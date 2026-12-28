//! Папка игры: какие моды в ней уже есть, что добавить и что убрать.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use memchr::memmem;
use serde::Serialize;
use ugt_core::{Architecture, Backup, BuiltFile, GameId, ScriptingBackend};
use ugt_font_engine::{BUNDLED, LICENSE};

use crate::config;
use crate::packages::Package;
use crate::unpack::unpack;
use crate::{PluginError, io_error};

const TRANSLATOR: &str = "BepInEx/plugins/XUnity.AutoTranslator";
const TRANSLATOR_CORE: &str =
    "BepInEx/plugins/XUnity.AutoTranslator/XUnity.AutoTranslator.Plugin.Core.dll";
/// Переводчики из архива отправляют текст в интернет, поэтому в игру они не
/// попадают. Вместо них ставится собственный: он спрашивает только UGT.
const ENDPOINTS: &str = "BepInEx/plugins/XUnity.AutoTranslator/Translators/";
const LOCAL_ENDPOINT: &str = "BepInEx/plugins/XUnity.AutoTranslator/Translators/UgtServer.dll";
const LOCAL_ENDPOINT_LIBRARY: &[u8] = include_bytes!("../../../mod/server/UgtServer.dll");
/// Настройки второй части мода: она создаёт их при первом запуске.
const REDIRECTOR_CONFIG: &str = "BepInEx/config/gravydevsupreme.xunity.resourceredirector.cfg";
/// Собственное дополнение UGT: папка `mod`, собирается `build-mod.ps1`.
const TEXT_ADDON_FOLDER: &str = "BepInEx/plugins/UGT/";
const TEXT_ADDON: &str = "UgtText.dll";
const TEXT_ADDON_MONO: &[u8] = include_bytes!("../../../mod/UgtText.dll");
const TEXT_ADDON_IL2CPP: &[u8] = include_bytes!("../../../mod/il2cpp/UgtText.dll");
/// Без этого исправления `BepInEx` не запускает моды в 32-разрядных играх на
/// IL2CPP: `mod/il2cpp/ShortFields.cs`.
const X86_FIX: &str = "BepInEx/patchers/UGT/UgtX86.dll";
const X86_FIX_LIBRARY: &[u8] = include_bytes!("../../../mod/il2cpp/UgtX86.dll");
const TRANSLATIONS: &str = "BepInEx/Translation";
const UNITY_LIBRARIES: &str = "BepInEx/unity-libs/";

/// Что умеет дополнение в этой игре.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAddon {
    /// Следит, чтобы перевод был виден целиком.
    Fit,
    /// Ещё и подбирает шрифт, если в шрифте игры нет русских букв. Нужен
    /// TextMesh Pro.
    FitAndFonts,
}

/// Папка игры глазами мода.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Workspace {
    /// Подходящий `BepInEx` уже стоит.
    pub loader_present: bool,
    /// Настройки загрузчика остались рядом с модами пользователя.
    pub loader_config_present: bool,
    pub backend: ScriptingBackend,
    pub architecture: Architecture,
    /// Исправление для 32-разрядных игр осталось от прошлой установки вместе с
    /// загрузчиком, который нужен модам пользователя.
    pub x86_fix_present: bool,
    /// Пусто, если дополнению в этой игре не с чем работать.
    pub text_addon: Option<TextAddon>,
}

