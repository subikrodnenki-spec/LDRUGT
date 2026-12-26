use std::fs::{self, File};
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use ugt_core::{Architecture, InspectError};

/// Части имён вспомогательных программ, которые лежат рядом с игрой.
const HELPERS: [&str; 12] = [
    "crashhandler",
    "crashreport",
    "crashpad",
    "notification_helper",
    "nwjc",
    "unins",
    "setup",
    "install",
    "redist",
    "start_protected_game",
    // Консоль разработчика в играх Valve и помощник встроенного браузера.
    "vconsole",
    "cefclient",
];

pub fn has_exe_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
}

/// Запускатель, а не сама игра.
pub fn is_launcher(path: &Path) -> bool {
    path.file_stem()
        .is_some_and(|name| name.to_string_lossy().to_lowercase().contains("launcher"))
}

/// Главный файл игры: названный движком, затем `Game.exe`, затем похожий на
/// название папки, затем самый большой.
/// Движок может назвать и файл во вложенной папке.
pub fn find(root: &Path, expected: Option<&str>) -> Result<Option<PathBuf>, InspectError> {
    if let Some(nested) = expected.filter(|name| name.contains('/')) {
        let path = root.join(nested);
        if path.is_file() {
            return Ok(Some(path));
        }
    }
    let mut candidates = Vec::new();
    for entry in fs::read_dir(root).map_err(InspectError::at(root))? {
        let entry = entry.map_err(InspectError::at(root))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if path.is_file()
            && has_exe_extension(&path)
            && !HELPERS.iter().any(|helper| name.contains(helper))
        {
            let size = entry.metadata().map_err(InspectError::at(&path))?.len();
            candidates.push((name, size, path));
        }
    }
    let expected = expected.map(str::to_lowercase);
    let folder = letters(&root.file_name().unwrap_or_default().to_string_lossy());
    Ok(candidates
        .into_iter()
        .max_by_key(|(name, size, _)| {
            (
                Some(name) == expected.as_ref(),
                name == "game.exe",
                letters(name.trim_end_matches(".exe")) == folder,
                *size,
            )
        })
        .map(|(_, _, path)| path))
}

/// Название без пробелов и знаков: `Grim Dawn` и `GrimDawn` это одно и то же.
fn letters(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// На сколько папок вглубь лежит файл игры: `game/bin/win64` или
/// `ph/work/bin/x64`. Папок смотрим немного: могли выбрать и целый диск.
const DEPTH: usize = 4;
const MOST_FOLDERS: usize = 400;

/// Файл игры во вложенных папках. Если exe лежат в разных местах, в папке
/// могли оказаться несколько игр, и ответа нет. Когда точно известно, что игра
/// одна (`is_one_game`), берётся самый большой.
pub fn find_deeper(root: &Path, is_one_game: bool) -> Result<Option<PathBuf>, InspectError> {
    let mut level = vec![root.to_path_buf()];
    let mut seen = 0;
    for _ in 0..DEPTH {
        let mut next = Vec::new();
        for folder in &level {
            next.extend(super::subfolders(folder)?.into_iter().filter(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let name = name.to_lowercase();
                !HELPERS.iter().any(|helper| name.contains(helper))
            }));
        }
        next.truncate(MOST_FOLDERS - seen);
        seen += next.len();
        let mut found = Vec::new();
        for folder in &next {
            found.extend(find(folder, None)?);
        }
        if is_one_game && !found.is_empty() {
            return Ok(found
                .into_iter()
                .max_by_key(|path| path.metadata().map_or(0, |file| file.len())));
        }
        if !found.is_empty() {
            let only = found.pop();
            return Ok(only.filter(|_| found.is_empty()));
        }
        level = next;
    }
    Ok(None)
}

/// Разрядность из заголовка exe. `None`, если это не обычный файл Windows.
pub fn architecture(exe: &Path) -> Result<Option<Architecture>, InspectError> {
    match read_machine(exe) {
        Ok(0x014C) => Ok(Some(Architecture::X86)),
        Ok(0x8664) => Ok(Some(Architecture::X64)),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(InspectError::at(exe)(error)),
    }
}

/// Тип процессора из заголовка PE; 0, если заголовка нет.
fn read_machine(exe: &Path) -> std::io::Result<u16> {
    let mut file = File::open(exe)?;
    let mut dos_header = [0; 64];
    file.read_exact(&mut dos_header)?;
    let [.., a, b, c, d] = dos_header;
    if !dos_header.starts_with(b"MZ") {
        return Ok(0);
    }
    file.seek(SeekFrom::Start(u64::from(u32::from_le_bytes([a, b, c, d]))))?;
    let mut pe_header = [0; 6];
    file.read_exact(&mut pe_header)?;
    let [b'P', b'E', 0, 0, low, high] = pe_header else {
        return Ok(0);
    };
    Ok(u16::from_le_bytes([low, high]))
}
