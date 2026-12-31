//! Подготовка программы при запуске. Идёт отдельно от окна: пока она не
//! закончилась, окно показывает заставку, а не пустой экран.

use std::path::PathBuf;

use tauri::async_runtime::{JoinHandle, Mutex, spawn_blocking};
use tauri::{AppHandle, Manager, State};

use crate::commands::CommandError;
use crate::state::AppState;
use crate::{edits, logging, setup, statistics};

/// Ещё не законченная подготовка.
pub struct Start(Mutex<Option<JoinHandle<()>>>);

pub fn begin(app: &AppHandle, data_dir: PathBuf) {
    let own = app.clone();
    let work = spawn_blocking(move || {
        let state = AppState::start(&data_dir, logging::init);
        if let Ok(live) = &state.live {
            let app = own.clone();
            live.translator
                .on_second_start(move || crate::show_window(&app));
        }
        own.manage(state);
        setup::resume_downloads(&own);
        statistics::begin(&own);
        edits::begin(&own);
    });
    app.manage(Start(Mutex::new(Some(work))));
}

/// Окно вызывает эту команду первой: до её ответа другим командам не с чем
/// работать.
#[tauri::command]
pub async fn wait_for_start(app: AppHandle, start: State<'_, Start>) -> Result<(), CommandError> {
    let mut work = start.0.lock().await;
    if let Some(work) = work.take() {
        work.await?;
    }
    // Окно могло спросить ещё раз после неудачи.
    app.try_state::<AppState>()
        .map(|_| ())
        .ok_or(CommandError::NotStarted)
}
