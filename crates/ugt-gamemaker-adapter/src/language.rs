//! Файлы языка рядом с `data.win`: `lang/lang_en.json`. Язык виден по имени.

use ugt_core::layout::Room;
use ugt_core::{GameFiles, InspectError, Script, StringId, Translations, is_english, is_russian};

use crate::json::{Value, replace, values};
use crate::room;
use crate::text::Style;

pub struct LanguageFile {
    pub path: String,
    pub is_english: bool,
    pub is_russian: bool,
}

const FOLDERS: [&str; 6] = [
    "lang",
    "langs",
    "language",
    "languages",
    "localization",
    "locale",
];

pub fn files(files: &dyn GameFiles) -> Result<Vec<LanguageFile>, InspectError> {
    let mut found = Vec::new();
    for folder in FOLDERS {
        for path in files.list(folder)? {
            let lower = path.to_lowercase();
            let Some(name) = lower.strip_suffix(".json") else {
                continue;
            };
            let name = name.rsplit('/').next().unwrap_or_default();
            let has = |is: fn(&str) -> bool| name.split(['_', '-', '.', ' ']).any(is);
            found.push(LanguageFile {
                is_english: has(is_english),
                is_russian: has(is_russian),
                path,
            });
        }
    }
    // На диске Windows `lang` и `Lang` это одна папка.
    found.dedup_by(|left, right| left.path.eq_ignore_ascii_case(&right.path));
    Ok(found)
}

struct Parsed<'a> {
    source: &'a str,
    values: Vec<Value>,
    style: Style,
}

fn parse(bytes: &[u8]) -> Option<Parsed<'_>> {
    let source = std::str::from_utf8(bytes).ok()?;
    let values = values(source)?;
    let style = Style::of(values.iter().map(|value| value.text.as_str()));
    Some(Parsed {
        source,
        values,
        style,
    })
}

/// Ключи и текст, который нужно перевести.
pub fn texts(bytes: &[u8]) -> Vec<(String, String)> {
    let Some(parsed) = parse(bytes) else {
        return Vec::new();
    };
    parsed
        .values
        .iter()
        .filter_map(|value| {
            let text = parsed.style.parse(&value.text)?.text;
            (Script::of(&text) == Some(Script::Latin)).then(|| (value.key.clone(), text))
        })
        .collect()
}

/// Сколько места у каждой строки, если это известно.
pub fn rooms(bytes: &[u8]) -> Vec<(String, Room)> {
    let Some(parsed) = parse(bytes) else {
        return Vec::new();
    };
    let texts = parsed.values.iter().map(|value| value.text.as_str());
    let rooms = room::rooms(&parsed.style, texts);
    (parsed.values.iter().zip(rooms))
        .filter_map(|(value, room)| Some((value.key.clone(), room?)))
        .collect()
}

pub fn build(path: &str, bytes: &[u8], translations: &Translations) -> Option<Vec<u8>> {
    let parsed = parse(bytes)?;
    let mut changes = Vec::new();
    for value in &parsed.values {
        let id = StringId {
            resource: path.to_owned(),
            key: value.key.clone(),
        };
        if let Some(translation) = translations.get(&id) {
            changes.push((
                value.place.clone(),
                parsed.style.build(&value.text, translation)?,
            ));
        }
    }
    Some(replace(parsed.source, &changes).into_bytes())
}

/// Те же ключи в том же порядке.
pub fn is_same(old: &[u8], new: &[u8]) -> bool {
    let keys = |bytes| {
        parse(bytes).map(|parsed| {
            parsed
                .values
                .into_iter()
                .map(|value| value.key)
                .collect::<Vec<_>>()
        })
    };
    keys(old).is_some_and(|own| keys(new) == Some(own))
}
