use std::path::Path;

use thiserror::Error;
use tracing_appender::rolling::{InitError, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::util::{SubscriberInitExt, TryInitError};

/// Сколько файлов журнала хранить: по одному на день, старые удаляются.
const KEPT_LOG_FILES: usize = 14;
const LEVEL_VARIABLE: &str = "UGT_LOG";

#[derive(Debug, Error)]
pub enum LoggingError {
    #[error("не удалось создать папку журнала: {0}")]
    CreateDirectory(#[from] std::io::Error),
    #[error("не удалось создать файл журнала: {0}")]
    CreateFile(#[from] InitError),
    #[error("не удалось включить журнал: {0}")]
    Install(#[from] TryInitError),
}

/// Включает запись журнала в `log_dir`.
///
/// Запись идёт сразу в файл, без фонового потока: событий немного, зато
/// последние строки не теряются при аварийном завершении.
pub fn init(log_dir: &Path) -> Result<(), LoggingError> {
    std::fs::create_dir_all(log_dir)?;
    let file = tracing_appender::rolling::Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix("ugt")
        .filename_suffix("log")
        .max_log_files(KEPT_LOG_FILES)
        .build(log_dir)?;
    let filter = EnvFilter::try_from_env(LEVEL_VARIABLE).unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(file)
        .finish()
        .try_init()?;
    log_panics();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "LDRUGT запущен");
    Ok(())
}

fn log_panics() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("внутренняя ошибка: {info}");
        default_hook(info);
    }));
}
