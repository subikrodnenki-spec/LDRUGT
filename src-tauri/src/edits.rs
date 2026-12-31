//! Правки из «Памяти» сами попадают в игру. Перевод в игре это файлы, поэтому
//! правка видна, только когда они поставлены заново: без новой работы модели, за
//! секунды. Запущенную игру менять нельзя, тогда правка ждёт, пока её закроют.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use ugt_core::{Game, GameId, GameRepository, LocalizationStore, StorageError};
use ugt_database::{Database, MemoryCounts, MemoryGame};

use crate::commands::{CommandError, JOB_EVENT, database, in_background};
use crate::jobs::{JobStatus, Task};
use crate::state::AppState;
use crate::statistics::Counter;
use ugt_localization_builder::Request;

const EVENT: &str = "edits";
const SETTING: &str = "games_with_edits";
/// Человек может исправлять несколько строк подряд: игра ставится после последней.
const DELAY: Duration = Duration::from_secs(3);
/// Очищенная игра сейчас запущена: через столько проверить ещё раз.
const CLEARING_PAUSE: Duration = Duration::from_secs(5);
const STEP: Duration = Duration::from_millis(500);
/// Сколько запуск игры ждёт правку, которая как раз ставится.
const LONGEST_WAIT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Stage {
    /// Скоро начнёт ставиться или уже ставится.
    Installing,
    /// Игра запущена.
    GameRunning,
    /// Файлы игры уже не те: что делать, написано на её странице.
    GameChanged,
    /// Переводы игры стёрты: одна правка поверх них вернула бы всё остальное
    /// на английский. Правка встанет вместе с новым переводом.
    Cleared,
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    game_id: GameId,
    stage: Stage,
    /// Когда строку исправили в последний раз.
    #[serde(skip)]
    edited: Instant,
}

/// Игры, в которые правки ещё не попали.
#[derive(Default)]
pub struct Edits(Mutex<Vec<Waiting>>);

impl Edits {
    /// Правки, которые не успели встать до закрытия программы.
    pub fn load(database: &Database) -> Self {
        let saved = database.text(SETTING).unwrap_or_else(|error| {
            tracing::error!(%error, "список игр с правками не прочитан");
            None
        });
        let edits = Self::default();
        for game in saved.iter().flat_map(|ids| ids.split(',')) {
            if let Some(game) = GameId::parse(game) {
                edits.add(game);
            }
        }
        edits
    }

    fn list(&self) -> MutexGuard<'_, Vec<Waiting>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, game_id: GameId) {
        let mut list = self.list();
        list.retain(|waiting| waiting.game_id != game_id);
        list.push(Waiting {
            game_id,
            stage: Stage::Installing,
            edited: Instant::now(),
        });
    }

    /// Все правки, сделанные до `moment`, уже в игре.
    pub fn installed(&self, game_id: GameId, moment: Instant) {
        self.list()
            .retain(|waiting| waiting.game_id != game_id || waiting.edited > moment);
    }

    /// Меняет состояние, если за это время строку не исправили ещё раз.
    fn mark(&self, game_id: GameId, moment: Instant, stage: &Stage) {
        for waiting in &mut *self.list() {
            if waiting.game_id == game_id && waiting.edited <= moment {
                waiting.stage = stage.clone();
            }
        }
    }

    /// Чья очередь. Остальные ждут, пока пользователь что-нибудь сделает.
    fn due(&self) -> Option<GameId> {
        let is_due = |waiting: &&Waiting| match waiting.stage {
            Stage::Installing => waiting.edited.elapsed() >= DELAY,
            Stage::GameRunning => true,
            Stage::GameChanged | Stage::Cleared | Stage::Failed { .. } => false,
        };
        let list = self.list();
        // Закрытия одной игры не должны ждать все остальные.
        let mut due: Vec<_> = list.iter().filter(is_due).collect();
        due.sort_by_key(|waiting| waiting.stage == Stage::GameRunning);
        due.first().map(|waiting| waiting.game_id)
    }

    fn is_installing(&self, game_id: GameId) -> bool {
        self.list()
            .iter()
            .any(|waiting| waiting.game_id == game_id && waiting.stage == Stage::Installing)
    }

    /// Запоминает список и сообщает о нём окну.
    pub fn publish(&self, app: &AppHandle, database: &Database) {
        let list = self.list().clone();
        let ids: Vec<_> = list.iter().map(|it| it.game_id.to_string()).collect();
        if let Err(error) = database.save_text(SETTING, &ids.join(",")) {
            tracing::error!(%error, "список игр с правками не сохранён");
        }
        if let Err(error) = app.emit(EVENT, list) {
            tracing::error!(%error, "окно не узнало о правках");
        }
    }
}

