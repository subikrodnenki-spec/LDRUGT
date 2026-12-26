//! Копии файлов игры, установка перевода и возврат оригинала.
//!
//! Главное правило: файл игры меняется, только если его содержимое известно.
//! Перед установкой это проверенная копия, при возврате: сам наш перевод.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest, Sha256};
use thiserror::Error;
use ugt_core::{Backup, BackupFile, BuiltFile, GameFiles, InspectError, list_files, read_part};

/// Описание копии рядом с её файлами: вернуть игру можно и без базы данных.
const MANIFEST: &str = "backup.json";
const FILES: &str = "files";

#[derive(Debug, Error)]
pub enum BackupError {
    #[error("недопустимый путь «{0}»: он ведёт за пределы папки игры")]
    UnsafePath(String),
    #[error("не удалось {action} «{}»: {source}", path.display())]
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    #[error("файл «{0}» изменился во время перевода. Закройте игру и попробуйте ещё раз")]
    Changed(String),
    #[error("в папке игры уже есть файл «{0}», и LDRUGT не знает, чей он")]
    Occupied(String),
    #[error("резервная копия файла «{0}» повреждена, оригинал из неё вернуть нельзя")]
    DamagedCopy(String),
    #[error("игра сейчас запущена. Закройте её и попробуйте ещё раз")]
    GameRunning,
    #[error(
        "в папку игры «{}» нельзя ничего записать: {source}. Проверьте права на неё \
         или перенесите игру в другую папку", path.display()
    )]
    ReadOnly { path: PathBuf, source: io::Error },
    #[error("не удалось описать резервную копию: {0}")]
    Manifest(#[from] serde_json::Error),
}

fn io_error(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> BackupError {
    let path = path.to_path_buf();
    move |source| BackupError::Io {
        action,
        path,
        source,
    }
}

/// Что получилось при возврате оригинала.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Restored {
    /// Файлы, которые изменил кто-то другой, например обновление игры. Их не
    /// трогаем: старый файл мог бы сломать новую версию.
    pub left_alone: Vec<String>,
}

/// Копирует файлы, которые изменит установка. `original_sha256`: сумма файла,
/// с которого делался перевод, или `None`, если такого файла в игре нет и
/// установка его создаст.
pub fn create(
    directory: &Path,
    root: &Path,
    files: &[BuiltFile],
    original_sha256: impl Fn(&str) -> Option<String>,
) -> Result<Backup, BackupError> {
    let mut backup = Backup {
        directory: directory.to_path_buf(),
        files: Vec::new(),
    };
    for file in files {
        let path = &file.relative_path;
        let source = inside(root, path)?;
        let original = match original_sha256(path) {
            Some(expected) => {
                let copy = inside(&directory.join(FILES), path)?;
                create_parent(&copy)?;
                fs::copy(&source, &copy).map_err(io_error("скопировать", &source))?;
                if hash_file(&copy)? != expected {
                    return Err(BackupError::Changed(path.clone()));
                }
                Some(expected)
            }
            None if source.exists() => return Err(BackupError::Occupied(path.clone())),
            None => None,
        };
        backup.files.push(BackupFile {
            relative_path: path.clone(),
            original_sha256: original,
            installed_sha256: hash(&file.bytes),
        });
    }
    fs::create_dir_all(directory).map_err(io_error("создать папку", directory))?;
    let manifest = directory.join(MANIFEST);
    fs::write(&manifest, serde_json::to_vec_pretty(&backup)?)
        .map_err(io_error("записать", &manifest))?;
    Ok(backup)
}

/// Ставит перевод. Если какой-то файл записать не удалось, все уже
/// заменённые возвращаются.
pub fn install(root: &Path, files: &[BuiltFile], backup: &Backup) -> Result<(), BackupError> {
    for file in files {
        let result = inside(root, &file.relative_path).and_then(|path| {
            create_parent(&path)?;
            replace(&path, &file.bytes, kept_time(&path, &path))
        });
        if let Err(error) = result {
            if let Err(undo) = restore(root, backup) {
                tracing::error!(error = %undo, "не удалось отменить начатую установку");
            }
            return Err(error);
        }
    }
    Ok(())
}

