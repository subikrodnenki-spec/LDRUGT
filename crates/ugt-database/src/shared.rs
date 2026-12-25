//! Переводы других игроков и свои переводы, выложенные в каталог.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use ugt_core::{
    Character, GameId, Gender, Origin, Recalled, ReviewStatus, SourceString, StorageError,
    StringId, Term,
};
use uuid::Uuid;

use crate::Database;
use crate::games::backend;
use crate::localization::TARGET_LANG;
use crate::review::{origin, status};

/// Знаков в отпечатке строки.
pub const HASH_LENGTH: usize = 32;

/// Отпечаток английской строки. По нему узнают свою строку, а прочитать её
/// нельзя: текст игры вместе с переводом не передаётся.
#[must_use]
pub fn source_hash(text: &str) -> String {
    let mut hash = format!("{:x}", Sha256::digest(text));
    hash.truncate(HASH_LENGTH);
    hash
}

/// Перевод одной строки, которым можно поделиться.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedString {
    pub id: StringId,
    pub hash: String,
    pub translation: String,
    pub is_reviewed: bool,
}

/// Чужой перевод, загруженный для игры.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedPackage {
    pub sha256: String,
    /// Описание перевода, каким его прислали.
    pub manifest: String,
    pub catalog_id: Option<String>,
    /// Сколько строк игры есть в переводе и сколько их всего.
    pub fits: Option<(usize, usize)>,
    pub imported_at: String,
}

/// Свой перевод, выложенный в каталог.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Publication {
    pub catalog_id: String,
    pub title: String,
    pub note: Option<String>,
    pub sha256: String,
    pub published_at: String,
}

impl Database {
    /// Все переводы текущей сборки игры и откуда они взялись.
    pub fn translations_to_share(
        &self,
        game: GameId,
    ) -> Result<Vec<(SharedString, Origin)>, StorageError> {
        self.connection()
            .prepare(
                "SELECT relative_path, string_key, substr(source_sha256, 1, ?3),
                     translated_text, origin, status
                 FROM translations
                 JOIN strings ON strings.id = string_id
                 JOIN assets ON assets.id = asset_id
                 WHERE game_version_id = (SELECT id FROM game_versions WHERE game_id = ?1
                                          ORDER BY scanned_at DESC LIMIT 1)
                     AND target_lang = ?2 AND status <> 'rejected'
                 ORDER BY assets.rowid, strings.rowid",
            )
            .and_then(|mut statement| {
                statement
                    .query_map(
                        params![game.to_string(), TARGET_LANG, HASH_LENGTH as i64],
                        |row| {
                            let shared = SharedString {
                                id: StringId {
                                    resource: row.get(0)?,
                                    key: row.get(1)?,
                                },
                                hash: row.get(2)?,
                                translation: row.get(3)?,
                                is_reviewed: status(row, 5)? == Some(ReviewStatus::Reviewed),
                            };
                            Ok((shared, origin(row, 4)?.unwrap_or(Origin::Model)))
                        },
                    )?
                    .collect()
            })
            .map_err(backend)
    }

