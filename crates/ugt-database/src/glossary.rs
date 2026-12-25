use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ugt_core::{Character, GameId, Gender, StorageError, Term};
use uuid::Uuid;

use crate::Database;
use crate::games::backend;

/// Слово словаря для показа и правки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermRow {
    pub id: String,
    pub source: String,
    /// `None`: слово не переводится.
    pub translation: Option<String>,
    pub note: Option<String>,
    /// Слово из общего словаря, а не только этой игры.
    pub common: bool,
}

/// Словарь и список персонажей.
impl Database {
    /// Слова игры и общего словаря по алфавиту.
    pub fn glossary(&self, game: GameId) -> Result<Vec<TermRow>, StorageError> {
        self.connection()
            .prepare_cached(
                "SELECT id, source_term, translation, note, game_id IS NULL FROM glossary
                 WHERE game_id IS NULL OR game_id = ?1
                 ORDER BY folded(source_term), game_id IS NULL",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([game.to_string()], |row| {
                        Ok(TermRow {
                            id: row.get(0)?,
                            source: row.get(1)?,
                            translation: row.get(2)?,
                            note: row.get(3)?,
                            common: row.get(4)?,
                        })
                    })?
                    .collect()
            })
            .map_err(backend)
    }

    /// Слово игры важнее такого же слова общего словаря.
    pub(crate) fn terms(&self, game: GameId) -> Result<Vec<Term>, StorageError> {
        let rows = self.glossary(game)?;
        let own: Vec<String> = rows
            .iter()
            .filter(|row| !row.common)
            .map(|row| row.source.to_lowercase())
            .collect();
        Ok(rows
            .into_iter()
            .filter(|row| !row.common || !own.contains(&row.source.to_lowercase()))
            .map(|row| Term {
                source: row.source,
                translation: row.translation,
            })
            .collect())
    }

    /// Добавляет слово или меняет уже записанное. `game`: `None` для общего
    /// словаря. `id` указывает запись, которую исправляют.
    pub fn save_term(
        &self,
        game: Option<GameId>,
        id: Option<&str>,
        term: &Term,
        note: Option<&str>,
    ) -> Result<(), StorageError> {
        let game = game.map(|game| game.to_string());
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        if let Some(id) = id {
            transaction
                .execute("DELETE FROM glossary WHERE id = ?1", [id])
                .map_err(backend)?;
        }
        transaction
            .execute(
                "INSERT INTO glossary (id, game_id, source_term, translation, note)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT DO UPDATE SET
                     source_term = excluded.source_term,
                     translation = excluded.translation,
                     note = excluded.note,
                     updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
                params![
                    Uuid::new_v4().to_string(),
                    game,
                    term.source,
                    term.translation,
                    note
                ],
            )
            .map_err(backend)?;
        transaction.commit().map_err(backend)
    }

    /// Удаляет слово и возвращает его.
    pub fn delete_term(&self, id: &str) -> Result<Option<Term>, StorageError> {
        self.connection()
            .query_row(
                "DELETE FROM glossary WHERE id = ?1 RETURNING source_term, translation",
                [id],
                |row| {
                    Ok(Term {
                        source: row.get(0)?,
                        translation: row.get(1)?,
                    })
                },
            )
            .optional()
            .map_err(backend)
    }

    /// Записывает персонажа, которого проверил пользователь. `before`: прежнее
    /// имя, если его исправили.
    pub fn save_character(
        &self,
        game: GameId,
        before: Option<&str>,
        character: &Character,
    ) -> Result<(), StorageError> {
        let game = game.to_string();
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        if let Some(before) = before {
            transaction
                .execute(
                    "DELETE FROM characters WHERE game_id = ?1 AND name = ?2",
                    [&game, before],
                )
                .map_err(backend)?;
        }
        transaction
            .execute(
                "INSERT INTO characters (game_id, name, translation, gender, origin)
                 VALUES (?1, ?2, ?3, ?4, 'user')
                 ON CONFLICT (game_id, name) DO UPDATE SET
                     translation = excluded.translation,
                     gender = excluded.gender,
                     origin = 'user'",
                params![
                    game,
                    character.name,
                    character.translation,
                    character.gender.map(Gender::as_str)
                ],
            )
            .map_err(backend)?;
        transaction.commit().map_err(backend)
    }

    pub fn delete_character(&self, game: GameId, name: &str) -> Result<(), StorageError> {
        self.connection()
            .execute(
                "DELETE FROM characters WHERE game_id = ?1 AND name = ?2",
                [&game.to_string(), name],
            )
            .map_err(backend)?;
        Ok(())
    }
}