/// Возвращает оригинальные файлы. Можно вызывать повторно и после сбоя
/// посреди установки.
pub fn restore(root: &Path, backup: &Backup) -> Result<Restored, BackupError> {
    // Сначала проверяются все копии: иначе игра осталась бы наполовину возвращённой.
    let mut originals = Vec::new();
    let mut created = Vec::new();
    let mut missing = Vec::new();
    let mut result = Restored::default();
    for file in &backup.files {
        let path = inside(root, &file.relative_path)?;
        let current = hash_if_exists(&path)?;
        if current == file.original_sha256 {
            continue;
        }
        let is_missing = current.is_none();
        if current.is_some_and(|current| current != file.installed_sha256) {
            result.left_alone.push(file.relative_path.clone());
            continue;
        }
        let Some(original) = &file.original_sha256 else {
            created.push(path);
            continue;
        };
        let copy = inside(&backup.directory.join(FILES), &file.relative_path)?;
        let bytes = fs::read(&copy).map_err(io_error("прочитать", &copy))?;
        if hash(&bytes) != *original {
            return Err(BackupError::DamagedCopy(file.relative_path.clone()));
        }
        if is_missing {
            missing.push((path, bytes));
        } else {
            originals.push((path, bytes));
        }
    }
    let copy_of = |path: &Path| {
        let relative = path.strip_prefix(root).unwrap_or(path);
        backup.directory.join(FILES).join(relative)
    };
    // Игра обновилась, и её старые файлы новой версии не нужны: иногда она их
    // даже подхватывает и ломается. Без обновления пропавший файл возвращается.
    if result.left_alone.is_empty() {
        originals.extend(missing);
    }
    for (path, bytes) in originals {
        replace(&path, &bytes, kept_time(&path, &copy_of(&path)))?;
    }
    for path in created {
        fs::remove_file(&path).map_err(io_error("удалить", &path))?;
        remove_empty_parents(root, &path);
    }
    Ok(result)
}

/// Удаляет копию, из которой всё уже вернулось: иначе копии больших игр копились
/// бы на диске. `backups`: папка с копиями, вне её ничего не удаляется.
pub fn discard(backup: &Backup, backups: &Path) {
    let directory = &backup.directory;
    let is_own = directory.parent() == Some(backups) && directory.join(MANIFEST).is_file();
    if is_own && let Err(error) = fs::remove_dir_all(directory) {
        tracing::warn!(%error, path = %directory.display(), "старая копия не удалена");
    }
}

/// Удаляет файл, который игра создала из файла перевода. Его может и не быть.
pub fn remove_trace(root: &Path, relative: &str) -> Result<(), BackupError> {
    let path = inside(root, relative)?;
    match fs::remove_file(&path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(io_error("удалить", &path)(error))
        }
        _ => Ok(()),
    }
}

/// Убирает папки, которые опустели после удаления файла. Папку, где что-то
/// осталось, Windows удалить не даст, поэтому чужие файлы в безопасности.
fn remove_empty_parents(root: &Path, file: &Path) {
    let parents = file.ancestors().skip(1);
    for folder in parents.take_while(|folder| *folder != root) {
        if fs::remove_dir(folder).is_err() {
            return;
        }
    }
}

/// Стоит ли в игре именно тот перевод, который был установлен.
pub fn is_intact(root: &Path, backup: &Backup) -> Result<bool, BackupError> {
    for file in &backup.files {
        let current = hash_if_exists(&inside(root, &file.relative_path)?)?;
        if current.as_ref() != Some(&file.installed_sha256) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Не осталось ни одного файла перевода: созданные удалены, а на месте
/// изменённых лежат оригиналы или ничего.
pub fn is_undone(root: &Path, backup: &Backup) -> Result<bool, BackupError> {
    for file in &backup.files {
        let current = hash_if_exists(&inside(root, &file.relative_path)?)?;
        if current.is_some() && current != file.original_sha256 {
            return Ok(false);
        }
    }
    Ok(!backup.files.is_empty())
}

/// Windows не даёт открыть на запись exe запущенной программы.
pub fn ensure_not_running(exe: &Path) -> Result<(), BackupError> {
    const SHARING_VIOLATION: i32 = 32;
    match File::options().write(true).open(exe) {
        Err(error) if error.raw_os_error() == Some(SHARING_VIOLATION) => {
            Err(BackupError::GameRunning)
        }
        // Другие причины, например запрет на запись, покажет сама установка.
        _ => Ok(()),
    }
}

/// Можно ли менять папку игры. Узнать это нужно до перевода: он идёт минутами,
/// а файлы игры меняются в самом конце.
pub fn ensure_writable(root: &Path) -> Result<(), BackupError> {
    let probe = root.join(".ldrugt-check");
    File::create(&probe)
        .and_then(|_| fs::remove_file(&probe))
        .map_err(|source| BackupError::ReadOnly {
            path: root.to_path_buf(),
            source,
        })
}

/// Оригинальные файлы игры, в которой уже стоит перевод.
pub struct OriginalFiles<'a> {
    pub root: &'a Path,
    pub backup: &'a Backup,
}

impl OriginalFiles<'_> {
    fn path(&self, relative_path: &str) -> PathBuf {
        let saved = self
            .backup
            .files
            .iter()
            .any(|file| file.relative_path == relative_path);
        if saved {
            self.backup.directory.join(FILES).join(relative_path)
        } else {
            self.root.join(relative_path)
        }
    }
}

