//! Память переводов для страницы «Память»: поиск, правка, удаление, обмен
//! через файл и подсказки похожих строк.

use std::collections::HashSet;

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ugt_core::{GameId, Origin, ReviewStatus, StorageError, StoredTranslation};
use uuid::Uuid;

use crate::Database;
use crate::games::backend;
use crate::localization::{SOURCE_LANG, TARGET_LANG, normalize};
use crate::review::Change;
use crate::review::{origin, status};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRow {
    pub id: String,
    pub source: String,
    pub translation: String,
    pub context: Option<String>,
    /// Название игры. `None`: запись пришла из файла или игра удалена.
    pub game: Option<String>,
    pub origin: Option<Origin>,
    pub status: Option<ReviewStatus>,
}

/// Игра, по которой можно отобрать записи.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryGame {
    pub id: String,
    pub title: String,
}

/// Место в игре, где стоит фраза из памяти.
struct Place {
    game: GameId,
    string: String,
    /// Это та самая строка, к которой относится запись.
    is_own: bool,
}

/// Запись в файле для обмена.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub source: String,
    pub translation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    pub reviewed: bool,
}

/// Перевод похожей строки: только подсказка, сам он никуда не ставится.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Similar {
    pub source: String,
    pub translation: String,
    pub game: Option<String>,
    pub reviewed: bool,
    /// Насколько похож оригинал, в процентах.
    pub likeness: usize,
}

/// Что именно исправляют или удаляют.
struct Phrase {
    game: Option<String>,
    source: String,
    translation: String,
}

/// Записи фразы `?3` (`?2` её вид для поиска) в игре `?1`.
const SAME_SOURCE: &str = "source_lang = 'en' AND target_lang = 'ru'
    AND normalized_source = ?2 AND source_text = ?3 AND game_id IS ?1";

/// Менее похожие строки только мешают.
const MIN_LIKENESS: usize = 50;

impl Database {
    pub fn memory_row(&self, id: &str) -> Result<MemoryRow, StorageError> {
        self.connection()
            .query_row(
                "SELECT translation_memory.id, source_text, translated_text, context, title, origin,
                     status
                 FROM translation_memory LEFT JOIN games ON games.id = game_id
                 WHERE translation_memory.id = ?1",
                [id],
                read_memory,
            )
            .optional()
            .map_err(backend)?
            .ok_or(StorageError::StringNotFound)
    }

    /// Меняет запись памяти и ту же фразу везде, где она есть в этой игре: одна
    /// и та же фраза бывает в ней несколько раз, и какая из них на экране, не
    /// видно. Другой перевод, который человек дал сам, остаётся, если только игру
    /// переводит не мод: он узнаёт строку по тексту, и перевод у неё один. В редакторе всё
    /// это можно отменить. Возвращает игры, которых коснулась правка.
    pub fn edit_memory(&self, id: &str, text: &str) -> Result<Vec<GameId>, StorageError> {
        let edited = StoredTranslation {
            text: text.to_owned(),
            issue: None,
            model: None,
            origin: Origin::User,
            status: ReviewStatus::Reviewed,
        };
        let was = self.phrase(id)?;
        let places = self.places(id)?;
        let has_own = places.iter().any(|place| place.is_own);
        let mut games: Vec<(GameId, Vec<Change>)> = Vec::new();
        for place in places {
            let change = (place.string, Some(edited.clone()));
            match games.iter_mut().find(|(game, _)| *game == place.game) {
                Some((_, changes)) => changes.push(change),
                None => games.push((place.game, vec![change])),
            }
        }
        // Строки этой записи в нынешней сборке игры может и не быть.
        if !has_own {
            self.edit_entry(id, text)?;
        }
        for (game, changes) in &games {
            self.change(*game, "правка в памяти переводов", changes)?;
        }
        // Записи мест, которых в нынешней сборке нет: иначе рядом с правкой
        // осталась бы вторая строка с прежним переводом.
        for other in self.outdated(&was, text)? {
            self.edit_entry(&other, text)?;
        }
        Ok(games.into_iter().map(|(game, _)| game).collect())
    }

