//! Счётчик для разработчика: сколько людей в программе и что они переводят.
//!
//! Уходит случайный номер этой установки, версия программы и что сделали с игрой.
//! Название есть только у игр из Steam. Имени, путей и текста игр здесь нет, а
//! событие сервер записывает отдельно от номера. Видит всё это только хозяин
//! каталога. Нет интернета: ничего не случится, счётчик не главный.

use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Manager, State};
use ugt_catalog::{Catalog, CatalogError, Deed, Event, Feed, Period, Statistics, Step};
use ugt_core::{Game, GameId, LocalizationStore, StorageError};
use ugt_database::Database;
use ugt_localization_builder::Summary;
use uuid::Uuid;

use crate::commands::CommandError;
use crate::reports::with_key;
use crate::state::AppState;

const PERSON: &str = "statistics_person";
/// Так часто программа сообщает, что она открыта: см. `stats_now`.
const PAUSE: Duration = Duration::from_secs(120);
/// На сервере ещё нет статистики: спрашивать каждые две минуты незачем.
const LONG_PAUSE: Duration = Duration::from_secs(3600);
/// Сколько раз отправляется событие, если сервер не отвечает.
const ATTEMPTS: u32 = 3;
const LONGEST_TITLE: usize = 200;

/// Куда сообщать. `None`, если это не настоящая программа, а проверка.
#[derive(Clone)]
pub struct Counter {
    catalog: Catalog,
    database: Arc<Database>,
}

impl Counter {
    pub fn new(state: &AppState) -> Option<Self> {
        let is_test =
            cfg!(debug_assertions) || std::env::var_os(crate::DATA_DIR_VARIABLE).is_some();
        if is_test && std::env::var_os(crate::state::CATALOG_VARIABLE).is_none() {
            return None;
        }
        Some(Self {
            catalog: state.catalog.clone(),
            database: Arc::clone(state.database.as_ref().ok()?),
        })
    }

    /// Русификация закончилась. `before`: игра, какой она была до неё.
    pub fn installed(self, before: &Game, summary: &Summary) {
        let ready = summary.total - summary.left.min(summary.total);
        let deed = if self.is_counted(before) {
            Deed::Updated
        } else if summary.from_shared * 2 > ready {
            Deed::Taken
        } else {
            Deed::Translated
        };
        self.tell(event(before, deed, ready));
    }

    pub fn restored(self, game: &Game) {
        self.tell(event(game, Deed::Restored, 0));
    }

    /// Каждая игра считается переведённой один раз, даже если её возвращали к
    /// оригиналу. Игры, переведённые до появления счётчика, уже не новые.
    fn is_counted(&self, game: &Game) -> bool {
        let name = format!("statistics_game_{}", game.id);
        let counted = self.database.flag(&name).unwrap_or(false);
        if let Err(error) = self.database.save_flag(&name, true) {
            tracing::warn!(%error, "игра для счётчика не отмечена");
        }
        counted || game.translated_at.is_some()
    }

    fn tell(self, event: Event) {
        std::thread::spawn(move || {
            for attempt in 1..=ATTEMPTS {
                let sent = person(&self.database).map(|person| self.catalog.tell(&person, &event));
                if !matches!(sent, Ok(Err(CatalogError::Offline))) {
                    return;
                }
                std::thread::sleep(PAUSE * attempt);
            }
        });
    }
}

fn event(game: &Game, deed: Deed, lines: usize) -> Event {
    let title: String = game.title.trim().chars().take(LONGEST_TITLE).collect();
    Event {
        deed,
        engine: game.engine,
        steam: ugt_steam::app_id(&game.install_path)
            .filter(|_| !title.is_empty())
            .map(|id| (id, title)),
        lines,
    }
}

/// Случайный номер установки. С тайным ключом автора он не связан.
fn person(database: &Database) -> Result<String, StorageError> {
    if let Some(known) = database.text(PERSON)? {
        return Ok(known);
    }
    let person = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    database.save_text(PERSON, &person)?;
    Ok(person)
}

