use std::fs;
use std::path::Path;

use crate::{Fonts, GameFont};

const ADDON: &str = "BepInEx/plugins/UGT/UgtText.dll";
const LOG: &str = "BepInEx/LogOutput.log";
/// Строки, которые пишет `mod/Fonts.cs`.
const REPLACED: &str = "Русские буквы для ";
const OWN: &str = "Русские буквы есть: ";

/// Что дополнение узнало о шрифтах при последнем запуске игры.
pub fn fonts(root: &Path) -> Fonts {
    if !root.join(ADDON).is_file() {
        return Fonts::AfterLaunch;
    }
    let log = fs::read(root.join(LOG)).unwrap_or_default();
    let fonts = parse(&String::from_utf8_lossy(&log));
    if fonts.is_empty() {
        Fonts::AfterLaunch
    } else {
        Fonts::Checked { fonts }
    }
}

fn parse(log: &str) -> Vec<GameFont> {
    let mut fonts: Vec<GameFont> = Vec::new();
    for line in log.lines() {
        let font = if let Some((_, rest)) = line.split_once(REPLACED) {
            let Some((name, file)) = rest.rsplit_once(": ") else {
                continue;
            };
            GameFont {
                name: name.to_owned(),
                has_russian: Some(false),
                replacement: Some(file.trim().trim_end_matches(".ttf").to_owned()),
            }
        } else if let Some((_, name)) = line.split_once(OWN) {
            GameFont {
                name: name.trim().to_owned(),
                has_russian: Some(true),
                replacement: None,
            }
        } else {
            continue;
        };
        if !fonts.iter().any(|known| known.name == font.name) {
            fonts.push(font);
        }
    }
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_of_the_addon_is_read_from_the_log() {
        let fonts = parse(
            "[Info   :   BepInEx] Loading [UGT Text 1.0.0]\n\
             [Info   :  UGT Text] Русские буквы для EN Body1: PressStart2P.ttf\r\n\
             [Info   :  UGT Text] Русские буквы есть: EN Card Name\r\n\
             [Info   :  UGT Text] Русские буквы для EN Body1: PressStart2P.ttf\r\n",
        );
        assert_eq!(fonts.len(), 2);
        assert_eq!(fonts[0].name, "EN Body1");
        assert_eq!(fonts[0].replacement.as_deref(), Some("PressStart2P"));
        assert_eq!(
            (fonts[1].name.as_str(), fonts[1].has_russian),
            ("EN Card Name", Some(true))
        );
    }

    #[test]
    fn nothing_is_known_before_the_first_launch() {
        let dir = tempfile::tempdir().expect("временная папка");
        assert_eq!(fonts(dir.path()), Fonts::AfterLaunch);
    }
}
