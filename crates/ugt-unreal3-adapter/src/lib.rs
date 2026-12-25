//! Unreal Engine 3. Текст лежит в папках `Localization/INT` обычными файлами,
//! русский перевод ставится на место английского. Русские буквы берутся из
//! шрифтов самой игры.

mod fonts;
mod letters;
mod lzo;
mod package;
mod subtitles;
#[cfg(test)]
mod tests;
mod text;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use ugt_core::{
    BuiltFile, DiskFiles, Engine, EngineAdapter, EngineFindings, GameFiles, InspectError,
    LocalizeError, ScriptCounter, SourceString, StringId, TextAdapter, TextFormat, TextResource,
    Translations, list_files,
};

use crate::text::{FONTS, Text};

pub struct Unreal3Adapter;

/// Папка английского языка. Остальные называются так же: `DEU`, `FRA`.
const ENGLISH: &str = "INT";
const RUSSIAN: &str = "RUS";
/// Файл, в котором меню узнаёт свои шрифты.
const MENU_FONTS: &str = "gfxui.int";

impl EngineAdapter for Unreal3Adapter {
    fn inspect(&self, root: &Path) -> Result<Option<EngineFindings>, InspectError> {
        // Папка `Engine` есть и у Unreal 4, а вот языков внутри неё там нет.
        if !root.join("Binaries").is_dir() || !root.join("Engine/Localization").is_dir() {
            return Ok(None);
        }
        let mut folders = Vec::new();
        for name in subfolders(root, "")? {
            if name != "Engine" && name != "Binaries" {
                language_folders(root, &name, 0, &mut folders)?;
            }
        }
        let mut findings = EngineFindings::new(Engine::Unreal3);
        findings.exe_name = program(root)?;

        let mut scripts = ScriptCounter::default();
        for folder in &folders {
            let languages = subfolders(root, folder)?;
            for path in &languages {
                let name = path.rsplit('/').next().unwrap_or(path).to_uppercase();
                if name == RUSSIAN && !list_files(root, path)?.is_empty() {
                    findings.has_russian = true;
                }
                if name != ENGLISH && !findings.languages.contains(&name) {
                    findings.languages.push(name);
                    continue;
                }
                for path in list_files(root, path)?
                    .into_iter()
                    .filter(|path| is_text(path))
                {
                    let bytes = DiskFiles { root }.read(&path)?;
                    for phrase in Text::parse(&bytes).phrases() {
                        scripts.add(&phrase.text);
                    }
                    findings
                        .text_files
                        .push((PathBuf::from(path), TextFormat::UnrealText));
                }
            }
        }
        findings.languages.retain(|name| name != ENGLISH);
        findings.languages.sort_unstable();
        if findings.has_russian {
            findings.blocker =
                Some("в игре уже есть русский язык, его можно выбрать в её настройках".to_owned());
            return Ok(Some(findings));
        }
        if findings.text_files.is_empty() {
            findings.blocker = Some("в игре нет файлов с английским текстом".to_owned());
            return Ok(Some(findings));
        }
        findings.judge(&scripts);
        if findings.blocker.is_none() {
            let files = DiskFiles { root };
            let drawn = drawn_fonts(&files, findings.exe_name.as_deref())?;
            if drawn.is_empty() && menu_font(&files)?.is_none() {
                findings.blocker = Some(
                    "в шрифтах игры LDRUGT не нашёл русских букв, а добавить их в Unreal Engine 3 \
                     пока не умеет"
                        .to_owned(),
                );
            }
            let mut others = subtitle_packages(&files)?;
            others.retain(|path| !drawn.contains(path));
            let subtitles = subtitles::find(&files, &others)?;
            let subtitles = subtitles
                .into_iter()
                .flat_map(|(settings, archive)| [settings, archive]);
            for path in drawn.into_iter().chain(subtitles) {
                findings
                    .text_files
                    .push((PathBuf::from(path), TextFormat::UnrealFonts));
            }
        }
        Ok(Some(findings))
    }
}

/// Папки `Localization`: у самой игры и у каждого дополнения своя.
fn language_folders(
    root: &Path,
    folder: &str,
    depth: usize,
    found: &mut Vec<String>,
) -> Result<(), InspectError> {
    const DEPTH: usize = 3;
    for path in subfolders(root, folder)? {
        if path.to_lowercase().ends_with("/localization") {
            found.push(path);
        } else if depth + 1 < DEPTH {
            language_folders(root, &path, depth + 1, found)?;
        }
    }
    Ok(())
}

fn subfolders(root: &Path, folder: &str) -> Result<Vec<String>, InspectError> {
    let path = root.join(folder);
    let mut found = Vec::new();
    for entry in fs::read_dir(&path).map_err(InspectError::at(&path))? {
        let entry = entry.map_err(InspectError::at(&path))?;
        let is_folder = entry.file_type().map_err(InspectError::at(&path))?.is_dir();
        if let (true, Ok(name)) = (is_folder, entry.file_name().into_string()) {
            found.push(if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            });
        }
    }
    found.sort_unstable();
    Ok(found)
}

