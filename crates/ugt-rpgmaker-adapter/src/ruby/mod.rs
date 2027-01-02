//! RPG Maker XP, VX и VX Ace: данные в двоичном формате Ruby, отдельными
//! файлами или в архиве.

mod archive;
mod bridge;
mod localize;
mod marshal;
#[cfg(test)]
mod tests;
mod vocab;

use std::fs;
use std::path::{Path, PathBuf};

use ugt_core::{
    DiskFiles, Engine, EngineFindings, InspectError, Language, ScriptCounter, TextFormat,
    TextResource, is_english, is_russian,
};
use ugt_font_engine::needs_russian;

pub use localize::{build, extract, is_same};

use crate::language::without_codes;

/// Архив, расширение файлов данных и движок.
const VERSIONS: [(&str, &str, Engine); 3] = [
    ("Game.rgss3a", "rvdata2", Engine::RpgMakerVxAce),
    ("Game.rgss2a", "rvdata", Engine::RpgMakerVx),
    ("Game.rgssad", "rxdata", Engine::RpgMakerXp),
];

pub fn inspect(root: &Path) -> Result<Option<EngineFindings>, InspectError> {
    let has = |path: &str| root.join(path).is_file();
    let Some((archive, extension, engine)) = VERSIONS
        .into_iter()
        .find(|(archive, extension, _)| has(archive) || has(&format!("Data/System.{extension}")))
    else {
        return Ok(None);
    };
    let mut findings = EngineFindings::new(engine);
    if has(archive) {
        findings
            .text_files
            .push((PathBuf::from(archive), TextFormat::RpgMakerArchive));
    } else {
        for name in names(&root.join("Data"))? {
            if localize::has_text(&format!("Data/{name}"), extension) {
                findings
                    .text_files
                    .push((Path::new("Data").join(name), TextFormat::RpgMakerRuby));
            }
        }
    }

    let resources: Vec<_> = findings
        .text_files
        .iter()
        .map(|(path, format)| TextResource {
            relative_path: path.to_string_lossy().replace('\\', "/"),
            format: *format,
            sha256: String::new(),
            size_bytes: 0,
        })
        .collect();
    match extract(&DiskFiles { root }, &resources) {
        Ok(text) => {
            findings.title = text.title;
            let mut scripts = ScriptCounter::default();
            for string in &text.strings {
                scripts.add(&without_codes(&string.text));
            }
            if scripts.reads_japanese() {
                findings.text_lines = Some(scripts.total());
                findings
                    .languages
                    .push(Language::Japanese.code().to_owned());
            } else {
                findings.judge(&scripts);
            }
        }
        Err(ugt_core::LocalizeError::Read(error)) => return Err(error),
        Err(error) => findings.blocker = Some(error.to_string()),
    }
    if findings.blocker.is_none() {
        let languages = language_folders(root)?;
        findings.has_russian = languages.iter().any(|name| is_russian(name));
        if findings.has_russian {
            findings.blocker =
                Some("в игре уже есть русский язык, его можно выбрать в её настройках".to_owned());
        } else if languages.iter().any(|name| is_english(name)) {
            findings.blocker = Some(
                "разработчик держит текст этой игры в своих файлах по папкам языков, \
                 а их LDRUGT пока не читает"
                    .to_owned(),
            );
        }
        if !languages.is_empty() {
            findings.languages = languages;
        }
    }
    if findings.blocker.is_none() {
        findings.text_files.extend(fonts(root)?);
    }
    Ok(Some(findings))
}

/// Папки языков рядом с игрой: `Text/ENG` и `Text/RUS`. Так текст хранят
/// игры, у которых для него свой код, а в базе лежит только малая часть.
fn language_folders(root: &Path) -> Result<Vec<String>, InspectError> {
    for folder in folders(root)? {
        let mut names = Vec::new();
        for folder in folders(&folder)? {
            names.extend(
                folder
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned),
            );
        }
        // Одна папка `English` ещё ни о чём не говорит.
        let known = |name: &String| is_english(name) || is_russian(name);
        if names.len() > 1 && names.iter().any(known) {
            names.sort_unstable();
            return Ok(names);
        }
    }
    Ok(Vec::new())
}

fn folders(folder: &Path) -> Result<Vec<PathBuf>, InspectError> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).map_err(InspectError::at(folder))? {
        let path = entry.map_err(InspectError::at(folder))?.path();
        if path.is_dir() {
            found.push(path);
        }
    }
    found.sort_unstable();
    Ok(found)
}

/// Шрифты игры, в которых нет русских букв: перевод заменит и их.
fn fonts(root: &Path) -> Result<Vec<(PathBuf, TextFormat)>, InspectError> {
    let mut fonts = Vec::new();
    for name in names(&root.join("Fonts"))? {
        let path = Path::new("Fonts").join(&name);
        let full = root.join(&path);
        let lower = name.to_ascii_lowercase();
        if (lower.ends_with(".ttf") || lower.ends_with(".otf"))
            && needs_russian(&fs::read(&full).map_err(InspectError::at(&full))?).is_some()
        {
            fonts.push((path, TextFormat::RpgMakerFont));
        }
    }
    Ok(fonts)
}

/// Файлы папки по алфавиту. Папки может и не быть.
fn names(folder: &Path) -> Result<Vec<String>, InspectError> {
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(folder).map_err(InspectError::at(folder))? {
        let entry = entry.map_err(InspectError::at(folder))?;
        if entry.path().is_file() {
            names.extend(entry.file_name().into_string());
        }
    }
    names.sort_unstable();
    Ok(names)
}