/// Ставит правки в игры, пока программа открыта.
pub fn begin(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        let Ok(database) = state.database.clone() else {
            return;
        };
        let mut is_unfinished = true;
        let mut asked = Instant::now();
        loop {
            if is_unfinished && asked <= Instant::now() {
                is_unfinished = finish_clearing(&state, &database).unwrap_or_else(|error| {
                    tracing::error!(%error, "очищенные игры не проверены");
                    false
                });
                asked = Instant::now() + CLEARING_PAUSE;
            }
            std::thread::sleep(STEP);
            if !state.jobs.is_running()
                && let Some(game) = state.edits.due()
            {
                let before = state.edits.list().clone();
                put(&app, &state, &database, game);
                let is_same = |old: &Waiting, new: &Waiting| {
                    (old.game_id, &old.stage) == (new.game_id, &new.stage)
                };
                let after = state.edits.list().clone();
                if before.len() != after.len()
                    || !before
                        .iter()
                        .zip(&after)
                        .all(|(old, new)| is_same(old, new))
                {
                    state.edits.publish(&app, &database);
                }
            }
        }
    });
}

/// Возвращает оригинал в игры, перевод которых очищен, а в файлах остался: тогда
/// это не вышло или очистку делала прошлая версия LDRUGT. Ответ: осталась ли
/// игра, с которой стоит попробовать позже.
fn finish_clearing(state: &AppState, database: &Database) -> Result<bool, StorageError> {
    let mut games = Vec::new();
    for game in database.list_games()? {
        if game.translated_at.is_some()
            && game.exe_path.is_file()
            && database.is_cleared(game.id)?
        {
            games.push(game);
        }
    }
    if games.is_empty() {
        return Ok(false);
    }
    let Some(_alone) = state.jobs.begin_restoring() else {
        return Ok(true);
    };
    let all = games.len();
    games.retain(|game| ugt_backup::ensure_not_running(&game.exe_path).is_ok());
    let is_unfinished = games.len() < all;
    take_out(state, database, games);
    Ok(is_unfinished)
}

/// Возвращает оригинал в игры. Ответ: названия тех, с которыми это не вышло.
fn take_out(state: &AppState, database: &Database, games: Vec<Game>) -> Vec<String> {
    let localizer = state.jobs.localizer(database, &state.scanner);
    let counter = Counter::new(state);
    let mut left = Vec::new();
    for game in games {
        match localizer.uninstall(game.id) {
            Ok(_) => {
                if let Some(counter) = &counter {
                    counter.clone().restored(&game);
                }
            }
            Err(error) => {
                tracing::error!(%error, game = game.title, "перевод остался в игре");
                left.push(game.title);
            }
        }
    }
    left
}

fn put(app: &AppHandle, state: &AppState, database: &Arc<Database>, id: GameId) {
    let moment = Instant::now();
    let Ok(game) = database.game(id) else {
        return state.edits.installed(id, moment);
    };
    // Вернули оригинал: правка встанет вместе со следующей русификацией.
    if game.translated_at.is_none() {
        return state.edits.installed(id, moment);
    }
    if ugt_backup::ensure_not_running(&game.exe_path).is_err() {
        return state.edits.mark(id, moment, &Stage::GameRunning);
    }
    match database.is_cleared(id) {
        Ok(false) => {}
        Ok(true) => return state.edits.mark(id, moment, &Stage::Cleared),
        Err(error) => {
            let reason = error.to_string();
            return state.edits.mark(id, moment, &Stage::Failed { reason });
        }
    }
    let localizer = state.jobs.localizer(database, &state.scanner);
    let stage = match localizer.check_update(id) {
        Ok(update) if update.updated || update.lost.is_some() => Some(Stage::GameChanged),
        Ok(_) => None,
        Err(error) => Some(Stage::Failed {
            reason: error.to_string(),
        }),
    };
    if let Some(stage) = stage {
        return state.edits.mark(id, moment, &stage);
    }
    // Пока игра проверялась, пользователь мог начать что-то сам.
    let Some(cancel) = state.jobs.begin(id, Task::Install) else {
        return;
    };
    let request = Request {
        game: id,
        // Мод в этой игре уже стоит, если он ей нужен.
        mod_accepted: true,
        best_model: None,
        known_only: true,
    };
    state
        .jobs
        .run(request, database, &state.scanner, &cancel, &|job| {
            if let Err(error) = app.emit(JOB_EVENT, job) {
                tracing::error!(%error, "окно не узнало о ходе установки правок");
            }
            match &job.status {
                JobStatus::Completed { .. } => state.edits.installed(id, moment),
                JobStatus::Cancelled => state.edits.mark(
                    id,
                    moment,
                    &Stage::Failed {
                        reason: "установку отменили".to_owned(),
                    },
                ),
                JobStatus::Failed { reason } => state.edits.mark(
                    id,
                    moment,
                    &Stage::Failed {
                        reason: reason.clone(),
                    },
                ),
                JobStatus::Running { .. } | JobStatus::Retranslated { .. } => {}
            }
        });
}

/// Игру запускают сразу после правки: сначала пусть правка встанет.
pub async fn finish(state: &AppState, id: GameId) -> Result<(), CommandError> {
    let edits = Arc::clone(&state.edits);
    let jobs = Arc::clone(&state.jobs);
    in_background(move || {
        let start = Instant::now();
        while edits.is_installing(id) && start.elapsed() < LONGEST_WAIT {
            // Перевод другой игры может идти долго.
            if jobs.last().is_some_and(|job| job.game_id != id) && jobs.is_running() {
                break;
            }
            std::thread::sleep(STEP / 5);
        }
    })
    .await
}

