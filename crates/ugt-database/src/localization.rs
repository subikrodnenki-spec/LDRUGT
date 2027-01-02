use std::collections::HashMap;
use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, Row, params};
use sha2::{Digest, Sha256};
use ugt_core::{
    Backup, BackupFile, Cast, Character, Game, GameId, Installation, JobId, JobState,
    LocalizationStore, Origin, Recalled, ReviewStatus, Rules, ScanReport, SourceString,
    StorageError, StoredTranslation, StringId, Support, Term, VersionId,
};
use uuid::Uuid;

use crate::Database;
use crate::games::{backend, find_game, insert_version, latest_version, path_text};
use crate::review::{origin, status};
use crate::{shared, versions};

/// Отметка в базе одна на все языки оригинала: японская строка отличается от
/// английской самим текстом, поэтому спутать их переводы нельзя.
pub const SOURCE_LANG: &str = "en";
pub const TARGET_LANG: &str = "ru";

impl LocalizationStore for Database {
    fn game(&self, id: GameId) -> Result<Game, StorageError> {
        find_game(&self.connection(), id)
    }

    fn current_version(&self, game: GameId) -> Result<(VersionId, ScanReport), StorageError> {
        latest_version(&self.connection(), game)
    }

    fn save_version(&self, game: GameId, report: &ScanReport) -> Result<VersionId, StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        let known: Option<String> = transaction
            .query_row(
                "SELECT id FROM game_versions WHERE game_id = ?1 AND fingerprint = ?2",
                [&game.to_string(), &report.fingerprint],
                |row| row.get(0),
            )
            .optional()
            .map_err(backend)?;
        let id = match known {
            Some(id) => {
                // Файлы те же, но новая версия UGT могла решить иначе.
                let (mode, reason) = support_columns(&report.support);
                let json = serde_json::to_string(report)
                    .map_err(|error| StorageError::Backend(Box::new(error)))?;
                transaction
                    .execute(
                        "UPDATE game_versions
                         SET scanned_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
                             support_mode = ?2, unsupported_reason = ?3, report_json = ?4,
                             has_anticheat = ?5, is_online = ?6
                         WHERE id = ?1",
                        params![
                            id,
                            mode,
                            reason,
                            json,
                            !report.anticheat.is_empty(),
                            !report.online.is_empty()
                        ],
                    )
                    .map_err(backend)?;
                id
            }
            None => insert_version(&transaction, &game.to_string(), report)?,
        };
        // Прежняя версия UGT могла не знать этот движок.
        transaction
            .execute(
                "UPDATE games SET engine = ?2 WHERE id = ?1",
                [&game.to_string(), report.engine.as_str()],
            )
            .map_err(backend)?;
        transaction.commit().map_err(backend)?;
        Ok(VersionId(id))
    }

    fn version_report(&self, version: &VersionId) -> Result<ScanReport, StorageError> {
        versions::report(&self.connection(), version)
    }

    fn last_translated(&self, game: GameId) -> Result<Option<VersionId>, StorageError> {
        versions::last_translated(&self.connection(), game)
    }

    fn version_strings(&self, version: &VersionId) -> Result<Vec<SourceString>, StorageError> {
        versions::strings(&self.connection(), version, false)
    }

    fn move_translations(
        &self,
        game: GameId,
        moved: &[(&SourceString, &SourceString)],
    ) -> Result<(), StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        versions::move_translations(&transaction, game, moved)?;
        transaction.commit().map_err(backend)
    }

    fn copy_live_strings(&self, from: &VersionId, to: &VersionId) -> Result<(), StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        versions::copy_live_strings(&transaction, from, to)?;
        transaction.commit().map_err(backend)
    }

    fn start_job(&self, version: &VersionId) -> Result<JobId, StorageError> {
        let id = Uuid::new_v4().to_string();
        self.connection()
            .execute(
                "INSERT INTO localization_jobs (id, game_version_id, mode, state)
                 SELECT ?1, id, support_mode, ?3 FROM game_versions WHERE id = ?2",
                params![id, version.0, JobState::Scanning.as_str()],
            )
            .map_err(backend)?;
        Ok(JobId(id))
    }

    fn update_job(
        &self,
        job: &JobId,
        state: JobState,
        error: Option<&str>,
    ) -> Result<(), StorageError> {
        self.connection()
            .execute(
                "UPDATE localization_jobs SET state = ?2, error_message = ?3,
                     finished_at = CASE WHEN ?4 THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END
                 WHERE id = ?1",
                params![job.0, state.as_str(), error, state.is_finished()],
            )
            .map_err(backend)?;
        Ok(())
    }

    fn save_strings(
        &self,
        version: &VersionId,
        strings: &[SourceString],
    ) -> Result<(), StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        let assets = assets(&transaction, version)?;
        {
            let mut insert = transaction
                .prepare(
                    "INSERT INTO strings
                         (id, asset_id, string_key, source_text, source_sha256, context, duplicate_of)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT (asset_id, string_key) DO UPDATE SET
                         source_text = excluded.source_text,
                         source_sha256 = excluded.source_sha256,
                         context = excluded.context
                     RETURNING id",
                )
                .map_err(backend)?;
            let mut first_with_text: HashMap<&str, String> = HashMap::new();
            for string in strings {
                let asset = asset(&assets, &string.id)?;
                let duplicate_of = first_with_text.get(string.text.as_str());
                let id: String = insert
                    .query_row(
                        params![
                            Uuid::new_v4().to_string(),
                            asset,
                            string.id.key,
                            string.text,
                            format!("{:x}", Sha256::digest(&string.text)),
                            string.context,
                            duplicate_of
                        ],
                        |row| row.get(0),
                    )
                    .map_err(backend)?;
                first_with_text.entry(&string.text).or_insert(id);
            }
        }
        // До 0.1.6 модель переводила и буквы кнопок: «X» как «И».
        transaction
            .execute(
                "DELETE FROM translations WHERE origin = 'model' AND status = 'draft'
                     AND string_id IN (SELECT strings.id FROM strings
                         JOIN assets ON assets.id = strings.asset_id
                         WHERE assets.game_version_id = ?1 AND source_text GLOB '[A-Za-z]')",
                [&version.0],
            )
            .map_err(backend)?;
        transaction.commit().map_err(backend)
    }

    fn recall(
        &self,
        game: GameId,
        strings: &[SourceString],
        best: Option<&str>,
    ) -> Result<Vec<Option<Recalled>>, StorageError> {
        let connection = self.connection();
        // Черновик, сделанный, когда говорящий был неизвестен, переводится
        // заново: в нём мог быть перепутан род.
        let mut same_string = connection
            .prepare(
                "SELECT translated_text, origin, status FROM translation_memory
                 WHERE source_lang = ?1 AND target_lang = ?2 AND normalized_source = ?3
                     AND source_text = ?4 AND game_id = ?5 AND string_key = ?6
                     AND status <> 'rejected'
                     AND NOT (origin = 'model' AND status = 'draft'
                         AND (?7 IS NOT NULL AND model_version IS NOT ?7
                             OR ?8 IS NOT NULL AND context IS NOT ?8))
                 ORDER BY origin <> 'model' DESC, status = 'reviewed' DESC, updated_at DESC
                 LIMIT 1",
            )
            .map_err(backend)?;
        let mut same_text = connection
            .prepare(
                "SELECT translated_text, origin, status FROM translation_memory
                 WHERE source_lang = ?1 AND target_lang = ?2 AND normalized_source = ?3
                     AND source_text = ?4 AND context IS ?5 AND status = 'reviewed'
                 ORDER BY origin = 'user' DESC, origin = 'model' DESC, updated_at DESC
                 LIMIT 1",
            )
            .map_err(backend)?;
        let game = game.to_string();
        let has_shared = shared::has_package(&connection, &game)?;
        strings
            .iter()
            .map(|string| {
                let normalized = normalize(&string.text);
                let found: Option<Recalled> = same_string
                    .query_row(
                        params![
                            SOURCE_LANG,
                            TARGET_LANG,
                            normalized,
                            string.text,
                            game,
                            memory_key(&string.id),
                            best,
                            string.context
                        ],
                        read_recalled,
                    )
                    .optional()
                    .map_err(backend)?;
                let is_own = |found: &Recalled| {
                    found.origin != Origin::Model || found.status == ReviewStatus::Reviewed
                };
                if has_shared
                    && !found.as_ref().is_some_and(is_own)
                    && let Some(shared) = shared::find(&connection, &game, string)?
                {
                    return Ok(Some(shared));
                }
                if found.is_some() {
                    return Ok(found);
                }
                same_text
                    .query_row(
                        params![
                            SOURCE_LANG,
                            TARGET_LANG,
                            normalized,
                            string.text,
                            string.context
                        ],
                        read_recalled,
                    )
                    .optional()
                    .map_err(backend)
            })
            .collect()
    }

    fn skip_shared(&self, game: GameId, strings: &[&SourceString]) -> Result<(), StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        for string in strings {
            shared::skip(&transaction, game, string)?;
        }
        transaction.commit().map_err(backend)
    }

    fn known_translations(
        &self,
        game: GameId,
        best: Option<&str>,
        limit: usize,
    ) -> Result<Vec<(String, String)>, StorageError> {
        let connection = self.connection();
        let mut newest = connection
            .prepare(
                "SELECT source_text, translated_text FROM translation_memory
                 WHERE source_lang = ?1 AND target_lang = ?2 AND game_id = ?3
                     AND status <> 'rejected'
                     AND NOT (origin = 'model' AND status = 'draft'
                         AND ?4 IS NOT NULL AND model_version IS NOT ?4)
                 ORDER BY updated_at DESC, rowid DESC LIMIT ?5",
            )
            .map_err(backend)?;
        let rows = newest
            .query_map(
                params![
                    SOURCE_LANG,
                    TARGET_LANG,
                    game.to_string(),
                    best,
                    i64::try_from(limit).unwrap_or(i64::MAX)
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .map_err(backend)?;
        Ok(rows.into_iter().rev().collect())
    }

    fn cast(&self, game: GameId) -> Result<Cast, StorageError> {
        Ok(Cast {
            hero: self.hero(game)?,
            characters: self.characters(game)?,
        })
    }

    fn rules(&self, game: GameId) -> Result<Rules, StorageError> {
        let (terms, found) = self.terms(game)?;
        Ok(Rules {
            terms,
            found,
            length: self.length_limits()?,
        })
    }

    fn save_characters(&self, game: GameId, characters: &[Character]) -> Result<(), StorageError> {
        self.replace_characters(game, characters)
    }

    fn save_found_terms(&self, game: GameId, terms: &[Term]) -> Result<(), StorageError> {
        self.replace_found_terms(game, terms)
    }

    fn save_translations(
        &self,
        game: GameId,
        version: &VersionId,
        translations: &[(&SourceString, StoredTranslation)],
    ) -> Result<(), StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        let assets = assets(&transaction, version)?;
        {
            let mut translation = transaction
                .prepare(
                    "INSERT INTO translations
                         (id, string_id, target_lang, translated_text, origin, status, issue)
                     SELECT ?1, id, ?2, ?3, ?7, ?8, ?4 FROM strings
                         WHERE asset_id = ?5 AND string_key = ?6
                     ON CONFLICT (string_id, target_lang) DO UPDATE SET
                         translated_text = excluded.translated_text,
                         origin = excluded.origin,
                         status = excluded.status,
                         issue = excluded.issue,
                         updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                     WHERE origin = 'import' OR origin = 'model' AND status = 'draft'",
                )
                .map_err(backend)?;
            let mut memory = transaction
                .prepare(
                    "INSERT INTO translation_memory
                         (id, source_text, normalized_source, translated_text, source_lang,
                          target_lang, context, game_id, string_key, model_version, origin, status)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'model', 'draft')
                     ON CONFLICT DO UPDATE SET
                         model_version = excluded.model_version,
                         context = excluded.context,
                         updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                     WHERE origin = 'model' AND status = 'draft'",
                )
                .map_err(backend)?;
            let mut used = transaction
                .prepare(
                    "UPDATE translation_memory SET usage_count = usage_count + 1
                     WHERE source_lang = ?1 AND target_lang = ?2 AND normalized_source = ?3
                         AND source_text = ?4 AND translated_text = ?5
                         AND game_id = ?6 AND string_key = ?7",
                )
                .map_err(backend)?;
            let game = game.to_string();
            for (string, stored) in translations {
                translation
                    .execute(params![
                        Uuid::new_v4().to_string(),
                        TARGET_LANG,
                        stored.text,
                        stored.issue,
                        asset(&assets, &string.id)?,
                        string.id.key,
                        stored.origin.as_str(),
                        stored.status.as_str()
                    ])
                    .map_err(backend)?;
                let normalized = normalize(&string.text);
                let key = memory_key(&string.id);
                if let Some(model) = &stored.model {
                    memory
                        .execute(params![
                            Uuid::new_v4().to_string(),
                            string.text,
                            normalized,
                            stored.text,
                            SOURCE_LANG,
                            TARGET_LANG,
                            string.context,
                            game,
                            key,
                            model
                        ])
                        .map_err(backend)?;
                } else {
                    used.execute(params![
                        SOURCE_LANG,
                        TARGET_LANG,
                        normalized,
                        string.text,
                        stored.text,
                        game,
                        key
                    ])
                    .map_err(backend)?;
                }
            }
        }
        transaction.commit().map_err(backend)
    }

    fn ready_translations(
        &self,
        version: &VersionId,
    ) -> Result<Vec<(String, String)>, StorageError> {
        self.connection()
            .prepare(
                "SELECT source_text, translated_text FROM translations
                 JOIN strings ON strings.id = string_id
                 JOIN assets ON assets.id = asset_id
                 WHERE game_version_id = ?1 AND format <> 'live' AND target_lang = ?2
                     AND status <> 'rejected'
                 ORDER BY status = 'reviewed' DESC, strings.rowid",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([&version.0, TARGET_LANG], |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })?
                    .collect()
            })
            .map_err(backend)
    }

    fn live_strings(&self, version: &VersionId) -> Result<Vec<SourceString>, StorageError> {
        versions::strings(&self.connection(), version, true)
    }

    fn save_live_strings(
        &self,
        version: &VersionId,
        strings: &[SourceString],
    ) -> Result<(), StorageError> {
        if strings.is_empty() {
            return Ok(());
        }
        self.connection()
            .execute(
                "INSERT INTO assets (id, game_version_id, relative_path, format, sha256, size_bytes)
                 VALUES (?1, ?2, ?3, 'live', ?4, 0)
                 ON CONFLICT (game_version_id, relative_path) DO NOTHING",
                params![
                    Uuid::new_v4().to_string(),
                    version.0,
                    ugt_core::LIVE_RESOURCE,
                    format!("{:x}", Sha256::digest(""))
                ],
            )
            .map_err(backend)?;
        self.save_strings(version, strings)
    }

    fn save_live_translation(
        &self,
        game: GameId,
        version: &VersionId,
        string: &SourceString,
        translation: StoredTranslation,
    ) -> Result<(), StorageError> {
        self.save_live_strings(version, std::slice::from_ref(string))?;
        self.save_translations(game, version, &[(string, translation)])
    }

    fn save_installation(
        &self,
        version: &VersionId,
        job: &JobId,
        backup: &Backup,
    ) -> Result<Installation, StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        let backup_id = Uuid::new_v4().to_string();
        transaction
            .execute(
                "INSERT INTO backups (id, game_version_id, directory) VALUES (?1, ?2, ?3)",
                params![backup_id, version.0, path_text(&backup.directory)?],
            )
            .map_err(backend)?;
        for file in &backup.files {
            transaction
                .execute(
                    "INSERT INTO backup_files
                         (backup_id, relative_path, kind, original_sha256, installed_sha256)
                     VALUES (?1, ?2, iif(?3 IS NULL, 'created', 'modified'), ?3, ?4)",
                    params![
                        backup_id,
                        file.relative_path,
                        file.original_sha256,
                        file.installed_sha256
                    ],
                )
                .map_err(backend)?;
        }
        let id = Uuid::new_v4().to_string();
        transaction
            .execute(
                "INSERT INTO installed_packages (id, game_version_id, backup_id, mode, job_id)
                 SELECT ?1, id, ?3, support_mode, ?4 FROM game_versions WHERE id = ?2",
                params![id, version.0, backup_id, job.0],
            )
            .map_err(backend)?;
        transaction.commit().map_err(backend)?;
        Ok(Installation {
            id,
            version: version.clone(),
            backup: backup.clone(),
        })
    }

    fn installation(&self, game: GameId) -> Result<Option<Installation>, StorageError> {
        let connection = self.connection();
        let found: Option<(String, String, String, String)> = connection
            .query_row(
                "SELECT installed_packages.id, backups.id, backups.directory, game_versions.id
                 FROM installed_packages
                 JOIN backups ON backups.id = backup_id
                 JOIN game_versions ON game_versions.id = installed_packages.game_version_id
                 WHERE game_id = ?1 AND uninstalled_at IS NULL
                 ORDER BY installed_at DESC LIMIT 1",
                [game.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(backend)?;
        let Some((id, backup_id, directory, version)) = found else {
            return Ok(None);
        };
        let files = connection
            .prepare(
                "SELECT relative_path, original_sha256, installed_sha256
                 FROM backup_files WHERE backup_id = ?1 ORDER BY relative_path",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([backup_id], |row| {
                        Ok(BackupFile {
                            relative_path: row.get(0)?,
                            original_sha256: row.get(1)?,
                            installed_sha256: row.get(2)?,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(backend)?;
        Ok(Some(Installation {
            id,
            version: VersionId(version),
            backup: Backup {
                directory: PathBuf::from(directory),
                files,
            },
        }))
    }

    fn finish_installation(&self, installation: &Installation) -> Result<(), StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        for sql in [
            "UPDATE backups SET restored_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = (SELECT backup_id FROM installed_packages WHERE id = ?1)",
            "UPDATE installed_packages SET uninstalled_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1",
        ] {
            transaction
                .execute(sql, [&installation.id])
                .map_err(backend)?;
        }
        transaction.commit().map_err(backend)
    }
}

fn read_recalled(row: &Row<'_>) -> rusqlite::Result<Recalled> {
    Ok(Recalled {
        text: row.get(0)?,
        origin: origin(row, 1)?.unwrap_or(Origin::Model),
        status: status(row, 2)?.unwrap_or(ReviewStatus::Draft),
    })
}

pub fn source_string(
    resource: String,
    key: String,
    text: String,
    context: Option<String>,
) -> SourceString {
    SourceString {
        id: StringId { resource, key },
        text,
        context,
    }
}

/// Файлы с текстом этой сборки: путь и номер записи.
fn assets(
    connection: &Connection,
    version: &VersionId,
) -> Result<HashMap<String, String>, StorageError> {
    connection
        .prepare("SELECT relative_path, id FROM assets WHERE game_version_id = ?1")
        .and_then(|mut statement| {
            statement
                .query_map([&version.0], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .map_err(backend)
}

fn asset<'a>(
    assets: &'a HashMap<String, String>,
    id: &StringId,
) -> Result<&'a String, StorageError> {
    assets.get(&id.resource).ok_or_else(|| {
        StorageError::CorruptedRecord(format!("нет файла «{}» с текстом", id.resource))
    })
}

pub fn memory_key(id: &StringId) -> String {
    format!("{}#{}", id.resource, id.key)
}

/// Вид текста для поиска: без учёта регистра и лишних пробелов.
pub fn normalize(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// Режим, под которым анализ игры хранится в базе, и причина отказа.
pub fn support_columns(support: &Support) -> (&'static str, Option<&str>) {
    match support {
        Support::Files => ("files", None),
        Support::Plugin => ("plugin", None),
        Support::None { reason } => ("none", Some(reason)),
    }
}
