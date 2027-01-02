//! Весь путь русификации: проверка игры, извлечение текста, перевод, сборка,
//! проверка собранного, копия, установка и возврат оригинала. Игры, где текст
//! не достать из файлов, переводятся через мод: см. [`plugin`].

mod changes;
mod patch;
mod plugin;
mod progress;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde::Serialize;
use thiserror::Error;
use ugt_backup::{BackupError, OriginalFiles};
use ugt_core::layout::Room;
use ugt_core::{
    BuiltFile, CancelToken, Cast, DiskFiles, Engine, Game, GameFiles, GameId, Installation, JobId,
    JobState, Language, LocalizationStore, LocalizeError, Origin, ReviewStatus, ScanReport,
    SourceString, StorageError, StringId, Support, TextAdapter, Translations, VersionId,
};
use ugt_game_scanner::{ScanError, Scanner};
use ugt_plugin_bridge::{PackageSource, PluginError};
use ugt_translation::{
    Checker, HISTORY, History, Issue, Line, TranslationError, TranslationProvider, Translator,
    Wish, find_characters, find_terms, fits,
};
use uuid::Uuid;

/// Место строк на экране. Известно не у всех игр.
type Rooms = HashMap<StringId, Room>;

pub use changes::Changes;
use patch::Patch;
pub use patch::{GameUpdate, Lost};
pub use plugin::PluginPlan;
pub use progress::{Progress, Summary};
use progress::{Restarts, Tracker};

