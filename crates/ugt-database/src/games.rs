use std::path::{Path, PathBuf};

use rusqlite::{Connection, ErrorCode, Row, params};
use ugt_core::{
    Architecture, Engine, Game, GameId, GameRepository, ScanReport, ScriptingBackend, StorageError,
    VersionId,
};
use uuid::Uuid;

use crate::Database;
use crate::localization::support_columns;

/// Последний столбец: когда в игру установлен перевод, если он установлен.
const COLUMNS: &str = "id, title, install_path, exe_path, engine, created_at,
    (SELECT max(installed_at) FROM installed_packages
     JOIN game_versions ON game_versions.id = game_version_id
     WHERE game_id = games.id AND uninstalled_at IS NULL)";

impl GameRepository for Database {
    fn list_games(&self) -> Result<Vec<Game>, StorageError> {
        let connection = self.connection();
        let mut statement = connection
            .prepare_cached(&format!("SELECT {COLUMNS} FROM games"))
            .map_err(backend)?;
        let rows = statement
            .query_map([], RawGame::read)
            .map_err(backend)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(backend)?;
        let mut games = rows
            .into_iter()
            .map(RawGame::into_game)
            .collect::<Result<Vec<_>, _>>()?;
        // SQLite не умеет сравнивать кириллицу без учёта регистра, поэтому сортируем здесь.
        games.sort_by_cached_key(|game| game.title.to_lowercase());
        Ok(games)
    }

    fn add_game(&self, report: &ScanReport) -> Result<Game, StorageError> {
        let install_path = path_text(&report.install_path)?;
        let exe_path = path_text(&report.exe_path)?;
        let mut connection = self.connection();
        // Если что-то не запишется, при выходе из функции отменится всё.
        let transaction = connection.transaction().map_err(backend)?;
        let raw = transaction
            .query_row(
                &format!(
                    "INSERT INTO games (id, title, install_path, exe_path, engine)
                     VALUES (?1, ?2, ?3, ?4, ?5) RETURNING {COLUMNS}"
                ),
                params![
                    GameId::random().to_string(),
                    report.title,
                    install_path,
                    exe_path,
                    report.engine.as_str()
                ],
                RawGame::read,
            )
            .map_err(|error| {
                if is_unique_violation(&error) {
                    StorageError::GameAlreadyAdded(report.install_path.clone())
                } else {
                    backend(error)
                }
            })?;
        insert_version(&transaction, &raw.id, report)?;
        transaction.commit().map_err(backend)?;
        raw.into_game()
    }

    fn game_report(&self, id: GameId) -> Result<ScanReport, StorageError> {
        latest_version(&self.connection(), id).map(|(_, report)| report)
    }
}

impl Database {
    /// Запоминает новое место игры. Папка записана и в отчёте о каждой сборке:
    /// по нему ставится и снимается перевод.
    pub fn move_game(&self, id: GameId, root: &Path, exe: &Path) -> Result<(), StorageError> {
        let mut connection = self.connection();
        let transaction = connection.transaction().map_err(backend)?;
        transaction
            .execute(
                "UPDATE games SET install_path = ?2, exe_path = ?3 WHERE id = ?1",
                params![id.to_string(), path_text(root)?, path_text(exe)?],
            )
            .map_err(|error| {
                if is_unique_violation(&error) {
                    StorageError::GameAlreadyAdded(root.to_path_buf())
                } else {
                    backend(error)
                }
            })?;
        transaction
            .execute(
                "UPDATE game_versions
                 SET report_json = json_set(report_json, '$.installPath', ?2, '$.exePath', ?3)
                 WHERE game_id = ?1 AND report_json IS NOT NULL",
                params![id.to_string(), path_text(root)?, path_text(exe)?],
            )
            .map_err(backend)?;
        transaction.commit().map_err(backend)
    }
}

pub fn find_game(connection: &Connection, id: GameId) -> Result<Game, StorageError> {
    connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM games WHERE id = ?1"),
            [id.to_string()],
            RawGame::read,
        )
        .map_err(missing_game)?
        .into_game()
}

