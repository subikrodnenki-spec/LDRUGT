use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ugt_catalog::Catalog;
use ugt_database::{Database, DatabaseError};
use ugt_game_scanner::{KnownEngines, Scanner};
use ugt_gamemaker_adapter::GameMakerAdapter;
use ugt_godot_adapter::GodotAdapter;
use ugt_plugin_bridge::{LiveTranslator, Server, port};
use ugt_renpy_adapter::RenpyAdapter;
use ugt_rpgmaker_adapter::RpgMakerAdapter;
use ugt_unity_adapter::UnityAdapter;
use ugt_unreal_adapter::UnrealAdapter;
use ugt_unreal3_adapter::Unreal3Adapter;
use ugt_update::Updates;

use crate::covers::Covers;
use crate::edits::Edits;
use crate::jobs::Jobs;
use crate::reports::Drafts;
use crate::setup::PREFER_FAST;
use crate::updates::Updater;

/// Другой адрес каталога: для проверок, чтобы не трогать настоящий.
pub const CATALOG_VARIABLE: &str = "UGT_CATALOG";
/// Другой адрес обновлений: тоже для проверок. Подпись при этом нужна настоящая.
const UPDATES_VARIABLE: &str = "UGT_UPDATES";

/// Проверка базы читает её с диска целиком. Пусть сначала откроется главная
/// страница с обложками.
const CHECK_DELAY: Duration = Duration::from_secs(10);

/// То, что приложение подготовило при запуске.
///
/// Сбой базы или журнала не закрывает приложение: причина сохраняется здесь
/// и показывается на главной странице.
pub struct AppState {
    pub data_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub logging: Result<(), String>,
    pub database: Result<Arc<Database>, String>,
    pub check: Arc<DatabaseCheck>,
    pub scanner: Arc<Scanner>,
    pub jobs: Arc<Jobs>,
    pub edits: Arc<Edits>,
    pub catalog: Catalog,
    pub covers: Covers,
    /// Картинки к жалобам, которые ещё не отправлены.
    pub drafts: Drafts,
    pub updater: Updater,
    /// Перевод во время игры для игр с модом.
    pub live: Result<Live, String>,
}

/// Проверка всего файла базы: одна за запуск, в фоне.
pub struct DatabaseCheck {
    path: PathBuf,
    damage: OnceLock<Option<String>>,
}

impl DatabaseCheck {
    const fn new(path: PathBuf) -> Self {
        Self {
            path,
            damage: OnceLock::new(),
        }
    }

    /// Что повреждено; `None`, если всё в порядке. Первый вызов сначала ждёт
    /// `delay`, остальные ждут его ответ.
    pub fn run(&self, delay: Duration) -> Option<String> {
        let check = || {
            std::thread::sleep(delay);
            match Database::check(&self.path) {
                Ok(()) => {
                    tracing::info!("база данных проверена, повреждений нет");
                    None
                }
                Err(error @ DatabaseError::Corrupted(_)) => {
                    tracing::error!(%error, "база данных повреждена");
                    Some(error.to_string())
                }
                Err(error) => {
                    tracing::warn!(%error, "база данных не проверена");
                    None
                }
            }
        };
        self.damage.get_or_init(check).clone()
    }

    pub fn run_later(&self) -> Option<String> {
        self.run(CHECK_DELAY)
    }
}

pub struct Live {
    pub translator: Arc<LiveTranslator>,
    /// Работает, пока открыто окно UGT.
    _server: Server,
}

impl Live {
    fn start(database: &Arc<Database>, jobs: &Arc<Jobs>) -> Result<Self, String> {
        let translator = Arc::new(LiveTranslator::new(
            Arc::clone(database) as _,
            Arc::clone(jobs) as _,
        ));
        let server = Server::start(port(), Arc::clone(&translator) as _).map_err(|error| {
            tracing::error!(%error, "сервер перевода не запустился");
            format!(
                "порт {} занят другой программой или вторым окном LDRUGT",
                port()
            )
        })?;
        Ok(Self {
            translator,
            _server: server,
        })
    }
}

impl AppState {
    /// Журнал включается первым, чтобы в него попали ошибки базы данных.
    pub fn start<E: Display>(
        data_dir: &Path,
        init_logging: impl FnOnce(&Path) -> Result<(), E>,
    ) -> Self {
        let logs_dir = data_dir.join("logs");
        let logging = init_logging(&logs_dir).map_err(|error| error.to_string());
        let path = data_dir.join("ugt.db");
        let database = Database::open(&path).map(Arc::new).map_err(|error| {
            tracing::error!(%error, "база данных не открылась");
            error.to_string()
        });
        let jobs = Arc::new(Jobs::new(data_dir));
        if let Ok(database) = &database {
            match database.flag(PREFER_FAST) {
                Ok(prefer) => jobs.models.prefer_fast(prefer),
                Err(error) => tracing::error!(%error, "настройка модели не прочитана"),
            }
        }
        let edits = database
            .as_ref()
            .map(|it| Edits::load(it))
            .unwrap_or_default();
        let live = match &database {
            Ok(database) => Live::start(database, &jobs),
            Err(_) => Err("база данных не открылась".to_owned()),
        };
        Self {
            data_dir: data_dir.to_path_buf(),
            logs_dir,
            logging,
            database,
            check: Arc::new(DatabaseCheck::new(path)),
            scanner: Arc::new(Scanner::new(vec![
                Box::new(RpgMakerAdapter),
                Box::new(RenpyAdapter),
                Box::new(UnrealAdapter),
                Box::new(GodotAdapter),
                Box::new(GameMakerAdapter),
                Box::new(UnityAdapter),
                Box::new(Unreal3Adapter),
                Box::new(KnownEngines),
            ])),
            jobs,
            edits: Arc::new(edits),
            catalog: std::env::var(CATALOG_VARIABLE)
                .map_or_else(|_| Catalog::default(), |address| Catalog::at(&address)),
            covers: Covers::new(&data_dir.join("covers")),
            drafts: Drafts::default(),
            updater: Updater::new(
                std::env::var(UPDATES_VARIABLE)
                    .map_or_else(|_| Updates::default(), |address| Updates::at(&address)),
            ),
            live,
        }
    }
}
