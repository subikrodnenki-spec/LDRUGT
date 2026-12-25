//! Какие модели перевода есть на компьютере и какая из них работает.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use serde::{Deserialize, Serialize};
use ugt_core::CancelToken;
use ugt_model_runtime::{
    BOOSTER, FAST, Hardware, ModelError, ModelPackage, Offer, SMART, free_space,
};

/// Что можно скачать на странице моделей.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Item {
    Smart,
    /// Ускорение умной модели для видеокарт NVIDIA.
    Booster,
    Fast,
}

impl Item {
    pub const fn offer(self) -> Offer {
        match self {
            Self::Smart => SMART,
            Self::Booster => BOOSTER,
            Self::Fast => FAST,
        }
    }
}

/// Как идёт или чем закончилось скачивание.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Download {
    Idle,
    Running {
        item: Item,
        done: u64,
        total: u64,
        /// Что скачается после этого.
        next: Vec<Item>,
    },
    Failed {
        item: Item,
        reason: String,
        next: Vec<Item>,
    },
}

fn running(item: Item, done: u64, next: &[Item]) -> Download {
    Download::Running {
        item,
        done,
        total: item.offer().size_bytes(),
        next: next.to_vec(),
    }
}

/// Папку программы Windows иногда не даёт менять.
fn can_write(folder: &Path) -> bool {
    fs::create_dir_all(folder).is_ok() && tempfile::tempfile_in(folder).is_ok()
}

fn gigabytes(bytes: u64) -> String {
    let tenths = bytes.div_ceil(100_000_000);
    format!("{},{}", tenths / 10, tenths % 10)
}

pub struct Models {
    folders: Vec<PathBuf>,
    /// Пользователь выбрал быструю модель, хотя есть умная.
    prefer_fast: AtomicBool,
    download: Mutex<(Download, CancelToken)>,
    hardware: OnceLock<Hardware>,
}

impl Models {
    pub fn new(data_dir: &Path) -> Self {
        Self::in_folders(model_folders(data_dir))
    }

    fn in_folders(folders: Vec<PathBuf>) -> Self {
        Self {
            folders,
            prefer_fast: AtomicBool::new(false),
            download: Mutex::new((Download::Idle, CancelToken::default())),
            hardware: OnceLock::new(),
        }
    }

    pub fn fast(&self) -> Result<ModelPackage, ModelError> {
        ModelPackage::find(&self.folders, FAST.name)
    }

    pub fn smart(&self) -> Result<ModelPackage, ModelError> {
        ModelPackage::find(&self.folders, SMART.name)
    }

    /// Ускорение, если оно скачано и подходит к этой версии UGT.
    pub fn booster(&self) -> Option<ModelPackage> {
        ModelPackage::find(&self.folders, BOOSTER.name)
            .ok()
            .filter(|package| package.manifest.version == BOOSTER.version)
    }

    pub fn is_ready(&self, item: Item) -> bool {
        match item {
            Item::Smart => self.smart().is_ok(),
            Item::Booster => self.booster().is_some(),
            Item::Fast => self.fast().is_ok(),
        }
    }

    /// Компьютер проверяется один раз.
    pub fn hardware(&self) -> &Hardware {
        self.hardware.get_or_init(|| {
            let hardware = Hardware::detect();
            tracing::info!(?hardware, "компьютер проверен");
            hardware
        })
    }

    /// Модель, которой нужно переводить.
    pub fn current(&self) -> Result<ModelPackage, ModelError> {
        if self.uses_smart() {
            self.smart()
        } else {
            self.fast()
        }
    }

    pub fn uses_smart(&self) -> bool {
        !self.prefer_fast.load(Ordering::Relaxed) && self.smart().is_ok()
    }

    pub fn prefer_fast(&self, prefer: bool) {
        self.prefer_fast.store(prefer, Ordering::Relaxed);
    }

