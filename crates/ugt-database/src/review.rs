//! Редактор перевода: список строк, правки и их отмена.

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params, params_from_iter};
use serde::{Deserialize, Serialize};
use ugt_core::{GameId, Origin, ReviewStatus, SourceString, StorageError, StoredTranslation};
use uuid::Uuid;

use crate::games::backend;
use crate::localization::{SOURCE_LANG, TARGET_LANG, memory_key, normalize, source_string};
use crate::{Database, Page};

/// Столько последних действий можно отменить.
const KEEP_STEPS: i64 = 100;

/// Какие строки показать.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Show {
    #[default]
    All,
    /// С замечаниями: их стоит посмотреть первыми.
    Issues,
    /// Без перевода.
    Missing,
    /// Переведены моделью и ещё не проверены.
    Draft,
    Reviewed,
    /// Исправлены пользователем.
    Mine,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filter {
    pub show: Show,
    /// Часть оригинала или перевода, регистр не важен.
    pub search: String,
}

/// Строка игры и её перевод.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StringRow {
    pub id: String,
    pub source: String,
    pub resource: String,
    pub key: String,
    pub context: Option<String>,
    pub translation: Option<String>,
    pub origin: Option<Origin>,
    pub status: Option<ReviewStatus>,
    pub issue: Option<String>,
}

impl StringRow {
    #[must_use]
    pub fn to_source(&self) -> SourceString {
        source_string(
            self.resource.clone(),
            self.key.clone(),
            self.source.clone(),
            self.context.clone(),
        )
    }

    #[must_use]
    pub fn is_reviewed(&self) -> bool {
        self.status == Some(ReviewStatus::Reviewed)
    }

    fn stored(&self) -> Option<StoredTranslation> {
        Some(StoredTranslation {
            text: self.translation.clone()?,
            issue: self.issue.clone(),
            model: None,
            origin: self.origin?,
            status: self.status?,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub total: usize,
    pub issues: usize,
    pub missing: usize,
    pub draft: usize,
    pub reviewed: usize,
    pub mine: usize,
}

/// Что отменилось или что можно отменить.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub label: String,
    pub strings: usize,
}

/// Перевод одной строки после правки. `None`: перевода больше нет.
pub type Change = (String, Option<StoredTranslation>);

/// Строки последней сборки игры. Повтор без своего перевода не показывается:
/// мод узнаёт строку по тексту, и её перевод общий с первой такой же.
const LISTED: &str = "FROM strings
    JOIN assets ON assets.id = asset_id
    LEFT JOIN translations ON string_id = strings.id AND target_lang = 'ru'
    WHERE game_version_id = (SELECT id FROM game_versions WHERE game_id = ?1
                             ORDER BY scanned_at DESC LIMIT 1)
        AND (translations.id IS NOT NULL OR duplicate_of IS NULL)";

const COLUMNS: &str = "strings.id, source_text, relative_path, string_key, context,
    translated_text, origin, status, issue";

const ORDER: &str = "ORDER BY assets.rowid, strings.rowid";

const SEARCH: &str = "AND (?2 = '' OR instr(folded(source_text), ?2)
    OR instr(folded(translated_text), ?2))";

impl Filter {
    /// Условие и значение второго параметра.
    fn condition(&self) -> (String, String) {
        let show = match self.show {
            Show::All => "",
            Show::Issues => "AND issue IS NOT NULL",
            Show::Missing => "AND translated_text IS NULL",
            Show::Draft => "AND status = 'draft'",
            Show::Reviewed => "AND status = 'reviewed'",
            Show::Mine => "AND origin = 'user'",
        };
        (format!("{show} {SEARCH}"), fold(self.search.trim()))
    }
}

/// Вид текста для поиска: `SQLite` не умеет сравнивать кириллицу без учёта
/// регистра.
pub fn fold(text: &str) -> String {
    text.to_lowercase().replace('ё', "е")
}

impl Database {
    /// Часть списка строк игры.
    pub fn strings(
        &self,
        game: GameId,
        filter: &Filter,
        offset: usize,
        limit: usize,
    ) -> Result<Page<StringRow>, StorageError> {
        let connection = self.connection();
        let (condition, search) = filter.condition();
        let game = game.to_string();
        let total: i64 = connection
            .query_row(
                &format!("SELECT count(*) {LISTED} {condition}"),
                params![game, search],
                |row| row.get(0),
            )
            .map_err(backend)?;
        let rows = connection
            .prepare_cached(&format!(
                "SELECT {COLUMNS} {LISTED} {condition} {ORDER} LIMIT ?3 OFFSET ?4"
            ))
            .and_then(|mut statement| {
                statement
                    .query_map(
                        params![game, search, limit as i64, offset as i64],
                        read_string,
                    )?
                    .collect()
            })
            .map_err(backend)?;
        Ok(Page {
            total: usize::try_from(total).unwrap_or_default(),
            rows,
        })
    }