impl Workspace {
    /// Отказывается от игр, где наш мод столкнулся бы с чужим.
    pub fn inspect(
        root: &Path,
        backend: ScriptingBackend,
        architecture: Architecture,
    ) -> Result<Self, PluginError> {
        let has = |path: &str| root.join(path).exists();
        let text_addon = match backend {
            ScriptingBackend::Mono => mono_addon(root)?,
            ScriptingBackend::Il2cpp => Some(il2cpp_addon(root)?),
        };
        if has(TRANSLATOR) || has(config::TRANSLATOR_CONFIG) {
            return Err(PluginError::OtherMod("мод XUnity.AutoTranslator"));
        }
        if has("MelonLoader") {
            return Err(PluginError::OtherMod("загрузчик модов MelonLoader"));
        }
        let (loader, other) = match backend {
            ScriptingBackend::Mono => ("BepInEx/core/BepInEx.dll", "BepInEx/core/BepInEx.Core.dll"),
            ScriptingBackend::Il2cpp => (
                "BepInEx/core/BepInEx.Unity.IL2CPP.dll",
                "BepInEx/core/BepInEx.dll",
            ),
        };
        if has(loader) {
            return Ok(Self {
                loader_present: true,
                loader_config_present: true,
                backend,
                architecture,
                x86_fix_present: root.join(X86_FIX).is_file(),
                text_addon,
            });
        }
        if has(other) {
            return Err(PluginError::OtherMod("другая версия BepInEx"));
        }
        if has("winhttp.dll") || has("doorstop_config.ini") {
            return Err(PluginError::OtherMod("другой загрузчик модов"));
        }
        Ok(Self {
            loader_present: false,
            loader_config_present: has(config::LOADER_CONFIG),
            backend,
            architecture,
            x86_fix_present: false,
            text_addon,
        })
    }
}

