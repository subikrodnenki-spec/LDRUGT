//! Русификация в отдельном потоке. Одновременно идёт только одна: модель и так
//! занимает половину процессора.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use ugt_core::{CancelToken, Engine, GameId, JobState, LocalizationStore, TextAdapter};
use ugt_database::Database;
use ugt_editor::{Editor, EditorError, Retranslated};
use ugt_game_scanner::Scanner;
use ugt_gamemaker_adapter::GameMakerAdapter;
use ugt_godot_adapter::GodotAdapter;
use ugt_localization_builder::{BuildError, Localizer, Progress, Request, Summary};
use ugt_model_runtime::{ModelSlot, Pace};
use ugt_plugin_bridge::{LoadProvider, OfficialReleases};
use ugt_renpy_adapter::RenpyAdapter;
use ugt_rpgmaker_adapter::RpgMakerAdapter;
use ugt_translation::TranslationProvider;
use ugt_unity_adapter::UnityAdapter;
use ugt_unreal_adapter::UnrealAdapter;
use ugt_unreal3_adapter::Unreal3Adapter;

use crate::models::Models;

/// Что делает задача.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Task {
    /// Русификация или установка правок.
    Install,
    /// Повторный перевод выбранных строк. Файлы игры не меняются.
    Retranslate,
}

/// Чем занята или чем закончилась последняя задача.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub game_id: GameId,
    pub task: Task,
    pub status: JobStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobStatus {
    Running { progress: Option<Progress> },
    Completed { summary: Summary },
    Retranslated { result: Retranslated },
    Cancelled,
    Failed { reason: String },
}

pub struct Jobs {
    text_adapters: Vec<(Engine, Arc<dyn TextAdapter>)>,
    backups: PathBuf,
    packages: OfficialReleases,
    pub models: Models,
    slot: ModelSlot,
    current: Mutex<Option<Current>>,
    /// Возвращается оригинал. Меняется, только пока закрыто `current`.
    restoring: AtomicBool,
}

/// Пока это есть, новая задача не начнётся: файлы игры уже меняются.
pub struct Restoring(Arc<Jobs>);

impl Drop for Restoring {
    fn drop(&mut self) {
        self.0.restoring.store(false, Ordering::Relaxed);
    }
}

struct Current {
    job: Job,
    cancel: CancelToken,
}

impl Jobs {
    pub fn new(data_dir: &Path) -> Self {
        let adapter: Arc<dyn TextAdapter> = Arc::new(RpgMakerAdapter);
        Self {
            text_adapters: vec![
                (Engine::RpgMakerMv, Arc::clone(&adapter)),
                (Engine::RpgMakerMz, Arc::clone(&adapter)),
                (Engine::RpgMakerVxAce, Arc::clone(&adapter)),
                (Engine::RpgMakerVx, Arc::clone(&adapter)),
                (Engine::RpgMakerXp, Arc::clone(&adapter)),
                (Engine::RpgMaker2000, adapter),
                (Engine::Unreal, Arc::new(UnrealAdapter)),
                (Engine::Unreal3, Arc::new(Unreal3Adapter)),
                (Engine::GameMaker, Arc::new(GameMakerAdapter)),
                (Engine::Godot, Arc::new(GodotAdapter)),
                (Engine::RenPy, Arc::new(RenpyAdapter)),
                (Engine::Unity, Arc::new(UnityAdapter)),
            ],
            backups: data_dir.join("backups"),
            packages: OfficialReleases {
                cache: data_dir.join("mods"),
            },
            models: Models::new(data_dir),
            slot: ModelSlot::default(),
            current: Mutex::default(),
            restoring: AtomicBool::new(false),
        }
    }

    pub fn last(&self) -> Option<Job> {
        self.current().as_ref().map(|current| current.job.clone())
    }

    pub fn is_running(&self) -> bool {
        self.current()
            .as_ref()
            .is_some_and(|current| matches!(current.job.status, JobStatus::Running { .. }))
    }

    /// Кто читает текст игр на этом движке.
    pub fn adapter(&self, engine: Engine) -> Option<Arc<dyn TextAdapter>> {
        self.text_adapters
            .iter()
            .find(|(known, _)| *known == engine)
            .map(|(_, adapter)| Arc::clone(adapter))
    }

