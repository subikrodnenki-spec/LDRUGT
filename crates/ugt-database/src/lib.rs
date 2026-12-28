//! Локальная база UGT (SQLite): подключение, проверка целостности, миграции
//! и реализация хранилищ из `ugt-core`.

mod cast;
mod games;
mod glossary;
mod localization;
mod memory;
mod migrations;
mod review;
mod settings;
mod shared;
mod versions;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use thiserror::Error;

pub use glossary::TermRow;
pub use memory::{Entry, MemoryRow, Similar};
pub use review::{Change, Counts, Filter, Show, Step, StringRow};
pub use shared::{HASH_LENGTH, Publication, SharedPackage, SharedString, source_hash};

/// Часть длинного списка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Page<T> {
    pub total: usize,
    pub rows: Vec<T>,
}

#[derive(Debug, Error)]
pub enum DatabaseError {
    #[error("не удалось создать папку для базы данных «{}»: {source}", path.display())]
    CreateDirectory {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(
        "файл ugt.db повреждён. Закройте LDRUGT и переименуйте этот файл: \
         при следующем запуске создастся новая, пустая база. Подробности: {0}"
    )]
    Corrupted(String),
    #[error("база данных создана более новой версией LDRUGT, обновите приложение")]
    CreatedByNewerVersion,
    #[error("не удалось обновить структуру базы данных: {0}")]
    Migration(#[source] rusqlite_migration::Error),
    #[error("ошибка SQLite: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

/// Открытая база данных. Её можно использовать из нескольких потоков:
/// запросы выполняются по очереди.
#[derive(Debug)]
pub struct Database {
    connection: Mutex<Connection>,
    schema_version: usize,
}

impl Database {
    /// Открывает файл базы, создавая его при первом запуске, и применяет миграции.
    ///
    /// Повреждение здесь видно, только если не читается само начало файла.
    /// Весь файл проверяет [`Database::check`].
    pub fn open(path: &Path) -> Result<Self, DatabaseError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| DatabaseError::CreateDirectory {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let database = Self::prepare(Connection::open(path)?)?;
        tracing::info!(
            path = %path.display(),
            schema_version = database.schema_version,
            "база данных открыта"
        );
        Ok(database)
    }

    /// Ищет повреждения во всём файле базы. Она читается с диска целиком, а это
    /// может занять десятки секунд, поэтому окно ждать проверку не должно.
    /// Открытой базой в это время можно пользоваться.
    pub fn check(path: &Path) -> Result<(), DatabaseError> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::from_secs(5))?;
        check_integrity(&connection)
    }

    /// База в памяти: для тестов, на диск ничего не пишется.
    pub fn open_in_memory() -> Result<Self, DatabaseError> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(mut connection: Connection) -> Result<Self, DatabaseError> {
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.create_scalar_function(
            "folded",
            1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |context| {
                let text: Option<String> = context.get(0)?;
                Ok(text.map(|text| review::fold(&text)))
            },
        )?;
        let version: i64 = connection
            .query_row("SELECT user_version FROM pragma_user_version", [], |row| {
                row.get(0)
            })
            .and_then(|version| {
                // Заодно читается описание всех таблиц.
                connection.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(version))
            })
            .map_err(damaged)?;
        // Перестраивать таблицы в повреждённом файле опасно.
        if migrations::will_rebuild(version) {
            check_integrity(&connection)?;
        }
        connection.pragma_update(None, "journal_mode", "WAL")?;
        // При включённых внешних ключах пересоздание таблицы в миграции удалило бы
        // связанные записи. Целостность проверяет сама миграция в конце.
        connection.pragma_update(None, "foreign_keys", false)?;
        let schema_version = migrations::apply(&mut connection)?;
        connection.pragma_update(None, "foreign_keys", true)?;
        Ok(Self {
            connection: Mutex::new(connection),
            schema_version,
        })
    }

    #[must_use]
    pub const fn schema_version(&self) -> usize {
        self.schema_version
    }

    fn connection(&self) -> MutexGuard<'_, Connection> {
        // Незавершённая транзакция откатывается сама, поэтому соединение
        // пригодно и после паники в другом потоке.
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn check_integrity(connection: &Connection) -> Result<(), DatabaseError> {
    let report: String = connection
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .map_err(damaged)?;
    if report == "ok" {
        Ok(())
    } else {
        Err(DatabaseError::Corrupted(report))
    }
}

fn damaged(error: rusqlite::Error) -> DatabaseError {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};

    match error.sqlite_error_code() {
        Some(DatabaseCorrupt | NotADatabase) => DatabaseError::Corrupted(error.to_string()),
        _ => error.into(),
    }
}