/// Что изменилось после правки в «Памяти».
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Edited {
    /// Игры с этой фразой.
    games: Vec<EditedGame>,
    waiting: Vec<Waiting>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditedGame {
    id: GameId,
    title: String,
    /// Перевод сейчас стоит в игре.
    translated: bool,
}

#[tauri::command]
pub async fn edit_memory(
    entry: String,
    text: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Edited, CommandError> {
    let database = database(&state)?;
    let edits = Arc::clone(&state.edits);
    in_background(move || {
        let mut games = Vec::new();
        for id in ugt_editor::edit_memory(&database, &entry, &text)? {
            let game = database.game(id)?;
            let translated = game.translated_at.is_some();
            if translated {
                edits.add(id);
            }
            games.push(EditedGame {
                id,
                title: game.title,
                translated,
            });
        }
        edits.publish(&app, &database);
        let waiting = edits.list().clone();
        Ok(Edited { games, waiting })
    })
    .await?
}

/// Пробует поставить правки ещё раз.
#[tauri::command]
pub async fn install_edits(
    id: GameId,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    let database = database(&state)?;
    let edits = Arc::clone(&state.edits);
    in_background(move || {
        edits.add(id);
        edits.publish(&app, &database);
    })
    .await
}

#[tauri::command]
pub fn get_waiting_edits(state: State<'_, AppState>) -> Vec<Waiting> {
    state.edits.list().clone()
}

/// Игры, переводы которых есть в памяти.
#[tauri::command]
pub async fn get_memory_games(state: State<'_, AppState>) -> Result<Vec<MemoryGame>, CommandError> {
    crate::commands::with_database(&state, |database| database.memory_games()).await
}

/// Сколько записей сотрёт очистка. `None`: по всем играм.
#[tauri::command]
pub async fn count_memory(
    game: Option<GameId>,
    state: State<'_, AppState>,
) -> Result<MemoryCounts, CommandError> {
    crate::commands::with_database(&state, move |database| database.count_memory(game)).await
}

/// Стирает переводы одной игры или всех и возвращает в сами игры оригинал: они
/// снова такие, как до первой русификации. Ответ: игры, из которых перевод
/// убрать не удалось. На их страницах предлагается перевести игру заново.
#[tauri::command]
pub async fn clear_memory(
    game: Option<GameId>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<String>, CommandError> {
    let database = database(&state)?;
    let edits = Arc::clone(&state.edits);
    // Пока переводы стираются, перевод игры начинаться не должен.
    let alone = state.jobs.begin_restoring().ok_or(CommandError::Busy)?;
    in_background(move || {
        let _alone = alone;
        let mut translated = match game {
            Some(id) => vec![database.game(id)?],
            None => database.list_games()?,
        };
        // Игру могли удалить с диска, тогда возвращать нечего.
        translated.retain(|game| game.translated_at.is_some() && game.exe_path.is_file());
        // Проверяются все сразу, чтобы не остановиться на половине.
        for game in &translated {
            if ugt_backup::ensure_not_running(&game.exe_path).is_err() {
                return Err(CommandError::GameIsRunning(game.title.clone()));
            }
        }
        database.clear_memory(game)?;
        edits
            .list()
            .retain(|waiting| game.is_some_and(|game| waiting.game_id != game));
        edits.publish(&app, &database);
        let state = app.state::<AppState>();
        Ok(take_out(&state, &database, translated))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_made_during_installation_is_not_lost() {
        let edits = Edits::default();
        let game = GameId::random();
        edits.add(game);
        assert!(edits.is_installing(game));
        assert_eq!(edits.due(), None, "человек может править дальше");
        let moment = Instant::now();
        std::thread::sleep(Duration::from_millis(5));
        edits.add(game);
        edits.installed(game, moment);
        assert_eq!(edits.list().len(), 1, "вторую правку ещё нужно поставить");
        edits.installed(game, Instant::now());
        assert!(edits.list().is_empty());
    }

    #[test]
    fn running_game_does_not_hold_the_others() {
        let edits = Edits::default();
        let (running, other) = (GameId::random(), GameId::random());
        edits.add(running);
        edits.mark(running, Instant::now(), &Stage::GameRunning);
        assert_eq!(edits.due(), Some(running), "вдруг её уже закрыли");
        edits.add(other);
        for waiting in &mut *edits.list() {
            waiting.edited -= DELAY;
        }
        assert_eq!(edits.due(), Some(other));
        let failed = Stage::Failed {
            reason: String::new(),
        };
        edits.mark(other, Instant::now(), &failed);
        assert_eq!(edits.due(), Some(running), "сбой сам не повторяется");
    }

    #[test]
    fn waiting_edits_survive_a_restart() {
        let database = Database::open_in_memory().expect("база создаётся");
        assert!(Edits::load(&database).list().is_empty());
        let game = GameId::random();
        database
            .save_text(SETTING, &game.to_string())
            .expect("настройка пишется");
        assert!(Edits::load(&database).is_installing(game));
    }
}