    /// Занимает место для новой задачи. `None`, если идёт другая.
    pub fn begin(&self, game_id: GameId, task: Task) -> Option<CancelToken> {
        let mut current = self.current();
        if let Some(Current { job, .. }) = &*current
            && matches!(job.status, JobStatus::Running { .. })
        {
            return None;
        }
        if self.restoring.load(Ordering::Relaxed) {
            return None;
        }
        let cancel = CancelToken::default();
        *current = Some(Current {
            job: Job {
                game_id,
                task,
                status: JobStatus::Running { progress: None },
            },
            cancel: cancel.clone(),
        });
        Some(cancel)
    }

    /// Занимает место для возврата оригинала. `None`, если идёт задача или
    /// другой возврат.
    pub fn begin_restoring(self: &Arc<Self>) -> Option<Restoring> {
        let current = self.current();
        let is_running = (current.as_ref())
            .is_some_and(|current| matches!(current.job.status, JobStatus::Running { .. }));
        let is_free = !is_running && !self.restoring.swap(true, Ordering::Relaxed);
        is_free.then(|| Restoring(Arc::clone(self)))
    }

    pub fn cancel(&self) {
        if let Some(current) = &*self.current() {
            current.cancel.cancel();
        }
    }

    /// Просит поставить то, что уже переведено, не дожидаясь остального.
    pub fn finish_early(&self) {
        if let Some(current) = &*self.current() {
            current.cancel.finish_early();
        }
    }

    /// Выполняет русификацию до конца. `notify` получает каждое изменение.
    pub fn run(
        &self,
        request: Request,
        database: &Database,
        scanner: &Scanner,
        cancel: &CancelToken,
        notify: &dyn Fn(&Job),
    ) {
        let game_id = request.game;
        let update = |status| self.update(game_id, Task::Install, status, notify);
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.localizer(database, scanner).localize(
                request,
                &|| self.load_for(Pace::Bulk),
                cancel,
                &mut |progress| {
                    update(JobStatus::Running {
                        progress: Some(progress),
                    });
                },
            )
        }));
        self.slot.unload();
        update(match result {
            Err(_) => broken(),
            Ok(Ok(summary)) => JobStatus::Completed { summary },
            Ok(Err(BuildError::Cancelled)) => JobStatus::Cancelled,
            Ok(Err(error)) => {
                tracing::error!(?error, "русификация не удалась");
                JobStatus::Failed {
                    reason: error.to_string(),
                }
            }
        });
    }

    /// Переводит выбранные строки заново.
    pub fn retranslate(
        &self,
        game_id: GameId,
        strings: &[String],
        database: &Database,
        cancel: &CancelToken,
        notify: &dyn Fn(&Job),
    ) {
        let update = |status| self.update(game_id, Task::Retranslate, status, notify);
        let work = || {
            let game = database.game(game_id)?;
            let adapter = self.adapter(game.engine);
            Editor {
                database,
                game: game_id,
                adapter: adapter.as_deref(),
            }
            .retranslate(
                strings,
                &|| self.load_for(Pace::Bulk),
                cancel,
                &mut |done, total| {
                    update(JobStatus::Running {
                        progress: Some(Progress {
                            state: JobState::Translating,
                            done,
                            total,
                            seconds_left: None,
                        }),
                    });
                },
            )
        };
        let result = catch_unwind(AssertUnwindSafe(work));
        self.slot.unload();
        update(match result {
            Err(_) => broken(),
            Ok(Ok(result)) => JobStatus::Retranslated { result },
            Ok(Err(EditorError::Cancelled)) => JobStatus::Cancelled,
            Ok(Err(error)) => {
                tracing::error!(?error, "повторный перевод не удался");
                JobStatus::Failed {
                    reason: error.to_string(),
                }
            }
        });
    }

    fn update(&self, game_id: GameId, task: Task, status: JobStatus, notify: &dyn Fn(&Job)) {
        let job = Job {
            game_id,
            task,
            status,
        };
        if let Some(current) = &mut *self.current() {
            current.job = job.clone();
        }
        notify(&job);
    }

    fn load_for(&self, pace: Pace) -> Result<Arc<dyn TranslationProvider>, String> {
        self.models
            .current()
            .and_then(|package| {
                let booster = self.models.booster();
                self.slot.get(&package, booster.as_ref(), pace)
            })
            .map_err(|error| error.to_string())
    }

    pub fn localizer<'a>(&'a self, database: &'a Database, scanner: &'a Scanner) -> Localizer<'a> {
        Localizer {
            store: database,
            scanner,
            text_adapters: &self.text_adapters,
            backups: &self.backups,
            packages: &self.packages,
        }
    }

    fn current(&self) -> MutexGuard<'_, Option<Current>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Ошибка в самой программе. Без этого задача считалась бы вечно идущей, и до
