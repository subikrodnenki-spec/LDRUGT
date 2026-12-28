//! Модель, которую можно скачать: откуда она берётся и как ставится. Версии и
//! суммы закреплены, поэтому подменённый файл не пройдёт проверку.

use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use ugt_core::CancelToken;
use ugt_download::{DownloadError, Wanted};
use zip::ZipArchive;

use crate::llama::SERVER;
use crate::package::{MANIFEST, Manifest, ModelError, ModelFile};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteFile {
    pub url: &'static str,
    pub sha256: &'static str,
    pub size_bytes: u64,
}

/// То, что можно скачать: модель, при необходимости с программой, которая её
/// запускает, или отдельно программа для видеокарт NVIDIA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    pub name: &'static str,
    pub version: &'static str,
    pub license: &'static str,
    /// Страница модели.
    pub source: &'static str,
    /// Файлы самой модели и их имена.
    pub plain: &'static [(&'static str, RemoteFile)],
    /// Архивы программы.
    pub engine: &'static [RemoteFile],
}

include!("smart.rs");

const ENGINE_FOLDER: &str = "engine";
/// Больше программа не занимает даже распакованной.
const MAX_ENGINE: u64 = 1500 * 1024 * 1024;
/// Сколько места на диске оставить другим программам.
const SPARE_SPACE: u64 = 500 * 1024 * 1024;

impl Offer {
    #[must_use]
    pub fn size_bytes(&self) -> u64 {
        self.files().map(|file| file.size_bytes).sum()
    }

    pub fn files(&self) -> impl Iterator<Item = RemoteFile> {
        let plain = self.plain.iter().map(|(_, file)| *file);
        plain.chain(self.engine.iter().copied())
    }

    /// Сколько места нужно на диске: архивы ещё лежат рядом, пока из них достают
    /// файлы, а они больше самих архивов.
    #[must_use]
    pub fn space_bytes(&self) -> u64 {
        let archives: u64 = self.engine.iter().map(|file| file.size_bytes).sum();
        self.size_bytes() + archives * 3 / 2 + SPARE_SPACE
    }

    /// Начато ли скачивание в этой папке.
    #[must_use]
    pub fn is_started(&self, models: &Path) -> bool {
        self.unfinished(models).is_dir()
    }

    fn unfinished(&self, models: &Path) -> PathBuf {
        models.join(format!("{}.part", self.name))
    }

    /// Скачивает модель в папку `models`. Прерванное скачивание в следующий раз
    /// продолжится. `advance` получает число готовых байтов.
    pub fn install(
        &self,
        models: &Path,
        cancel: &CancelToken,
        advance: &mut dyn FnMut(u64),
    ) -> Result<(), ModelError> {
        let ready = models.join(self.name);
        let unfinished = self.unfinished(models);
        create_folder(&unfinished)?;
        if !self.engine.is_empty() {
            create_folder(&unfinished.join(ENGINE_FOLDER))?;
        }

        let (mut files, mut archives) = (Vec::new(), Vec::new());
        for (index, archive) in self.engine.iter().enumerate() {
            let path = unfinished.join(format!("engine{index}.zip"));
            fetch(*archive, &path, cancel, advance)?;
            files.extend(unpack(&path, &unfinished)?);
            // Удаляются архивы в самом конце: иначе после перерыва их пришлось бы
            // скачивать заново.
            archives.push(path);
        }
        if !self.engine.is_empty() && !files.iter().any(|file| file.name.ends_with(SERVER)) {
            return Err(ModelError::Download(
                "в архиве нет нужной программы".to_owned(),
            ));
        }
        for (name, remote) in self.plain {
            let path = unfinished.join(name);
            fetch(*remote, &path, cancel, advance)?;
            files.push(ModelFile {
                name: (*name).to_owned(),
                size_bytes: remote.size_bytes,
                sha256: remote.sha256.to_owned(),
            });
        }

        for archive in archives {
            fs::remove_file(&archive).map_err(write_error(&archive))?;
        }

        let manifest = Manifest {
            name: self.name.to_owned(),
            version: self.version.to_owned(),
            source_lang: "en".to_owned(),
            target_lang: "ru".to_owned(),
            license: self.license.to_owned(),
            source: self.source.to_owned(),
            files,
        };
        let json = serde_json::to_vec_pretty(&manifest)
            .map_err(|error| ModelError::Download(error.to_string()))?;
        let path = unfinished.join(MANIFEST);
        fs::write(&path, json).map_err(write_error(&path))?;
        if ready.exists() {
            fs::remove_dir_all(&ready).map_err(write_error(&ready))?;
        }
        fs::rename(&unfinished, &ready).map_err(write_error(&ready))?;
        tracing::info!(model = self.name, "модель скачана");
        Ok(())
    }
}

/// Скачивает файл и сверяет его сумму. Начатое раньше продолжается.
fn fetch(
    remote: RemoteFile,
    path: &Path,
    cancel: &CancelToken,
    advance: &mut dyn FnMut(u64),
) -> Result<(), ModelError> {
    let wanted = Wanted {
        addresses: &[remote.url],
        sha256: remote.sha256,
        size_bytes: remote.size_bytes,
    };
    ugt_download::fetch(wanted, path, cancel, advance).map_err(|error| match error {
        DownloadError::Cancelled => ModelError::Cancelled,
        DownloadError::Write(source) => write_error(path)(source),
        other => ModelError::Download(other.to_string()),
    })
}

/// Достаёт сервер и его библиотеки. Остальные программы архива не нужны.
fn unpack(archive: &Path, folder: &Path) -> Result<Vec<ModelFile>, ModelError> {
    let broken = |error: String| ModelError::Download(format!("архив повреждён: {error}"));
    let file = File::open(archive).map_err(write_error(archive))?;
    let mut archive =
        ZipArchive::new(BufReader::new(file)).map_err(|error| broken(error.to_string()))?;
    let mut files = Vec::new();
    let mut left = MAX_ENGINE;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| broken(error.to_string()))?;
        // Берётся только имя: файл не сможет попасть в другую папку.
        let Some(name) = entry
            .enclosed_name()
            .and_then(|path| path.file_name()?.to_str().map(str::to_owned))
        else {
            continue;
        };
        if entry.is_dir()
            || !(name == SERVER || name.ends_with(".dll") || name.starts_with("LICENSE"))
        {
            continue;
        }
        let mut bytes = Vec::new();
        entry
            .by_ref()
            .take(left + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| broken(error.to_string()))?;
        left = left
            .checked_sub(bytes.len() as u64)
            .ok_or_else(|| broken("он слишком большой".to_owned()))?;
        let name = format!("{ENGINE_FOLDER}/{name}");
        let path = folder.join(&name);
        fs::write(&path, &bytes).map_err(write_error(&path))?;
        files.push(ModelFile {
            name,
            size_bytes: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(&bytes)),
        });
    }
    Ok(files)
}

fn create_folder(path: &Path) -> Result<(), ModelError> {
    fs::create_dir_all(path).map_err(write_error(path))
}

fn write_error(path: &Path) -> impl FnOnce(io::Error) -> ModelError + '_ {
    move |source| ModelError::Write {
        path: path.to_path_buf(),
        source,
    }
}