/// Самая большая программа в `Binaries/Win32` или `Binaries/Win64`: рядом лежат
/// только маленькие помощники.
fn program(root: &Path) -> Result<Option<String>, InspectError> {
    let mut found = Vec::new();
    for folder in ["Binaries/Win32", "Binaries/Win64"] {
        let path = root.join(folder);
        if !path.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&path).map_err(InspectError::at(&path))? {
            let entry = entry.map_err(InspectError::at(&path))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.to_lowercase().ends_with(".exe") {
                let size = entry.metadata().map_err(InspectError::at(&path))?.len();
                found.push((size, format!("{folder}/{name}")));
            }
        }
    }
    Ok(found.into_iter().max().map(|(_, path)| path))
}

/// Тексты редактора уровней игрок не видит, а соглашения переводит только
/// издатель.
fn is_text(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let Some(name) = name.strip_suffix(".int") else {
        return false;
    };
    !["editor", "unrealed", "eula", "privacy", "terms"]
        .iter()
        .any(|word| name.contains(word))
}

/// Архивы, в которых могут лежать шрифты: их видно по названию.
fn font_packages(files: &dyn GameFiles) -> Result<Vec<String>, InspectError> {
    named_like_fonts(files, false)
}

/// То же и вместе с архивами самого движка: субтитры по умолчанию пишет он.
fn subtitle_packages(files: &dyn GameFiles) -> Result<Vec<String>, InspectError> {
    named_like_fonts(files, true)
}

fn named_like_fonts(files: &dyn GameFiles, with_engine: bool) -> Result<Vec<String>, InspectError> {
    let mut found: Vec<_> = files
        .list("")?
        .into_iter()
        .filter(|path| {
            let path = path.to_lowercase();
            let name = path.rsplit('/').next().unwrap_or(&path);
            (with_engine || !path.starts_with("engine/"))
                && !subtitles::is_added(&path)
                && name.ends_with(".upk")
                && (name.contains("font")
                    || ["startup.upk", "startup_loc_int.upk"].contains(&name)
                    || name.contains("gfx"))
        })
        .collect();
    found.sort_unstable();
    Ok(found)
}

/// Архивы с нарисованными шрифтами, где недостающие буквы есть в соседнем
/// шрифте. Сжатые архивы UGT не пересобирает, а те, которые игра сверяет, не
/// трогает: с изменёнными она не запускается, а проверку UGT не обходит.
fn drawn_fonts(files: &dyn GameFiles, program: Option<&str>) -> Result<Vec<String>, InspectError> {
    let program = program.map(|path| files.read(path)).transpose()?;
    let mut found = Vec::new();
    for path in font_packages(files)? {
        if is_packed(files, &path)? {
            continue;
        }
        let bytes = files.read(&path)?;
        let size = bytes.len();
        if package::Package::parse(bytes)
            .is_some_and(|package| package.bytes.len() == size && fonts::can_replace(&package))
            && !is_checked(program.as_deref().unwrap_or_default(), &path)
        {
            found.push(path);
        }
    }
    Ok(found)
}

/// Сверяет ли игра этот файл с суммой, записанной в ней самой. Движок хранит там
/// список: название строчными буквами, ноль и двадцать байтов суммы.
fn is_checked(program: &[u8], path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let wanted = [name.as_bytes(), b"\0"].concat();
    program.windows(wanted.len()).any(|part| part == wanted)
}

/// Что известно о шрифтах меню.
struct MenuFonts {
    /// Шрифт с русскими буквами.
    russian: String,
    /// Шрифты, в которых русских букв нет.
    others: HashSet<String>,
}

fn menu_font(files: &dyn GameFiles) -> Result<Option<MenuFonts>, InspectError> {
    let mut known = Vec::new();
    for path in font_packages(files)? {
        if let Some(package) = fonts::open(files.read(&path)) {
            known.extend(fonts::menu_fonts(&package));
        }
    }
    let russian = known.iter().find(|(_, has_russian)| *has_russian);
    Ok(russian.map(|(name, _)| MenuFonts {
        russian: name.clone(),
        others: known
            .iter()
            .filter(|(name, _)| !known.contains(&(name.clone(), true)))
            .map(|(name, _)| name.clone())
            .collect(),
    }))
}

impl MenuFonts {
    /// `Compacta Bd BT,normal` станет `DFGGothicP-W5,normal`. Шрифты для цифр
    /// остаются прежними: букв в них и не было.
    fn change(&self, value: &str) -> Option<String> {
        let (name, style) = value.split_once(',').unwrap_or((value, "normal"));
        let is_for_numbers = value.to_lowercase().contains("cpu");
        (self.others.contains(name.trim()) && !is_for_numbers)
            .then(|| format!("{},{style}", self.russian))
    }
}

