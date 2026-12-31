use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::layout::Room;
use crate::{InspectError, TextResource};

/// Постоянный номер строки: файл и место в нём. От текста не зависит, поэтому
/// не меняется, когда разработчик исправил реплику.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StringId {
    pub resource: String,
    pub key: String,
}

/// Условное место строк, которые мод прислал во время игры: из какого они
/// файла, он не знает.
pub const LIVE_RESOURCE: &str = "(текст во время игры)";

/// Строка игры, которую нужно перевести. Служебное оформление формата
/// (кавычки ячейки, ручные переносы) из текста уже убрано.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceString {
    pub id: StringId,
    pub text: String,
    /// Кто говорит или где показывается текст.
    pub context: Option<String>,
}

pub type Translations = HashMap<StringId, String>;

/// Готовый файл с переводом. Путь указан относительно папки игры.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltFile {
    pub relative_path: String,
    pub bytes: Vec<u8>,
}

/// Откуда читать файлы игры.
pub trait GameFiles: Sync {
    fn read(&self, relative_path: &str) -> Result<Vec<u8>, InspectError>;

    fn size(&self, relative_path: &str) -> Result<u64, InspectError> {
        Ok(self.read(relative_path)?.len() as u64)
    }

    /// Все файлы папки вместе с вложенными, пути через `/`.
    fn list(&self, folder: &str) -> Result<Vec<String>, InspectError>;

    /// Часть большого файла: не больше `length` байт, начиная со `start`.
    fn read_part(
        &self,
        relative_path: &str,
        start: u64,
        length: usize,
    ) -> Result<Vec<u8>, InspectError> {
        let mut bytes = self.read(relative_path)?;
        let start = usize::try_from(start)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        bytes.drain(..start);
        bytes.truncate(length);
        Ok(bytes)
    }
}

/// Все файлы папки `folder` внутри `root`, по алфавиту. Нет папки, нет и файлов.
pub fn list_files(root: &Path, folder: &str) -> Result<Vec<String>, InspectError> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        let path = root.join(&folder);
        if !path.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(&path).map_err(InspectError::at(&path))? {
            let entry = entry.map_err(InspectError::at(&path))?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let name = if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            };
            // Ссылка на другую папку здесь не папка: в неё не заходим.
            if entry.file_type().map_err(InspectError::at(&path))?.is_dir() {
                folders.push(name);
            } else {
                found.push(name);
            }
        }
    }
    found.sort_unstable();
    Ok(found)
}

/// Читает часть файла. Если он короче, чем просили, вернётся сколько есть.
pub fn read_part(path: &Path, start: u64, length: usize) -> Result<Vec<u8>, InspectError> {
    let read = || {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(length as u64).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read().map_err(InspectError::at(path))
}

/// Файлы установленной игры.
pub struct DiskFiles<'a> {
    pub root: &'a Path,
}

impl GameFiles for DiskFiles<'_> {
    fn read(&self, relative_path: &str) -> Result<Vec<u8>, InspectError> {
        let path = self.root.join(relative_path);
        std::fs::read(&path).map_err(InspectError::at(&path))
    }

    fn size(&self, relative_path: &str) -> Result<u64, InspectError> {
        let path = self.root.join(relative_path);
        let metadata = std::fs::metadata(&path).map_err(InspectError::at(&path))?;
        Ok(metadata.len())
    }

    fn list(&self, folder: &str) -> Result<Vec<String>, InspectError> {
        list_files(self.root, folder)
    }

    fn read_part(
        &self,
        relative_path: &str,
        start: u64,
        length: usize,
    ) -> Result<Vec<u8>, InspectError> {
        read_part(&self.root.join(relative_path), start, length)
    }
}

#[derive(Debug, Error)]
pub enum LocalizeError {
    #[error(transparent)]
    Read(#[from] InspectError),
    #[error("не удалось разобрать файл «{}»: {reason}", path.display())]
    Format { path: PathBuf, reason: String },
}

/// Извлечение текста из файлов игры и сборка файлов с переводом.
///
/// Обе операции знают один и тот же формат, поэтому живут вместе.
pub trait TextAdapter: Send + Sync {
    /// Файлы, которые игра сама создаёт из файлов перевода. Их нужно убрать
    /// вместе с ним. Пути указаны относительно папки игры.
    fn traces(&self) -> &'static [&'static str] {
        &[]
    }

    /// Приводит настройки игрока в соответствие с файлами игры. Вызывается после
    /// установки перевода и после возврата оригинала.
    fn settle(&self, _root: &Path) {}

    /// Имя того, кто произносит строку, если это известно.
    fn speaker<'a>(&self, _string: &'a SourceString) -> Option<&'a str> {
        None
    }

    /// К какой сцене относится строка. Строки одной сцены стоят рядом и
    /// помогают модели понять друг друга.
    fn scene<'a>(&self, string: &'a SourceString) -> &'a str {
        string.context.as_deref().unwrap_or(&string.id.resource)
    }

    /// Текст, который виден в файлах игры, но записать перевод обратно нельзя.
    /// Его показывает мод, поэтому номера у строк те же, что во время игры.
    fn hidden(&self, _root: &Path) -> Result<Vec<SourceString>, LocalizeError> {
        Ok(Vec::new())
    }

    fn extract(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
    ) -> Result<Vec<SourceString>, LocalizeError>;

    /// Место строк на экране, если его видно по самой игре.
    fn rooms(
        &self,
        _files: &dyn GameFiles,
        _resources: &[TextResource],
    ) -> Result<HashMap<StringId, Room>, LocalizeError> {
        Ok(HashMap::new())
    }

    /// Собирает только те файлы, в которых что-то переведено. Строки без
    /// перевода остаются как были.
    fn build(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        translations: &Translations,
    ) -> Result<Vec<BuiltFile>, LocalizeError>;

    /// Проверяет, что в собранных файлах изменился только текст.
    fn validate(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        built: &[BuiltFile],
    ) -> Result<(), LocalizeError>;
}

/// Копии файлов игры, сделанные перед установкой перевода.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub directory: PathBuf,
    pub files: Vec<BackupFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFile {
    pub relative_path: String,
    /// `None`: такого файла в игре не было, его создала установка.
    pub original_sha256: Option<String>,
    /// Сумма файла с переводом: по ней видно, что его никто не менял.
    pub installed_sha256: String,
}

/// Просьба остановить долгую операцию.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicU8>);

const ENOUGH: u8 = 1;
const CANCELLED: u8 = 2;

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(CANCELLED, Ordering::Relaxed);
    }

    /// Просит не переводить остальное заранее, а поставить то, что готово.
    pub fn finish_early(&self) {
        self.0.fetch_max(ENOUGH, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_enough(&self) -> bool {
        self.0.load(Ordering::Relaxed) == ENOUGH
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed) == CANCELLED
    }
}