    /// Есть ли в текущей сборке игры хоть одна переведённая строка.
    pub fn has_translations(&self, game: GameId) -> Result<bool, StorageError> {
        self.connection()
            .query_row(
                "SELECT EXISTS (
                     SELECT 1 FROM translations
                     JOIN strings ON strings.id = string_id
                     JOIN assets ON assets.id = asset_id
                     WHERE game_version_id = (SELECT id FROM game_versions WHERE game_id = ?1
                                              ORDER BY scanned_at DESC LIMIT 1)
                         AND status <> 'rejected')",
                [game.to_string()],
                |row| row.get(0),
            )
            .map_err(backend)
    }

    /// Сколько строк из файлов текущей сборки осталось без перевода.
    pub fn untranslated(&self, game: GameId) -> Result<usize, StorageError> {
        self.connection()
            .query_row(
                "SELECT count(*) FROM strings
                 JOIN assets ON assets.id = asset_id
                 WHERE game_version_id = (SELECT id FROM game_versions WHERE game_id = ?1
                                          ORDER BY scanned_at DESC LIMIT 1)
                     AND format <> 'live'
                     AND NOT EXISTS (SELECT 1 FROM translations
                                     WHERE string_id = strings.id AND status <> 'rejected')",
                [game.to_string()],
                |row| {
                    row.get(0)
                        .map(|count: i64| usize::try_from(count).unwrap_or(0))
                },
            )
            .map_err(backend)
    }

    /// Чужой перевод этой игры, если он загружен.
    pub fn shared_package(&self, game: GameId) -> Result<Option<SharedPackage>, StorageError> {
        self.connection()
            .query_row(
                "SELECT package_sha256, manifest_json, catalog_id, matched, total, imported_at
                 FROM shared_packages WHERE game_id = ?1",
                [game.to_string()],
                |row| {
                    let count = |index| -> rusqlite::Result<Option<usize>> {
                        let count: Option<i64> = row.get(index)?;
                        Ok(count.map(|count| usize::try_from(count).unwrap_or_default()))
                    };
                    Ok(SharedPackage {
                        sha256: row.get(0)?,
                        manifest: row.get(1)?,
                        catalog_id: row.get(2)?,
                        fits: count(3)?.zip(count(4)?),
                        imported_at: row.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(backend)
    }

    /// Записывает чужой перевод вместо прежнего. В игру он попадёт при
    /// следующей русификации. Время записи ставит база.
    pub fn save_shared_package(
        &self,
        game: GameId,
        package: &SharedPackage,
        strings: &[SharedString],
    ) -> Result<(), StorageError> {
        let count = |value: usize| i64::try_from(value).unwrap_or(i64::MAX);
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        forget(&transaction, game)?;
        let game = game.to_string();
        transaction
            .execute(
                "INSERT INTO shared_packages
                     (game_id, package_sha256, manifest_json, catalog_id, matched, total)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    game,
                    package.sha256,
                    package.manifest,
                    package.catalog_id,
                    package.fits.map(|(matched, _)| count(matched)),
                    package.fits.map(|(_, total)| count(total)),
                ],
            )
            .map_err(backend)?;
        {
            let mut insert = transaction
                .prepare(
                    "INSERT INTO shared_strings
                         (game_id, resource, string_key, source_hash, translated_text, is_reviewed)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT DO NOTHING",
                )
                .map_err(backend)?;
            for string in strings {
                insert
                    .execute(params![
                        game,
                        string.id.resource,
                        string.id.key,
                        string.hash,
                        string.translation,
                        string.is_reviewed
                    ])
                    .map_err(backend)?;
            }
        }
        transaction.commit().map_err(backend)
    }

    /// Убирает чужой перевод. Строки, которые пользователь исправил или
    /// одобрил, остаются.
    pub fn forget_shared_package(&self, game: GameId) -> Result<(), StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        forget(&transaction, game)?;
        transaction.commit().map_err(backend)
    }

    /// Добавляет в словарь игры слова, которых там нет. Возвращает их число.
    pub fn add_terms(&self, game: GameId, terms: &[Term]) -> Result<usize, StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        let mut added = 0;
        for term in terms {
            added += transaction
                .execute(
                    "INSERT INTO glossary (id, game_id, source_term, translation)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT DO UPDATE SET
                         source_term = excluded.source_term,
                         translation = excluded.translation,
                         origin = 'user'
                     WHERE origin = 'found'",
                    params![
                        Uuid::new_v4().to_string(),
                        game.to_string(),
                        term.source,
                        term.translation
                    ],
                )
                .map_err(backend)?;
        }
        transaction.commit().map_err(backend)?;
        Ok(added)
    }

    /// Записывает персонажей, которых проверил человек. Тех, кого проверил сам
    /// пользователь, не меняет.
    pub fn add_characters(
        &self,
        game: GameId,
        characters: &[Character],
    ) -> Result<usize, StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        let mut added = 0;
        for character in characters {
            added += transaction
                .execute(
                    "INSERT INTO characters (game_id, name, translation, gender, origin)
                     VALUES (?1, ?2, ?3, ?4, 'user')
                     ON CONFLICT (game_id, name) DO UPDATE SET
                         translation = excluded.translation,
                         gender = excluded.gender,
                         origin = 'user'
                     WHERE origin = 'found'",
                    params![
                        game.to_string(),
                        character.name,
                        character.translation,
                        character.gender.map(Gender::as_str)
                    ],
                )
                .map_err(backend)?;
        }
        transaction.commit().map_err(backend)?;
        Ok(added)
    }

    pub fn publication(&self, game: GameId) -> Result<Option<Publication>, StorageError> {
        self.connection()
            .query_row(
                "SELECT catalog_id, title, note, package_sha256, published_at
                 FROM publications WHERE game_id = ?1",
                [game.to_string()],
                |row| {
                    Ok(Publication {
                        catalog_id: row.get(0)?,
                        title: row.get(1)?,
                        note: row.get(2)?,
                        sha256: row.get(3)?,
                        published_at: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(backend)
    }

    /// Запоминает, что перевод выложен. Время записи ставит база.
    pub fn save_publication(
        &self,
        game: GameId,
        publication: &Publication,
    ) -> Result<(), StorageError> {
        self.connection()
            .execute(
                "INSERT OR REPLACE INTO publications
                     (game_id, catalog_id, title, note, package_sha256)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    game.to_string(),
                    publication.catalog_id,
                    publication.title,
                    publication.note,
                    publication.sha256
                ],
            )
            .map_err(backend)?;
        Ok(())
    }

    /// Забывает запись каталога, какой бы игре она ни принадлежала.
    pub fn forget_publication(&self, catalog_id: &str) -> Result<(), StorageError> {
        self.connection()
            .execute(
                "DELETE FROM publications WHERE catalog_id = ?1",
                [catalog_id],
            )
            .map_err(backend)?;
        Ok(())
    }
}

fn forget(transaction: &Transaction<'_>, game: GameId) -> Result<(), StorageError> {
    let game = game.to_string();
    for sql in [
        "DELETE FROM shared_packages WHERE game_id = ?1",
        // Одобренное пользователем лежит и в памяти переводов.
        "DELETE FROM translations WHERE origin = 'import' AND string_id IN (
             SELECT strings.id FROM strings
             JOIN assets ON assets.id = asset_id
             JOIN game_versions ON game_versions.id = game_version_id
             WHERE game_id = ?1 AND NOT EXISTS (
                 SELECT 1 FROM translation_memory
                 WHERE translation_memory.game_id = ?1 AND origin = 'import'
                     AND translation_memory.string_key =
                         relative_path || '#' || strings.string_key
                     AND translation_memory.source_text = strings.source_text))",
    ] {
        transaction.execute(sql, [&game]).map_err(backend)?;
    }
    Ok(())
}

pub fn has_package(connection: &Connection, game: &str) -> Result<bool, StorageError> {
    connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM shared_packages WHERE game_id = ?1)",
            [game],
            |row| row.get(0),
        )
        .map_err(backend)
}

