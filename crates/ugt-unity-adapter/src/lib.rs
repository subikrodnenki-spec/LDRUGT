//! Unity: версия движка, Mono или IL2CPP, признаки сетевой игры и файлы
//! локализации.

mod ahead;
mod libraries;
mod localization;
mod russian;
mod text;

use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use libraries::{DEFAULT, DEFAULT_NAME, NETWORK, PROTECTION};
use ugt_core::{Engine, EngineAdapter, EngineFindings, InspectError, ScriptingBackend};

pub struct UnityAdapter;

const METADATA: &str = "il2cpp_data/Metadata/global-metadata.dat";
/// Первые байты файла метаданных IL2CPP, если он не зашифрован.
const METADATA_SIGNATURE: [u8; 4] = [0xAF, 0x1B, 0xB1, 0xFA];

impl EngineAdapter for UnityAdapter {
    fn inspect(&self, root: &Path) -> Result<Option<EngineFindings>, InspectError> {
        let Some((exe_name, data)) = data_folder(root)? else {
            return Ok(None);
        };
        let data_path = root.join(&data);
        let mut findings = EngineFindings::new(Engine::Unity);
        findings.engine_version = engine_version(&data_path)?;
        findings.title = product_name(&data_path);
        findings.exe_name = Some(exe_name);
        findings.code_files = [data.join("globalgamemanagers"), data.join("data.unity3d")]
            .into_iter()
            .filter(|file| root.join(file).is_file())
            .collect();

        inspect_code(root, &data, &mut findings)?;
        localization::inspect(root, &data, &mut findings)?;
        findings.has_russian = findings.has_russian || russian::has_text(&data_path)?;
        Ok(Some(findings))
    }
}

/// Папка `Игра_Data` и имя exe рядом с ней.
fn data_folder(root: &Path) -> Result<Option<(String, PathBuf)>, InspectError> {
    for name in file_names(root)? {
        if let Some(game) = name.strip_suffix("_Data")
            && ["globalgamemanagers", "data.unity3d", "mainData"]
                .iter()
                .any(|marker| root.join(&name).join(marker).is_file())
        {
            return Ok(Some((format!("{game}.exe"), PathBuf::from(&name))));
        }
    }
    Ok(None)
}

fn inspect_code(
    root: &Path,
    data: &Path,
    findings: &mut EngineFindings,
) -> Result<(), InspectError> {
    let metadata = root.join(data).join(METADATA);
    let managed = data.join("Managed");
    if root.join("GameAssembly.dll").is_file() && metadata.is_file() {
        findings.scripting_backend = Some(ScriptingBackend::Il2cpp);
        findings.code_files.push(PathBuf::from("GameAssembly.dll"));
        let bytes = fs::read(&metadata).map_err(InspectError::at(&metadata))?;
        if bytes.starts_with(&METADATA_SIGNATURE) {
            findings.online = libraries::in_metadata(&NETWORK, &bytes);
            findings.protection = libraries::in_metadata(&PROTECTION, &bytes);
            findings.plugin_possible = true;
        } else {
            findings.blocker = Some("код игры зашифрован, а защиту LDRUGT не обходит".to_owned());
        }
    } else if root.join(&managed).is_dir() {
        findings.scripting_backend = Some(ScriptingBackend::Mono);
        let game_code = managed.join("Assembly-CSharp.dll");
        if root.join(&game_code).is_file() {
            findings.code_files.push(game_code);
        }
        let files = file_names(&root.join(&managed))?;
        findings.online = libraries::in_files(&NETWORK, &files);
        if findings.online.iter().any(|name| name == DEFAULT_NAME)
            && !uses_default_network(&root.join(&managed), &files)?
        {
            findings.online.retain(|name| name != DEFAULT_NAME);
        }
        findings.protection = libraries::in_files(&PROTECTION, &files);
        findings.plugin_possible = true;
    } else if root.join("GameAssembly.dll").is_file() {
        findings.scripting_backend = Some(ScriptingBackend::Il2cpp);
        findings.blocker =
            Some("разработчик спрятал описание кода игры, а защиту LDRUGT не обходит".to_owned());
    } else {
        findings.blocker = Some("не удалось понять, как собран код этой Unity-игры".to_owned());
    }
    Ok(())
}

/// Обращается ли код игры к сетевой библиотеке, которую Unity кладёт всем.
fn uses_default_network(managed: &Path, files: &[String]) -> Result<bool, InspectError> {
    let is_code = |name: &&String| {
        name.strip_suffix(".dll")
            .is_some_and(|name| !name.eq_ignore_ascii_case(DEFAULT))
    };
    for name in files.iter().filter(is_code) {
        let path = managed.join(name);
        let bytes = fs::read(&path).map_err(InspectError::at(&path))?;
        if libraries::refers_to(&bytes, DEFAULT) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Версия Unity записана открытым текстом в начале главных файлов данных.
fn engine_version(data: &Path) -> Result<Option<String>, InspectError> {
    for name in ["globalgamemanagers", "data.unity3d", "mainData"] {
        let path = data.join(name);
        let mut head = Vec::new();
        match File::open(&path) {
            Ok(file) => file
                .take(4096)
                .read_to_end(&mut head)
                .map_err(InspectError::at(&path))?,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(InspectError::at(&path)(error)),
        };
        if let Some(version) = find_version(&head) {
            return Ok(Some(version));
        }
    }
    Ok(None)
}

fn find_version(bytes: &[u8]) -> Option<String> {
    bytes
        .split(|byte| !byte.is_ascii_alphanumeric() && *byte != b'.')
        .filter_map(|run| std::str::from_utf8(run).ok())
        .find(|run| is_version(run))
        .map(str::to_owned)
}

/// Версии вида `2021.3.4f1`.
fn is_version(text: &str) -> bool {
    let parts: Vec<_> = text.split('.').collect();
    let [major, minor, patch] = parts[..] else {
        return false;
    };
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    is_number(major)
        && is_number(minor)
        && patch
            .split_once(['a', 'b', 'f', 'p'])
            .is_some_and(|(number, build)| {
                is_number(number) && build.starts_with(|c: char| c.is_ascii_digit())
            })
}

/// Вторая строка `app.info`: название игры, заданное разработчиком.
fn product_name(data: &Path) -> Option<String> {
    let info = fs::read_to_string(data.join("app.info")).ok()?;
    let name = info.lines().nth(1)?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn file_names(folder: &Path) -> Result<Vec<String>, InspectError> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder).map_err(InspectError::at(folder))? {
        let entry = entry.map_err(InspectError::at(folder))?;
        if let Ok(name) = entry.file_name().into_string() {
            names.push(name);
        }
    }
    names.sort_unstable();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_found_among_binary_data() {
        assert_eq!(
            find_version(b"UnityFS\0\0\0\0\x085.x.x\x002021.3.4f1\0\0\x01\x02").as_deref(),
            Some("2021.3.4f1")
        );
        assert_eq!(
            find_version(b"\0\0\x006000.0.23f1\n2\0").as_deref(),
            Some("6000.0.23f1")
        );
        assert_eq!(find_version(b"1.2.3 5.x.x 10.0.0.1"), None);
    }
}
