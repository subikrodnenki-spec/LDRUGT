//! Какие моды нужны игре и откуда они берутся. Версии и суммы закреплены:
//! подменённый или обновлённый на сайте файл не пройдёт проверку.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};
use ugt_core::{Architecture, CancelToken, ScriptingBackend};
use ugt_download::{DownloadError, Wanted};
use zip::ZipArchive;

use crate::{PluginError, io_error};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub name: &'static str,
    pub version: &'static str,
    /// Зачем он нужен: показывается пользователю.
    pub purpose: &'static str,
    pub license: &'static str,
    pub url: &'static str,
    /// Точная копия того же файла в выпусках LDRUGT. Скачивается первой:
    /// официальный сайт медленный и не у всех открывается, поэтому он запасной.
    /// Подменить копию нельзя, сумма проверяется та же.
    pub mirror: Option<&'static str>,
    pub sha256: &'static str,
    pub size_bytes: u64,
}

impl Package {
    /// Откуда скачивать, по порядку.
    fn addresses(&self) -> Vec<&'static str> {
        self.mirror.into_iter().chain([self.url]).collect()
    }
}

const LOADER_PURPOSE: &str = "запускает моды в играх на Unity";

const LOADER_MONO_X64: Package = Package {
    name: "BepInEx",
    version: "5.4.23.6",
    purpose: LOADER_PURPOSE,
    license: "LGPL-2.1",
    url: "https://github.com/BepInEx/BepInEx/releases/download/v5.4.23.6/BepInEx_win_x64_5.4.23.6.zip",
    mirror: None,
    sha256: "6c57a714a892efb4e9e1fef63d608a3391f30ec984031c465404e4ee381a0755",
    size_bytes: 642_076,
};

const LOADER_MONO_X86: Package = Package {
    url: "https://github.com/BepInEx/BepInEx/releases/download/v5.4.23.6/BepInEx_win_x86_5.4.23.6.zip",
    sha256: "a4024dafaca5d3784097e34b3c2921415030c0b461e52f30053ed8914be9622d",
    size_bytes: 641_457,
    ..LOADER_MONO_X64
};

// Для IL2CPP у BepInEx нет готового выпуска на GitHub, который понимал бы
// Unity 6: последний, 6.0.0-pre.2, роняет такие игры при запуске. Авторы
// XUnity.AutoTranslator сами советуют сборки с официального сайта BepInEx.
const LOADER_IL2CPP_X64: Package = Package {
    version: "6.0.0-be.794",
    url: "https://builds.bepinex.dev/projects/bepinex_be/794/BepInEx-Unity.IL2CPP-win-x64-6.0.0-be.794%2B54792c7.zip",
    mirror: Some(
        "https://github.com/subikrodnenki-spec/LDRUGT/releases/download/bepinex-6.0.0-be.794/BepInEx-Unity.IL2CPP-win-x64-6.0.0-be.794.zip",
    ),
    sha256: "0db23e255f957d8c8e1eb5fa4c3a02487b14b9440eb2864abf30e9ec76ca1f60",
    size_bytes: 40_460_870,
    ..LOADER_MONO_X64
};

const LOADER_IL2CPP_X86: Package = Package {
    url: "https://builds.bepinex.dev/projects/bepinex_be/794/BepInEx-Unity.IL2CPP-win-x86-6.0.0-be.794%2B54792c7.zip",
    mirror: Some(
        "https://github.com/subikrodnenki-spec/LDRUGT/releases/download/bepinex-6.0.0-be.794/BepInEx-Unity.IL2CPP-win-x86-6.0.0-be.794.zip",
    ),
    sha256: "926a28ee84976c8c26a45a3dbc706f5ae8abdd019dd0ed6bd3f1beafc1e6bfdc",
    size_bytes: 37_564_750,
    ..LOADER_IL2CPP_X64
};

const TRANSLATOR_MONO: Package = Package {
    name: "XUnity.AutoTranslator",
    version: "5.6.4",
    purpose: "заменяет текст в игре на перевод от LDRUGT",
    license: "MIT",
    url: "https://github.com/bbepis/XUnity.AutoTranslator/releases/download/v5.6.4/XUnity.AutoTranslator-BepInEx-5.6.4.zip",
    mirror: None,
    sha256: "95e242dc842f09ef1fda87c2d3092fcae5e79141c030f32b7a1fb570065865d7",
    size_bytes: 760_364,
};

const TRANSLATOR_IL2CPP: Package = Package {
    url: "https://github.com/bbepis/XUnity.AutoTranslator/releases/download/v5.6.4/XUnity.AutoTranslator-BepInEx-IL2CPP-5.6.4.zip",
    sha256: "0f3419c7c68bb0aa664bb594efeae15ad7c557e912f9d079f59d184282e7af6d",
    size_bytes: 764_228,
    ..TRANSLATOR_MONO
};

