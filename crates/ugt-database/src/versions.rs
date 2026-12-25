//! Переход на новую сборку игры: что было в прежней и что из этого остаётся.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};
use ugt_core::{GameId, ScanReport, SourceString, StorageError, StringId, VersionId};
use uuid::Uuid;

use crate::games::backend;
use crate::localization::memory_key;

pub fn report(connection: &Connection, version: &VersionId) -> Result<ScanReport, StorageError> {
    let json: Option<String> = connection
        .query_row(
            "SELECT report_json FROM game_versions WHERE id = ?1",
            [&version.0],
            |row| row.get(0),
        )
        .map_err(backend)?;
    json.and_then(|json| serde_json::from_str(&json).ok())
        .ok_or_else(|| StorageError::CorruptedRecord(format!("отчёт о сборке {}", version.0)))
}

/// Сборка, на которую перевод ставили последний раз, даже если он уже убран.
pub fn last_translated(
    connection: &Connection,
    game: GameId,
) -> Result<Option<VersionId>, StorageError> {
    connection
        .query_row(
            "SELECT game_version_id FROM installed_packages
             JOIN game_versions ON game_versions.id = game_version_id
             WHERE game_id = ?1
             ORDER BY installed_at DESC, installed_packages.rowid DESC LIMIT 1",
            [game.to_string()],
            |row| row.get(0).map(VersionId),
        )
        .optional()
        .map_err(backend)
}

/// Строки сборки: из файлов игры или присланные модом.
pub fn strings(
    connection: &Connection,
    version: &VersionId,
    live: bool,
) -> Result<Vec<SourceString>, StorageError> {
    connection
        .prepare(
            "SELECT relative_path, string_key, source_text, context FROM strings
             JOIN assets ON assets.id = asset_id
             WHERE game_version_id = ?1 AND (format = 'live') = ?2
             ORDER BY strings.rowid",
        )
        .and_then(|mut statement| {
            statement
                .query_map(params![version.0, live], |row| {
                    Ok(SourceString {
                        id: StringId {
                            resource: row.get(0)?,
                            key: row.get(1)?,
                        },
                        text: row.get(2)?,
                        context: row.get(3)?,
                    })
                })?
                .collect()
        })
        .map_err(backend)
}

/// Повторяет переводы строк в памяти для их нового места. Прежние записи
/// остаются: игру могут вернуть к старой сборке.
pub fn move_translations(
    transaction: &Transaction<'_>,
    game: GameId,
    moved: &[(&SourceString, &SourceString)],
) -> Result<(), StorageError> {
    let mut copy = transaction
        .prepare(
            "INSERT INTO translation_memory
                 (id, source_text, normalized_source, translated_text, source_lang, target_lang,
                  context, game_id, string_key, model_version, origin, status, usage_count,
                  created_at, updated_at)
             SELECT ?5 || '-' || rowid, source_text, normalized_source, translated_text,
                 source_lang, target_lang, ?6, game_id, ?4, model_version, origin, status, 0,
                 created_at, updated_at
             FROM translation_memory
             WHERE game_id = ?1 AND string_key = ?2 AND source_text = ?3
             ON CONFLICT DO NOTHING",
        )
        .map_err(backend)?;
    let game = game.to_string();
    for (old, new) in moved {
        copy.execute(params![
            game,
            memory_key(&old.id),
            old.text,
            memory_key(&new.id),
            Uuid::new_v4().to_string(),
            new.context,
        ])
        .map_err(backend)?;
    }
    Ok(())
}

/// Переносит в новую сборку строки, которые мод прислал в прежней. Есть ли они
/// в игре до сих пор, узнать нельзя, а лишний перевод ей не мешает.
pub fn copy_live_strings(
    transaction: &Transaction<'_>,
    from: &VersionId,
    to: &VersionId,
) -> Result<(), StorageError> {
    let strings = strings(transaction, from, true)?;
    let Some(first) = strings.first() else {
        return Ok(());
    };
    transaction
        .execute(
            "INSERT INTO assets (id, game_version_id, relative_path, format, sha256, size_bytes)
             VALUES (?1, ?2, ?3, 'live', ?4, 0)
             ON CONFLICT (game_version_id, relative_path) DO NOTHING",
            params![
                Uuid::new_v4().to_string(),
                to.0,
                first.id.resource,
                format!("{:x}", Sha256::digest(""))
            ],
        )
        .map_err(backend)?;
    let id_of = "(SELECT id FROM assets WHERE game_version_id = ?1 AND format = 'live')";
    let mut copy_string = transaction
        .prepare(&format!(
            "INSERT INTO strings (id, asset_id, string_key, source_text, source_sha256, context)
             SELECT ?3, {}, string_key, source_text, source_sha256, context FROM strings
             WHERE asset_id = {id_of} AND string_key = ?4
             ON CONFLICT DO NOTHING",
            id_of.replace("?1", "?2")
        ))
        .map_err(backend)?;
    let mut copy_translation = transaction
        .prepare(&format!(
            "INSERT INTO translations
                 (id, string_id, target_lang, translated_text, origin, status, issue)
             SELECT ?3 || '-' || translations.rowid,
                 (SELECT id FROM strings WHERE string_key = ?4 AND asset_id = {}),
                 target_lang, translated_text, origin, status, issue
             FROM translations JOIN strings ON strings.id = string_id
             WHERE asset_id = {id_of} AND string_key = ?4
             ON CONFLICT DO NOTHING",
            id_of.replace("?1", "?2")
        ))
        .map_err(backend)?;
    for string in &strings {
        let id = Uuid::new_v4().to_string();
        let values = params![from.0, to.0, id, string.id.key];
        copy_string.execute(values).map_err(backend)?;
        copy_translation.execute(values).map_err(backend)?;
    }
    Ok(())
}