impl TextAdapter for Unreal3Adapter {
    /// У озвученных реплик в названии раздела последним стоит тот, кто говорит:
    /// `vo_ep11_echo_jack/Subtitles[0]`.
    fn speaker<'a>(&self, string: &'a SourceString) -> Option<&'a str> {
        let (section, field) = string.id.key.split_once('/')?;
        let (_, name) = section.rsplit_once('_')?;
        (field.starts_with("Subtitles")
            && name.len() > 2
            && name.bytes().all(|byte| byte.is_ascii_alphabetic()))
        .then_some(name)
    }

    fn settle(&self, root: &Path) {
        subtitles::update_player(root, dirs::document_dir().as_deref());
    }

    fn extract(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
    ) -> Result<Vec<SourceString>, LocalizeError> {
        let mut strings = Vec::new();
        for path in paths(resources, TextFormat::UnrealText) {
            for phrase in Text::parse(&files.read(path)?).phrases() {
                strings.push(SourceString {
                    id: id(path, &phrase.key),
                    text: phrase.text,
                    context: None,
                });
            }
        }
        Ok(strings)
    }

    fn build(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        translations: &Translations,
    ) -> Result<Vec<BuiltFile>, LocalizeError> {
        let mut built = Vec::new();
        for path in paths(resources, TextFormat::UnrealText) {
            let phrases = Text::parse(&files.read(path)?).phrases();
            let is_changed = phrases
                .iter()
                .any(|phrase| translations.contains_key(&id(path, &phrase.key)));
            let is_menu = path.to_lowercase().ends_with(MENU_FONTS);
            if !is_changed && (!is_menu || translations.is_empty()) {
                continue;
            }
            let mut text = Text::parse(&files.read(path)?)
                .with(|key| translations.get(&id(path, key)).cloned());
            if is_menu && let Some(fonts) = menu_font(files)? {
                text.replace_in(FONTS, |value| fonts.change(value));
            }
            built.push(BuiltFile {
                relative_path: path.to_owned(),
                bytes: text.into_bytes(),
            });
        }
        if built.is_empty() {
            return Ok(built);
        }
        let subtitles = subtitle_files(files, resources)?;
        for path in paths(resources, TextFormat::UnrealFonts) {
            let is_source = subtitles.is_some_and(|(_, archive)| archive == path);
            if subtitles::is_settings(path) || is_source {
                continue;
            }
            let bytes = fonts::open(files.read(path))
                .and_then(|package| fonts::replaced(&package))
                .ok_or_else(|| problem(path, "шрифты в нём записаны незнакомо"))?;
            built.push(BuiltFile {
                relative_path: path.to_owned(),
                bytes,
            });
        }
        if let Some((settings, archive)) = subtitles {
            let added = subtitles::build(files, settings, archive)?
                .ok_or_else(|| problem(archive, "шрифт субтитров в нём записан незнакомо"))?;
            built.extend(added);
        }
        Ok(built)
    }

    fn validate(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        built: &[BuiltFile],
    ) -> Result<(), LocalizeError> {
        let subtitles = subtitle_files(files, resources)?;
        for file in built {
            let path = file.relative_path.as_str();
            let is_same = if let Some((_, archive)) = subtitles
                && (subtitles::is_settings(path) || subtitles::is_added(path))
            {
                subtitles::is_right(files, archive, file)?
            } else if paths(resources, TextFormat::UnrealFonts).any(|font| font == path) {
                fonts::open(files.read(path))
                    .is_some_and(|package| fonts::is_same_except_fonts(&package, &file.bytes))
            } else {
                let old = Text::parse(&files.read(path)?);
                let phrases: HashSet<_> =
                    old.phrases().into_iter().map(|phrase| phrase.key).collect();
                old.skeleton(&phrases) == Text::parse(&file.bytes).skeleton(&phrases)
            };
            if !is_same {
                return Err(problem(path, "кроме текста изменилось что-то ещё"));
            }
        }
        Ok(())
    }
}

/// Файл настроек и архив со шрифтом субтитров: их нашла проверка игры.
fn subtitle_files<'a>(
    files: &dyn GameFiles,
    resources: &'a [TextResource],
) -> Result<Option<(&'a str, &'a str)>, InspectError> {
    let (settings, archives): (Vec<_>, Vec<_>) =
        paths(resources, TextFormat::UnrealFonts).partition(|path| subtitles::is_settings(path));
    let Some(settings) = settings.first() else {
        return Ok(None);
    };
    let archive = subtitles::source(files, settings, archives.into_iter())?;
    Ok(archive.map(|archive| (*settings, archive)))
}

fn is_packed(files: &dyn GameFiles, path: &str) -> Result<bool, InspectError> {
    Ok(lzo::is_packed(&files.read_part(path, 0, 16)?))
}

fn paths(resources: &[TextResource], format: TextFormat) -> impl Iterator<Item = &str> {
    resources
        .iter()
        .filter(move |resource| resource.format == format)
        .map(|resource| resource.relative_path.as_str())
}

fn id(path: &str, key: &str) -> StringId {
    StringId {
        resource: path.to_owned(),
        key: key.to_owned(),
    }
}

fn problem(path: &str, reason: &str) -> LocalizeError {
    LocalizeError::Format {
        path: PathBuf::from(path),
        reason: reason.to_owned(),
    }
}
