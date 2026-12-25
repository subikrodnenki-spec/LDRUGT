//! Распаковка архива мода в память.

use std::io::{Cursor, Read};

use ugt_core::BuiltFile;
use zip::ZipArchive;

use crate::PluginError;

/// Больше официальные пакеты не занимают даже распакованными.
const MAX_UNPACKED: u64 = 300 * 1024 * 1024;

/// Файлы архива, которые подходят под `keep`.
pub fn unpack(
    name: &'static str,
    archive: &[u8],
    keep: impl Fn(&str) -> bool,
) -> Result<Vec<BuiltFile>, PluginError> {
    let failed = |reason: String| PluginError::Archive { name, reason };
    let mut archive =
        ZipArchive::new(Cursor::new(archive)).map_err(|error| failed(error.to_string()))?;
    let mut files = Vec::new();
    let mut left = MAX_UNPACKED;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| failed(error.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        // `enclosed_name` не пропускает пути, ведущие за пределы папки.
        let path = entry
            .enclosed_name()
            .and_then(|path| path.to_str().map(|path| path.replace('\\', "/")))
            .ok_or_else(|| failed("недопустимый путь внутри".to_owned()))?;
        if !keep(&path) {
            continue;
        }
        let mut bytes = Vec::new();
        entry
            .by_ref()
            .take(left + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| failed(error.to_string()))?;
        left = left
            .checked_sub(bytes.len() as u64)
            .ok_or_else(|| failed("он слишком большой".to_owned()))?;
        files.push(BuiltFile {
            relative_path: path,
            bytes,
        });
    }
    Ok(files)
}
