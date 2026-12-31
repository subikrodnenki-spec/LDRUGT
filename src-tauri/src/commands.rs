//! Команды, которые вызывает интерфейс. Здесь только передача данных:
//! логика живёт в модулях `ugt-*`.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

use serde::{Serialize, Serializer};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_dialog::{DialogExt, FilePath};
use thiserror::Error;
use ugt_catalog::CatalogError;
use ugt_core::{
    Game, GameId, GameRepository, Gender, LocalizationStore, ScanReport, StorageError, Support,
};
use ugt_database::Database;
use ugt_editor::EditorError;
use ugt_font_engine::Fonts;
use ugt_game_scanner::ScanError;
use ugt_localization_builder::{BuildError, GameUpdate, PluginPlan, Request, Restored};
use ugt_model_runtime::ModelError;
use ugt_report::PictureError;
use ugt_sharing::SharingError;
use ugt_update::UpdateError;

use crate::covers::CoverError;
use crate::edits;
use crate::jobs::{Job, JobStatus, Task};
use crate::places;
use crate::sharing::Sharing;
use crate::state::AppState;
use crate::statistics;

/// Событие с новым состоянием русификации.
pub const JOB_EVENT: &str = "localization";

#[derive(Debug, Error)]
pub enum CommandError {
    /// Причину показывает состояние приложения, здесь её не повторяем.
    #[error("база данных недоступна")]
    DatabaseUnavailable,
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error(transparent)]
    Build(#[from] BuildError),
    #[error(transparent)]
    Editor(#[from] EditorError),
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error(transparent)]
    Sharing(#[from] SharingError),
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    #[error(transparent)]
    Picture(#[from] PictureError),
    #[error("опишите проблему чуть подробнее, хотя бы одним предложением")]
    ShortReport,
    #[error("напишите ответ")]
    EmptyAnswer,
    #[error("картинка потерялась. Уберите её и приложите снова")]
    LostPicture,
    #[error("сейчас переводится игра. Дождитесь конца или отмените перевод")]
    Busy,
    #[error("игра «{0}» сейчас запущена. Закройте её и попробуйте ещё раз")]
    GameIsRunning(String),
    #[error(transparent)]
    Update(#[from] UpdateError),
    #[error("сейчас идёт перевод или скачивается модель. Обновитесь, когда это закончится")]
    BusyForUpdate,
    #[error("файлов игры нет на диске. Установите игру заново")]
    GameIsGone,
    #[error("обновление поставлено, но программа не открылась сама. Закройте её и откройте снова")]
    RestartByHand(std::io::Error),
    #[error("сайт не открылся: {0}")]
    Site(tauri_plugin_opener::Error),
    #[error("игра не запустилась: {0}")]
    Launch(std::io::Error),
    #[error("Steam не открылся. Запустите Steam и попробуйте ещё раз")]
    Steam(tauri_plugin_opener::Error),
    #[error("обложка не поставлена: {0}")]
    Cover(#[from] CoverError),
    #[error("не удалось открыть папку «{}»", .0.display())]
    OpenFolder(PathBuf),
    #[error("подготовка прервалась, причина записана в журнал")]
    NotStarted,
    #[error("внутренняя ошибка приложения")]
    Interrupted(#[from] tauri::Error),
}

/// Интерфейс получает текст ошибки, а подробности остаются в журнале.
impl Serialize for CommandError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        tracing::error!(error = ?self, "команда не выполнена");
        serializer.collect_str(self)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    version: &'static str,
    data_dir: PathBuf,
    /// `None`, если всё в порядке, иначе причина сбоя.
    database_error: Option<String>,
    logging_error: Option<String>,
    /// Почему не переводятся игры с модом. `None`, если всё в порядке.
    live_error: Option<String>,
}

impl From<&AppState> for AppStatus {
    fn from(state: &AppState) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            data_dir: state.data_dir.clone(),
            database_error: state.database.as_ref().err().cloned(),
            logging_error: state.logging.as_ref().err().cloned(),
            live_error: state.live.as_ref().err().cloned(),
        }
    }
}

#[tauri::command]
pub fn get_app_status(state: State<'_, AppState>) -> AppStatus {
    AppStatus::from(state.inner())
}

/// Что повреждено в базе. Ответ приходит не сразу: файл проверяется в фоне.
#[tauri::command]
pub async fn get_database_damage(
    state: State<'_, AppState>,
) -> Result<Option<String>, CommandError> {
    // Неоткрытую базу проверять незачем: причина уже показана.
    database(&state)?;
    let check = Arc::clone(&state.check);
    in_background(move || check.run_later()).await
}

#[tauri::command]
pub async fn get_games(state: State<'_, AppState>) -> Result<Vec<Game>, CommandError> {
    let steam = state.covers.steam.clone();
    with_database(&state, move |database| {
        places::present(database, || places::all(steam.as_deref()))
    })
    .await
}

/// Окно выбора папки. `None`, если пользователь передумал.
#[tauri::command]
pub async fn pick_game_folder(app: AppHandle) -> Result<Option<PathBuf>, CommandError> {
    let dialog = app.dialog().file().set_title("Выберите папку с игрой");
    in_background(move || into_path(dialog.blocking_pick_folder())).await
}

#[tauri::command]
pub async fn pick_game_exe(app: AppHandle) -> Result<Option<PathBuf>, CommandError> {
    let dialog = app
        .dialog()
        .file()
        .set_title("Выберите файл игры")
        .add_filter("Программы", &["exe"]);
    in_background(move || into_path(dialog.blocking_pick_file())).await
}

pub fn into_path(chosen: Option<FilePath>) -> Option<PathBuf> {
    chosen.and_then(|path| path.into_path().ok())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameDetails {
    game: Game,
    report: ScanReport,
    hero: Option<Gender>,
    sharing: Sharing,
    /// Обложку выбрал сам пользователь.
    own_cover: bool,
    /// Сколько строк игры осталось без перевода.
    untranslated: usize,
    /// Переводы игры стёрты из памяти, и заново её ещё не переводили.
    cleared: bool,
}

#[tauri::command]
pub async fn get_game_details(
    id: GameId,
    state: State<'_, AppState>,
) -> Result<GameDetails, CommandError> {
    let own_cover = state.covers.has_own(id);
    let load = move |database: &Database| {
        Ok(GameDetails {
            own_cover,
            untranslated: database.untranslated(id)?,
            cleared: database.is_cleared(id)?,
            game: database.game(id)?,
            report: database.game_report(id)?,
            hero: database.hero(id)?,
            sharing: Sharing::read(database, id)?,
        })
    };
    let details = with_database(&state, load).await?;
    if !details.report.is_outdated() {
        return Ok(details);
    }
    let report = match scan(&state, details.game.exe_path.clone()).await {
        Ok(report) => report,
        // Папки может уже не быть, но страница игры всё равно должна открыться.
        Err(error) => {
            tracing::warn!(?error, "игру не удалось проверить заново");
            return Ok(details);
        }
    };
    with_database(&state, move |database| {
        database.save_version(id, &report)?;
        load(database)
    })
    .await
}

/// Есть ли в шрифтах игры русские буквы.
#[tauri::command]
pub async fn get_game_fonts(id: GameId, state: State<'_, AppState>) -> Result<Fonts, CommandError> {
    let report = with_database(&state, move |database| database.game_report(id)).await?;
    in_background(move || ugt_font_engine::inspect(&report)).await
}

/// Какие моды будут скачаны и поставлены в игру.
#[tauri::command]
pub async fn get_plugin_plan(
    id: GameId,
    state: State<'_, AppState>,
) -> Result<PluginPlan, CommandError> {
    let report = with_database(&state, move |database| database.game_report(id)).await?;
    Ok(in_background(move || PluginPlan::new(&report)).await??)
}

/// Обновилась ли игра после установки перевода. Файлы игры только читаются.
#[tauri::command]
pub async fn get_game_update(
    id: GameId,
    state: State<'_, AppState>,
) -> Result<GameUpdate, CommandError> {
    let database = database(&state)?;
    let scanner = Arc::clone(&state.scanner);
    let jobs = Arc::clone(&state.jobs);
    Ok(in_background(move || jobs.localizer(&database, &scanner).check_update(id)).await??)
}

/// Переведённые игры, которые с тех пор обновились.
#[tauri::command]
pub async fn get_updated_games(state: State<'_, AppState>) -> Result<Vec<GameId>, CommandError> {
    let database = database(&state)?;
    let scanner = Arc::clone(&state.scanner);
    let jobs = Arc::clone(&state.jobs);
    in_background(move || {
        let games = places::known(&database)?.into_iter();
        let translated = games.filter(|game| game.translated_at.is_some());
        let localizer = jobs.localizer(&database, &scanner);
        let is_updated = |game: &Game| match localizer.check_update(game.id) {
            Ok(update) => update.updated,
            Err(error) => {
                // Например, игру удалили. Полка из-за этого пустой быть не должна.
                tracing::warn!(game = game.title, %error, "игра не проверена");
                false
            }
        };
        Ok(translated.filter(is_updated).map(|game| game.id).collect())
    })
    .await?
}

/// Запоминает, кто главный герой: `None`, если пользователь этого не знает.
#[tauri::command]
pub async fn choose_hero(
    id: GameId,
    hero: Option<Gender>,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    with_database(&state, move |database| database.save_hero(id, hero)).await
}

/// Начинает русификацию и сразу возвращается: дальше приходят события.
/// `known_only`: поставить готовые переводы, ничего не переводя.
#[tauri::command]
pub fn start_localization(
    id: GameId,
    mod_accepted: bool,
    known_only: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    start_job(&app, &state, id, mod_accepted, known_only)
}

pub fn start_job(
    app: &AppHandle,
    state: &AppState,
    id: GameId,
    mod_accepted: bool,
    known_only: bool,
) -> Result<(), CommandError> {
    let app = app.clone();
    let database = database(state)?;
    let scanner = Arc::clone(&state.scanner);
    let jobs = Arc::clone(&state.jobs);
    let cancel = jobs.begin(id, Task::Install).ok_or(CommandError::Busy)?;
    let watched = statistics::watch(state, id);
    let edits = Arc::clone(&state.edits);
    let moment = Instant::now();
    tauri::async_runtime::spawn_blocking(move || {
        let request = Request {
            game: id,
            mod_accepted,
            // Правки ставятся в тот перевод, который есть, какой бы моделью он
            // ни был сделан.
            best_model: jobs.models.best().filter(|_| !known_only),
            known_only,
        };
        jobs.run(request, &database, &scanner, &cancel, &|job| {
            if let Err(error) = app.emit(JOB_EVENT, job) {
                tracing::error!(%error, "окно не узнало о ходе русификации");
            }
            if let JobStatus::Completed { summary } = &job.status {
                if let Err(error) = database.forget_cleared(id) {
                    tracing::error!(%error, "игра так и числится очищенной");
                }
                edits.installed(id, moment);
                edits.publish(&app, &database);
                if let Some((counter, before)) = &watched {
                    counter.clone().installed(before, summary);
                }
            }
        });
    });
    Ok(())
}

#[tauri::command]
pub fn cancel_localization(state: State<'_, AppState>) {
    state.jobs.cancel();
}

/// Ставит то, что уже переведено, не дожидаясь остальных строк.
#[tauri::command]
pub fn finish_early(state: State<'_, AppState>) {
    state.jobs.finish_early();
}

/// Последняя русификация: нужна окну, которое открыли посреди неё.
#[tauri::command]
pub fn get_job_progress(state: State<'_, AppState>) -> Option<Job> {
    state.jobs.last()
}

/// Возвращает оригинал.
#[tauri::command]
pub async fn uninstall_translation(
    id: GameId,
    state: State<'_, AppState>,
) -> Result<Restored, CommandError> {
    let database = database(&state)?;
    let scanner = Arc::clone(&state.scanner);
    let jobs = Arc::clone(&state.jobs);
    let restoring = jobs.begin_restoring().ok_or(CommandError::Busy)?;
    let watched = statistics::watch(&state, id);
    let restored = in_background(move || {
        let _restoring = restoring;
        jobs.localizer(&database, &scanner).uninstall(id)
    })
    .await??;
    if let Some((counter, game)) = watched {
        counter.restored(&game);
    }
    Ok(restored)
}

/// Запускает игру, которую добавил сам пользователь. Игру из Steam запускает
/// Steam, остальные UGT открывает сам.
#[tauri::command]
pub async fn launch_game(id: GameId, state: State<'_, AppState>) -> Result<(), CommandError> {
    let (game, uses_mod) = with_database(&state, move |database| {
        let uses_mod = database.game_report(id)?.support == Support::Plugin;
        Ok((database.game(id)?, uses_mod))
    })
    .await?;
    if !game.exe_path.is_file() {
        return Err(CommandError::GameIsGone);
    }
    edits::finish(&state, id).await?;
    if let (true, Ok(live)) = (uses_mod && game.translated_at.is_some(), &state.live) {
        let translator = Arc::clone(&live.translator);
        // Пока игра открывается, модель успеет загрузиться.
        tauri::async_runtime::spawn_blocking(move || {
            if let Err(error) = translator.warm_up() {
                tracing::error!(%error, "модель для игры не загрузилась");
            }
        });
    }
    if let Some(url) = ugt_steam::launch_url(&game.install_path) {
        tracing::info!(game = game.title, url, "запуск через Steam");
        return tauri_plugin_opener::open_url(url, None::<&str>).map_err(CommandError::Steam);
    }
    Command::new(&game.exe_path)
        .current_dir(&game.install_path)
        .spawn()
        .map(|_| ())
        .map_err(CommandError::Launch)
}

pub async fn scan(state: &AppState, path: PathBuf) -> Result<ScanReport, CommandError> {
    let scanner = Arc::clone(&state.scanner);
    Ok(in_background(move || scanner.scan(&path)).await??)
}

#[tauri::command]
pub fn open_logs_folder(state: State<'_, AppState>) -> Result<(), CommandError> {
    tauri_plugin_opener::open_path(&state.logs_dir, None::<&str>).map_err(|error| {
        tracing::error!(%error, "проводник не открылся");
        CommandError::OpenFolder(state.logs_dir.clone())
    })
}

/// Выполняет запрос к базе, не останавливая окно.
pub async fn with_database<T: Send + 'static>(
    state: &AppState,
    query: impl FnOnce(&Database) -> Result<T, StorageError> + Send + 'static,
) -> Result<T, CommandError> {
    let database = database(state)?;
    Ok(in_background(move || query(&database)).await??)
}

pub fn database(state: &AppState) -> Result<Arc<Database>, CommandError> {
    state
        .database
        .as_ref()
        .map(Arc::clone)
        .map_err(|_| CommandError::DatabaseUnavailable)
}

/// Выполняет долгую работу в отдельном потоке, чтобы окно не зависало.
pub async fn in_background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, CommandError> {
    Ok(tauri::async_runtime::spawn_blocking(work).await?)
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::path::Path;
    use std::time::Duration;

    use super::*;

    fn start(dir: &Path) -> AppState {
        AppState::start(dir, |_| Ok::<_, Infallible>(()))
    }

    #[test]
    fn healthy_start_reports_no_errors_and_empty_game_list() {
        let dir = tempfile::tempdir().expect("временная папка");
        let state = start(dir.path());

        let status = serde_json::to_value(AppStatus::from(&state)).expect("статус сериализуется");
        assert_eq!(status["databaseError"], serde_json::Value::Null);
        assert_eq!(status["loggingError"], serde_json::Value::Null);
        assert!(dir.path().join("ugt.db").is_file());

        let games = tauri::async_runtime::block_on(with_database(&state, |db| db.list_games()));
        assert_eq!(games.expect("список читается"), []);
    }

    #[test]
    fn broken_database_does_not_stop_the_app_and_reason_reaches_the_interface() {
        let dir = tempfile::tempdir().expect("временная папка");
        std::fs::write(dir.path().join("ugt.db"), "мусор".repeat(500)).expect("файл пишется");
        let state = start(dir.path());

        let reason = AppStatus::from(&state)
            .database_error
            .expect("есть причина");
        assert!(reason.contains("повреждён"), "{reason}");

        let error = tauri::async_runtime::block_on(with_database(&state, |db| db.list_games()))
            .expect_err("список недоступен");
        let shown = serde_json::to_value(&error).expect("ошибка сериализуется");
        assert_eq!(shown, "база данных недоступна");
    }

    /// Начало файла целое, поэтому база открывается, но дальше в ней мусор.
    #[test]
    fn damage_deep_in_the_database_is_found_after_start() {
        let dir = tempfile::tempdir().expect("временная папка");
        let path = dir.path().join("ugt.db");
        let healthy = start(dir.path());
        assert_eq!(healthy.check.run(Duration::ZERO), None);
        drop(healthy);
        damage_last_page(&path);

        let state = start(dir.path());
        assert!(state.database.is_ok(), "{:?}", state.database);
        let damage = state.check.run(Duration::ZERO).expect("мусор найден");
        assert!(damage.contains("повреждён"), "{damage}");
    }

    fn damage_last_page(path: &Path) {
        let mut bytes = std::fs::read(path).expect("файл читается");
        let from = bytes.len() - 4096;
        bytes[from..].fill(0xAB);
        std::fs::write(path, bytes).expect("файл пишется");
    }

    #[test]
    fn logging_failure_is_reported() {
        let dir = tempfile::tempdir().expect("временная папка");
        let state = AppState::start(dir.path(), |_| Err("нет доступа"));
        assert_eq!(
            AppStatus::from(&state).logging_error.as_deref(),
            Some("нет доступа")
        );
        assert!(state.database.is_ok());
    }
}
