//! Команды для моделей перевода: какие подходят этому компьютеру, скачивание,
//! выбор и удаление.

use std::path::Path;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use ugt_core::{CancelToken, GameRepository, StorageError};
use ugt_database::Database;
use ugt_model_runtime::{Cuda, Hardware, ModelError, ModelPackage, SMART};
use ugt_plugin_bridge::LoadProvider;

use crate::commands::{CommandError, in_background, with_database};
use crate::models::{Download, Item, Models};
use crate::state::AppState;

/// Событие с ходом скачивания модели.
const DOWNLOAD_EVENT: &str = "model-download";
/// Настройка в базе: пользователь выбрал быструю модель.
pub const PREFER_FAST: &str = "prefer_fast_model";
/// Что пользователь разрешил скачать, но оно ещё не скачалось. Если закрыть
/// программу, в следующий раз скачивание продолжится само.
const PENDING: &str = "models_pending";
/// Официальная страница драйверов.
const DRIVERS: &str = "https://www.nvidia.com/en-us/drivers/";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    /// `None`, если модель на месте, иначе что с ней не так.
    error: Option<String>,
    name: Option<String>,
    license: Option<String>,
    size_bytes: Option<u64>,
    /// Перевод пойдёт на видеокарте, а не на процессоре.
    on_gpu: bool,
}

/// Есть ли модель. Суммы файлов сверяются позже, при загрузке в память.
#[tauri::command]
pub async fn get_model_status(state: State<'_, AppState>) -> Result<ModelStatus, CommandError> {
    let package = state.jobs.models.current();
    // Первая проверка видеокарты читает с диска большие библиотеки.
    in_background(move || model_status(package)).await
}

fn model_status(package: Result<ModelPackage, ModelError>) -> ModelStatus {
    match package {
        Ok(package) => ModelStatus {
            error: None,
            on_gpu: package.manifest.name == SMART.name || ugt_model_runtime::uses_gpu(&package),
            size_bytes: Some(package.size_bytes()),
            name: Some(package.manifest.name),
            license: Some(package.manifest.license),
        },
        Err(error) => ModelStatus {
            error: Some(error.to_string()),
            name: None,
            license: None,
            size_bytes: None,
            on_gpu: false,
        },
    }
}

/// Все модели для главной страницы и страницы «Модели».
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    fast: ModelStatus,
    fast_offer: OfferView,
    /// Умная модель скачана.
    smart_ready: bool,
    uses_smart: bool,
    offer: OfferView,
    booster: Booster,
    download: Download,
    computer: Computer,
    /// Моделей ещё нет, переводить нечем.
    is_new: bool,
    /// Чего не хватает для лучшего перевода на этом компьютере.
    advised: Vec<Item>,
}

/// Ускорение умной модели.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Booster {
    /// Заработает на этой видеокарте.
    suits: bool,
    ready: bool,
    offer: OfferView,
}

/// Что программа узнала о компьютере.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Computer {
    card: Option<String>,
    /// Собственная память видеокарты.
    card_memory: u64,
    memory: u64,
    suits_smart: bool,
    /// Видеокарта подходит для ускорения, но драйвер NVIDIA старый.
    driver_is_old: bool,
}

impl From<&Hardware> for Computer {
    fn from(hardware: &Hardware) -> Self {
        let card = hardware.card.as_ref();
        Self {
            card: card.map(|card| card.name.clone()),
            card_memory: card.map_or(0, |card| card.memory),
            memory: hardware.memory,
            suits_smart: hardware.suits_smart(),
            driver_is_old: hardware.cuda == Cuda::OldDriver && hardware.suits_smart(),
        }
    }
}

/// Что именно будет скачано.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferView {
    name: &'static str,
    license: &'static str,
    source: &'static str,
    size_bytes: u64,
    files: Vec<OfferedFile>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferedFile {
    url: &'static str,
    sha256: &'static str,
}