    pub fn string_counts(&self, game: GameId) -> Result<Counts, StorageError> {
        self.connection()
            .query_row(
                &format!(
                    "SELECT count(*), count(issue), count(*) - count(translated_text),
                         count(*) FILTER (WHERE status = 'draft'),
                         count(*) FILTER (WHERE status = 'reviewed'),
                         count(*) FILTER (WHERE origin = 'user') {LISTED}"
                ),
                [game.to_string()],
                |row| {
                    let number = |index| {
                        let value: i64 = row.get(index)?;
                        Ok::<_, rusqlite::Error>(usize::try_from(value).unwrap_or_default())
                    };
                    Ok(Counts {
                        total: number(0)?,
                        issues: number(1)?,
                        missing: number(2)?,
                        draft: number(3)?,
                        reviewed: number(4)?,
                        mine: number(5)?,
                    })
                },
            )
            .map_err(backend)
    }

    /// Сохраняет правки одним действием, которое можно отменить. Память
    /// переводов меняется вместе с ними. Возвращает число изменённых строк.
    pub fn change(
        &self,
        game: GameId,
        label: &str,
        changes: &[Change],
    ) -> Result<usize, StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        let mut before = Vec::new();
        for (id, after) in changes {
            let row = string(&transaction, game, id)?;
            let known = row.stored();
            let same = match (&known, after) {
                (Some(known), Some(after)) => {
                    (&known.text, known.origin, known.status)
                        == (&after.text, after.origin, after.status)
                }
                (known, after) => known.is_none() && after.is_none(),
            };
            if same {
                continue;
            }
            put(&transaction, game, &row, after.as_ref())?;
            before.push((id, known));
        }
        if before.is_empty() {
            return Ok(0);
        }
        transaction
            .execute(
                "INSERT INTO edit_steps (game_id, label) VALUES (?1, ?2)",
                params![game.to_string(), label],
            )
            .map_err(backend)?;
        let step = transaction.last_insert_rowid();
        for (id, known) in &before {
            transaction
                .execute(
                    "INSERT INTO edit_changes
                         (step_id, string_id, translated_text, origin, status, issue)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        step,
                        id,
                        known.as_ref().map(|known| &known.text),
                        known.as_ref().map(|known| known.origin.as_str()),
                        known.as_ref().map(|known| known.status.as_str()),
                        known.as_ref().and_then(|known| known.issue.as_ref())
                    ],
                )
                .map_err(backend)?;
        }
        transaction
            .execute(
                "DELETE FROM edit_steps WHERE game_id = ?1 AND id NOT IN
                     (SELECT id FROM edit_steps WHERE game_id = ?1 ORDER BY id DESC LIMIT ?2)",
                params![game.to_string(), KEEP_STEPS],
            )
            .map_err(backend)?;
        transaction.commit().map_err(backend)?;
        Ok(before.len())
    }

    /// Действие, которое отменится следующим.
    pub fn last_step(&self, game: GameId) -> Result<Option<Step>, StorageError> {
        Ok(find_last_step(&self.connection(), game)?.map(|(_, step)| step))
    }

    /// Отменяет последнее действие.
    pub fn undo(&self, game: GameId) -> Result<Option<Step>, StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        let Some((id, step)) = find_last_step(&transaction, game)? else {
            return Ok(None);
        };
        let changes: Vec<Change> = transaction
            .prepare(
                "SELECT string_id, translated_text, origin, status, issue
                 FROM edit_changes WHERE step_id = ?1",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([id], |row| {
                        let text: Option<String> = row.get(1)?;
                        let stored = match text {
                            Some(text) => Some(StoredTranslation {
                                text,
                                issue: row.get(4)?,
                                model: None,
                                origin: origin(row, 2)?.unwrap_or(Origin::Model),
                                status: status(row, 3)?.unwrap_or(ReviewStatus::Draft),
                            }),
                            None => None,
                        };
                        Ok((row.get(0)?, stored))
                    })?
                    .collect()
            })
            .map_err(backend)?;
        for (string_id, known) in &changes {
            let row = string(&transaction, game, string_id)?;
            put(&transaction, game, &row, known.as_ref())?;
        }
        transaction
            .execute("DELETE FROM edit_steps WHERE id = ?1", [id])
            .map_err(backend)?;
        transaction.commit().map_err(backend)?;
        Ok(Some(step))
    }

    /// Обновляет замечания к черновикам: это не правка, отменять её незачем.
    pub fn save_issues(&self, issues: &[(String, Option<String>)]) -> Result<(), StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        for (id, issue) in issues {
            transaction
                .execute(
                    "UPDATE translations SET issue = ?2
                     WHERE string_id = ?1 AND target_lang = 'ru' AND status = 'draft'",
                    params![id, issue],
                )
                .map_err(backend)?;
        }
        transaction.commit().map_err(backend)
    }

    /// Строки с такими номерами, в том же порядке, что и в игре.
    pub fn strings_by_id(
        &self,
        game: GameId,
        ids: &[String],
    ) -> Result<Vec<StringRow>, StorageError> {
        let connection = self.connection();
        let mut found = Vec::new();
        // Число параметров одного запроса ограничено.
        for ids in ids.chunks(500) {
            let marks = vec!["?"; ids.len()].join(", ");
            let values = std::iter::once(game.to_string())
                .chain(ids.iter().cloned())
                .map(Value::Text);
            let rows: Vec<StringRow> = connection
                .prepare(&format!(
                    "SELECT {COLUMNS} {LISTED} AND strings.id IN ({marks}) {ORDER}"
                ))
                .and_then(|mut statement| {
                    statement
                        .query_map(params_from_iter(values), read_string)?
                        .collect()
                })
                .map_err(backend)?;
            found.extend(rows);
        }
        Ok(found)
    }

    /// Остальные строки игры с точно таким же текстом.
    pub fn same_strings(&self, game: GameId, id: &str) -> Result<Vec<StringRow>, StorageError> {
        self.connection()
            .prepare_cached(&format!(
                "SELECT {COLUMNS} {LISTED}
                     AND source_sha256 = (SELECT source_sha256 FROM strings WHERE id = ?2)
                     AND strings.id <> ?2 {ORDER}"
            ))
            .and_then(|mut statement| {
                statement
                    .query_map(params![game.to_string(), id], read_string)?
                    .collect()
            })
            .map_err(backend)
    }
}

