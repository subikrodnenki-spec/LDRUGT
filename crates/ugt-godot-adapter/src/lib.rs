//! Godot. Текст берётся из архива игры, а перевод кладётся рядом: файл `.po` и
//! `override.cfg`, который подключает его в настройках. Дальше всё делает сам
//! движок: он ищет перевод для каждой надписи. Архив игры не меняется.

mod game;
mod localize;
mod pck;
mod po;
mod project;
mod smaz;
mod table;
#[cfg(test)]
mod tests;
mod text;

use std::fs;
use std::path::{Path, PathBuf};

use ugt_core::{
    DiskFiles, Engine, EngineAdapter, EngineFindings, InspectError, ScriptCounter, TextFormat,
    is_english, is_russian,
};

use crate::game::Game;
use crate::project::language;

pub struct GodotAdapter;

/// Настройки, которые движок читает рядом с программой.
const SETTINGS: &str = "override.cfg";
const TEXT: &str = "ugt/ru.po";
/// Таблицы игры с русским текстом: `ugt/table0.en.translation`.
const TABLES: &str = "ugt/table";
/// По этой строке UGT узнаёт свой файл настроек.
const MARK: &str = "; Этот файл создала программа UGT: он подключает русский перевод.";

impl EngineAdapter for GodotAdapter {
    fn inspect(&self, root: &Path) -> Result<Option<EngineFindings>, InspectError> {
        let files = DiskFiles { root };
        let Some(path) = find_archive(root, &files)? else {
            return Ok(None);
        };
        let mut findings = EngineFindings::new(Engine::Godot);
        let exe = Path::new(&path).with_extension("exe");
        if root.join(&exe).is_file() {
            findings.exe_name = exe.to_str().map(str::to_owned);
        }
        findings.text_files = vec![(PathBuf::from(&path), TextFormat::GodotArchive)];
        let game = match Game::open(&files, &path)? {
            Ok(game) => game,
            Err(problem) => {
                findings.blocker = Some(problem.reason().to_owned());
                return Ok(Some(findings));
            }
        };
        let [major, minor, patch] = game.archive.engine;
        findings.engine_version = Some(format!("{major}.{minor}.{patch}"));
        findings.title.clone_from(&game.project.title);
        findings.languages = game
            .project
            .translations
            .iter()
            .map(|path| language(path).to_owned())
            .filter(|name| !is_english(name))
            .collect();
        findings.has_russian = findings.languages.iter().any(|name| is_russian(name));
        findings.blocker = refusal(root, &game)?;
        if findings.blocker.is_some() {
            return Ok(Some(findings));
        }
        let strings = match game.strings()? {
            Ok(strings) => strings,
            Err(problem) => {
                findings.blocker = Some(problem.reason().to_owned());
                return Ok(Some(findings));
            }
        };
        let mut counter = ScriptCounter::default();
        for line in &strings {
            counter.add(&line.original);
        }
        findings.judge(&counter);
        Ok(Some(findings))
    }
}

/// Почему эту игру перевести нельзя.
fn refusal(root: &Path, game: &Game<'_>) -> Result<Option<String>, InspectError> {
    let project = &game.project;
    let reason = if project
        .translations
        .iter()
        .any(|path| is_russian(language(path)))
    {
        "в игре уже есть русский язык, его можно выбрать в её настройках"
    } else if !project.translations.is_empty() && game.tables.is_empty() {
        "среди таблиц с текстом этой игры нет английской, которую LDRUGT умеет читать"
    } else if project.is_locked {
        "разработчик запретил менять настройки игры, поэтому подключить перевод нельзя"
    } else if has_foreign_settings(root)? {
        "в папке игры уже есть файл override.cfg от другой программы или мода, LDRUGT его не трогает"
    } else if !game.can_show_russian()? {
        "в шрифтах игры нет русских букв, а заменить их в этой версии Godot LDRUGT не умеет"
    } else {
        return Ok(None);
    };
    Ok(Some(reason.to_owned()))
}

fn has_foreign_settings(root: &Path) -> Result<bool, InspectError> {
    let path = root.join(SETTINGS);
    if !path.is_file() {
        return Ok(false);
    }
    let bytes = fs::read(&path).map_err(InspectError::at(&path))?;
    Ok(!bytes.starts_with(MARK.as_bytes()))
}

/// `RTV.pck` рядом с `RTV.exe`, просто `.pck` или архив внутри программы.
fn find_archive(root: &Path, files: &DiskFiles<'_>) -> Result<Option<String>, InspectError> {
    let mut names = Vec::new();
    for entry in fs::read_dir(root).map_err(InspectError::at(root))? {
        let entry = entry.map_err(InspectError::at(root))?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let kind = Path::new(&name)
            .extension()
            .and_then(|kind| kind.to_str())
            .map(str::to_ascii_lowercase);
        let order = match kind.as_deref() {
            Some("pck") if root.join(&name).with_extension("exe").is_file() => 0,
            Some("pck") => 1,
            Some("exe") => 2,
            _ => continue,
        };
        if entry.path().is_file() {
            names.push((order, name));
        }
    }
    names.sort_unstable();
    for (_, name) in names {
        if pck::start(files, &name)?.is_some() {
            return Ok(Some(name));
        }
    }
    Ok(None)
}
