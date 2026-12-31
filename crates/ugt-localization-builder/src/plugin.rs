//! Перевод через мод. Строки, которые UGT нашёл в файлах игры, переводятся
//! заранее и достаются моду готовыми. Остальные он присылает во время игры.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use ugt_core::{
    Backup, DiskFiles, Installation, JobId, JobState, ScanReport, ScriptingBackend, Support,
};
use ugt_plugin_bridge::{
    Libraries, Package, PluginError, TextAddon, Workspace, assemble, ready_file, required,
};
use ugt_translation::Checker;

use crate::patch::Patch;
use crate::progress::{Summary, Tracker};
use crate::{BuildError, LoadModel, Localizer, Request, Subject};

/// Что произойдёт при установке. Показывается пользователю до неё.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginPlan {
    pub packages: Vec<Package>,
    /// Ещё нужны файлы с сайта `BepInEx` для версии Unity, на которой сделана
    /// игра.
    pub unity_libraries: bool,
    /// Что будет делать дополнение UGT, которое ставится вместе с модом.
    pub text_addon: Option<TextAddon>,
}

impl PluginPlan {
    pub fn new(report: &ScanReport) -> Result<Self, BuildError> {
        if report.support != Support::Plugin {
            return Err(BuildError::Unsupported("мод ей не подходит".to_owned()));
        }
        let (backend, workspace) = inspect(report)?;
        Ok(Self {
            packages: required(backend, workspace.architecture, workspace.loader_present),
            unity_libraries: backend == ScriptingBackend::Il2cpp && !workspace.loader_present,
            text_addon: workspace.text_addon,
        })
    }
}

fn inspect(report: &ScanReport) -> Result<(ScriptingBackend, Workspace), PluginError> {
    let backend = report.scripting_backend.ok_or(PluginError::UnknownBuild)?;
    let architecture = report.architecture.ok_or(PluginError::UnknownBuild)?;
    let workspace = Workspace::inspect(&report.install_path, backend, architecture)?;
    Ok((backend, workspace))
}

/// Установлен мод, а не перевод файлов. Новые файлы бывают у обоих, но мод
/// всегда лежит в папке загрузчика.
pub fn is_plugin(backup: &Backup) -> bool {
    let is_mod = |path: &str| path.starts_with("BepInEx/");
    backup.files.iter().any(|file| is_mod(&file.relative_path))
}