    /// Умная модель переводит заново то, что перевела быстрая или она сама с
    /// прежними указаниями.
    pub fn best(&self) -> Option<String> {
        if !self.uses_smart() {
            return None;
        }
        self.smart().ok().map(|package| package.version())
    }

    pub fn download_state(&self) -> Download {
        self.state().0.clone()
    }

    /// Занимает место для скачивания того, чего ещё нет. `None`, если скачивать
    /// нечего или скачивание уже идёт.
    pub fn begin_downloads(&self, items: &[Item]) -> Option<(CancelToken, Vec<Item>)> {
        let mut items: Vec<_> = items
            .iter()
            .copied()
            .filter(|item| !self.is_ready(*item))
            .collect();
        items.dedup();
        let (first, next) = items.split_first()?;
        let mut state = self.state();
        if matches!(state.0, Download::Running { .. }) {
            return None;
        }
        let cancel = CancelToken::default();
        *state = (running(*first, 0, next), cancel.clone());
        Some((cancel, items))
    }

    pub fn cancel_download(&self) {
        self.state().1.cancel();
    }

    /// Скачивает всё по очереди. `notify` вызывается не чаще, чем раз на
    /// тысячную часть файла.
    pub fn download(&self, items: &[Item], cancel: &CancelToken, notify: &dyn Fn(&Download)) {
        let update = |state: Download| {
            self.state().0 = state.clone();
            notify(&state);
        };
        for (index, item) in items.iter().copied().enumerate() {
            let next = &items[index + 1..];
            let mut done = 0;
            let mut shown = 0;
            let total = item.offer().size_bytes();
            update(running(item, 0, next));
            let result = self
                .install_folder(items.get(index..).unwrap_or_default())
                .and_then(|folder| {
                    let mut advance = |count| {
                        done += count;
                        if done - shown > total / 1000 {
                            shown = done;
                            update(running(item, done, next));
                        }
                    };
                    let result = item.offer().install(&folder, cancel, &mut advance);
                    result.map_err(|error| match error {
                        ModelError::Cancelled => None,
                        other => Some(other.to_string()),
                    })
                });
            match result {
                Ok(()) => {}
                Err(None) => break,
                Err(Some(reason)) => {
                    tracing::error!(reason, ?item, "модель не скачалась");
                    return update(Download::Failed {
                        item,
                        reason,
                        next: next.to_vec(),
                    });
                }
            }
        }
        update(Download::Idle);
    }

    /// Удаляет скачанное. Этого нельзя делать, пока модель работает.
    pub fn remove(&self, item: Item) -> Result<(), ModelError> {
        let directory = ModelPackage::find(&self.folders, item.offer().name)?.directory;
        fs::remove_dir_all(&directory).map_err(|source| ModelError::Write {
            path: directory,
            source,
        })
    }

    /// Куда скачивать. Лучше в папку данных: она на системном диске, а он обычно
    /// самый быстрый. Если там мало места, то рядом с программой: её ставят и на
    /// другой диск. Ошибка: сколько места не хватает.
    fn install_folder(&self, items: &[Item]) -> Result<PathBuf, Option<String>> {
        let (Some(data), Some(beside)) = (self.folders.last(), self.folders.first()) else {
            return Err(Some("для моделей нет папки".to_owned()));
        };
        let need: u64 = items.iter().map(|item| item.offer().space_bytes()).sum();
        let first = items.first().map(|item| item.offer());
        // Начатое продолжается там же: часть места оно уже заняло.
        let started = [data, beside]
            .into_iter()
            .find(|folder| first.is_some_and(|offer| offer.is_started(folder)));
        if let Some(folder) = started {
            return Ok(folder.clone());
        }
        let mut most = 0;
        for folder in [data, beside] {
            // Если узнать не вышло, об ошибке скажет сама запись.
            let free = free_space(folder).unwrap_or(u64::MAX);
            if free >= need && can_write(folder) {
                return Ok(folder.clone());
            }
            most = most.max(free);
        }
        Err(Some(format!(
            "мало места на диске: нужно {} ГБ, свободно {} ГБ. Освободите место или установите \
             LDRUGT на другой диск, тогда модели лягут рядом с ней",
            gigabytes(need),
            gigabytes(most)
        )))
    }