/// Последняя сборка игры и отчёт о ней.
pub fn latest_version(
    connection: &Connection,
    game: GameId,
) -> Result<(VersionId, ScanReport), StorageError> {
    let (version, json): (String, Option<String>) = connection
        .query_row(
            "SELECT id, report_json FROM game_versions
             WHERE game_id = ?1 ORDER BY scanned_at DESC LIMIT 1",
            [game.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(missing_game)?;
    let report = json
        .and_then(|json| serde_json::from_str(&json).ok())
        .ok_or_else(|| StorageError::CorruptedRecord(format!("отчёт об игре {game}")))?;
    Ok((VersionId(version), report))
}

fn missing_game(error: rusqlite::Error) -> StorageError {
    match error {
        rusqlite::Error::QueryReturnedNoRows => StorageError::GameNotFound,
        other => backend(other),
    }
}

/// Записывает сборку игры и её файлы с текстом. Возвращает номер сборки.
pub fn insert_version(
    connection: &Connection,
    game_id: &str,
    report: &ScanReport,
) -> Result<String, StorageError> {
    let (mode, reason) = support_columns(&report.support);
    let json =
        serde_json::to_string(report).map_err(|error| StorageError::Backend(Box::new(error)))?;
    let version_id = Uuid::new_v4().to_string();
    connection
        .execute(
            "INSERT INTO game_versions (id, game_id, fingerprint, engine_version, scripting_backend,
                 architecture, support_mode, unsupported_reason, has_anticheat, is_online,
                 has_russian, report_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                version_id,
                game_id,
                report.fingerprint,
                report.engine_version,
                report.scripting_backend.map(ScriptingBackend::as_str),
                report.architecture.map(Architecture::as_str),
                mode,
                reason,
                !report.anticheat.is_empty(),
                !report.online.is_empty(),
                report.has_russian,
                json
            ],
        )
        .map_err(backend)?;

    let mut insert_asset = connection
        .prepare(
            "INSERT INTO assets (id, game_version_id, relative_path, format, sha256, size_bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .map_err(backend)?;
    for resource in &report.text_resources {
        insert_asset
            .execute(params![
                Uuid::new_v4().to_string(),
                version_id,
                resource.relative_path,
                resource.format.as_str(),
                resource.sha256,
                i64::try_from(resource.size_bytes).unwrap_or(i64::MAX)
            ])
            .map_err(backend)?;
    }
    Ok(version_id)
}

/// Строка таблицы до проверки значений.
struct RawGame {
    id: String,
    title: String,
    install_path: String,
    exe_path: String,
    engine: String,
    created_at: String,
    translated_at: Option<String>,
}

impl RawGame {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            title: row.get(1)?,
            install_path: row.get(2)?,
            exe_path: row.get(3)?,
            engine: row.get(4)?,
            created_at: row.get(5)?,
            translated_at: row.get(6)?,
        })
    }

    fn into_game(self) -> Result<Game, StorageError> {
        let id = GameId::parse(&self.id)
            .ok_or_else(|| StorageError::CorruptedRecord(format!("номер игры «{}»", self.id)))?;
        let engine = Engine::parse(&self.engine)
            .ok_or_else(|| StorageError::CorruptedRecord(format!("движок «{}»", self.engine)))?;
        Ok(Game {
            id,
            title: self.title,
            install_path: PathBuf::from(self.install_path),
            exe_path: PathBuf::from(self.exe_path),
            engine,
            created_at: self.created_at,
            translated_at: self.translated_at,
        })
    }
}

pub fn path_text(path: &Path) -> Result<&str, StorageError> {
    path.to_str()
        .ok_or_else(|| StorageError::UnsupportedPath(path.to_path_buf()))
}

pub fn backend(error: rusqlite::Error) -> StorageError {
    StorageError::Backend(Box::new(error))
}

fn is_unique_violation(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(ErrorCode::ConstraintViolation)
        && error
            .sqlite_error()
            .is_some_and(|e| e.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE)
}
