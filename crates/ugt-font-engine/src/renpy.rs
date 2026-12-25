use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::{Fonts, GameFont};

#[derive(Deserialize)]
struct Translation {
    /// Шрифт игры и файл, который показывается вместо него.
    fonts: BTreeMap<String, String>,
}

/// Известно только после установки: чтобы найти шрифты, нужно открыть архивы.
pub fn fonts(root: &Path) -> Fonts {
    let translation = fs::read(root.join("game/ugt/ru.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Translation>(&bytes).ok());
    let fonts: Vec<_> = translation
        .into_iter()
        .flat_map(|translation| translation.fonts)
        .map(|(name, file)| GameFont {
            name: last(&name),
            has_russian: Some(false),
            replacement: Some(last(&file)),
        })
        .collect();
    if fonts.is_empty() {
        Fonts::Unknown
    } else {
        Fonts::Checked { fonts }
    }
}

fn last(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaced_fonts_are_shown_after_installation() {
        let dir = tempfile::tempdir().expect("временная папка");
        assert_eq!(fonts(dir.path()), Fonts::Unknown);
        let folder = dir.path().join("game/ugt");
        fs::create_dir_all(&folder).expect("папка создаётся");
        fs::write(
            folder.join("ru.json"),
            r#"{"text":{},"fonts":{"gui/fonts/Old.ttf":"ugt/PTSerif.ttf"}}"#,
        )
        .expect("файл пишется");
        assert_eq!(
            fonts(dir.path()),
            Fonts::Checked {
                fonts: vec![GameFont {
                    name: "Old.ttf".to_owned(),
                    has_russian: Some(false),
                    replacement: Some("PTSerif.ttf".to_owned()),
                }]
            }
        );
    }
}
