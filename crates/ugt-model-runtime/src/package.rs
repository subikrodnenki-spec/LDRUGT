use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::SMART;

pub(crate) const MANIFEST: &str = "model.json";

const HUGE: u64 = 1 << 30;

/// Номер указаний для умной модели. Меняется вместе с ними: старые черновики
/// после этого считаются устаревшими.
const WORDING: &str = "r2";

#[derive(Debug, Error)]
pub enum ModelError {
    #[error("модель перевода ещё не скачана: это делается на вкладке «Модели»")]
    NotFound(PathBuf),
    #[error("не удалось прочитать файл модели «{}»: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("описание модели «{}» повреждено: {reason}", path.display())]
    BadManifest { path: PathBuf, reason: String },
    #[error("файл модели «{}» повреждён или изменён, скачайте модель заново", .0.display())]
    Damaged(PathBuf),
    #[error("модель не запустилась: {0}")]
    Load(String),
    #[error("модель не скачалась: {0}")]
    Download(String),
    #[error("скачивание отменено")]
    Cancelled,
    #[error("не удалось записать «{}»: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
}

/// Описание модели, которое лежит рядом с её файлами.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub source_lang: String,
    pub target_lang: String,
    pub license: String,
    pub source: String,
    pub files: Vec<ModelFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFile {
    pub name: String,
    pub size_bytes: u64,
    pub sha256: String,
}

/// Модель на диске.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPackage {
    pub directory: PathBuf,
    pub manifest: Manifest,
}

impl ModelPackage {
    /// Ищет модель в папках `models` по порядку.
    pub fn find(folders: &[PathBuf], name: &str) -> Result<Self, ModelError> {
        let directory = folders
            .iter()
            .map(|folder| folder.join(name))
            .find(|directory| directory.join(MANIFEST).is_file())
            .ok_or_else(|| {
                ModelError::NotFound(folders.first().map(|f| f.join(name)).unwrap_or_default())
            })?;
        let path = directory.join(MANIFEST);
        let bytes = fs::read(&path).map_err(|source| ModelError::Read {
            path: path.clone(),
            source,
        })?;
        let bad = |reason: String| ModelError::BadManifest {
            path: path.clone(),
            reason,
        };
        let manifest: Manifest =
            serde_json::from_slice(&bytes).map_err(|error| bad(error.to_string()))?;
        for file in &manifest.files {
            let mut parts = Path::new(&file.name).components().peekable();
            if parts.peek().is_none() || !parts.all(|part| matches!(part, Component::Normal(_))) {
                return Err(bad(format!("недопустимое имя файла «{}»", file.name)));
            }
        }
        Ok(Self {
            directory,
            manifest,
        })
    }

    #[must_use]
    pub fn size_bytes(&self) -> u64 {
        self.manifest.files.iter().map(|file| file.size_bytes).sum()
    }

    /// Название и версия: записываются рядом с каждым переводом.
    #[must_use]
    pub fn version(&self) -> String {
        let Manifest { name, version, .. } = &self.manifest;
        if *name == SMART.name {
            format!("{name} {version} {WORDING}")
        } else {
            format!("{name} {version}")
        }
    }

    /// Файл модели с подходящим именем.
    pub(crate) fn file(&self, wanted: impl Fn(&str) -> bool) -> Option<PathBuf> {
        self.manifest
            .files
            .iter()
            .find(|file| wanted(&file.name))
            .map(|file| self.directory.join(&file.name))
    }

    /// Сверяет размер и сумму каждого файла с описанием. У файлов на несколько
    /// гигабайтов здесь сверяется только размер: их сумма проверена сразу после
    /// скачивания, а считать её при каждом запуске слишком долго.
    pub fn verify(&self) -> Result<(), ModelError> {
        for expected in &self.manifest.files {
            let path = self.directory.join(&expected.name);
            if expected.size_bytes > HUGE {
                let size = fs::metadata(&path)
                    .map_err(|source| ModelError::Read {
                        path: path.clone(),
                        source,
                    })?
                    .len();
                if size != expected.size_bytes {
                    return Err(ModelError::Damaged(path));
                }
                continue;
            }
            let (sha256, size) = hash_file(&path).map_err(|source| ModelError::Read {
                path: path.clone(),
                source,
            })?;
            if size != expected.size_bytes || sha256 != expected.sha256 {
                return Err(ModelError::Damaged(path));
            }
        }
        Ok(())
    }
}

/// SHA-256 и размер файла.
pub(crate) fn hash_file(path: &Path) -> io::Result<(String, u64)> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut size = 0;
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok((format!("{:x}", hasher.finalize()), size));
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_model(folder: &Path, file_name: &str) {
        let directory = folder.join("test");
        fs::create_dir_all(&directory).expect("папка создаётся");
        fs::write(directory.join("model.bin"), "веса").expect("файл пишется");
        let manifest = Manifest {
            name: "test".to_owned(),
            version: "1".to_owned(),
            source_lang: "en".to_owned(),
            target_lang: "ru".to_owned(),
            license: "Apache-2.0".to_owned(),
            source: String::new(),
            files: vec![ModelFile {
                name: file_name.to_owned(),
                size_bytes: 8,
                sha256: format!("{:x}", Sha256::digest("веса")),
            }],
        };
        let json = serde_json::to_vec(&manifest).expect("описание сериализуется");
        fs::write(directory.join(MANIFEST), json).expect("файл пишется");
    }

    #[test]
    fn model_is_found_in_later_folder_and_damage_is_noticed() {
        let dir = tempfile::tempdir().expect("временная папка");
        write_model(dir.path(), "model.bin");
        let folders = [dir.path().join("нет такой"), dir.path().to_path_buf()];
        let model = ModelPackage::find(&folders, "test").expect("модель находится");
        model.verify().expect("файлы целы");

        fs::write(model.directory.join("model.bin"), "весы").expect("файл пишется");
        assert!(matches!(model.verify(), Err(ModelError::Damaged(_))));
        assert!(matches!(
            ModelPackage::find(&folders, "другая"),
            Err(ModelError::NotFound(_))
        ));
    }

    #[test]
    fn manifest_cannot_point_outside_model_folder() {
        let dir = tempfile::tempdir().expect("временная папка");
        write_model(dir.path(), "../model.bin");
        assert!(matches!(
            ModelPackage::find(&[dir.path().to_path_buf()], "test"),
            Err(ModelError::BadManifest { .. })
        ));
    }
}
