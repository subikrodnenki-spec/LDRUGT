use rusqlite::{OptionalExtension, params};
use ugt_core::{LengthLimits, StorageError};

use crate::Database;
use crate::games::backend;

const LENGTH_LIMITS: &str = "length_limits";

/// Настройки приложения.
impl Database {
    pub fn flag(&self, key: &str) -> Result<bool, StorageError> {
        let value: Option<bool> = self
            .connection()
            .query_row(
                "SELECT value_json = 'true' FROM settings WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
            .map_err(backend)?;
        Ok(value.unwrap_or(false))
    }

    pub fn save_flag(&self, key: &str, value: bool) -> Result<(), StorageError> {
        self.save_setting(key, &value.to_string())
    }

    pub fn text(&self, key: &str) -> Result<Option<String>, StorageError> {
        let json: Option<String> = self
            .connection()
            .query_row(
                "SELECT value_json FROM settings WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
            .map_err(backend)?;
        Ok(json.and_then(|json| serde_json::from_str(&json).ok()))
    }

    pub fn save_text(&self, key: &str, value: &str) -> Result<(), StorageError> {
        self.save_setting(key, &serde_json::Value::from(value).to_string())
    }

    /// Допустимая длина строк. Пока пользователь её не менял, обычная.
    pub fn length_limits(&self) -> Result<LengthLimits, StorageError> {
        let json: Option<String> = self
            .connection()
            .query_row(
                "SELECT value_json FROM settings WHERE key = ?1",
                [LENGTH_LIMITS],
                |row| row.get(0),
            )
            .optional()
            .map_err(backend)?;
        Ok(json
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    pub fn save_length_limits(&self, limits: &LengthLimits) -> Result<(), StorageError> {
        let json = serde_json::to_string(limits)
            .map_err(|error| StorageError::Backend(Box::new(error)))?;
        self.save_setting(LENGTH_LIMITS, &json)
    }

    fn save_setting(&self, key: &str, json: &str) -> Result<(), StorageError> {
        self.connection()
            .execute(
                "INSERT INTO settings (key, value_json) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET
                     value_json = excluded.value_json,
                     updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
                params![key, json],
            )
            .map_err(backend)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_is_off_until_saved_and_can_be_changed() {
        let database = Database::open_in_memory().expect("база создаётся");
        assert!(!database.flag("a").expect("настройка читается"));
        for value in [true, false, true] {
            database.save_flag("a", value).expect("настройка пишется");
            assert_eq!(database.flag("a").expect("настройка читается"), value);
        }
        assert!(!database.flag("b").expect("настройка читается"));
    }

    #[test]
    fn text_is_kept_with_any_characters() {
        let database = Database::open_in_memory().expect("база создаётся");
        assert_eq!(database.text("имя").expect("настройка читается"), None);
        let name = "Лис \"№1\"\n";
        database.save_text("имя", name).expect("настройка пишется");
        let saved = database.text("имя").expect("настройка читается");
        assert_eq!(saved.as_deref(), Some(name));
    }

    #[test]
    fn length_limits_are_usual_until_changed() {
        let database = Database::open_in_memory().expect("база создаётся");
        let read = || database.length_limits().expect("настройка читается");
        assert_eq!(read(), LengthLimits::default());
        let limits = LengthLimits {
            short_percent: 130,
            ..LengthLimits::default()
        };
        database
            .save_length_limits(&limits)
            .expect("настройка пишется");
        assert_eq!(read(), limits);
    }
}