/// Папка `Игра_Data`.
fn data_folder(root: &Path) -> Result<Option<PathBuf>, PluginError> {
    for entry in fs::read_dir(root).map_err(io_error("прочитать папку", root))? {
        let entry = entry.map_err(io_error("прочитать папку", root))?;
        if entry.file_name().to_string_lossy().ends_with("_Data") {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// Библиотеки игры на Mono лежат в `Игра_Data/Managed`, и по ним видно, какими
/// надписями она пользуется.
fn mono_addon(root: &Path) -> Result<Option<TextAddon>, PluginError> {
    let Some(data) = data_folder(root)? else {
        return Ok(None);
    };
    let has = |library: &str| data.join("Managed").join(library).is_file();
    Ok(if !has("UnityEngine.CoreModule.dll") {
        None
    } else if has("Unity.TextMeshPro.dll") {
        Some(TextAddon::FitAndFonts)
    } else {
        has("UnityEngine.UI.dll").then_some(TextAddon::Fit)
    })
}

/// В игре на IL2CPP от библиотек остались только имена.
fn il2cpp_addon(root: &Path) -> Result<TextAddon, PluginError> {
    let Some(data) = data_folder(root)? else {
        return Ok(TextAddon::Fit);
    };
    let path = data.join("il2cpp_data/Metadata/global-metadata.dat");
    let names = match fs::read(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(TextAddon::Fit),
        names => names.map_err(io_error("прочитать", &path))?,
    };
    Ok(
        if memmem::find(&names, b"\0Unity.TextMeshPro.dll\0").is_some() {
            TextAddon::FitAndFonts
        } else {
            TextAddon::Fit
        },
    )
}

/// Библиотеки Unity, которые нужны `BepInEx` 6 при первом запуске игры.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Libraries {
    /// Версия Unity: `2021.3.45`.
    pub version: String,
    /// `None`, если скачать их не удалось.
    pub archive: Option<Vec<u8>>,
}

impl Libraries {
    /// Версия без окончания: `2021.3.45f1` это `2021.3.45`.
    #[must_use]
    pub fn version(engine_version: &str) -> Option<String> {
        let mut parts = engine_version.splitn(3, '.');
        let number = |part: &str| part.parse::<u32>().ok();
        let major = number(parts.next()?)?;
        let minor = number(parts.next()?)?;
        let last = parts.next()?;
        let end = last.find(|c: char| !c.is_ascii_digit());
        let build = number(&last[..end.unwrap_or(last.len())])?;
        Some(format!("{major}.{minor}.{build}"))
    }
}

/// Готовит файлы для папки игры из скачанных архивов. `libraries`: для
/// загрузчика, который ставится в игру на IL2CPP.
pub fn assemble(
    game: GameId,
    workspace: Workspace,
    archives: &[(Package, Vec<u8>)],
    libraries: Option<Libraries>,
) -> Result<Vec<BuiltFile>, PluginError> {
    let mut files = Vec::new();
    for (package, bytes) in archives {
        files.extend(unpack(package.name, bytes, is_needed)?);
    }
    let has = |path: &str| files.iter().any(|file| file.relative_path == path);
    if !has(TRANSLATOR_CORE) || !(workspace.loader_present || has("winhttp.dll")) {
        return Err(PluginError::Archive {
            name: "мода",
            reason: "в нём нет нужных файлов".to_owned(),
        });
    }
    files.push(text_file(
        config::TRANSLATOR_CONFIG,
        &config::translator(game),
    ));
    files.push(BuiltFile {
        relative_path: LOCAL_ENDPOINT.to_owned(),
        bytes: LOCAL_ENDPOINT_LIBRARY.to_vec(),
    });
    if let Some(addon) = workspace.text_addon {
        let library = match workspace.backend {
            ScriptingBackend::Mono => TEXT_ADDON_MONO,
            ScriptingBackend::Il2cpp => TEXT_ADDON_IL2CPP,
        };
        let mut add = |name: String, bytes: &[u8]| {
            files.push(BuiltFile {
                relative_path: format!("{TEXT_ADDON_FOLDER}{name}"),
                bytes: bytes.to_vec(),
            });
        };
        add(TEXT_ADDON.to_owned(), library);
        // Нужны дополнению, если в шрифте игры нет русских букв.
        if addon == TextAddon::FitAndFonts {
            for (name, bytes) in BUNDLED.iter().chain([&LICENSE]) {
                add(format!("fonts/{name}"), bytes);
            }
        }
    }
    if workspace.backend == ScriptingBackend::Il2cpp
        && workspace.architecture == Architecture::X86
        && !workspace.x86_fix_present
    {
        files.push(BuiltFile {
            relative_path: X86_FIX.to_owned(),
            bytes: X86_FIX_LIBRARY.to_vec(),
        });
    }
    if !workspace.loader_present && !workspace.loader_config_present {
        let has_no_libraries = libraries.as_ref().is_some_and(|it| it.archive.is_none());
        let ending = if has_no_libraries {
            config::NO_LIBRARIES
        } else {
            ""
        };
        files.push(text_file(
            config::LOADER_CONFIG,
            &format!("{}{ending}", config::LOADER),
        ));
    }
    if let Some(Libraries {
        version,
        archive: Some(bytes),
    }) = libraries
        && !workspace.loader_present
    {
        // Архив с таким именем `BepInEx` берёт вместо скачивания.
        files.push(BuiltFile {
            relative_path: format!("{UNITY_LIBRARIES}{version}.zip"),
            bytes,
        });
    }
    Ok(files)
}

fn is_needed(path: &str) -> bool {
    let is_document = path == "changelog.txt" || path.ends_with(".md") || path.ends_with(".xml");
    !is_document && !path.starts_with(ENDPOINTS)
}

fn text_file(path: &str, text: &str) -> BuiltFile {
    BuiltFile {
        relative_path: path.to_owned(),
        bytes: text.as_bytes().to_vec(),
    }
}

/// Что получилось при уборке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cleaned {
    /// `BepInEx` оставлен: им пользуются моды, которые добавил пользователь.
    pub kept_loader: bool,
}

/// Убирает то, что моды создали во время игры. Вызывается до удаления
/// установленных файлов и убирает из списка `backup` те, что ещё нужны чужим
/// модам. Накопленные переводы сохраняются рядом с резервной копией.
///
/// `renewing`: мод сейчас же поставят снова. Свой загрузчик тогда ставится
/// заново, даже если им пользуются чужие моды: иначе UGT забыл бы, что он свой,
/// и потом не убрал бы его.
pub fn clean_up(root: &Path, backup: &mut Backup, renewing: bool) -> Result<Cleaned, PluginError> {
    let ours: HashSet<String> = backup
        .files
        .iter()
        .map(|file| file.relative_path.to_lowercase())
        .collect();
    let installed_loader = ours.contains("winhttp.dll");
    let has_neighbours = installed_loader && has_other_mods(root, &ours)?;
    let kept_loader = has_neighbours && !renewing;

    let translations = root.join(TRANSLATIONS);
    if translations.is_dir() {
        copy_folder(&translations, &backup.directory.join("Translation"))?;
        remove_folder(&translations)?;
    }
    // Плагин переписывает свои настройки при каждом запуске, поэтому сумма
    // файла уже не та, что при установке.
    remove_file(&root.join(config::TRANSLATOR_CONFIG))?;
    remove_file(&root.join(REDIRECTOR_CONFIG))?;
    backup
        .files
        .retain(|file| file.relative_path != config::TRANSLATOR_CONFIG);

    if has_neighbours && renewing {
        // Здесь могут быть и настройки, которые нужны чужим модам.
        backup
            .files
            .retain(|file| file.relative_path != config::LOADER_CONFIG);
    }
    if installed_loader && !has_neighbours {
        // `patchers` загрузчик создаёт пустой; чужих файлов там нет, это уже
        // проверил `has_other_mods`.
        for folder in ["config", "cache", "interop", "unity-libs", "patchers"] {
            remove_folder(&root.join("BepInEx").join(folder))?;
        }
        backup.files.retain(|file| {
            ![config::LOADER_CONFIG, X86_FIX].contains(&file.relative_path.as_str())
                && !file.relative_path.starts_with(UNITY_LIBRARIES)
        });
        for path in list_files(&root.join("BepInEx"), false)? {
            if path.extension().is_some_and(|extension| extension == "log") {
                remove_file(&path)?;
            }
        }
    }
    if kept_loader {
        // Исправление для 32-разрядных игр остаётся вместе с загрузчиком: без
        // него чужие моды перестали бы работать.
        backup.files.retain(|file| {
            file.relative_path.starts_with("BepInEx/plugins/XUnity.")
                || file.relative_path.ends_with("/XUnity.Common.dll")
                || file.relative_path.starts_with(TEXT_ADDON_FOLDER)
        });
    }
    Ok(Cleaned { kept_loader })
}

/// Есть ли в папках модов файлы, которых UGT не ставил.
fn has_other_mods(root: &Path, ours: &HashSet<String>) -> Result<bool, PluginError> {
    for folder in ["BepInEx/plugins", "BepInEx/patchers"] {
        for path in list_files(&root.join(folder), true)? {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            let relative = relative.to_string_lossy().replace('\\', "/").to_lowercase();
            if !ours.contains(&relative) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn list_files(folder: &Path, deep: bool) -> Result<Vec<PathBuf>, PluginError> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error("прочитать папку", folder)(error)),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io_error("прочитать папку", folder))?;
        // Ссылки на другие папки здесь не считаются папками: в них не заходим.
        let kind = entry
            .file_type()
            .map_err(io_error("прочитать папку", folder))?;
        if !kind.is_dir() {
            files.push(entry.path());
        } else if deep {
            files.extend(list_files(&entry.path(), true)?);
        }
    }
    Ok(files)
}

fn copy_folder(from: &Path, to: &Path) -> Result<(), PluginError> {
    for path in list_files(from, true)? {
        let copy = to.join(path.strip_prefix(from).unwrap_or(&path));
        let folder = copy.parent().unwrap_or(to);
        fs::create_dir_all(folder).map_err(io_error("создать папку", folder))?;
        fs::copy(&path, &copy).map_err(io_error("скопировать", &path))?;
    }
    Ok(())
}

fn remove_folder(path: &Path) -> Result<(), PluginError> {
    ignore_missing(fs::remove_dir_all(path)).map_err(io_error("удалить", path))
}

fn remove_file(path: &Path) -> Result<(), PluginError> {
    ignore_missing(fs::remove_file(path)).map_err(io_error("удалить", path))
}

fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}
