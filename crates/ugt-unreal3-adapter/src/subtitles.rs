//! Субтитры роликов. Их рисует сам движок шрифтом, название которого записано в
//! настройке `SubtitleFontName`. Сам архив со шрифтом менять нельзя: игра сверяет
//! его сумму и с другим файлом не запускается. Поэтому рядом кладётся отдельный
//! архив с дорисованными русскими буквами, а в настройке меняется название.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use ugt_core::{BuiltFile, GameFiles, InspectError};

use crate::letters;
use crate::package::Package;

/// Название добавленного архива.
const ADDED: &str = "LDRUGT_Fonts";
const SECTION: &str = "[Engine.Engine]";
const KEY: &str = "SubtitleFontName";
const DEFAULTS: &str = "DefaultEngine.ini";

pub fn is_added(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .and_then(|name| name.split_once('.'))
        .is_some_and(|(name, _)| name.eq_ignore_ascii_case(ADDED))
}

pub fn is_settings(path: &str) -> bool {
    path.to_lowercase().ends_with(".ini")
}

/// Файл настроек игры и архив, в котором лежит шрифт субтитров. `None`: шрифт
/// другой или русские буквы в нём уже есть.
pub fn find(
    files: &dyn GameFiles,
    archives: &[String],
) -> Result<Option<(String, String)>, InspectError> {
    let all = files.list("")?;
    let ending = format!("/config/{}", DEFAULTS.to_lowercase());
    let settings = all.iter().find(|path| {
        let path = path.to_lowercase();
        !path.starts_with("engine/") && path.ends_with(&ending)
    });
    let Some(settings) = settings else {
        return Ok(None);
    };
    let archive = source(files, settings, archives.iter().map(String::as_str))?;
    Ok(archive.map(|archive| (settings.clone(), archive.to_owned())))
}

/// Архив, в котором лежит шрифт субтитров без русских букв.
pub fn source<'a>(
    files: &dyn GameFiles,
    settings: &str,
    archives: impl Iterator<Item = &'a str>,
) -> Result<Option<&'a str>, InspectError> {
    let Some(font) = game_font(settings, |path| files.read(path).ok()) else {
        return Ok(None);
    };
    for archive in archives {
        if with_letters(files.read(archive)?, &font).is_some() {
            return Ok(Some(archive));
        }
    }
    Ok(None)
}

/// Шрифт субтитров, который выбрала игра. Чего нет в её файле настроек, то
/// записано в файле, на котором он основан, вплоть до общих настроек движка.
fn game_font(settings: &str, read: impl Fn(&str) -> Option<Vec<u8>>) -> Option<String> {
    const LONGEST: usize = 8;
    let mut path = settings.to_owned();
    for _ in 0..LONGEST {
        let settings = Settings::parse(&read(&path)?);
        if let Some(font) = settings.font() {
            return Some(font);
        }
        // Путь записан от папки с программой: `..\Engine\Config\BaseEngine.ini`.
        let base = settings.value("[Configuration]", "BasedOn")?;
        let base = settings.text[base].trim().replace('\\', "/");
        path = base.trim_start_matches("../").to_owned();
    }
    None
}

/// `MultiFont'UI.Body'` и `"UI.Body"` значат то же, что `UI.Body`.
fn object(font: &str) -> &str {
    font.split(['\'', '"']).nth(1).unwrap_or(font)
}

/// Архив с буквами и настройка, которая на него указывает.
pub fn build(
    files: &dyn GameFiles,
    settings: &str,
    archive: &str,
) -> Result<Option<[BuiltFile; 2]>, InspectError> {
    let Some(font) = game_font(settings, |path| files.read(path).ok()) else {
        return Ok(None);
    };
    let Some(bytes) = with_letters(files.read(archive)?, &font) else {
        return Ok(None);
    };
    let mut changed = Settings::parse(&files.read(settings)?);
    if !changed.set_font(&name_in_added(archive, object(&font))) {
        return Ok(None);
    }
    Ok(Some([
        BuiltFile {
            relative_path: added_next_to(archive),
            bytes,
        },
        BuiltFile {
            relative_path: settings.to_owned(),
            bytes: changed.into_bytes(),
        },
    ]))
}