/// Пакеты для игры. `loader_present`: `BepInEx` в ней уже поставил сам
/// пользователь, тогда нужен только переводчик.
#[must_use]
pub fn required(
    backend: ScriptingBackend,
    architecture: Architecture,
    loader_present: bool,
) -> Vec<Package> {
    let loader = match (backend, architecture) {
        (ScriptingBackend::Mono, Architecture::X64) => LOADER_MONO_X64,
        (ScriptingBackend::Mono, Architecture::X86) => LOADER_MONO_X86,
        (ScriptingBackend::Il2cpp, Architecture::X64) => LOADER_IL2CPP_X64,
        (ScriptingBackend::Il2cpp, Architecture::X86) => LOADER_IL2CPP_X86,
    };
    let translator = match backend {
        ScriptingBackend::Mono => TRANSLATOR_MONO,
        ScriptingBackend::Il2cpp => TRANSLATOR_IL2CPP,
    };
    if loader_present {
        vec![translator]
    } else {
        vec![loader, translator]
    }
}

/// Откуда берутся архивы модов.
pub trait PackageSource: Send + Sync {
    /// Возвращает проверенный архив. `advance` получает число новых байтов.
    fn fetch(
        &self,
        package: &Package,
        cancel: &CancelToken,
        advance: &mut dyn FnMut(u64),
    ) -> Result<Vec<u8>, PluginError>;

    /// Архив с библиотеками Unity этой версии: с ними `BepInEx` 6 готовит игру
    /// при первом запуске. `None`, если его нет или он не скачался: моды
    /// работают и без него.
    fn unity_libraries(&self, version: &str) -> Option<Vec<u8>>;
}

/// Официальные страницы модов. Скачанное хранится в папке данных UGT, поэтому
/// для следующей игры интернет не нужен.
pub struct OfficialReleases {
    pub cache: PathBuf,
}

impl PackageSource for OfficialReleases {
    fn fetch(
        &self,
        package: &Package,
        cancel: &CancelToken,
        advance: &mut dyn FnMut(u64),
    ) -> Result<Vec<u8>, PluginError> {
        let saved = self.cache.join(format!("{}.zip", package.sha256));
        if let Ok(bytes) = fs::read(&saved)
            && is_genuine(&bytes, package)
        {
            advance(package.size_bytes);
            return Ok(bytes);
        }
        create_folder(&self.cache)?;
        // Прерванное скачивание в следующий раз продолжится.
        let unfinished = saved.with_extension("part");
        download(package, &unfinished, cancel, advance)?;
        fs::rename(&unfinished, &saved).map_err(io_error("записать", &saved))?;
        tracing::info!(name = package.name, version = package.version, "мод скачан");
        fs::read(&saved).map_err(io_error("прочитать", &saved))
    }

    fn unity_libraries(&self, version: &str) -> Option<Vec<u8>> {
        let saved = self.cache.join(format!("unity-{version}.zip"));
        if let Ok(bytes) = fs::read(&saved)
            && are_libraries(&bytes)
        {
            return Some(bytes);
        }
        let url = format!("{UNITY_LIBRARIES}{version}.zip");
        let bytes = (0..LIBRARY_ATTEMPTS).find_map(|_| {
            ugt_download::download_small(&url, LARGEST_LIBRARIES)
                .inspect_err(|error| tracing::warn!(%error, version, "библиотеки Unity не скачаны"))
                .ok()
                .filter(|bytes| are_libraries(bytes))
        })?;
        if let Err(error) = create_folder(&self.cache)
            .and_then(|()| fs::write(&saved, &bytes).map_err(io_error("записать", &saved)))
        {
            // Они уже в памяти, просто в следующий раз скачаются снова.
            tracing::warn!(%error, "библиотеки Unity не сохранены");
        }
        Some(bytes)
    }
}

/// Отсюда же их взял бы сам `BepInEx` при первом запуске игры.
const UNITY_LIBRARIES: &str = "https://unity.bepinex.dev/libraries/";
const LIBRARY_ATTEMPTS: usize = 2;
const LARGEST_LIBRARIES: u64 = 20 * 1024 * 1024;

/// Суммы этих архивов заранее неизвестны, версий Unity сотни. Поэтому
/// проверяется, что внутри только библиотеки, без вложенных папок.
fn are_libraries(bytes: &[u8]) -> bool {
    ZipArchive::new(Cursor::new(bytes)).is_ok_and(|archive| {
        !archive.is_empty()
            && archive
                .file_names()
                .all(|name| name.is_ok_and(|name| is_library(&name)))
    })
}

fn is_genuine(bytes: &[u8], package: &Package) -> bool {
    format!("{:x}", Sha256::digest(bytes)) == package.sha256
}