impl From<Item> for OfferView {
    fn from(item: Item) -> Self {
        let offer = item.offer();
        Self {
            name: offer.name,
            license: offer.license,
            source: offer.source,
            size_bytes: offer.size_bytes(),
            files: offer
                .files()
                .map(|file| OfferedFile {
                    url: file.url,
                    sha256: file.sha256,
                })
                .collect(),
        }
    }
}

impl ModelChoice {
    fn new(models: &Models) -> Self {
        let hardware = models.hardware();
        let is_ready = |item: &Item| models.is_ready(*item);
        Self {
            fast: model_status(models.fast()),
            fast_offer: Item::Fast.into(),
            smart_ready: is_ready(&Item::Smart),
            uses_smart: models.uses_smart(),
            offer: Item::Smart.into(),
            booster: Booster {
                suits: hardware.suits_booster(),
                ready: is_ready(&Item::Booster),
                offer: Item::Booster.into(),
            },
            download: models.download_state(),
            computer: hardware.into(),
            is_new: !is_ready(&Item::Smart) && !is_ready(&Item::Fast),
            advised: advised(hardware)
                .into_iter()
                .filter(|item| !is_ready(item))
                .collect(),
        }
    }
}

/// Лучшее, что потянет компьютер.
fn advised(hardware: &Hardware) -> Vec<Item> {
    if hardware.suits_booster() {
        // Сначала сама модель: без ускорения она работает, а оно без неё нет.
        vec![Item::Smart, Item::Booster]
    } else if hardware.suits_smart() {
        vec![Item::Smart]
    } else {
        vec![Item::Fast]
    }
}

#[tauri::command]
pub async fn get_models(state: State<'_, AppState>) -> Result<ModelChoice, CommandError> {
    let jobs = Arc::clone(&state.jobs);
    in_background(move || ModelChoice::new(&jobs.models)).await
}

/// Начинает скачивать модели по очереди и сразу возвращается: дальше приходят
/// события.
#[tauri::command]
pub async fn download_models(
    items: Vec<Item>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    let Some((cancel, items)) = state.jobs.models.begin_downloads(&items) else {
        return Ok(());
    };
    if let Ok(database) = &state.database
        && let Err(error) = save_pending(database, &items)
    {
        // Скачаться это не мешает, только не продолжится само.
        tracing::error!(%error, "список скачивания не сохранён");
    }
    run_downloads(app, items, cancel);
    Ok(())
}

/// Продолжает то, что не успело скачаться в прошлый раз.
pub fn resume_downloads(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Ok(database) = &state.database else {
        return;
    };
    let items = match pending(database) {
        Ok(items) => items,
        Err(error) => {
            tracing::error!(%error, "список скачивания не прочитан");
            return;
        }
    };
    if let Some((cancel, items)) = state.jobs.models.begin_downloads(&items) {
        tracing::info!(?items, "скачивание продолжается");
        run_downloads(app.clone(), items, cancel);
    }
}

fn run_downloads(app: AppHandle, items: Vec<Item>, cancel: CancelToken) {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        state.jobs.models.download(&items, &cancel, &|download| {
            if *download == Download::Idle
                && let Ok(database) = &state.database
                && let Err(error) = save_pending(database, &[])
            {
                tracing::error!(%error, "список скачивания не очищен");
            }
            if let Err(error) = app.emit(DOWNLOAD_EVENT, download) {
                tracing::error!(%error, "окно не узнало о ходе скачивания");
            }
        });
    });
}

fn save_pending(database: &Database, items: &[Item]) -> Result<(), StorageError> {
    let names: Vec<_> = items.iter().map(|item| item.offer().name).collect();
    database.save_text(PENDING, &names.join(" "))
}

fn pending(database: &Database) -> Result<Vec<Item>, StorageError> {
    let names = database.text(PENDING)?.unwrap_or_default();
    Ok([Item::Smart, Item::Booster, Item::Fast]
        .into_iter()
        .filter(|item| names.split(' ').any(|name| name == item.offer().name))
        .collect())
}

#[tauri::command]
pub fn cancel_model_download(state: State<'_, AppState>) {
    state.jobs.models.cancel_download();
}