impl GameFiles for OriginalFiles<'_> {
    fn read(&self, relative_path: &str) -> Result<Vec<u8>, InspectError> {
        let path = self.path(relative_path);
        fs::read(&path).map_err(InspectError::at(&path))
    }

    fn size(&self, relative_path: &str) -> Result<u64, InspectError> {
        let path = self.path(relative_path);
        let metadata = fs::metadata(&path).map_err(InspectError::at(&path))?;
        Ok(metadata.len())
    }

    /// Без файлов, которые добавил перевод.
    fn list(&self, folder: &str) -> Result<Vec<String>, InspectError> {
        let mut files = list_files(self.root, folder)?;
        files.retain(|path| {
            !self
                .backup
                .files
                .iter()
                .any(|file| file.original_sha256.is_none() && file.relative_path == *path)
        });
        Ok(files)
    }

    fn read_part(
        &self,
        relative_path: &str,
        start: u64,
        length: usize,
    ) -> Result<Vec<u8>, InspectError> {
        read_part(&self.path(relative_path), start, length)
    }
}

fn inside(root: &Path, relative: &str) -> Result<PathBuf, BackupError> {
    let path = Path::new(relative);
    let safe = !relative.is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    if safe {
        Ok(root.join(path))
    } else {
        Err(BackupError::UnsafePath(relative.to_owned()))
    }
}

fn create_parent(path: &Path) -> Result<(), BackupError> {
    let parent = path.parent().unwrap_or(path);
    fs::create_dir_all(parent).map_err(io_error("создать папку", parent))
}

/// Время, которое нужно оставить файлу. По времени файлов `.ini` Unreal решает, не
/// устарели ли настройки игрока, и сбросил бы их после замены.
fn kept_time(path: &Path, original: &Path) -> Option<SystemTime> {
    let is_settings = path
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("ini"));
    let time = is_settings.then(|| fs::metadata(original).and_then(|data| data.modified()));
    time?.ok()
}

/// Заменяет файл целиком: при сбое на его месте останется либо старый, либо
/// новый, но не половина.
fn replace(path: &Path, bytes: &[u8], time: Option<SystemTime>) -> Result<(), BackupError> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".ugt-new");
    let temporary = path.with_file_name(name);
    let written = File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            if let Some(time) = time {
                file.set_modified(time)?;
            }
            file.sync_all()
        })
        .and_then(|()| {
            // Заменить файл «только для чтения» Windows не даёт. Новому файлу
            // эта отметка возвращается.
            let was_read_only = mark_read_only(path, false)?;
            let renamed = fs::rename(&temporary, path);
            if was_read_only {
                mark_read_only(path, true)?;
            }
            renamed
        });
    written.map_err(|error| {
        // Временный файл мог и не появиться, это не важно.
        let _ = fs::remove_file(&temporary);
        io_error("записать", path)(error)
    })
}

/// Ставит или снимает отметку «только для чтения» и говорит, изменилась ли она.
fn mark_read_only(path: &Path, read_only: bool) -> io::Result<bool> {
    let mut permissions = match fs::metadata(path) {
        Ok(metadata) => metadata.permissions(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if permissions.readonly() == read_only {
        return Ok(false);
    }
    permissions.set_readonly(read_only);
    fs::set_permissions(path, permissions).map(|()| true)
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn hash_if_exists(path: &Path) -> Result<Option<String>, BackupError> {
    match hash_file(path) {
        Ok(hash) => Ok(Some(hash)),
        Err(BackupError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn hash_file(path: &Path) -> Result<String, BackupError> {
    let bytes = fs::read(path).map_err(io_error("прочитать", path))?;
    Ok(hash(&bytes))
}
