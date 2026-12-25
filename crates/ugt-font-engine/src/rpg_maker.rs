//! Шрифт RPG Maker: у MV он назван в `fonts/gamefont.css`, у MZ в `System.json`.
//! Букв, которых в нём нет, сама игра возьмёт из шрифта Windows: так работает
//! встроенный в неё браузер.

use std::fs;
use std::path::{Component, Path};

use serde_json::Value;

use crate::GameFont;
use crate::bundled::similar;
use crate::check::{check, needs_russian};

const SYSTEM: &str = "шрифт Windows";

pub fn fonts(root: &Path) -> Vec<GameFont> {
    ["www", ""]
        .iter()
        .map(|content| root.join(content))
        .find(|content| content.join("fonts").is_dir())
        .map(|content| {
            names(&content)
                .into_iter()
                .filter_map(|name| inspect(&content.join("fonts"), &name))
                .collect()
        })
        .unwrap_or_default()
}

/// Шрифты XP, VX и VX Ace из папки `Fonts`. Те, в которых нет русских букв,
/// перевод заменяет похожими.
pub fn own_fonts(root: &Path) -> Vec<GameFont> {
    let Ok(folder) = fs::read_dir(root.join("Fonts")) else {
        return Vec::new();
    };
    let mut fonts: Vec<_> = folder
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            let bytes = fs::read(entry.path()).ok()?;
            let (name, has_russian) = check(&bytes)?;
            let replacement =
                needs_russian(&bytes).map(|family| similar(&format!("{file} {family}")).to_owned());
            Some(GameFont {
                name: name.unwrap_or(file),
                has_russian: Some(has_russian),
                replacement,
            })
        })
        .collect();
    fonts.sort_by(|a, b| a.name.cmp(&b.name));
    fonts
}

fn names(content: &Path) -> Vec<String> {
    if let Ok(css) = fs::read_to_string(content.join("fonts/gamefont.css")) {
        return css_files(&css);
    }
    let system = fs::read_to_string(content.join("data/System.json")).unwrap_or_default();
    let system: Value =
        serde_json::from_str(system.trim_start_matches('\u{feff}')).unwrap_or_default();
    ["mainFontFilename", "numberFontFilename"]
        .iter()
        .filter_map(|key| system["advanced"][key].as_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Файлы из записей `src: url("…")`. В каждом блоке действует последняя.
fn css_files(css: &str) -> Vec<String> {
    let mut files = Vec::new();
    for block in css.split("@font-face").skip(1) {
        let block = block.split('}').next().unwrap_or_default();
        let last = block
            .rsplit_once("url(")
            .and_then(|(_, rest)| rest.split(')').next())
            .map(|name| name.trim_matches(['"', '\'', ' ']).to_owned());
        if let Some(name) = last
            && !files.contains(&name)
        {
            files.push(name);
        }
    }
    files
}

fn inspect(folder: &Path, name: &str) -> Option<GameFont> {
    // Из папки шрифтов имя выводить не должно.
    let inside = Path::new(name)
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    if !inside {
        return None;
    }
    let bytes = fs::read(folder.join(name))
        .inspect_err(|error| tracing::warn!(%error, name, "шрифт игры не прочитан"))
        .ok()?;
    let checked = check(&bytes);
    let has_russian = checked.as_ref().map(|(_, has_russian)| *has_russian);
    Some(GameFont {
        name: checked
            .and_then(|(family, _)| family)
            .unwrap_or_else(|| name.to_owned()),
        has_russian,
        replacement: (has_russian == Some(false)).then(|| SYSTEM.to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_of_the_game_is_found_and_checked() {
        let dir = tempfile::tempdir().expect("временная папка");
        let fonts_folder = dir.path().join("www/fonts");
        fs::create_dir_all(&fonts_folder).expect("папка создаётся");
        fs::write(
            fonts_folder.join("gamefont.css"),
            "@font-face { font-family: GameFont; src: url(\"old.ttf\");\n src: url('new.ttf') format('truetype'); }
             @font-face { src: url(broken.woff) } @font-face { src: url(\"../../secret\") }",
        )
        .expect("файл пишется");
        fs::write(
            fonts_folder.join("new.ttf"),
            include_bytes!("../../../mod/fonts/PTSans.ttf"),
        )
        .expect("файл пишется");
        fs::write(fonts_folder.join("broken.woff"), "wOFF").expect("файл пишется");

        let found = fonts(dir.path());
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(
            (found[0].name.as_str(), found[0].has_russian),
            ("PT Sans", Some(true))
        );
        assert_eq!(
            (found[1].name.as_str(), found[1].has_russian),
            ("broken.woff", None)
        );
    }

    #[test]
    fn font_of_mz_is_named_in_system_json() {
        let dir = tempfile::tempdir().expect("временная папка");
        for folder in ["fonts", "data"] {
            fs::create_dir_all(dir.path().join(folder)).expect("папка создаётся");
        }
        fs::write(
            dir.path().join("data/System.json"),
            r#"{"advanced": {"mainFontFilename": "a.ttf", "numberFontFilename": ""}}"#,
        )
        .expect("файл пишется");
        fs::write(dir.path().join("fonts/a.ttf"), "не шрифт").expect("файл пишется");
        let found = fonts(dir.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].has_russian, None);
    }
}
