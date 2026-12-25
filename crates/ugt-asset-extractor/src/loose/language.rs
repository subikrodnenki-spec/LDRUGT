//! Какой это язык: по имени файла, папки, столбца или поля.

use super::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Russian,
    Other,
}

const ENGLISH: [&str; 7] = ["en", "eng", "english", "enus", "engb", "enu", "ingles"];
const RUSSIAN: [&str; 4] = ["ru", "rus", "russian", "ruru"];
const OTHER_NAMES: [&str; 46] = [
    "french",
    "german",
    "spanish",
    "italian",
    "portuguese",
    "brazilian",
    "japanese",
    "korean",
    "chinese",
    "schinese",
    "tchinese",
    "koreana",
    "latam",
    "polish",
    "turkish",
    "ukrainian",
    "czech",
    "dutch",
    "swedish",
    "danish",
    "finnish",
    "norwegian",
    "hungarian",
    "thai",
    "vietnamese",
    "indonesian",
    "arabic",
    "greek",
    "romanian",
    "bulgarian",
    "hebrew",
    "fra",
    "deu",
    "ger",
    "spa",
    "ita",
    "por",
    "jpn",
    "kor",
    "chs",
    "cht",
    "zho",
    "pol",
    "tur",
    "ukr",
    "ptbr",
];
/// Двухбуквенные коды бывают и обычными словами (`it`, `no`), поэтому внутри
/// длинного имени не ищутся.
const OTHER_CODES: [&str; 27] = [
    "fr", "de", "es", "it", "pt", "ja", "jp", "ko", "kr", "zh", "cn", "tw", "pl", "tr", "uk", "ua",
    "cs", "nl", "sv", "da", "fi", "no", "hu", "th", "vi", "ar", "el",
];

/// Язык по имени целиком: `en`, `en-US`, `English(en)`, `Text_EN`.
#[must_use]
pub fn of_name(name: &str) -> Option<Language> {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if let Some(language) = words.iter().find_map(|word| {
        if ENGLISH[1..].contains(word) {
            Some(Language::English)
        } else if RUSSIAN[1..].contains(word) {
            Some(Language::Russian)
        } else if OTHER_NAMES.contains(word) {
            Some(Language::Other)
        } else {
            None
        }
    }) {
        return Some(language);
    }
    // Код стоит с краю: `en-US`, `strings_en`.
    [words.first(), words.last()]
        .into_iter()
        .flatten()
        .find_map(|word| match *word {
            "en" => Some(Language::English),
            "ru" => Some(Language::Russian),
            code if OTHER_CODES.contains(&code) => Some(Language::Other),
            _ => None,
        })
}

/// Язык поля или столбца. Здесь имя должно быть только названием языка: поле
/// `it_was_late` это обычная строка, а не итальянский.
#[must_use]
pub fn of_label(label: &str) -> Option<Language> {
    let is_part_of_name = |word: &str| {
        of_name(word).is_some()
            || [
                "text",
                "us",
                "gb",
                "br",
                "hans",
                "hant",
                "simplified",
                "traditional",
                "mx",
            ]
            .contains(&word)
    };
    let lower = label.trim().to_lowercase();
    let mut words = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty());
    if words.all(is_part_of_name) {
        of_name(label)
    } else {
        None
    }
}

/// Язык по пути. Имя файла важнее папки: `english/fr.json` это французский.
#[must_use]
pub fn of_path(path: &str) -> Option<Language> {
    let inside = path
        .split_once("StreamingAssets/")
        .map_or(path, |(_, inside)| inside);
    let mut parts: Vec<_> = inside.split('/').collect();
    let file = parts.pop()?;
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    of_name(stem).or_else(|| parts.into_iter().rev().find_map(of_label))
}

/// Английский ли это текст. Проверяется по самым частым словам, поэтому
/// короткий файл останется неизвестным, и трогать его UGT не будет.
#[must_use]
pub fn looks_english(entries: &[Entry]) -> bool {
    const COMMON: [&str; 24] = [
        "the", "and", "you", "your", "to", "of", "is", "are", "for", "with", "this", "that",
        "have", "not", "will", "can", "what", "start", "game", "settings", "back", "continue",
        "new", "yes",
    ];
    let mut words = 0;
    let mut common = 0;
    for entry in entries {
        for word in entry.text.split(|c: char| !c.is_alphabetic()) {
            if word.is_empty() {
                continue;
            }
            words += 1;
            common += usize::from(COMMON.contains(&word.to_lowercase().as_str()));
        }
    }
    // Во французском и немецком тексте таких слов почти нет.
    common >= 3 && common * 12 >= words
}