fn find_last_step(
    connection: &Connection,
    game: GameId,
) -> Result<Option<(i64, Step)>, StorageError> {
    // Строки прежней сборки игры уже не видны, менять их нельзя.
    connection
        .query_row(
            "SELECT edit_steps.id, label, count(*) FROM edit_steps
             JOIN edit_changes ON step_id = edit_steps.id
             JOIN strings ON strings.id = string_id
             JOIN assets ON assets.id = asset_id
             WHERE game_id = ?1 AND game_version_id =
                 (SELECT id FROM game_versions WHERE game_id = ?1
                  ORDER BY scanned_at DESC LIMIT 1)
             GROUP BY edit_steps.id ORDER BY edit_steps.id DESC LIMIT 1",
            [game.to_string()],
            |row| {
                let strings: i64 = row.get(2)?;
                Ok((
                    row.get(0)?,
                    Step {
                        label: row.get(1)?,
                        strings: usize::try_from(strings).unwrap_or_default(),
                    },
                ))
            },
        )
        .optional()
        .map_err(backend)
}

fn string(connection: &Connection, game: GameId, id: &str) -> Result<StringRow, StorageError> {
    connection
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM strings
             JOIN assets ON assets.id = asset_id
             JOIN game_versions ON game_versions.id = game_version_id
             LEFT JOIN translations ON string_id = strings.id AND target_lang = 'ru'
             WHERE strings.id = ?1 AND game_id = ?2"
        ))
        .and_then(|mut statement| {
            statement
                .query_row(params![id, game.to_string()], read_string)
                .optional()
        })
        .map_err(backend)?
        .ok_or(StorageError::StringNotFound)
}