/// Сообщает, что программа открыта, пока её не закроют.
pub fn begin(app: &AppHandle) {
    let Some(counter) = app
        .try_state::<AppState>()
        .and_then(|state| Counter::new(&state))
    else {
        return;
    };
    std::thread::spawn(move || {
        loop {
            let answer = person(&counter.database)
                .map(|person| counter.catalog.ping(&person, env!("CARGO_PKG_VERSION")));
            std::thread::sleep(match answer {
                Ok(Err(CatalogError::NotSetUp | CatalogError::TooOften)) => LONG_PAUSE,
                _ => PAUSE,
            });
        }
    });
}

/// Игра до того, как с ней что-то сделали, и счётчик, которому это интересно.
pub fn watch(state: &AppState, id: GameId) -> Option<(Counter, Game)> {
    let counter = Counter::new(state)?;
    let game = counter.database.game(id).ok()?;
    Some((counter, game))
}

#[tauri::command]
pub async fn get_statistics(
    period: Period,
    step: Step,
    zone: String,
    state: State<'_, AppState>,
) -> Result<Statistics, CommandError> {
    with_key(&state, move |catalog, key| {
        Ok(catalog.statistics(key, &period, step, &zone)?)
    })
    .await
}

#[tauri::command]
pub async fn get_statistics_feed(
    period: Period,
    group: Option<String>,
    offset: usize,
    state: State<'_, AppState>,
) -> Result<Feed, CommandError> {
    with_key(&state, move |catalog, key| {
        Ok(catalog.feed(key, &period, group.as_deref(), offset)?)
    })
    .await
}

#[cfg(test)]
mod tests {
    use ugt_core::{Engine, GameRepository};

    use super::*;

    fn game(path: &std::path::Path, title: &str) -> Game {
        Game {
            id: GameId::random(),
            title: title.to_owned(),
            install_path: path.to_path_buf(),
            exe_path: path.join("game.exe"),
            engine: Engine::Unity,
            created_at: String::new(),
            translated_at: None,
        }
    }

    #[test]
    fn folder_name_is_never_sent() {
        let dir = tempfile::tempdir().expect("временная папка");
        let own = event(&game(&dir.path().join("Ivan"), "Ivan"), Deed::Translated, 3);
        assert_eq!(own.steam, None);

        let library = dir.path().join("steamapps");
        let path = library.join("common/Portal");
        std::fs::create_dir_all(&path).expect("папка создаётся");
        std::fs::write(
            library.join("appmanifest_400.acf"),
            "\"AppState\"\n{\n\"appid\" \"400\"\n\"installdir\" \"Portal\"\n}",
        )
        .expect("файл пишется");
        let steam = event(&game(&path, "Portal"), Deed::Translated, 3);
        assert_eq!(steam.steam, Some((400, "Portal".to_owned())));
    }

    #[test]
    fn game_is_counted_once_and_the_number_does_not_change() {
        let database = Arc::new(Database::open_in_memory().expect("база создаётся"));
        assert!(database.list_games().expect("список есть").is_empty());
        let counter = Counter {
            catalog: Catalog::at("http://127.0.0.1:9"),
            database: Arc::clone(&database),
        };
        let mut game = game(std::path::Path::new("C:/Игра"), "Игра");
        assert!(!counter.is_counted(&game));
        assert!(counter.is_counted(&game));
        game.id = GameId::random();
        game.translated_at = Some("2026-12-01".to_owned());
        assert!(counter.is_counted(&game));

        let number = person(&database).expect("номер есть");
        assert_eq!(number.len(), 64);
        assert_eq!(person(&database).expect("номер есть"), number);
        assert_ne!(
            Some(number),
            crate::sharing::known_key(&database).expect("ключ читается")
        );
    }
}
