use std::fmt::Write as _;
use std::fs::File;
use std::io::{Read, copy};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use ugt_core::{EngineFindings, InspectError, TextResource};

/// Сколько байт программы или данных игры читать для отпечатка.
const HASHED_START: u64 = 64 << 20;

/// Отпечаток сборки и описание файлов с текстом.
///
/// В отпечаток входят имена и содержимое exe, файлов кода и текста. Он
/// не зависит от того, куда игра установлена.
pub fn compute(
    root: &Path,
    exe: &Path,
    findings: &EngineFindings,
) -> Result<(String, Vec<TextResource>), InspectError> {
    let mut parts = Vec::new();
    let exe_name = exe.file_name().map(PathBuf::from).unwrap_or_default();
    parts.push((portable(&exe_name), hash_start(exe)?));
    for file in &findings.code_files {
        parts.push((portable(file), hash_start(&root.join(file))?));
    }

    let mut resources = Vec::new();
    for (file, format) in &findings.text_files {
        let path = root.join(file);
        let (sha256, size_bytes) = if format.is_archive() {
            let size = path.metadata().map_err(InspectError::at(&path))?.len();
            (hash_start(&path)?, size)
        } else {
            hash_file(&path)?
        };
        let relative_path = portable(file);
        parts.push((relative_path.clone(), sha256.clone()));
        resources.push(TextResource {
            relative_path,
            format: *format,
            sha256,
            size_bytes,
        });
    }

    parts.sort_unstable();
    let mut hasher = Sha256::new();
    for (path, hash) in parts {
        hasher.update(format!("{path}\n{hash}\n"));
    }
    Ok((hex(&hasher.finalize()), resources))
}

/// Путь с `/`, одинаковый на любом компьютере.
fn portable(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Хеш размера и начала файла. Данные Unity бывают в несколько гигабайт, и
/// читать их целиком долго, а сведения о содержимом записаны в начале.
fn hash_start(path: &Path) -> Result<String, InspectError> {
    let file = File::open(path).map_err(InspectError::at(path))?;
    let size = file.metadata().map_err(InspectError::at(path))?.len();
    let mut hasher = Sha256::new();
    hasher.update(size.to_le_bytes());
    copy(&mut file.take(HASHED_START), &mut hasher).map_err(InspectError::at(path))?;
    Ok(hex(&hasher.finalize()))
}

fn hash_file(path: &Path) -> Result<(String, u64), InspectError> {
    let mut file = File::open(path).map_err(InspectError::at(path))?;
    let mut hasher = Sha256::new();
    let size = copy(&mut file, &mut hasher).map_err(InspectError::at(path))?;
    Ok((hex(&hasher.finalize()), size))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Запись в строку не может закончиться ошибкой.
        let _ = write!(text, "{byte:02x}");
        text
    })
}