fn create_folder(path: &Path) -> Result<(), PluginError> {
    fs::create_dir_all(path).map_err(io_error("создать папку", path))
}

fn download(
    package: &Package,
    path: &Path,
    cancel: &CancelToken,
    advance: &mut dyn FnMut(u64),
) -> Result<(), PluginError> {
    let wanted = Wanted {
        addresses: &package.addresses(),
        sha256: package.sha256,
        size_bytes: package.size_bytes,
    };
    ugt_download::fetch(wanted, path, cancel, advance).map_err(|error| match error {
        DownloadError::Cancelled => PluginError::Cancelled,
        DownloadError::WrongSize | DownloadError::WrongSum => {
            PluginError::WrongChecksum(package.name)
        }
        DownloadError::Write(source) => io_error("записать", path)(source),
        error @ DownloadError::Network(_) => PluginError::Download {
            name: package.name,
            reason: error.to_string(),
        },
    })
}

fn is_library(name: &str) -> bool {
    name.ends_with(".dll") && !name.contains(['/', '\\', ':'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_match_the_game_and_come_only_from_official_sites() {
        for backend in [ScriptingBackend::Mono, ScriptingBackend::Il2cpp] {
            for architecture in [Architecture::X64, Architecture::X86] {
                let packages = required(backend, architecture, false);
                assert_eq!(packages.len(), 2);
                assert!(packages[0].url.contains(architecture.as_str()));
                for package in &packages {
                    assert_eq!(
                        package.url.contains("IL2CPP"),
                        backend == ScriptingBackend::Il2cpp
                    );
                    assert_eq!(package.sha256.len(), 64);
                    // Сначала своя копия, официальный сайт последним.
                    let first = package.mirror.unwrap_or(package.url);
                    assert_eq!(package.addresses().first(), Some(&first));
                    assert_eq!(package.addresses().last(), Some(&package.url));
                    assert!(package.mirror.is_none_or(|mirror| {
                        mirror.starts_with("https://github.com/subikrodnenki-spec/LDRUGT/releases/")
                            && mirror.contains(architecture.as_str())
                    }));
                    assert!(
                        [
                            "https://github.com/BepInEx/BepInEx/",
                            "https://github.com/bbepis/XUnity.AutoTranslator/",
                            "https://builds.bepinex.dev/projects/bepinex_be/",
                        ]
                        .iter()
                        .any(|site| package.url.starts_with(site))
                    );
                }
                assert_eq!(required(backend, architecture, true), packages[1..]);
            }
        }
    }

    #[test]
    fn damaged_saved_archive_is_not_used() {
        let dir = tempfile::tempdir().expect("временная папка");
        // Адрес не https: до сети дело не дойдёт, а испорченный файл не вернётся.
        let package = Package {
            url: "http://127.0.0.1:1/нет",
            ..TRANSLATOR_MONO
        };
        fs::write(
            dir.path().join(format!("{}.zip", package.sha256)),
            "не архив",
        )
        .expect("файл пишется");
        let source = OfficialReleases {
            cache: dir.path().to_path_buf(),
        };
        let result = source.fetch(&package, &CancelToken::default(), &mut |_| {});
        assert!(matches!(result, Err(PluginError::Download { .. })));
    }

    #[test]
    fn genuine_saved_archive_needs_no_internet() {
        let dir = tempfile::tempdir().expect("временная папка");
        let package = Package {
            url: "http://127.0.0.1:1/нет",
            // Сумма слова «мод».
            sha256: Box::leak(format!("{:x}", Sha256::digest("мод")).into_boxed_str()),
            size_bytes: 6,
            ..TRANSLATOR_MONO
        };
        fs::write(dir.path().join(format!("{}.zip", package.sha256)), "мод").expect("файл пишется");
        let source = OfficialReleases {
            cache: dir.path().to_path_buf(),
        };
        let mut seen = 0;
        let bytes = source
            .fetch(&package, &CancelToken::default(), &mut |count| {
                seen += count
            })
            .expect("архив на месте");
        assert_eq!((bytes.as_slice(), seen), ("мод".as_bytes(), 6));
    }

    #[test]
    fn only_plain_libraries_are_accepted() {
        let archive = |names: &[&str]| {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for name in names {
                zip.start_file(*name, zip::write::SimpleFileOptions::default())
                    .expect("файл добавляется");
            }
            zip.finish().expect("архив готов").into_inner()
        };
        assert!(are_libraries(&archive(&[
            "UnityEngine.dll",
            "UnityEngine.UI.dll"
        ])));
        for bad in [
            &["run.exe"][..],
            &["../a.dll"],
            &["a/b.dll"],
            &["C:a.dll"],
            &[],
        ] {
            assert!(!are_libraries(&archive(bad)), "{bad:?}");
        }
        assert!(!are_libraries(b"<html>"));
    }
}