impl Localizer<'_> {
    /// Скачивает всё, что понадобится, чтобы поставить мод заново. Если это не
    /// удастся, прежний мод останется на месте.
    fn fetch_again(
        &self,
        report: &ScanReport,
        installed: &Installation,
        tracker: &mut Tracker<'_>,
    ) -> Result<(), BuildError> {
        let backend = report.scripting_backend.ok_or(PluginError::UnknownBuild)?;
        let architecture = report.architecture.ok_or(PluginError::UnknownBuild)?;
        let own_loader = installed
            .backup
            .files
            .iter()
            .any(|file| file.relative_path == "winhttp.dll");
        self.fetch(required(backend, architecture, !own_loader), tracker)?;
        tracker.check()
    }

    fn fetch(
        &self,
        packages: Vec<Package>,
        tracker: &mut Tracker<'_>,
    ) -> Result<Vec<(Package, Vec<u8>)>, BuildError> {
        let total = packages.iter().map(|p| p.size_bytes as usize).sum();
        let mut archives = Vec::new();
        for package in packages {
            let cancel = tracker.cancel_token().clone();
            let bytes = self.packages.fetch(&package, &cancel, &mut |count| {
                tracker.show(count as usize, total);
            })?;
            archives.push((package, bytes));
        }
        Ok(archives)
    }

    /// `None`, если игре они не нужны или версия Unity неизвестна.
    fn libraries(&self, report: &ScanReport) -> Option<Libraries> {
        if report.scripting_backend != Some(ScriptingBackend::Il2cpp) {
            return None;
        }
        let version = Libraries::version(report.engine_version.as_deref()?)?;
        Some(Libraries {
            archive: self.packages.unity_libraries(&version),
            version,
        })
    }

    pub(crate) fn run_plugin(
        &self,
        request: &Request,
        subject: &Subject,
        job: &JobId,
        load_model: &LoadModel<'_>,
        tracker: &mut Tracker<'_>,
    ) -> Result<Summary, BuildError> {
        let game = request.game;
        let renewed = subject.installed.as_ref().filter(|_| subject.has_mod());
        // Если мод не ставится или не скачивается, об этом лучше узнать до
        // перевода: он может идти часами.
        self.enter(tracker, job, JobState::Extracting)?;
        if let Some(installed) = renewed {
            self.fetch_again(&subject.report, installed, tracker)?;
        } else {
            self.fetch(PluginPlan::new(&subject.report)?.packages, tracker)?;
        }
        let libraries = self.libraries(&subject.report);
        tracker.restart()?;
        let mut summary = Summary::default();
        let mut ready =
            self.translate_ahead(request, subject, job, load_model, tracker, &mut summary)?;
        self.add_played(request, subject, &mut ready, &mut summary)?;

        self.enter(tracker, job, JobState::Building)?;
        if let Some(installed) = renewed {
            ugt_backup::ensure_not_running(&subject.report.exe_path)?;
            self.fetch_again(&subject.report, installed, tracker)?;
            // Всё нужное скачано, осталось меньше секунды.
            tracker.commit();
            self.remove(game, true)?;
        }
        let plan = PluginPlan::new(&subject.report)?;
        let (_, workspace) = inspect(&subject.report)?;
        let archives = self.fetch(plan.packages, tracker)?;
        let mut files = assemble(game, workspace, &archives, libraries)?;
        if !ready.is_empty() {
            files.push(ready_file(&ready));
        }

        self.enter(tracker, job, JobState::BackingUp)?;
        ugt_backup::ensure_not_running(&subject.report.exe_path)?;
        self.install(subject, job, &files, tracker, |_| None)?;
        summary.files = files.len();
        tracing::info!(game = subject.report.title, ?summary, "мод установлен");
        Ok(summary)
    }

    /// Добавляет переводы строк, которые мод уже присылал. Черновик самого мода
    /// при установке исчезает, а с ними правки видны сразу и без открытого UGT.
    fn add_played(
        &self,
        request: &Request,
        subject: &Subject,
        ready: &mut Vec<(String, String)>,
        summary: &mut Summary,
    ) -> Result<(), BuildError> {
        if let Some(before) = self.store.last_translated(request.game)?
            && before != subject.version
        {
            self.store.copy_live_strings(&before, &subject.version)?;
        }
        let mut strings = self.store.live_strings(&subject.version)?;
        let known: HashSet<_> = ready.iter().map(|(source, _)| source.as_str()).collect();
        strings.retain(|string| !known.contains(string.text.as_str()));
        let best = request.best_model.as_deref();
        let rules = self.store.rules(request.game)?;
        let cast = self.store.cast(request.game)?;
        let checker = Checker {
            cast: &cast,
            rules: &rules,
        };
        let recalled = checker.recall(self.store, request.game, &strings, &|_| None, best)?;
        for (string, known) in strings.into_iter().zip(recalled) {
            // Чего здесь нет, то переведётся во время игры.
            let Some(known) = known else { continue };
            summary.total += 1;
            summary.recalled(known.origin);
            ready.push((string.text, known.text));
        }
        Ok(())
    }

    /// Переводит строки, которые видны в файлах игры ещё до её запуска.
    fn translate_ahead(
        &self,
        request: &Request,
        subject: &Subject,
        job: &JobId,
        load_model: &LoadModel<'_>,
        tracker: &mut Tracker<'_>,
        summary: &mut Summary,
    ) -> Result<Vec<(String, String)>, BuildError> {
        let report = &subject.report;
        let files = DiskFiles {
            root: &report.install_path,
        };
        let adapter = self.adapter(report)?;
        let mut strings = Vec::new();
        let mut patch = Patch::default();
        if !report.text_resources.is_empty() {
            strings = adapter.extract(&files, &report.text_resources)?;
            self.store.save_strings(&subject.version, &strings)?;
            patch = self.compare(request.game, &subject.version, &strings)?;
            summary.changes = patch.changes;
        }
        let hidden = adapter.hidden(&report.install_path)?;
        self.store.save_live_strings(&subject.version, &hidden)?;
        strings.extend(hidden);
        if strings.is_empty() {
            return Ok(Vec::new());
        }
        // Мод узнаёт строку по тексту, поэтому одинаковым хватит одного перевода.
        let mut seen = HashSet::new();
        strings.retain(|string| seen.insert(string.text.clone()));
        summary.total = strings.len();

        self.enter(tracker, job, JobState::Translating)?;
        let translations = self.translate(
            request,
            adapter,
            &subject.version,
            &strings,
            // Размеры надписей во время игры подбирает мод.
            &HashMap::new(),
            &patch,
            load_model,
            tracker,
            summary,
        )?;
        let ready: Vec<_> = strings
            .into_iter()
            .filter_map(|string| Some((string.text, translations.get(&string.id)?.clone())))
            .collect();
        summary.left = summary.total - ready.len();
        Ok(ready)
    }
}
