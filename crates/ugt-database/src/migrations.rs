use rusqlite::Connection;
use rusqlite_migration::{Error, M, MigrationDefinitionError, Migrations};

use crate::DatabaseError;

/// Миграции по порядку. Выпущенную миграцию менять нельзя: любое изменение
/// структуры добавляется новым файлом в конец списка.
const LIST: &[M<'static>] = &[
    M::up(include_str!("../migrations/0001_initial.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/0002_scan_reports.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/0003_installations.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/0004_characters.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/0005_edits.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/0006_sharing.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/0007_found_terms.sql")).foreign_key_check(),
];

const MIGRATIONS: Migrations<'static> = Migrations::from_slice(LIST);

/// В базе уже есть данные, и миграции будут их менять.
pub fn will_rebuild(version: i64) -> bool {
    usize::try_from(version).is_ok_and(|version| (1..LIST.len()).contains(&version))
}

/// Доводит базу до последней версии и возвращает номер этой версии.
pub fn apply(connection: &mut Connection) -> Result<usize, DatabaseError> {
    MIGRATIONS
        .to_latest(connection)
        .map_err(|error| match error {
            Error::MigrationDefinition(MigrationDefinitionError::DatabaseTooFarAhead) => {
                DatabaseError::CreatedByNewerVersion
            }
            other => DatabaseError::Migration(other),
        })?;
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(usize::try_from(version).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_are_valid() {
        MIGRATIONS.validate().expect("миграции применяются");
    }

    #[test]
    fn data_of_first_version_survives_rebuilding_tables() {
        let mut connection = Connection::open_in_memory().expect("база создаётся");
        connection
            .pragma_update(None, "foreign_keys", false)
            .expect("внешние ключи отключаются");
        MIGRATIONS
            .to_version(&mut connection, 1)
            .expect("первая версия создаётся");
        connection
            .execute_batch(
                "INSERT INTO games (id, title, install_path, exe_path, engine)
                     VALUES ('g1', 'Игра', 'C:\\Game', 'C:\\Game\\game.exe', 'unity');
                 INSERT INTO game_versions
                     (id, game_id, fingerprint, support_mode, has_anticheat, is_online, has_russian)
                     VALUES ('v1', 'g1', 'отпечаток', 'files', 0, 0, 0);
                 INSERT INTO assets (id, game_version_id, relative_path, format, sha256, size_bytes)
                     VALUES ('a1', 'v1', 'en.json', 'json', printf('%064d', 0), 1);
                 INSERT INTO strings (id, asset_id, string_key, source_text, source_sha256)
                     VALUES ('s1', 'a1', 'menu.play', 'Play', printf('%064d', 0));",
            )
            .expect("записи добавляются");

        apply(&mut connection).expect("миграции применяются");

        connection
            .pragma_update(None, "foreign_keys", true)
            .expect("внешние ключи включаются");
        let count = |sql: &str| -> i64 {
            connection
                .query_row(sql, [], |row| row.get(0))
                .expect("запрос выполняется")
        };
        let linked = "SELECT count(*) FROM strings
            JOIN assets ON assets.id = asset_id
            JOIN game_versions ON game_versions.id = game_version_id
            JOIN games ON games.id = game_id";
        assert_eq!(count(linked), 1);
        connection
            .execute("DELETE FROM games", [])
            .expect("игра удаляется");
        assert_eq!(count("SELECT count(*) FROM strings"), 0, "связи работают");
    }
}
