//! Настройки игры из `project.binary` или `project.godot`.

use std::collections::BTreeMap;

/// Нужные UGT настройки.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Project {
    pub title: Option<String>,
    /// Готовые переводы самой игры: `res://text.en.translation`.
    pub translations: Vec<String>,
    /// Разработчик запретил менять настройки файлом рядом с игрой.
    pub is_locked: bool,
}

const TITLE: &str = "application/config/name";
const TRANSLATIONS: &str = "internationalization/locale/translations";
const LOCKED: &str = "application/config/disable_project_settings_override";

pub fn from_binary(bytes: &[u8]) -> Option<Project> {
    let number = |at: usize| {
        let bytes = bytes.get(at..at.checked_add(4)?)?;
        usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
    };
    if !bytes.starts_with(b"ECFG") {
        return None;
    }
    let mut settings = BTreeMap::new();
    let mut at = 8_usize;
    for _ in 0..number(4)? {
        let mut part = || {
            let start = at + 4;
            let end = start.checked_add(number(at)?)?;
            at = end;
            bytes.get(start..end)
        };
        let name = String::from_utf8_lossy(part()?).into_owned();
        settings.insert(name, part()?);
    }
    // Значение: номер типа, длина и сам текст.
    let title = settings.get(TITLE).and_then(|value| {
        let length = usize::try_from(u32::from_le_bytes(value.get(4..8)?.try_into().ok()?)).ok()?;
        String::from_utf8(value.get(8..8_usize.checked_add(length)?)?.to_vec()).ok()
    });
    let list = settings
        .get(TRANSLATIONS)
        .map(|value| String::from_utf8_lossy(value).into_owned())
        .unwrap_or_default();
    Some(Project {
        title: title.filter(|title| !title.is_empty()),
        translations: paths(list.split(|c: char| c.is_control() || c == '\u{fffd}')),
        is_locked: settings
            .get(LOCKED)
            .is_some_and(|value| value.get(4).is_some_and(|byte| *byte != 0)),
    })
}

pub fn from_text(text: &str) -> Project {
    let mut section = "";
    let mut project = Project::default();
    for line in text.lines() {
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            section = name;
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        match format!("{section}/{name}").as_str() {
            TITLE => project.title = Some(value.trim_matches('"').to_owned()),
            TRANSLATIONS => project.translations = paths(value.split('"')),
            LOCKED => project.is_locked = value == "true",
            _ => {}
        }
    }
    project
}

fn paths<'a>(found: impl Iterator<Item = &'a str>) -> Vec<String> {
    found
        // Перед первым путём бывает его длина, если она похожа на букву.
        .filter_map(|text| text.find("res://").map(|start| &text[start..]))
        .filter(|path| {
            path.rsplit_once('.')
                .is_some_and(|(_, kind)| matches!(kind, "translation" | "po" | "mo"))
        })
        .map(str::to_owned)
        .collect()
}

/// `res://text.pt_BR.translation` это `pt_BR`.
pub fn language(path: &str) -> &str {
    let path = path.rsplit_once('.').map_or(path, |(path, _)| path);
    path.rsplit(['.', '/']).next().unwrap_or_default()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn binary(settings: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut bytes = b"ECFG".to_vec();
        let mut put = |part: &[u8]| {
            bytes.extend(u32::try_from(part.len()).expect("мало").to_le_bytes());
            bytes.extend(part);
        };
        put(&[]);
        for (name, value) in settings {
            put(name.as_bytes());
            put(value);
        }
        bytes[4..8].copy_from_slice(&u32::try_from(settings.len()).expect("мало").to_le_bytes());
        bytes
    }

    pub fn text(value: &str) -> Vec<u8> {
        let mut bytes = 4_u32.to_le_bytes().to_vec();
        bytes.extend(u32::try_from(value.len()).expect("мало").to_le_bytes());
        bytes.extend(value.as_bytes());
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes
    }

    #[test]
    fn both_kinds_of_settings_say_the_same() {
        let mut list = 34_u32.to_le_bytes().to_vec();
        list.extend(2_u32.to_le_bytes());
        for path in ["res://text.en.translation", "res://po/ru.po"] {
            list.extend(&text(path)[4..]);
        }
        let bytes = binary(&[
            ("application/config/name", text("My Game")),
            (TRANSLATIONS, list),
            (LOCKED, vec![1, 0, 0, 0, 1, 0, 0, 0]),
        ]);
        let expected = Project {
            title: Some("My Game".to_owned()),
            translations: vec![
                "res://text.en.translation".to_owned(),
                "res://po/ru.po".to_owned(),
            ],
            is_locked: true,
        };
        assert_eq!(from_binary(&bytes).as_ref(), Some(&expected));
        assert_eq!(from_binary(&bytes[..30]), None);
        assert_eq!(language("res://text.pt_BR.translation"), "pt_BR");
        assert_eq!(language("res://po/ru.po"), "ru");
        assert_eq!(
            from_text(concat!(
                "config_version=5\n[application]\nconfig/name=\"My Game\"\n",
                "config/disable_project_settings_override=true\n[internationalization]\n",
                "locale/translations=PackedStringArray(\"res://text.en.translation\", ",
                "\"res://po/ru.po\")\n"
            )),
            expected
        );
    }
}