/// Выбирает, какой моделью переводить.
#[tauri::command]
pub async fn choose_model(smart: bool, state: State<'_, AppState>) -> Result<(), CommandError> {
    if state.jobs.is_running() {
        return Err(CommandError::Busy);
    }
    with_database(&state, move |database| {
        database.save_flag(PREFER_FAST, !smart)
    })
    .await?;
    state.jobs.models.prefer_fast(!smart);
    let jobs = Arc::clone(&state.jobs);
    in_background(move || jobs.unload()).await
}

/// Удаляет скачанное, чтобы освободить место.
#[tauri::command]
pub async fn remove_model(item: Item, state: State<'_, AppState>) -> Result<(), CommandError> {
    if state.jobs.is_running() {
        return Err(CommandError::Busy);
    }
    let jobs = Arc::clone(&state.jobs);
    in_background(move || {
        jobs.unload();
        jobs.models.remove(item)
    })
    .await??;
    Ok(())
}

/// Открывает в браузере официальную страницу драйверов NVIDIA. Сам драйвер
/// ставит пользователь: ему нужны права администратора и перезагрузка.
#[tauri::command]
pub fn open_driver_page() -> Result<(), CommandError> {
    tauri_plugin_opener::open_url(DRIVERS, None::<&str>).map_err(CommandError::Site)
}

/// Стоит ли сейчас хоть в одной игре перевод. Об этом спрашивает удаление
/// программы: вместе с её данными пропали бы оригиналы файлов этих игр.
///
/// Если этого не узнать, безопаснее считать, что переводы есть.
pub fn has_translated_games(data_dir: &Path) -> bool {
    let path = data_dir.join("ugt.db");
    if !path.is_file() {
        let backups = data_dir.join("backups").read_dir();
        return backups.is_ok_and(|mut backups| backups.next().is_some());
    }
    let Ok(database) = Database::open(&path) else {
        return true;
    };
    database.list_games().map_or(true, |games| {
        games.iter().any(|game| game.translated_at.is_some())
    })
}

#[cfg(test)]
mod tests {
    use ugt_model_runtime::Card;

    use super::*;

    #[test]
    fn best_models_for_each_computer() {
        let mut hardware = Hardware {
            card: Some(Card {
                name: "RTX".to_owned(),
                is_nvidia: true,
                memory: 8 << 30,
            }),
            memory: 16 << 30,
            cuda: Cuda::Works,
        };
        assert_eq!(advised(&hardware), [Item::Smart, Item::Booster]);
        assert!(!Computer::from(&hardware).driver_is_old);
        hardware.cuda = Cuda::OldDriver;
        assert_eq!(advised(&hardware), [Item::Smart]);
        assert!(Computer::from(&hardware).driver_is_old);
        hardware.card = None;
        assert_eq!(advised(&hardware), [Item::Fast]);
    }

    #[test]
    fn unfinished_downloads_are_remembered() {
        let database = Database::open_in_memory().expect("база создаётся");
        assert_eq!(pending(&database).expect("читается"), []);
        save_pending(&database, &[Item::Booster, Item::Smart]).expect("пишется");
        assert_eq!(
            pending(&database).expect("читается"),
            [Item::Smart, Item::Booster]
        );
        save_pending(&database, &[]).expect("пишется");
        assert_eq!(pending(&database).expect("читается"), []);
    }

    #[test]
    fn data_is_kept_when_it_cannot_be_read() {
        let dir = tempfile::tempdir().expect("временная папка");
        assert!(!has_translated_games(dir.path()));
        std::fs::create_dir_all(dir.path().join("backups/1")).expect("папка создаётся");
        assert!(has_translated_games(dir.path()));
        let path = dir.path().join("ugt.db");
        drop(Database::open(&path).expect("база создаётся"));
        assert!(
            !has_translated_games(dir.path()),
            "оригиналы уже возвращены"
        );
        std::fs::write(&path, "не база, а что-то другое").expect("файл пишется");
        assert!(has_translated_games(dir.path()));
    }
}
