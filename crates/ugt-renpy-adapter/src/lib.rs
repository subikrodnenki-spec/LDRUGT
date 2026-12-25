//! Ren'Py. Текст берётся из скомпилированных сценариев, а перевод кладётся
//! рядом отдельной папкой `game/ugt`: её движок загружает сам, файлы игры не
//! меняются.

mod archive;
mod localize;
mod markup;
mod pickle;
mod script;

use std::path::{Path, PathBuf};
use std::{fs, io};

use ugt_core::{
    DiskFiles, Engine, EngineAdapter, EngineFindings, InspectError, ScriptCounter, TextFormat,
    TextResource, is_russian,
};

use crate::localize::{Scripts, load};

pub struct RenpyAdapter;

/// Папка перевода: её создаёт UGT.
const FOLDER: &str = "game/ugt/";

impl EngineAdapter for RenpyAdapter {
    fn inspect(&self, root: &Path) -> Result<Option<EngineFindings>, InspectError> {
        if !root.join("renpy").is_dir() || !root.join("game").is_dir() {
            return Ok(None);
        }
        let mut findings = EngineFindings::new(Engine::RenPy);
        findings.engine_version = engine_version(root);
        findings.exe_name = exe_name(root)?;
        findings.text_files = text_files(root)?;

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
        let scripts = match load(&DiskFiles { root }, &resources)? {
            Ok(scripts) => scripts,
            Err(problem) => {
                findings.blocker = Some(format!(
                    "файл {} защищён или повреждён, прочитать из него текст нельзя",
                    problem.path
                ));
                return Ok(Some(findings));
            }
        };
        describe(&scripts, &mut findings);
        Ok(Some(findings))
    }
}

fn describe(scripts: &Scripts, findings: &mut EngineFindings) {
    findings.title = scripts.title.clone();
    findings.languages.clone_from(&scripts.languages);
    findings.has_russian = findings.languages.iter().any(|name| is_russian(name));
    let mut counter = ScriptCounter::default();
    scripts.for_each(&mut |string| counter.add(&string.text));
    findings.judge(&counter);
}

/// Архивы и отдельные сценарии. То, что лежит отдельно, движок предпочитает
/// архиву, поэтому такие файлы идут первыми.
fn text_files(root: &Path) -> Result<Vec<(PathBuf, TextFormat)>, InspectError> {
    let mut found = Vec::new();
    let mut folders = vec![PathBuf::from("game")];
    while let Some(folder) = folders.pop() {
        let full = root.join(&folder);
        for entry in fs::read_dir(&full).map_err(InspectError::at(&full))? {
            let entry = entry.map_err(InspectError::at(&full))?;
            let path = folder.join(entry.file_name());
            let kind = entry.file_type().map_err(InspectError::at(&full))?;
            if kind.is_dir() {
                folders.push(path);
                continue;
            }
            let format = match path.extension().and_then(|extension| extension.to_str()) {
                Some("rpyc") => TextFormat::RenpyScript,
                Some("rpa") => TextFormat::RenpyArchive,
                _ => continue,
            };
            if !path.starts_with(FOLDER.trim_end_matches('/')) {
                found.push((path, format));
            }
        }
    }
    found.sort_unstable_by_key(|(path, format)| (format.is_archive(), path.clone()));
    Ok(found)
}

/// Рядом с exe лежит файл запуска с тем же именем.
fn exe_name(root: &Path) -> Result<Option<String>, InspectError> {
    let names: Vec<_> = fs::read_dir(root)
        .and_then(Iterator::collect::<io::Result<Vec<_>>>)
        .map_err(InspectError::at(root))?
        .into_iter()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    Ok(names
        .iter()
        .filter_map(|name| name.strip_suffix(".py"))
        .map(|name| format!("{name}.exe"))
        .find(|exe| names.contains(exe)))
}

/// `(8, 0, 3)` из файла, который движок добавляет при сборке игры.
fn engine_version(root: &Path) -> Option<String> {
    let text = fs::read_to_string(root.join("game/script_version.txt")).ok()?;
    let numbers: Vec<_> = text
        .trim_matches(|c: char| !c.is_ascii_digit())
        .split(',')
        .map(str::trim)
        .collect();
    numbers
        .iter()
        .all(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .then(|| numbers.join("."))
}
