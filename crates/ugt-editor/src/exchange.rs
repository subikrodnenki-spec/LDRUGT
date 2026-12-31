//! Память переводов в файле: им можно поделиться с другом. Внутри только
//! строки и их переводы, поэтому чужой файл ничего не запускает, но верить ему
//! на слово нельзя: каждая запись проверяется.

use std::fs;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use ugt_core::GameId;
use ugt_database::{Database, Entry};
use ugt_translation::check_human;

use crate::EditorError;

const FORMAT: &str = "ugt-memory";
const VERSION: u32 = 1;
/// Больше не бывает даже у десятков игр.
const LARGEST_FILE: u64 = 128 * 1024 * 1024;
const LONGEST_TEXT: usize = 20_000;

#[derive(Serialize, Deserialize)]
struct File {
    format: String,
    version: u32,
    entries: Vec<Entry>,
}

/// Что получилось из файла.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub total: usize,
    pub added: usize,
    /// Пустые, слишком длинные или с потерянными переменными.
    pub damaged: usize,
}

/// Записывает память в файл и возвращает число записей.
pub fn export_memory(
    database: &Database,
    path: &Path,
    reviewed_only: bool,
) -> Result<usize, EditorError> {
    let entries = database.export_memory(reviewed_only)?;
    let count = entries.len();
    let json = serde_json::to_vec_pretty(&File {
        format: FORMAT.to_owned(),
        version: VERSION,
        entries,
    })
    .map_err(|error| EditorError::BadFile(error.to_string()))?;
    fs::write(path, json).map_err(|source| EditorError::File {
        action: "записать файл",
        source,
    })?;
    Ok(count)
}

/// Добавляет в память записи из файла. Свои переводы не меняются.
pub fn import_memory(database: &Database, path: &Path) -> Result<Imported, EditorError> {
    let read = |source| EditorError::File {
        action: "прочитать файл",
        source,
    };
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(read)?
        .take(LARGEST_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(read)?;
    if bytes.len() as u64 > LARGEST_FILE {
        return Err(EditorError::BadFile("он слишком большой".to_owned()));
    }
    let bad = |reason: &str| EditorError::BadFile(reason.to_owned());
    let file: File =
        serde_json::from_slice(&bytes).map_err(|_| bad("содержимое не удалось разобрать"))?;
    if file.format != FORMAT {
        return Err(bad("в нём другие данные"));
    }
    if file.version != VERSION {
        return Err(bad("он сделан более новой версией LDRUGT"));
    }
    let total = file.entries.len();
    let good: Vec<_> = file.entries.into_iter().filter(is_good).collect();
    let imported = Imported {
        total,
        added: database.import_memory(&good)?,
        damaged: total - good.len(),
    };
    tracing::info!(?imported, "память переводов загружена из файла");
    Ok(imported)
}

/// Исправляет запись памяти и строки игр, которые взяли из неё перевод.
pub fn edit_memory(database: &Database, id: &str, text: &str) -> Result<Vec<GameId>, EditorError> {
    let source = database.memory_row(id)?.source;
    check_human(&source, text).map_err(EditorError::Broken)?;
    Ok(database.edit_memory(id, text)?)
}

fn is_good(entry: &Entry) -> bool {
    let is_short = |text: &str| text.len() <= LONGEST_TEXT;
    !entry.source.trim().is_empty()
        && is_short(&entry.source)
        && is_short(&entry.translation)
        && entry.context.as_deref().is_none_or(is_short)
        && check_human(&entry.source, &entry.translation).is_ok()
}