/// Отличаются ли собранные файлы от файлов игры только буквами и названием.
pub fn is_right(
    files: &dyn GameFiles,
    archive: &str,
    built: &BuiltFile,
) -> Result<bool, InspectError> {
    if is_settings(&built.relative_path) {
        let mut old = Settings::parse(&files.read(&built.relative_path)?);
        let new = Settings::parse(&built.bytes);
        let font = new.font().filter(|font| font.starts_with(ADDED));
        return Ok(font.is_some_and(|font| old.set_font(&font)) && new.text == old.text);
    }
    Ok(Package::parse(files.read(archive)?)
        .and_then(Package::standalone)
        .is_some_and(|old| letters::is_same_except_letters(&old, &built.bytes)))
}

/// Без сжатия: сжатый архив игра читает только при запуске и только свой.
fn with_letters(archive: Vec<u8>, font: &str) -> Option<Vec<u8>> {
    let name = object(font).rsplit('.').next()?;
    letters::drawn(&Package::parse(archive)?.standalone()?, name)
}

fn added_next_to(archive: &str) -> String {
    let folder = archive.rfind('/').map_or("", |at| &archive[..=at]);
    format!("{folder}{ADDED}.upk")
}

/// `ui_fonts.body` из `Startup.upk` становится `LDRUGT_Fonts.ui_fonts.body`, а из
/// `UI_Fonts.upk` просто `LDRUGT_Fonts.body`.
fn name_in_added(archive: &str, font: &str) -> String {
    let file = archive.rsplit('/').next().unwrap_or(archive);
    let own = file.split('.').next().unwrap_or(file);
    let inside = match font.split_once('.') {
        Some((first, rest)) if first.eq_ignore_ascii_case(own) => rest,
        _ => font,
    };
    format!("{ADDED}.{inside}")
}

/// Файл `.ini`, в котором меняется одна строка. Всё остальное остаётся прежним
/// до байта.
struct Settings {
    text: String,
    is_wide: bool,
}

impl Settings {
    fn parse(bytes: &[u8]) -> Self {
        if let [0xFF, 0xFE, rest @ ..] = bytes {
            let units: Vec<_> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            return Self {
                text: String::from_utf16_lossy(&units),
                is_wide: true,
            };
        }
        Self {
            text: bytes.iter().map(|byte| char::from(*byte)).collect(),
            is_wide: false,
        }
    }

    fn into_bytes(self) -> Vec<u8> {
        if self.is_wide {
            let units = self.text.encode_utf16().flat_map(u16::to_le_bytes);
            return [0xFF, 0xFE].into_iter().chain(units).collect();
        }
        self.text.chars().map(|letter| letter as u8).collect()
    }

    /// Место значения в тексте.
    fn value(&self, section: &str, key: &str) -> Option<std::ops::Range<usize>> {
        let mut at = 0;
        let mut is_inside = false;
        for line in self.text.split_inclusive('\n') {
            let start = at;
            at += line.len();
            let content = line.trim_end();
            if content.starts_with('[') {
                is_inside = content.eq_ignore_ascii_case(section);
            } else if is_inside
                && let Some((name, value)) = content.split_once('=')
                && name.eq_ignore_ascii_case(key)
            {
                let start = start + name.len() + 1;
                return Some(start..start + value.len());
            }
        }
        None
    }

    fn font(&self) -> Option<String> {
        let value = self.text[self.value(SECTION, KEY)?].trim();
        (!value.is_empty()).then(|| value.to_owned())
    }