/// перезапуска нельзя было бы перевести ни одну игру.
fn broken() -> JobStatus {
    tracing::error!("задача прервалась из-за ошибки в программе");
    JobStatus::Failed {
        reason: "внутренняя ошибка LDRUGT. Попробуйте ещё раз, готовые строки сохранены".to_owned(),
    }
}

/// Перевод файлов и перевод во время игры пользуются одной и той же моделью.
impl LoadProvider for Jobs {
    fn load(&self) -> Result<Arc<dyn TranslationProvider>, String> {
        self.load_for(Pace::Live)
    }

    fn unload(&self) {
        if !self.is_running() {
            self.slot.unload();
        }
    }

    fn best(&self) -> Option<String> {
        self.models.best()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_job_runs_at_a_time_and_next_can_start_after_it() {
        let dir = tempfile::tempdir().expect("временная папка");
        let jobs = Jobs::new(dir.path());
        let game = GameId::random();
        let cancel = jobs.begin(game, Task::Install).expect("место свободно");
        assert!(jobs.is_running());
        assert!(jobs.begin(GameId::random(), Task::Retranslate).is_none());
        jobs.cancel();
        assert!(cancel.is_cancelled());

        // Игры с таким номером нет, поэтому задача заканчивается ошибкой.
        let database = Database::open_in_memory().expect("база создаётся");
        let seen = Mutex::new(Vec::new());
        jobs.run(
            Request {
                game,
                mod_accepted: false,
                best_model: None,
                known_only: false,
            },
            &database,
            &Scanner::new(vec![]),
            &CancelToken::default(),
            &|job| seen.lock().expect("никто не паниковал").push(job.clone()),
        );
        assert!(!jobs.is_running());
        let last = jobs.last().expect("итог сохранён");
        assert!(matches!(last.status, JobStatus::Failed { .. }), "{last:?}");
        assert_eq!(seen.lock().expect("никто не паниковал").last(), Some(&last));
        let cancel = jobs.begin(game, Task::Retranslate).expect("место свободно");
        jobs.retranslate(game, &[], &database, &cancel, &|_| {});
        let last = jobs.last().expect("итог сохранён");
        assert_eq!(last.task, Task::Retranslate);
        assert!(matches!(last.status, JobStatus::Failed { .. }), "{last:?}");
    }

    #[test]
    fn game_is_not_translated_while_the_original_returns() {
        let dir = tempfile::tempdir().expect("временная папка");
        let jobs = Arc::new(Jobs::new(dir.path()));
        let game = GameId::random();
        let restoring = jobs.begin_restoring().expect("место свободно");
        assert!(jobs.begin(game, Task::Install).is_none());
        assert!(jobs.begin_restoring().is_none());
        drop(restoring);
        assert!(jobs.begin(game, Task::Install).is_some());
        assert!(jobs.begin_restoring().is_none());
    }

    #[test]
    fn error_in_the_program_does_not_block_other_games() {
        let dir = tempfile::tempdir().expect("временная папка");
        let jobs = Jobs::new(dir.path());
        let game = GameId::random();
        let cancel = jobs.begin(game, Task::Install).expect("место свободно");
        let database = Database::open_in_memory().expect("база создаётся");
        let request = Request {
            game,
            mod_accepted: false,
            best_model: None,
            known_only: false,
        };
        jobs.run(request, &database, &Scanner::new(vec![]), &cancel, &|job| {
            assert!(!matches!(job.status, JobStatus::Running { .. }), "сбой");
        });
        let last = jobs.last().expect("итог сохранён");
        let JobStatus::Failed { reason } = last.status else {
            panic!("{last:?}")
        };
        assert!(reason.contains("внутренняя ошибка"), "{reason}");
        assert!(jobs.begin(game, Task::Install).is_some());
    }

    #[test]
    fn job_status_has_the_shape_the_interface_expects() {
        let job = Job {
            game_id: GameId::random(),
            task: Task::Retranslate,
            status: JobStatus::Failed {
                reason: "причина".to_owned(),
            },
        };
        let json = serde_json::to_value(&job).expect("задача сериализуется");
        assert_eq!(json["task"], "retranslate");
        assert_eq!(json["status"]["kind"], "failed");
        assert_eq!(json["status"]["reason"], "причина");
        assert_eq!(json["gameId"], job.game_id.to_string());
    }
}
