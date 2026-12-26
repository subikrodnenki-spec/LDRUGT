//! Команды обновления самой программы.

use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use ugt_database::Database;
use ugt_update::{Release, UpdateError, Updates};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE};

use crate::commands::{CommandError, database, in_background};
use crate::models::Download;
use crate::state::AppState;

/// С этим словом программа открывает свою новую версию.
pub const AFTER_UPDATE: &str = "--after-update";
/// Прежняя версия закрывается за доли секунды.
const CLOSING_LIMIT: Duration = Duration::from_secs(5);

/// Событие с ходом скачивания: доля от 0 до 1.
const PROGRESS_EVENT: &str = "update-progress";
/// Какую версию и до какого времени не предлагать.
const POSTPONED: &str = "update_postponed";
/// Запись установщика в списке программ Windows.
const INSTALLED: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\LDRUGT";
/// «Напомнить позже» это завтра, а не через минуту.
const PAUSE_SECONDS: u64 = 24 * 60 * 60;

pub struct Updater {
    pub source: Updates,
    /// Обновление уже ставится: второе нажатие ничего не начнёт.
    is_installing: AtomicBool,
}

impl Updater {
    pub fn new(source: Updates) -> Self {
        Self {
            source,
            is_installing: AtomicBool::new(false),
        }
    }
}

/// Обновление, которое показывает окно.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offered {
    version: String,
    notes: String,
    size_bytes: u64,
}

/// Последняя версия, если она новее этой. `asked`: пользователь сам нажал
/// «Проверить обновления», поэтому отложенное тоже показывается.
#[tauri::command]
pub async fn get_update(
    asked: bool,
    state: State<'_, AppState>,
) -> Result<Option<Offered>, CommandError> {
    if !asked && is_busy(&state) {
        return Ok(None);
    }
    let database = database(&state)?;
    let source = state.updater.source.clone();
    in_background(move || {
        let Some(release) = newest(&source)? else {
            return Ok(None);
        };
        let postponed = database.text(POSTPONED)?.unwrap_or_default();
        if !asked && is_postponed(&postponed, &release.version, now()) {
            return Ok(None);
        }
        Ok(Some(Offered {
            version: release.version,
            notes: release.notes,
            size_bytes: release.packed_bytes,
        }))
    })
    .await?
}

/// «Напомнить позже».
#[tauri::command]
pub async fn postpone_update(
    version: String,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    let database = database(&state)?;
    in_background(move || postpone(&database, &version, now())).await?
}

/// Скачивает обновление, проверяет, ставит и открывает новую версию.
#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    if is_busy(&state) {
        return Err(CommandError::BusyForUpdate);
    }
    if state.updater.is_installing.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let result = install(&app, &state).await;
    state.updater.is_installing.store(false, Ordering::SeqCst);
    result
}

async fn install(app: &AppHandle, state: &AppState) -> Result<(), CommandError> {
    let source = state.updater.source.clone();
    let window = app.clone();
    let program = in_background(move || {
        let release = newest(&source)?.ok_or(UpdateError::Damaged)?;
        let (mut done, mut shown) = (0, 0);
        source.fetch(&release, &mut |count| {
            done += count;
            if done - shown > release.packed_bytes / 100 {
                shown = done;
                #[expect(clippy::cast_precision_loss, reason = "это доля для полоски")]
                let part = done as f64 / release.packed_bytes as f64;
                let _ = window.emit(PROGRESS_EVENT, part);
            }
        })
    })
    .await??;
    // Пока файл скачивался, в другом месте могла начаться работа.
    if is_busy(state) {
        return Err(CommandError::BusyForUpdate);
    }
    in_background(move || {
        let exe = exe()?;
        ugt_update::replace(&exe, &program)?;
        Command::new(&exe)
            .arg(AFTER_UPDATE)
            .spawn()
            .map_err(CommandError::RestartByHand)
    })
    .await??;
    tracing::info!("обновление поставлено, открывается новая версия");
    app.exit(0);
    Ok(())
}

fn newest(source: &Updates) -> Result<Option<Release>, UpdateError> {
    source.newer_than(env!("CARGO_PKG_VERSION"))
}

fn exe() -> Result<PathBuf, UpdateError> {
    std::env::current_exe().map_err(UpdateError::Replace)
}

/// Ждёт, пока прежняя версия закроется и освободит порт для игр.
pub fn wait_for_old_version() {
    let address = (Ipv4Addr::LOCALHOST, ugt_plugin_bridge::port());
    let started = Instant::now();
    while TcpListener::bind(address).is_err() && started.elapsed() < CLOSING_LIMIT {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Убирает прежнюю версию после обновления.
pub fn finish() {
    if let Ok(exe) = exe() {
        ugt_update::finish(&exe);
        record_version(&exe);
    }
}

/// После обновления в списке программ Windows осталась бы версия, которую
/// записал установщик.
fn record_version(exe: &Path) {
    let Ok(record) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(INSTALLED, KEY_QUERY_VALUE | KEY_SET_VALUE)
    else {
        return;
    };
    let value = |name| record.get_value::<String, _>(name).unwrap_or_default();
    let folder = value("InstallLocation");
    let version = env!("CARGO_PKG_VERSION");
    // Запустить могли и другую копию программы, не установленную.
    let is_ours = exe
        .parent()
        .is_some_and(|own| ugt_steam::same_path(own, Path::new(folder.trim_matches('"'))));
    if is_ours
        && value("DisplayVersion") != version
        && let Err(error) = record.set_value("DisplayVersion", &version)
    {
        tracing::warn!(%error, "версия в списке программ не обновлена");
    }
}

/// Перевод, установку в игру и скачивание модели прерывать нельзя.
fn is_busy(state: &AppState) -> bool {
    state.jobs.is_running()
        || matches!(state.jobs.models.download_state(), Download::Running { .. })
}

fn postpone(database: &Database, version: &str, now: u64) -> Result<(), CommandError> {
    let until = now + PAUSE_SECONDS;
    Ok(database.save_text(POSTPONED, &format!("{version} {until}"))?)
}

/// Отложена ли именно эта версия. О следующей окно скажет сразу.
fn is_postponed(saved: &str, version: &str, now: u64) -> bool {
    saved.split_once(' ').is_some_and(|(postponed, until)| {
        // Часы могли перевести назад: дольше суток молчать всё равно не нужно.
        postponed == version
            && until
                .parse::<u64>()
                .is_ok_and(|until| (now..=now + PAUSE_SECONDS).contains(&until))
    })
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postponed_version_is_quiet_for_a_day() {
        let database = Database::open_in_memory().expect("база создаётся");
        let start = 1_000_000;
        postpone(&database, "0.2.0", start).expect("записано");
        let saved = database
            .text(POSTPONED)
            .expect("читается")
            .expect("запись есть");
        assert!(is_postponed(&saved, "0.2.0", start + 60));
        assert!(!is_postponed(&saved, "0.2.0", start + PAUSE_SECONDS + 1));
        assert!(!is_postponed(&saved, "0.3.0", start + 60));
        assert!(!is_postponed(&saved, "0.2.0", start - 60));
        assert!(!is_postponed("", "0.2.0", start));
    }
}