    /// `false`: в файле нет раздела с настройками движка.
    fn set_font(&mut self, font: &str) -> bool {
        if let Some(place) = self.value(SECTION, KEY) {
            self.text.replace_range(place, font);
            return true;
        }
        let mut at = 0;
        for line in self.text.split_inclusive('\n') {
            at += line.len();
            let content = line.trim_end();
            if content.eq_ignore_ascii_case(SECTION) && line.ends_with('\n') {
                let end = &line[content.len()..];
                let new = format!("{KEY}={font}{end}");
                self.text.insert_str(at, &new);
                return true;
            }
        }
        false
    }

    /// Создан ли этот файл из настроек игры, изменённых в `time`. Иначе игра при
    /// запуске создаст его заново.
    fn is_made_at(&self, time: u64) -> bool {
        const HOUR: u64 = 3600;
        (0..8)
            .filter_map(|index| self.value("[IniVersion]", &index.to_string()))
            .filter_map(|place| self.text[place].split('.').next()?.parse::<u64>().ok())
            // Летнее время Windows иногда прибавляет к времени файла час.
            .any(|made| matches!(made.abs_diff(time), 0 | HOUR))
    }
}

/// Игра хранит настройки игрока отдельно, у каждого свои. Здесь в них меняется
/// название шрифта: на добавленный после установки и обратно после возврата.
/// Остальные настройки не трогаются.
pub fn update_player(root: &Path, documents: Option<&Path>) {
    for game in folders(root) {
        let defaults = root.join(&game).join("Config").join(DEFAULTS);
        let made = fs::metadata(&defaults).and_then(|data| data.modified());
        let made = made
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok());
        let font = game_font(&format!("{game}/Config/{DEFAULTS}"), |path| {
            fs::read(root.join(path)).ok()
        });
        let (Some(font), Some(made)) = (font, made) else {
            continue;
        };
        let short = game.strip_suffix("Game").unwrap_or(&game);
        let own = Path::new(&game)
            .join("Config")
            .join(format!("{short}Engine.ini"));
        let mut places = vec![root.join(&own)];
        if let Some(games) = documents.map(|folder| folder.join("My Games")) {
            places.extend(
                folders(&games)
                    .iter()
                    .map(|name| games.join(name).join(&own)),
            );
        }
        for path in places {
            if let Err(error) = update(&path, &font, made.as_secs()) {
                tracing::warn!(%error, path = %path.display(), "шрифт субтитров в настройках не изменён");
            }
        }
    }
}

fn update(path: &PathBuf, font: &str, made: u64) -> std::io::Result<()> {
    if !path.is_file() {
        return Ok(());
    }
    let mut settings = Settings::parse(&fs::read(path)?);
    let Some(now) = settings.font() else {
        return Ok(());
    };
    let is_ours = |font: &str| font.starts_with(ADDED);
    if now == font || !(is_ours(&now) || is_ours(font)) || !settings.is_made_at(made) {
        return Ok(());
    }
    settings.set_font(font);
    fs::write(path, settings.into_bytes())
}

