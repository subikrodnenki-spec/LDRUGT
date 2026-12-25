use rusqlite::{OptionalExtension, params};
use ugt_core::{Character, GameId, Gender, StorageError};

use crate::Database;
use crate::games::backend;

/// Персонажи игры и её главный герой.
impl Database {
    /// Кого пользователь назвал главным героем.
    pub fn hero(&self, game: GameId) -> Result<Option<Gender>, StorageError> {
        let hero: Option<Option<String>> = self
            .connection()
            .query_row(
                "SELECT hero_gender FROM games WHERE id = ?1",
                [game.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(backend)?;
        Ok(hero
            .ok_or(StorageError::GameNotFound)?
            .and_then(|name| Gender::from_name(&name)))
    }

    pub fn save_hero(&self, game: GameId, hero: Option<Gender>) -> Result<(), StorageError> {
        let changed = self
            .connection()
            .execute(
                "UPDATE games SET hero_gender = ?2 WHERE id = ?1",
                params![game.to_string(), hero.map(Gender::as_str)],
            )
            .map_err(backend)?;
        if changed == 0 {
            return Err(StorageError::GameNotFound);
        }
        Ok(())
    }

    pub fn characters(&self, game: GameId) -> Result<Vec<Character>, StorageError> {
        self.connection()
            .prepare(
                "SELECT name, translation, gender, origin = 'user' FROM characters
                 WHERE game_id = ?1 ORDER BY name",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([game.to_string()], |row| {
                        let gender: Option<String> = row.get(2)?;
                        Ok(Character {
                            name: row.get(0)?,
                            translation: row.get(1)?,
                            gender: gender.and_then(|name| Gender::from_name(&name)),
                            by_user: row.get(3)?,
                        })
                    })?
                    .collect()
            })
            .map_err(backend)
    }

    pub(crate) fn replace_characters(
        &self,
        game: GameId,
        characters: &[Character],
    ) -> Result<(), StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        let game = game.to_string();
        transaction
            .execute(
                "DELETE FROM characters WHERE game_id = ?1 AND origin = 'found'",
                [&game],
            )
            .map_err(backend)?;
        for character in characters {
            transaction
                .execute(
                    "INSERT INTO characters (game_id, name, translation, gender)
                     VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
                    params![
                        game,
                        character.name,
                        character.translation,
                        character.gender.map(Gender::as_str)
                    ],
                )
                .map_err(backend)?;
        }
        transaction.commit().map_err(backend)
    }
}