#[derive(Debug, Error)]
pub enum BuildError {
    #[error("перевод отменён")]
    Cancelled,
    #[error("перевести игру нельзя: {0}")]
    Unsupported(String),
    #[error("сначала подтвердите, что в игру можно добавить мод")]
    ModNotAccepted,
    #[error("в игре нет установленного перевода")]
    NotInstalled,
    #[error("файлов игры нет на диске, возвращать нечего. Готовый перевод сохранён в LDRUGT")]
    NothingToRestore,
    #[error("в файлах игры не нашлось текста для перевода")]
    NoText,
    #[error("не нашлось ни одной переведённой строки")]
    NothingTranslated,
    #[error("{0}")]
    Model(String),
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error(transparent)]
    Localize(#[from] LocalizeError),
    #[error(transparent)]
    Translation(#[from] TranslationError),
    #[error(transparent)]
    Backup(#[from] BackupError),
    #[error(transparent)]
    Plugin(PluginError),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

impl From<PluginError> for BuildError {
    fn from(error: PluginError) -> Self {
        match error {
            PluginError::Cancelled => Self::Cancelled,
            other => Self::Plugin(other),
        }
    }
}

/// Быстрая модель обучена только на английском.
const NEEDS_SMART_MODEL: &str = "эта игра на японском, а с него переводит только умная модель. \
     Скачайте её на вкладке «Модели» и нажмите «Русифицировать» ещё раз";
const GAME_IS_GONE: &str = "её файлов нет на диске. Установите игру заново";

/// Столько новых строк бывает в обновлении игры, а не в пропущенных фразах.
const MANY_NEW_LINES: usize = 100;

fn is_mostly_japanese(strings: &[SourceString]) -> bool {
    let is_japanese = |string: &&SourceString| Language::of(&string.text) == Language::Japanese;
    strings.iter().filter(is_japanese).count() * 2 > strings.len()
}

/// Загружает модель перед переводом: до этого она память не занимает.
pub type LoadModel<'a> = dyn Fn() -> Result<Arc<dyn TranslationProvider>, String> + Sync + 'a;

pub struct Localizer<'a> {
    pub store: &'a dyn LocalizationStore,
    pub scanner: &'a Scanner,
    pub text_adapters: &'a [(Engine, Arc<dyn TextAdapter>)],
    /// Папка, где хранятся копии файлов игр.
    pub backups: &'a Path,
    /// Откуда брать моды.
    pub packages: &'a dyn PackageSource,
}

/// Что и на каких условиях русифицировать.
#[derive(Debug, Clone)]
pub struct Request {
    pub game: GameId,
    /// Пользователь подтвердил, что игра одиночная и в неё можно добавить мод.
    pub mod_accepted: bool,
    /// Лучшая модель из имеющихся: черновики остальных переводятся заново.
    /// `None`: годятся любые.
    pub best_model: Option<String>,
    /// Поставить только готовые переводы, модель не загружать. Так правки из
    /// редактора попадают в игру за секунды.
    pub known_only: bool,
}

/// Что получилось при возврате оригинала.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    /// Файлы, которые изменил кто-то другой: они оставлены как есть.
    pub left_alone: Vec<String>,
    /// Загрузчик модов оставлен: в игре есть и другие моды.
    pub kept_loader: bool,
}

/// Игра, готовая к переводу.
struct Subject {
    version: VersionId,
    report: ScanReport,
    installed: Option<Installation>,
}

impl Subject {
    fn has_mod(&self) -> bool {
        self.installed
            .as_ref()
            .is_some_and(|installed| plugin::is_plugin(&installed.backup))
    }
}

impl Localizer<'_> {
    /// Переводит игру и ставит перевод. Файлы игры меняются только на
    /// последнем шаге, поэтому отмена и любая ошибка до него безопасны.
    pub fn localize(
        &self,
        request: Request,
        load_model: &LoadModel<'_>,
        cancel: &CancelToken,
        report: &mut dyn FnMut(Progress),
    ) -> Result<Summary, BuildError> {
        let mut tracker = Tracker::new(cancel, report);
        tracker.enter(JobState::Scanning)?;
        let game = request.game;
        let subject = self.prepare(game)?;
        let adapter = match &subject.report.support {
            Support::None { reason } => return Err(BuildError::Unsupported(reason.clone())),
            Support::Plugin if !request.mod_accepted => return Err(BuildError::ModNotAccepted),
            Support::Plugin => None,
            Support::Files => Some(self.adapter(&subject.report)?),
        };
        ugt_backup::ensure_writable(&subject.report.install_path)?;

        let job = self.store.start_job(&subject.version)?;
        let result = match adapter {
            Some(adapter) => self.run(&request, &subject, adapter, &job, load_model, &mut tracker),
            None => self.run_plugin(&request, &subject, &job, load_model, &mut tracker),
        };
        let (state, reason) = match &result {
            Ok(_) => (JobState::Completed, None),
            Err(BuildError::Cancelled) => (JobState::Cancelled, None),
            Err(error) => (JobState::Failed, Some(error.to_string())),
        };
        if let Err(error) = self.store.update_job(&job, state, reason.as_deref()) {
            tracing::error!(%error, "итог задачи не сохранился");
        }
        result
    }

    /// Возвращает оригинальные файлы.
    pub fn uninstall(&self, id: GameId) -> Result<Restored, BuildError> {
        self.remove(id, false)
    }

    /// `renewing`: перевод сейчас же поставят снова.
    fn remove(&self, id: GameId, renewing: bool) -> Result<Restored, BuildError> {
        let installation = self
            .store
            .installation(id)?
            .ok_or(BuildError::NotInstalled)?;
        let game = self.store.game(id)?;
        self.restore(&game, &installation, renewing)
            .map_err(|error| {
                let update = self.update(&game, &installation);
                if update.is_ok_and(|update| update.lost == Some(Lost::Game)) {
                    tracing::warn!(%error, game = game.title, "игру удалили");
                    return BuildError::NothingToRestore;
                }
                error
            })
    }

    fn restore(
        &self,
        game: &Game,
        installation: &Installation,
        renewing: bool,
    ) -> Result<Restored, BuildError> {
        ugt_backup::ensure_not_running(&game.exe_path)?;
        let mut backup = installation.backup.clone();
        let kept_loader = plugin::is_plugin(&backup)
            && ugt_plugin_bridge::clean_up(&game.install_path, &mut backup, renewing)?.kept_loader;
        if !plugin::is_plugin(&backup) {
            self.remove_traces(game.engine, &game.install_path)?;
        }
        let restored = Restored {
            left_alone: ugt_backup::restore(&game.install_path, &backup)?.left_alone,
            kept_loader,
        };
        self.settle(game.engine, &game.install_path);
        self.store.finish_installation(installation)?;
        // Рядом с копией мода лежит то, что он сам создал во время игры.
        if restored.left_alone.is_empty() && !plugin::is_plugin(&backup) {
            ugt_backup::discard(&installation.backup, self.backups);
        }
        tracing::info!(game = game.title, ?restored, "оригинал возвращён");
        Ok(restored)
    }

    /// Весь текст, который видно в файлах игры. Файлы не меняются. Если текст
    /// появляется только во время игры, список пустой.
    pub fn read_strings(&self, id: GameId) -> Result<Vec<SourceString>, BuildError> {
        let game = self.store.game(id)?;
        let (_, report) = self.store.current_version(id)?;
        if let Support::None { reason } = &report.support {
            return Err(BuildError::Unsupported(reason.clone()));
        }
        let resources: Vec<_> = report
            .text_resources
            .iter()
            .filter(|resource| {
                report.support == Support::Plugin || resource.format.is_translatable()
            })
            .cloned()
            .collect();
        if resources.is_empty() {
            return Ok(Vec::new());
        }
        let root = &game.install_path;
        let adapter = self.adapter(&report)?;
        Ok(match self.store.installation(id)? {
            Some(installed) if !plugin::is_plugin(&installed.backup) => adapter.extract(
                &OriginalFiles {
                    root,
                    backup: &installed.backup,
                },
                &resources,
            )?,
            _ => adapter.extract(&DiskFiles { root }, &resources)?,
        })
    }

    fn prepare(&self, id: GameId) -> Result<Subject, BuildError> {
        let game = self.store.game(id)?;
        ugt_backup::ensure_not_running(&game.exe_path)?;
        let installed = self.store.installation(id)?;
        if let Some(installed) = &installed
            && patch::replaces_files(&installed.backup)
        {
            let update = self.update(&game, installed)?;
            if update.lost == Some(Lost::Game) {
                return Err(BuildError::Unsupported(GAME_IS_GONE.to_owned()));
            }
            if !update.updated && update.lost.is_none() {
                return Ok(Subject {
                    version: installed.version.clone(),
                    report: self.store.version_report(&installed.version)?,
                    installed: Some(installed.clone()),
                });
            }
            // Часть файлов новая, часть с прежним переводом: собирать на такой
            // смеси нельзя. Файлы, которые обновила сама игра, не трогаем.
            tracing::info!(
                game = game.title,
                "игра обновилась, перевод собирается заново"
            );
            self.uninstall(id)?;
            let report = self.scanner.scan(&game.exe_path)?;
            return Ok(Subject {
                version: self.store.save_version(id, &report)?,
                report,
                installed: None,
            });
        }
        // Игра могла обновиться с тех пор, как её добавили. Мод и перевод из
        // одних новых файлов оригинал не меняют, и проверка видит его и с ними.
        let report = self.scanner.scan(&game.exe_path)?;
        Ok(Subject {
            version: self.store.save_version(id, &report)?,
            report,
            installed,
        })
    }

    /// Убирает то, что игра сама создала из файлов перевода.
    fn remove_traces(&self, engine: Engine, root: &Path) -> Result<(), BuildError> {
        let adapter = self.text_adapters.iter().find(|(own, _)| *own == engine);
        for trace in adapter.map_or(&[][..], |(_, adapter)| adapter.traces()) {
            ugt_backup::remove_trace(root, trace)?;
        }
        Ok(())
    }

    fn settle(&self, engine: Engine, root: &Path) {
        if let Some((_, adapter)) = self.text_adapters.iter().find(|(own, _)| *own == engine) {
            adapter.settle(root);
        }
    }

    fn adapter(&self, report: &ScanReport) -> Result<&dyn TextAdapter, BuildError> {
        self.text_adapters
            .iter()
            .find(|(engine, _)| *engine == report.engine)
            .map(|(_, adapter)| &**adapter)
            .ok_or_else(|| {
                BuildError::Unsupported(
                    "для игр на этом движке перевод файлов ещё не сделан".to_owned(),
                )
            })
    }

    fn run(
        &self,
        request: &Request,
        subject: &Subject,
        adapter: &dyn TextAdapter,
        job: &JobId,
        load_model: &LoadModel<'_>,
        tracker: &mut Tracker<'_>,
    ) -> Result<Summary, BuildError> {
        let root = &subject.report.install_path;
        let disk = DiskFiles { root };
        let original;
        let has_mod = subject.has_mod();
        let files: &dyn GameFiles = match &subject.installed {
            Some(installed) if !has_mod => {
                original = OriginalFiles {
                    root,
                    backup: &installed.backup,
                };
                &original
            }
            _ => &disk,
        };
        // Таблицы Unity записать нельзя, поэтому и обещать их перевод нельзя.
        let resources: Vec<_> = subject
            .report
            .text_resources
            .iter()
            .filter(|resource| resource.format.is_translatable())
            .cloned()
            .collect();
        let resources = resources.as_slice();

        self.enter(tracker, job, JobState::Extracting)?;
        let strings = adapter.extract(files, resources)?;
        if strings.is_empty() {
            return Err(BuildError::NoText);
        }
        let rooms = adapter.rooms(files, resources)?;
        self.store.save_strings(&subject.version, &strings)?;
        let patch = self.compare(request.game, &subject.version, &strings)?;

        self.enter(tracker, job, JobState::Translating)?;
        let mut summary = Summary {
            total: strings.len(),
            changes: patch.changes,
            ..Summary::default()
        };
        let translations = self.translate(
            request,
            adapter,
            &subject.version,
            &strings,
            &rooms,
            &patch,
            load_model,
            tracker,
            &mut summary,
        )?;
        if translations.is_empty() {
            return Err(BuildError::NothingTranslated);
        }

        self.enter(tracker, job, JobState::Building)?;
        let built = adapter.build(files, resources, &translations)?;

        self.enter(tracker, job, JobState::Validating)?;
        adapter.validate(files, resources, &built)?;

        self.enter(tracker, job, JobState::BackingUp)?;
        ugt_backup::ensure_not_running(&subject.report.exe_path)?;
        if has_mod {
            self.uninstall(request.game)?;
        } else if let Some(installed) = &subject.installed {
            self.remove_traces(subject.report.engine, root)?;
            let restored = ugt_backup::restore(root, &installed.backup)?;
            self.settle(subject.report.engine, root);
            self.store.finish_installation(installed)?;
            if restored.left_alone.is_empty() {
                ugt_backup::discard(&installed.backup, self.backups);
            }
        }
        let checksums: HashMap<_, _> = resources
            .iter()
            .map(|resource| (resource.relative_path.as_str(), resource.sha256.as_str()))
            .collect();
        self.install(subject, job, &built, tracker, |path| {
            checksums.get(path).map(|sum| (*sum).to_owned())
        })?;
        summary.files = built.len();
        tracing::info!(game = subject.report.title, ?summary, "перевод установлен");
        Ok(summary)
    }

    /// Сохраняет копии и ставит файлы. Вызывается на шаге `BackingUp`.
    fn install(
        &self,
        subject: &Subject,
        job: &JobId,
        files: &[BuiltFile],
        tracker: &mut Tracker<'_>,
        original_sha256: impl Fn(&str) -> Option<String>,
    ) -> Result<(), BuildError> {
        let root = &subject.report.install_path;
        let backup = ugt_backup::create(&self.backup_directory(), root, files, original_sha256)?;

        self.enter(tracker, job, JobState::Installing)?;
        let installation = self
            .store
            .save_installation(&subject.version, job, &backup)?;
        if let Err(error) = ugt_backup::install(root, files, &backup) {
            // Файлы уже возвращены, если это было возможно. Если нет, запись об
            // установке остаётся, и вернуть их можно будет позже.
            if ugt_backup::restore(root, &backup).is_ok() {
                self.store.finish_installation(&installation)?;
                ugt_backup::discard(&backup, self.backups);
            }
            return Err(error.into());
        }
        self.settle(subject.report.engine, root);
        Ok(())
    }

    /// Берёт готовые переводы из памяти, остальное переводит моделью.
    #[allow(clippy::too_many_arguments)]
    fn translate(
        &self,
        request: &Request,
        adapter: &dyn TextAdapter,
        version: &VersionId,
        strings: &[SourceString],
        rooms: &Rooms,
        patch: &Patch,
        load_model: &LoadModel<'_>,
        tracker: &mut Tracker<'_>,
        summary: &mut Summary,
    ) -> Result<Translations, BuildError> {
        let game = request.game;
        let best = request.best_model.as_deref();
        let rules = self.store.rules(game)?;
        let cast = self.store.cast(game)?;
        let checker = Checker {
            cast: &cast,
            rules: &rules,
        };
        let mut translations = Translations::new();
        let mut remembered = Vec::new();
        let recalled = checker.recall(
            self.store,
            game,
            strings,
            &|string| adapter.speaker(string),
            best,
        )?;
        // Прежний перевод мог не поместиться на своё место. Модель всё равно
        // понадобится новым строкам, заодно она сделает короче и его.
        let will_translate = !request.known_only && recalled.iter().any(Option::is_none);
        let mut long = HashSet::new();
        for (string, known) in strings.iter().zip(recalled) {
            if let Some(mut known) = known {
                let is_draft =
                    known.origin == Origin::Model && known.status != ReviewStatus::Reviewed;
                let is_long = (rooms.get(&string.id)).is_some_and(|room| !fits(&known.text, *room));
                if is_draft && is_long {
                    let describe = || Issue::Length.describe().to_owned();
                    known.issue.get_or_insert_with(describe);
                }
                if is_draft && is_long && will_translate {
                    long.insert(&string.id);
                } else {
                    summary.with_issues += usize::from(known.issue.is_some());
                    summary.recalled(known.origin);
                }
                translations.insert(string.id.clone(), known.text.clone());
                remembered.push((string, known));
            }
        }
        self.store.save_translations(game, version, &remembered)?;
        tracker.advance(remembered.len() - long.len(), strings.len())?;
        if remembered.len() == strings.len() || request.known_only {
            summary.left = strings.len() - remembered.len();
            return Ok(translations);
        }

        let mut restarts = Restarts::new(translations.len());
        let left = summary.left;
        loop {
            let model = load_model().map_err(BuildError::Model)?;
            tracker.check()?;
            if model.lines().is_none() && is_mostly_japanese(strings) {
                return Err(BuildError::Model(NEEDS_SMART_MODEL.to_owned()));
            }
            let result = self.translate_new(
                request,
                adapter,
                version,
                strings,
                rooms,
                &long,
                patch,
                &*model,
                tracker,
                summary,
                &mut translations,
            );
            match result {
                Err(BuildError::Translation(error))
                    if !model.is_working() && restarts.is_allowed(translations.len()) =>
                {
                    // Готовые строки сохранены, поэтому работа продолжится с них.
                    // Оставшиеся на английском модель спросят снова.
                    summary.left = left;
                    tracing::warn!(%error, ready = translations.len(), "запускаю модель заново");
                }
                result => return result.map(|()| translations),
            }
        }
    }

    /// Переводит моделью строки, которых ещё нет среди готовых.
    #[allow(clippy::too_many_arguments)]
    fn translate_new(
        &self,
        request: &Request,
        adapter: &dyn TextAdapter,
        version: &VersionId,
        strings: &[SourceString],
        rooms: &Rooms,
        long: &HashSet<&StringId>,
        patch: &Patch,
        model: &dyn TranslationProvider,
        tracker: &mut Tracker<'_>,
        summary: &mut Summary,
        translations: &mut Translations,
    ) -> Result<(), BuildError> {
        let game = request.game;
        let best = request.best_model.as_deref();
        let ready = translations.clone();
        let lines: Vec<_> = strings
            .iter()
            .map(|string| Line {
                text: &string.text,
                scene: adapter.scene(string),
                speaker: adapter.speaker(string),
                known: (ready.get(&string.id))
                    .filter(|_| !long.contains(&string.id))
                    .map(String::as_str),
                rejected: None,
                room: rooms.get(&string.id).copied(),
            })
            .collect();
        let title = self.store.game(game)?.title;
        let cast = self.cast(game, &title, &lines, model)?;
        // Читается после поиска слов мира игры: они тоже входят в словарь.
        let rules = self.store.rules(game)?;
        let mut history = History::default();
        for (source, translation) in self.store.known_translations(game, best, HISTORY)? {
            history.add(&source, &translation);
        }
        let mut translator = Translator::new(model)
            .in_game(&title, history)
            .with_cast(cast)
            .with_rules(rules);
        let mut failure = None;
        translator.translate_all(&lines, &mut |batch| {
            let mut results = Vec::with_capacity(batch.len());
            let count = batch.len();
            for (index, translated) in batch {
                let string = &strings[index];
                let was_edited = patch.edited.get(&string.id);
                let is_same = translated.text == string.text;
                if is_same && translated.issue.is_some() {
                    summary.left += 1;
                } else {
                    summary.count(translated.issue.is_some() || was_edited.is_some());
                }
                if !is_same {
                    translations.insert(string.id.clone(), translated.text.clone());
                    // Непереведённое в память не попадает: в следующий раз будет
                    // ещё одна попытка.
                    let mut draft = translated.into_draft(model.version());
                    if let Some(edit) = was_edited {
                        draft.issue = Some(patch::describe_edit(edit));
                    }
                    results.push((string, draft));
                }
            }
            let saved = if results.is_empty() {
                Ok(())
            } else {
                self.store.save_translations(game, version, &results)
            };
            let next = saved.map_err(BuildError::from).and_then(|()| {
                if count == 0 {
                    tracker.check()
                } else {
                    tracker.advance(count, strings.len())
                }
            });
            match next {
                Ok(()) if tracker.is_enough() => Wish::Finish,
                Ok(()) => Wish::Continue,
                Err(error) => {
                    failure = Some(error);
                    Wish::Cancel
                }
            }
        })?;
        failure.map_or(Ok(()), Err)
    }

    /// Кто есть в игре и какие слова в ней свои. Ищется заново, когда новых строк много: у обновлённой
    /// игры могли появиться и новые персонажи.
    fn cast(
        &self,
        game: GameId,
        title: &str,
        lines: &[Line<'_>],
        model: &dyn TranslationProvider,
    ) -> Result<Cast, BuildError> {
        let known = self.store.cast(game)?;
        let new = lines.iter().filter(|line| line.known.is_none()).count();
        let Some(provider) = model.lines() else {
            return Ok(known);
        };
        if new < MANY_NEW_LINES && !known.characters.is_empty() {
            return Ok(known);
        }
        let stop = AtomicBool::new(false);
        let characters = find_characters(lines, Some(provider), &stop);
        tracing::info!(count = characters.len(), "персонажи определены");
        self.store.save_characters(game, &characters)?;
        let terms = find_terms(lines, &characters, title, provider, &stop);
        tracing::info!(count = terms.len(), "слова мира игры определены");
        self.store.save_found_terms(game, &terms)?;
        Ok(self.store.cast(game)?)
    }

    fn enter(
        &self,
        tracker: &mut Tracker<'_>,
        job: &JobId,
        state: JobState,
    ) -> Result<(), BuildError> {
        tracker.enter(state)?;
        Ok(self.store.update_job(job, state, None)?)
    }

    fn backup_directory(&self) -> PathBuf {
        self.backups.join(Uuid::new_v4().to_string())
    }
}