fn folders(root: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    const GAME: &str = "[Other]\r\nSubtitleFontName=no\r\n[Engine.Engine]\r\nA=\u{e9}\r\nSubtitleFontName=ui_fonts.body\r\nB=2\r\n";

    #[test]
    fn only_the_name_of_the_font_changes() {
        let plain: Vec<u8> = GAME.chars().map(|letter| letter as u8).collect();
        let wide = Settings {
            text: GAME.to_owned(),
            is_wide: true,
        }
        .into_bytes();
        for bytes in [plain, wide] {
            let mut settings = Settings::parse(&bytes);
            assert_eq!(settings.font().as_deref(), Some("ui_fonts.body"));
            assert!(settings.set_font("LDRUGT_Fonts.ui_fonts.body"));
            let changed = settings.into_bytes();
            assert_ne!(changed, bytes);
            let mut settings = Settings::parse(&changed);
            assert!(settings.set_font("ui_fonts.body"));
            assert_eq!(settings.into_bytes(), bytes);
        }
    }

    #[test]
    fn font_is_named_as_it_lies_in_the_archive() {
        assert_eq!(
            name_in_added("Game/Cooked/Startup_LOC_INT.upk", "ui_fonts.body"),
            "LDRUGT_Fonts.ui_fonts.body"
        );
        assert_eq!(
            name_in_added("Game/Cooked/UI_Fonts.upk", "ui_fonts.body"),
            "LDRUGT_Fonts.body"
        );
        let added = added_next_to("Game/Cooked/UI_Fonts.upk");
        assert_eq!(added, "Game/Cooked/LDRUGT_Fonts.upk");
        assert!(is_added(&added) && !is_added("Game/Cooked/UI_Fonts.upk"));
    }

    /// Так устроена Viscera Cleanup Detail: своих слов о шрифте в первом файле нет.
    #[test]
    fn font_is_looked_for_in_the_base_settings() {
        let read = |path: &str| -> Option<Vec<u8>> {
            let text = match path {
                "G/Config/DefaultEngine.ini" => {
                    "[Configuration]\r\nBasedOn=..\\Engine\\Config\\BaseEngine.ini\r\n[Engine.Engine]\r\nA=1\r\n"
                }
                "Engine/Config/BaseEngine.ini" => {
                    "[Engine.Engine]\nSubtitleFontName=Font'UI.HUD.Body'\n"
                }
                _ => return None,
            };
            Some(text.into())
        };
        let font = game_font("G/Config/DefaultEngine.ini", read).expect("шрифт найден");
        assert_eq!(object(&font), "UI.HUD.Body");
        assert_eq!(object("UI.Body"), "UI.Body");
        assert_eq!(game_font("нет", read), None);

        let own = read("G/Config/DefaultEngine.ini").expect("файл есть");
        let mut settings = Settings::parse(&own);
        assert!(settings.set_font("X.Y"));
        assert!(
            settings
                .text
                .ends_with("[Engine.Engine]\r\nSubtitleFontName=X.Y\r\nA=1\r\n")
        );
        assert!(!Settings::parse(b"[Other]\nA=1\n").set_font("X.Y"));
    }

    /// Настройки другой игры и устаревшие настройки не трогаются.
    #[test]
    fn player_settings_follow_the_game() {
        let dir = tempfile::tempdir().expect("временная папка");
        let (root, documents) = (dir.path().join("game"), dir.path().join("documents"));
        let write = |path: PathBuf, text: &str| {
            fs::create_dir_all(path.parent().expect("папка есть")).expect("папка создаётся");
            fs::write(path, text).expect("файл пишется");
        };
        let defaults = root.join("HeroGame/Config/DefaultEngine.ini");
        let set = |font: &str| {
            write(
                defaults.clone(),
                &format!("[Engine.Engine]\nSubtitleFontName={font}\n"),
            );
            fs::File::options()
                .write(true)
                .open(&defaults)
                .and_then(|file| {
                    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000))
                })
                .expect("время меняется");
        };
        let player = |made: u64| {
            format!(
                "[Engine.Engine]\nSubtitleFontName=f.body\nVolume=7\n[IniVersion]\n0=5.000000\n1={made}.000000\n"
            )
        };
        let own = documents.join("My Games/Hero/HeroGame/Config/HeroEngine.ini");
        let stale = documents.join("My Games/Hero 2/HeroGame/Config/HeroEngine.ini");
        write(own.clone(), &player(1_700_000_000));
        write(stale.clone(), &player(1_600_000_000));
        let read = |path: &PathBuf| fs::read_to_string(path).expect("файл читается");

        set("g.other");
        update_player(&root, Some(&documents));
        assert_eq!(read(&own), player(1_700_000_000), "шрифт не наш");

        set("LDRUGT_Fonts.f.body");
        update_player(&root, Some(&documents));
        assert!(read(&own).contains("SubtitleFontName=LDRUGT_Fonts.f.body\nVolume=7"));
        assert_eq!(read(&stale), player(1_600_000_000));

        set("f.body");
        update_player(&root, Some(&documents));
        assert_eq!(read(&own), player(1_700_000_000));
    }
}