/// Записывает перевод строки и приводит к нему память переводов.
fn put(
    transaction: &Transaction<'_>,
    game: GameId,
    row: &StringRow,
    after: Option<&StoredTranslation>,
) -> Result<(), StorageError> {
    match after {
        Some(after) => transaction.execute(
            "INSERT INTO translations
                 (id, string_id, target_lang, translated_text, origin, status, issue)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (string_id, target_lang) DO UPDATE SET
                 translated_text = excluded.translated_text,
                 origin = excluded.origin,
                 status = excluded.status,
                 issue = excluded.issue,
                 updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
            params![
                Uuid::new_v4().to_string(),
                row.id,
                TARGET_LANG,
                after.text,
                after.origin.as_str(),
                after.status.as_str(),
                after.issue
            ],
        ),
        None => transaction.execute(
            "DELETE FROM translations WHERE string_id = ?1 AND target_lang = ?2",
            params![row.id, TARGET_LANG],
        ),
    }
    .map_err(backend)?;
    // Пользователь решил сам, чужой перевод здесь больше не нужен.
    crate::shared::skip(transaction, game, &row.to_source())?;
    remember(transaction, game, row, after)
}

/// В памяти у строки остаётся одна правка пользователя, а черновики моделей
/// хранятся дальше: к ним возвращает отмена.
fn remember(
    transaction: &Transaction<'_>,
    game: GameId,
    row: &StringRow,
    after: Option<&StoredTranslation>,
) -> Result<(), StorageError> {
    const PLACE: &str = "game_id = ?1 AND string_key = ?2 AND source_text = ?3
        AND source_lang = 'en' AND target_lang = 'ru'";
    let source = row.to_source();
    let game = game.to_string();
    let key = memory_key(&source.id);
    for sql in [
        // Правка, а не одобренный перевод модели.
        format!(
            "DELETE FROM translation_memory
             WHERE {PLACE} AND origin <> 'model' AND model_version IS NULL"
        ),
        format!(
            "UPDATE translation_memory SET origin = 'model', status = 'draft'
             WHERE {PLACE} AND status <> 'rejected'"
        ),
    ] {
        transaction
            .execute(&sql, params![game, key, row.source])
            .map_err(backend)?;
    }
    let Some(after) = after else { return Ok(()) };
    // Прежний вариант модели больше не нужен ни после нового, ни после отмены.
    // Полагаться только на время нельзя: оно бывает одинаковым.
    if after.origin == Origin::Model
        && let Some(before) = &row.translation
        && *before != after.text
    {
        transaction
            .execute(
                &format!(
                    "UPDATE translation_memory SET status = 'rejected'
                     WHERE {PLACE} AND translated_text = ?4"
                ),
                params![game, key, row.source, before],
            )
            .map_err(backend)?;
    }
    if after.origin == Origin::Model && after.model.is_none() {
        transaction
            .execute(
                &format!(
                    "UPDATE translation_memory SET status = ?5,
                         updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                     WHERE {PLACE} AND translated_text = ?4"
                ),
                params![game, key, row.source, after.text, after.status.as_str()],
            )
            .map_err(backend)?;
        return Ok(());
    }
    transaction
        .execute(
            "INSERT INTO translation_memory
                 (id, source_text, normalized_source, translated_text, source_lang, target_lang,
                  context, game_id, string_key, model_version, origin, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT DO UPDATE SET
                 origin = excluded.origin,
                 status = excluded.status,
                 model_version = coalesce(excluded.model_version, model_version),
                 updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
            params![
                Uuid::new_v4().to_string(),
                row.source,
                normalize(&row.source),
                after.text,
                SOURCE_LANG,
                TARGET_LANG,
                row.context,
                game,
                key,
                after.model,
                after.origin.as_str(),
                after.status.as_str()
            ],
        )
        .map_err(backend)?;
    Ok(())
}

fn read_string(row: &Row<'_>) -> rusqlite::Result<StringRow> {
    Ok(StringRow {
        id: row.get(0)?,
        source: row.get(1)?,
        resource: row.get(2)?,
        key: row.get(3)?,
        context: row.get(4)?,
        translation: row.get(5)?,
        origin: origin(row, 6)?,
        status: status(row, 7)?,
        issue: row.get(8)?,
    })
}

pub fn origin(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<Origin>> {
    let name: Option<String> = row.get(index)?;
    Ok(name.and_then(|name| Origin::from_name(&name)))
}

pub fn status(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<ReviewStatus>> {
    let name: Option<String> = row.get(index)?;
    Ok(name.and_then(|name| ReviewStatus::from_name(&name)))
}