    fn edit_entry(&self, id: &str, text: &str) -> Result<(), StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        // Такая же запись могла быть и раньше: останется одна.
        transaction
            .execute(
                "DELETE FROM translation_memory WHERE id IN (
                     SELECT other.id FROM translation_memory AS other
                     JOIN translation_memory AS this ON this.id = ?1
                     WHERE other.id <> this.id AND other.source_text = this.source_text
                         AND other.translated_text = ?2
                         AND (other.string_key IS NOT NULL OR other.context IS this.context)
                         AND other.game_id IS this.game_id
                         AND other.string_key IS this.string_key)",
                params![id, text],
            )
            .map_err(backend)?;
        transaction
            .execute(
                "UPDATE translation_memory SET translated_text = ?2, origin = 'user',
                     status = 'reviewed', model_version = NULL,
                     updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 WHERE id = ?1",
                params![id, text],
            )
            .map_err(backend)?;
        transaction.commit().map_err(backend)
    }

    /// Удаляет перевод фразы вместе с прежними вариантами, иначе вместо него
    /// в списке появился бы старый. В редакторе он удаляется тоже: там он
    /// показывался бы, а в игру уже не попал бы.
    pub fn delete_memory(&self, id: &str) -> Result<(), StorageError> {
        let phrase = self.phrase(id)?;
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        let keys: Vec<Option<String>> = transaction
            .prepare(&format!(
                "SELECT DISTINCT string_key FROM translation_memory AS this
                 WHERE {SAME_SOURCE} AND translated_text = ?4"
            ))
            .and_then(|mut statement| {
                statement
                    .query_map(
                        params![
                            phrase.game,
                            normalize(&phrase.source),
                            phrase.source,
                            phrase.translation
                        ],
                        |row| row.get(0),
                    )?
                    .collect()
            })
            .map_err(backend)?;
        for key in keys {
            transaction
                .execute(
                    &format!(
                        "DELETE FROM translation_memory WHERE id IN (
                             SELECT id FROM translation_memory AS this WHERE {SAME_SOURCE}
                                 AND string_key IS ?5
                                 AND (string_key IS NOT NULL OR translated_text = ?4))"
                    ),
                    params![
                        phrase.game,
                        normalize(&phrase.source),
                        phrase.source,
                        phrase.translation,
                        key
                    ],
                )
                .map_err(backend)?;
            transaction
                .execute(
                    "DELETE FROM translations WHERE target_lang = 'ru' AND string_id IN (
                         SELECT strings.id FROM strings JOIN assets ON assets.id = asset_id
                         WHERE source_sha256 = ?1 AND source_text = ?2
                             AND relative_path || '#' || string_key = ?4
                             AND game_version_id = (SELECT id FROM game_versions
                                 WHERE game_id = ?3 ORDER BY scanned_at DESC LIMIT 1))",
                    params![
                        format!("{:x}", Sha256::digest(&phrase.source)),
                        phrase.source,
                        phrase.game,
                        key
                    ],
                )
                .map_err(backend)?;
        }
        transaction.commit().map_err(backend)
    }

    /// Стирает переводы игры, а без номера переводы всех игр: и машинные, и
    /// сделанные человеком, и загруженные от других игроков. Убрать перевод из
    /// самой игры удаётся не всегда, поэтому запоминается, что ставить поверх
    /// него отдельные правки уже нельзя.
    pub fn clear_memory(&self, game: Option<GameId>) -> Result<(), StorageError> {
        let game = game.map(|game| game.to_string());
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        for sql in [
            "DELETE FROM translation_memory WHERE ?1 IS NULL OR game_id = ?1",
            "DELETE FROM translations WHERE ?1 IS NULL OR string_id IN (
                 SELECT strings.id FROM strings
                 JOIN assets ON assets.id = asset_id
                 JOIN game_versions ON game_versions.id = game_version_id
                 WHERE game_id = ?1)",
            "DELETE FROM shared_packages WHERE ?1 IS NULL OR game_id = ?1",
            "DELETE FROM edit_steps WHERE ?1 IS NULL OR game_id = ?1",
            "INSERT OR REPLACE INTO settings (key, value_json)
             SELECT 'memory_cleared:' || id, 'true' FROM games WHERE ?1 IS NULL OR id = ?1",
        ] {
            transaction.execute(sql, [&game]).map_err(backend)?;
        }
        transaction.commit().map_err(backend)
    }

    /// Переводы игры стёрты, и заново её ещё не переводили.
    pub fn is_cleared(&self, game: GameId) -> Result<bool, StorageError> {
        self.connection()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM settings WHERE key = 'memory_cleared:' || ?1)",
                [game.to_string()],
                |row| row.get(0),
            )
            .map_err(backend)
    }

    /// Игра снова переведена целиком.
    pub fn forget_cleared(&self, game: GameId) -> Result<(), StorageError> {
        self.connection()
            .execute(
                "DELETE FROM settings WHERE key = 'memory_cleared:' || ?1",
                [game.to_string()],
            )
            .map(|_| ())
            .map_err(backend)
    }

    fn phrase(&self, id: &str) -> Result<Phrase, StorageError> {
        self.connection()
            .query_row(
                "SELECT game_id, source_text, translated_text FROM translation_memory
                 WHERE id = ?1",
                [id],
                |row| {
                    Ok(Phrase {
                        game: row.get(0)?,
                        source: row.get(1)?,
                        translation: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(backend)?
            .ok_or(StorageError::StringNotFound)
    }

    /// Записи той же фразы, до которых правка строк игры не дошла. Не считаются
    /// те, на смену которым для того же места уже есть другая: они не видны.
    fn outdated(&self, phrase: &Phrase, text: &str) -> Result<Vec<String>, StorageError> {
        self.connection()
            .prepare(&format!(
                "SELECT id FROM translation_memory AS this
                 WHERE {SAME_SOURCE} AND status <> 'rejected' AND translated_text <> ?5
                     AND (translated_text = ?4 OR game_id IS NOT NULL AND (status = 'draft'
                         OR (SELECT support_mode FROM game_versions AS last
                             WHERE last.game_id = this.game_id
                             ORDER BY scanned_at DESC LIMIT 1) = 'plugin'))
                     AND NOT EXISTS (
                         SELECT 1 FROM translation_memory AS other
                         WHERE other.game_id = this.game_id AND other.string_key = this.string_key
                             AND other.source_text = this.source_text
                             AND other.status <> 'rejected'
                             AND (other.origin <> 'model', other.status = 'reviewed',
                                  other.updated_at, other.rowid)
                               > (this.origin <> 'model', this.status = 'reviewed',
                                  this.updated_at, this.rowid))"
            ))
            .and_then(|mut statement| {
                statement
                    .query_map(
                        params![
                            phrase.game,
                            normalize(&phrase.source),
                            phrase.source,
                            phrase.translation,
                            text
                        ],
                        |row| row.get(0),
                    )?
                    .collect()
            })
            .map_err(backend)
    }

    /// Где в играх стоит эта фраза. Запись из файла ни к какой игре не относится,
    /// поэтому для неё подходят все места, где стоит её перевод.
    fn places(&self, id: &str) -> Result<Vec<Place>, StorageError> {
        let connection = self.connection();
        let source: String = connection
            .query_row(
                "SELECT source_text FROM translation_memory WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(backend)?
            .ok_or(StorageError::StringNotFound)?;
        connection
            .prepare(
                "SELECT versions.game_id, strings.id,
                     memory.game_id IS NOT NULL
                         AND relative_path || '#' || strings.string_key = memory.string_key AS own
                 FROM translation_memory AS memory
                 JOIN strings ON source_sha256 = ?2 AND strings.source_text = memory.source_text
                 JOIN assets ON assets.id = asset_id
                 JOIN game_versions AS versions ON versions.id = game_version_id
                 LEFT JOIN translations AS known
                     ON known.string_id = strings.id AND known.target_lang = 'ru'
                 WHERE memory.id = ?1
                     AND versions.id = (SELECT id FROM game_versions AS last
                         WHERE last.game_id = versions.game_id
                         ORDER BY scanned_at DESC LIMIT 1)
                     AND CASE WHEN memory.game_id IS NULL
                         THEN known.translated_text = memory.translated_text
                             AND known.origin <> 'user'
                         ELSE versions.game_id = memory.game_id
                             AND (own OR known.status = 'draft'
                                 OR support_mode = 'plugin' AND known.id IS NOT NULL
                                 OR known.translated_text = memory.translated_text
                                 OR known.id IS NULL AND duplicate_of IS NULL)
                         END",
            )
            .and_then(|mut statement| {
                statement
                    .query_map(
                        params![id, format!("{:x}", Sha256::digest(&source))],
                        |row| {
                            let game: String = row.get(0)?;
                            let (string, is_own) = (row.get(1)?, row.get(2)?);
                            Ok(GameId::parse(&game).map(|game| Place {
                                game,
                                string,
                                is_own,
                            }))
                        },
                    )?
                    .filter_map(Result::transpose)
                    .collect()
            })
            .map_err(backend)
    }

    /// Игры, переводы которых есть в памяти, по алфавиту.
    pub fn memory_games(&self) -> Result<Vec<MemoryGame>, StorageError> {
        self.connection()
            .prepare(
                "SELECT id, title FROM games
                 WHERE EXISTS (SELECT 1 FROM translation_memory WHERE game_id = games.id)
                 ORDER BY folded(title), created_at",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| {
                        Ok(MemoryGame {
                            id: row.get(0)?,
                            title: row.get(1)?,
                        })
                    })?
                    .collect()
            })
            .map_err(backend)
    }

    /// Вся память для файла. Одинаковые записи разных игр объединяются.
    pub fn export_memory(&self, reviewed_only: bool) -> Result<Vec<Entry>, StorageError> {
        self.connection()
            .prepare(
                "SELECT source_text, translated_text, context, max(status = 'reviewed')
                 FROM translation_memory
                 WHERE source_lang = 'en' AND target_lang = 'ru' AND status <> 'rejected'
                     AND (NOT ?1 OR status = 'reviewed')
                 GROUP BY source_text, translated_text, context
                 ORDER BY min(rowid)",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([reviewed_only], |row| {
                        Ok(Entry {
                            source: row.get(0)?,
                            translation: row.get(1)?,
                            context: row.get(2)?,
                            reviewed: row.get(3)?,
                        })
                    })?
                    .collect()
            })
            .map_err(backend)
    }

    /// Добавляет записи из файла. То, что уже есть, не меняется. Возвращает,
    /// сколько записей новых.
    pub fn import_memory(&self, entries: &[Entry]) -> Result<usize, StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        let mut added = 0;
        {
            let mut insert = transaction
                .prepare(
                    "INSERT INTO translation_memory
                         (id, source_text, normalized_source, translated_text, source_lang,
                          target_lang, context, origin, status)
                     SELECT ?1, ?2, ?3, ?4, 'en', 'ru', ?5, 'import', ?6
                     WHERE NOT EXISTS (
                         SELECT 1 FROM translation_memory
                         WHERE source_lang = 'en' AND target_lang = 'ru'
                             AND normalized_source = ?3 AND source_text = ?2
                             AND translated_text = ?4 AND context IS ?5
                             AND (status = ?6 OR status = 'reviewed'))",
                )
                .map_err(backend)?;
            for entry in entries {
                added += insert
                    .execute(params![
                        Uuid::new_v4().to_string(),
                        entry.source,
                        normalize(&entry.source),
                        entry.translation,
                        entry.context,
                        if entry.reviewed { "reviewed" } else { "draft" }
                    ])
                    .map_err(backend)?;
            }
        }
        transaction.commit().map_err(backend)?;
        Ok(added)
    }

    /// Самые похожие строки памяти, кроме перевода `current` этой же строки.
    pub fn similar(
        &self,
        source: &str,
        current: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Similar>, StorageError> {
        let words = words(source);
        let length = source.chars().count();
        let connection = self.connection();
        let mut statement = connection
            .prepare_cached(
                "SELECT source_text, translated_text, title, status = 'reviewed'
                 FROM translation_memory LEFT JOIN games ON games.id = game_id
                 WHERE source_lang = ?1 AND target_lang = ?2 AND status <> 'rejected'
                     AND length(source_text) BETWEEN ?3 AND ?4
                 ORDER BY status = 'reviewed' DESC, origin = 'user' DESC, updated_at DESC",
            )
            .map_err(backend)?;
        let rows = statement
            .query_map(
                params![
                    SOURCE_LANG,
                    TARGET_LANG,
                    (length / 2) as i64,
                    (length * 2) as i64
                ],
                |row| {
                    Ok(Similar {
                        source: row.get(0)?,
                        translation: row.get(1)?,
                        game: row.get(2)?,
                        reviewed: row.get(3)?,
                        likeness: 0,
                    })
                },
            )
            .map_err(backend)?;
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        for row in rows {
            let mut row = row.map_err(backend)?;
            let is_same = normalize(&row.source) == normalize(source);
            row.likeness = if is_same {
                100
            } else {
                likeness(&words, &self::words(&row.source))
            };
            if row.likeness >= MIN_LIKENESS
                && !(is_same && Some(row.translation.as_str()) == current)
                && seen.insert(row.translation.clone())
            {
                found.push(row);
            }
        }
        // Порядок равных сохраняется: сначала проверенные человеком.
        found.sort_by_key(|row| std::cmp::Reverse(row.likeness));
        found.truncate(limit);
        Ok(found)
    }
}

pub fn read_memory(row: &Row<'_>) -> rusqlite::Result<MemoryRow> {
    Ok(MemoryRow {
        id: row.get(0)?,
        source: row.get(1)?,
        translation: row.get(2)?,
        context: row.get(3)?,
        game: row.get(4)?,
        origin: origin(row, 5)?,
        status: status(row, 6)?,
    })
}

fn words(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Доля общих слов в процентах.
fn likeness(left: &HashSet<String>, right: &HashSet<String>) -> usize {
    let all = left.len() + right.len();
    if all == 0 {
        return 0;
    }
    // Одинаковые слова ещё не одинаковая строка.
    (left.intersection(right).count() * 200 / all).min(99)
}