    fn state(&self) -> MutexGuard<'_, (Download, CancelToken)> {
        self.download.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Папка `models` рядом с программой или выше неё (так запуск из папки проекта
/// и установленная программа находят модель одинаково), затем папка данных.
fn model_folders(data_dir: &Path) -> Vec<PathBuf> {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors()
        .skip(1)
        .chain([data_dir])
        .map(|folder| folder.join("models"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_model(folder: &Path, name: &str) {
        let directory = folder.join(name);
        fs::create_dir_all(&directory).expect("папка создаётся");
        let json = serde_json::json!({
            "name": name, "version": "1", "sourceLang": "en", "targetLang": "ru",
            "license": "", "source": "", "files": []
        });
        fs::write(directory.join("model.json"), json.to_string()).expect("файл пишется");
    }

    #[test]
    fn smart_model_is_used_when_present_unless_fast_is_preferred() {
        let dir = tempfile::tempdir().expect("временная папка");
        let models = Models::in_folders(vec![dir.path().to_path_buf()]);
        assert!(matches!(models.current(), Err(ModelError::NotFound(_))));
        add_model(dir.path(), FAST.name);
        assert_eq!(
            models.current().expect("модель есть").manifest.name,
            FAST.name
        );
        assert_eq!(models.best(), None);

        add_model(dir.path(), SMART.name);
        assert_eq!(
            models.current().expect("модель есть").manifest.name,
            SMART.name
        );
        let best = models.best().expect("есть лучшая модель");
        assert!(best.starts_with(SMART.name), "{best}");

        models.prefer_fast(true);
        assert_eq!(
            models.current().expect("модель есть").manifest.name,
            FAST.name
        );
        assert_eq!(models.best(), None);

        models.prefer_fast(false);
        models.remove(Item::Smart).expect("модель удаляется");
        assert_eq!(
            models.current().expect("модель есть").manifest.name,
            FAST.name
        );
    }

    #[test]
    fn only_one_download_runs_at_a_time() {
        let dir = tempfile::tempdir().expect("временная папка");
        let models = Models::in_folders(vec![dir.path().to_path_buf()]);
        add_model(dir.path(), FAST.name);
        assert!(models.begin_downloads(&[Item::Fast]).is_none(), "уже есть");
        let wanted = [Item::Fast, Item::Smart, Item::Booster];
        let (cancel, items) = models.begin_downloads(&wanted).expect("место свободно");
        assert_eq!(items, [Item::Smart, Item::Booster]);
        assert!(matches!(
            models.download_state(),
            Download::Running { item: Item::Smart, next, .. } if next == [Item::Booster]
        ));
        assert!(models.begin_downloads(&wanted).is_none());
        models.cancel_download();
        assert!(cancel.is_cancelled());
    }

    #[test]
    fn unfinished_download_stays_where_it_was() {
        let dir = tempfile::tempdir().expect("временная папка");
        let [beside, data] = ["программа", "данные"].map(|name| dir.path().join(name));
        let models = Models::in_folders(vec![beside.clone(), data.clone()]);
        assert_eq!(models.install_folder(&[Item::Fast]), Ok(data));
        let started = beside.join(format!("{}.part", FAST.name));
        fs::create_dir_all(started).expect("папка создаётся");
        assert_eq!(models.install_folder(&[Item::Fast]), Ok(beside));
    }

    #[test]
    fn missing_space_is_explained() {
        let dir = tempfile::tempdir().expect("временная папка");
        let models = Models::in_folders(vec![dir.path().to_path_buf()]);
        let many = vec![Item::Smart; 100_000];
        let reason = models.install_folder(&many).expect_err("места не хватит");
        assert!(reason.is_some_and(|reason| reason.contains("мало места")));
    }
}