/// Чужой перевод строки. Лучше всего подходит та же строка в том же месте. Если
/// игра обновилась и строки сдвинулись, подходит и такой же текст в другом.
pub fn find(
    connection: &Connection,
    game: &str,
    string: &SourceString,
) -> Result<Option<Recalled>, StorageError> {
    let found: Option<(Option<String>, bool)> = connection
        .prepare_cached(
            "SELECT translated_text, is_reviewed FROM (
                 SELECT *, resource = ?3 AND string_key = ?4 AS is_same_place
                 FROM shared_strings WHERE game_id = ?1 AND source_hash = ?2)
             WHERE is_same_place OR translated_text IS NOT NULL
             ORDER BY is_same_place DESC, is_reviewed DESC, id LIMIT 1",
        )
        .and_then(|mut statement| {
            statement
                .query_row(
                    params![
                        game,
                        source_hash(&string.text),
                        string.id.resource,
                        string.id.key
                    ],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
        })
        .map_err(backend)?;
    Ok(found.and_then(|(text, is_reviewed)| {
        Some(Recalled {
            text: text?,
            origin: Origin::Import,
            status: if is_reviewed {
                ReviewStatus::Reviewed
            } else {
                ReviewStatus::Draft
            },
        })
    }))
}

/// Больше не предлагает этой строке чужой перевод.
pub fn skip(
    connection: &Connection,
    game: GameId,
    string: &SourceString,
) -> Result<(), StorageError> {
    connection
        .prepare_cached(
            "INSERT INTO shared_strings (game_id, resource, string_key, source_hash)
             SELECT game_id, ?2, ?3, ?4 FROM shared_packages WHERE game_id = ?1
             ON CONFLICT DO UPDATE SET translated_text = NULL",
        )
        .and_then(|mut statement| {
            statement.execute(params![
                game.to_string(),
                string.id.resource,
                string.id.key,
                source_hash(&string.text)
            ])
        })
        .map_err(backend)?;
    Ok(())
}
