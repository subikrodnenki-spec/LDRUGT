//! Отдельные файлы локализации: JSON, XML и CSV.
//!
//! Файл не пересобирается заново: UGT находит в нём места с английским текстом
//! и заменяет только их. Всё остальное, вплоть до отступов, остаётся байт в
//! байт как было.

mod csv;
mod json;
pub mod language;
mod xml;

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::{FormatError, has_english_words};
use language::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Xml,
    Csv,
}

/// Строка файла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Место в файле: `menu.play`. От текста не зависит.
    pub key: String,
    pub text: String,
    /// Раздел файла, в котором лежит строка.
    pub section: Option<String>,
    range: Range<usize>,
    style: Style,
}

/// Как записан текст: так же нужно записать и перевод.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Json,
    XmlText,
    XmlAttribute,
    XmlCdata,
    Csv { delimiter: char, quoted: bool },
}

/// Место, где может быть текст. Нужно ли его переводить, решает [`choose`].
#[derive(Debug, Clone)]
struct Candidate {
    entry: Entry,
    /// Язык этого места, если он указан в самом файле.
    language: Option<Language>,
    /// Похоже на текст, а не на имя картинки или номер.
    is_text: bool,
    /// Поле, общее для всех записей списка: `notes.[].font`.
    column: Option<String>,
}

const BOM: &str = "\u{feff}";

/// Английские строки файла. Пустой список: переводить здесь нечего.
///
/// `path` нужен, чтобы узнать язык файла: `lang/en.json`.
pub fn read(format: Format, path: &str, bytes: &[u8]) -> Result<Vec<Entry>, FormatError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| FormatError::new("файл не в кодировке UTF-8, такие LDRUGT пока не читает"))?;
    let start = if text.starts_with(BOM) { BOM.len() } else { 0 };
    let body = &text[start..];
    let mut candidates = match format {
        Format::Json => json::read(body)?,
        Format::Xml => xml::read(body)?,
        Format::Csv => csv::read(body)?,
    };
    let mut seen: HashMap<String, usize> = HashMap::new();
    for Candidate { entry, .. } in &mut candidates {
        entry.range = entry.range.start + start..entry.range.end + start;
        // Одинаковые номера в одном файле различаются порядком.
        let count = seen.entry(entry.key.clone()).or_default();
        *count += 1;
        if *count > 1 {
            entry.key = format!("{}~{count}", entry.key);
        }
    }
    Ok(choose(language::of_path(path), candidates))
}

/// Оставляет английский текст.
fn choose(file: Option<Language>, candidates: Vec<Candidate>) -> Vec<Entry> {
    let marked = candidates.iter().any(|c| c.language.is_some());
    let has_english = candidates
        .iter()
        .any(|c| c.language == Some(Language::English));
    if !has_english && (marked || file.is_some_and(|language| language != Language::English)) {
        return Vec::new();
    }
    let choices = choices(&candidates);
    let chosen: Vec<_> = candidates
        .into_iter()
        .filter(|c| c.column.as_ref().is_none_or(|name| !choices.contains(name)))
        .filter(|c| !has_english || c.language == Some(Language::English))
        .filter(|c| c.is_text && has_english_words(&c.entry.text))
        .map(|c| c.entry)
        .collect();
    // Язык нигде не указан: файл может оказаться и немецким.
    if !has_english && file.is_none() && !language::looks_english(&chosen) {
        return Vec::new();
    }
    chosen
}

/// Поля, где выбирается одно из нескольких слов: `"style": "bold"` у каждой
/// записки. Игра сравнивает такие слова со своими, и перевод её сломал бы.
fn choices(candidates: &[Candidate]) -> HashSet<String> {
    /// По нескольким записям не понять, повторяются ли слова случайно.
    const ENOUGH: usize = 8;
    let mut columns: HashMap<&String, Vec<&str>> = HashMap::new();
    for candidate in candidates {
        if let Some(column) = &candidate.column
            && !candidate.entry.text.is_empty()
        {
            let words = columns.entry(column).or_default();
            words.push(&candidate.entry.text);
        }
    }
    let is_choice = |words: &[&str]| {
        let different: HashSet<_> = words.iter().collect();
        words.len() >= ENOUGH
            && different.len() * 4 <= words.len()
            && (words.iter()).all(|word| word.bytes().all(|b| b.is_ascii_lowercase()))
    };
    columns
        .into_iter()
        .filter(|(_, words)| is_choice(words))
        .map(|(column, _)| column.clone())
        .collect()
}

/// Собирает файл с переводом. `translate` возвращает `None`, если строка
/// остаётся как была; `None` в ответе: в файле ничего не изменилось.
pub fn replace(
    bytes: &[u8],
    entries: &[Entry],
    translate: &mut dyn FnMut(&Entry) -> Option<String>,
) -> Option<Vec<u8>> {
    let mut edits: Vec<_> = entries
        .iter()
        .filter_map(|entry| Some((entry, translate(entry)?)))
        .filter(|(entry, text)| *text != entry.text)
        .collect();
    if edits.is_empty() {
        return None;
    }
    edits.sort_unstable_by_key(|(entry, _)| entry.range.start);
    let mut built = Vec::with_capacity(bytes.len());
    let mut copied = 0;
    for (entry, text) in edits {
        built.extend(&bytes[copied..entry.range.start]);
        built.extend(encode(&text, entry.style).as_bytes());
        copied = entry.range.end;
    }
    built.extend(&bytes[copied..]);
    Some(built)
}

/// Проверяет собранный файл: он снова читается, строки в нём те же и стоят на
/// своих местах, а между ними ничего не изменилось.
pub fn differs_only_in_text(
    format: Format,
    original: &[u8],
    built: &[u8],
) -> Result<bool, FormatError> {
    // Переведённый файл уже не похож на английский, поэтому язык здесь не
    // определяется: сравниваются все места, где может быть текст.
    let before = places(format, original)?;
    let after = places(format, built)?;
    Ok(before == after)
}

/// Файл, в котором вместо английских строк стоят их номера.
fn places(format: Format, bytes: &[u8]) -> Result<Vec<Vec<u8>>, FormatError> {
    let text = std::str::from_utf8(bytes).map_err(|_| FormatError::new("файл не в UTF-8"))?;
    let start = if text.starts_with(BOM) { BOM.len() } else { 0 };
    let body = &text[start..];
    let mut candidates = match format {
        Format::Json => json::read(body)?,
        Format::Xml => xml::read(body)?,
        Format::Csv => csv::read(body)?,
    };
    candidates.sort_unstable_by_key(|c| c.entry.range.start);
    let mut parts = Vec::new();
    let mut copied = 0;
    for Candidate { entry, .. } in candidates {
        parts.push(body.as_bytes()[copied..entry.range.start].to_vec());
        parts.push(entry.key.into_bytes());
        copied = entry.range.end;
    }
    parts.push(body.as_bytes()[copied..].to_vec());
    Ok(parts)
}

fn encode(text: &str, style: Style) -> String {
    let escape = |quotes: bool| {
        let mut escaped = text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        if quotes {
            // Перенос строки внутри атрибута при чтении стал бы пробелом.
            escaped = escaped
                .replace('"', "&quot;")
                .replace('\'', "&apos;")
                .replace('\n', "&#10;")
                .replace('\t', "&#9;");
        }
        escaped
    };
    match style {
        Style::Json => serde_json::Value::from(text).to_string(),
        Style::XmlText => escape(false),
        Style::XmlAttribute => escape(true),
        Style::XmlCdata if !text.contains("]]>") => format!("<![CDATA[{text}]]>"),
        Style::XmlCdata => escape(false),
        Style::Csv { delimiter, quoted } => {
            if quoted || text.contains([delimiter, '"', '\n', '\r']) {
                format!("\"{}\"", text.replace('"', "\"\""))
            } else {
                text.to_owned()
            }
        }
    }
}

/// Имена полей, в которых лежат настройки, а не текст.
fn is_service_name(name: &str) -> bool {
    const NAMES: [&str; 34] = [
        "id", "key", "guid", "uuid", "type", "tag", "tags", "code", "language", "lang", "locale",
        "culture", "font", "fontname", "icon", "image", "sprite", "texture", "audio", "sound",
        "voice", "clip", "file", "filename", "path", "url", "link", "color", "colour", "comment",
        "comments", "author", "version", "date",
    ];
    NAMES.contains(&name.to_lowercase().as_str())
}

/// Номер строки среди её полей: по нему строку можно узнать и после того, как
/// разработчик добавил рядом новые.
fn is_id_name(name: &str) -> bool {
    ["id", "key", "name", "identifier", "term"].contains(&name.to_lowercase().as_str())
}

/// Поле с самим текстом рядом с номером строки.
fn is_value_name(name: &str) -> bool {
    const NAMES: [&str; 9] = [
        "value",
        "text",
        "translation",
        "translated",
        "string",
        "content",
        "message",
        "localized",
        "label",
    ];
    NAMES.contains(&name.to_lowercase().as_str())
}

/// Не похоже на фразу: путь, ссылка, имя файла или переменной.
fn is_identifier(text: &str) -> bool {
    let text = text.trim();
    if text.contains(char::is_whitespace) {
        return false;
    }
    let mut previous = ' ';
    let hump = text.chars().any(|c| {
        let found = previous.is_ascii_lowercase() && c.is_ascii_uppercase();
        previous = c;
        found
    });
    let extension = text.rsplit_once('.').is_some_and(|(_, end)| {
        (2..=5).contains(&end.len()) && end.bytes().all(|b| b.is_ascii_alphanumeric())
    });
    hump || extension || text.contains(['_', '\\', '#', '@']) || text.contains("://") || {
        // «и/или» это текст, а «ui/menu/play» уже путь.
        text.matches('/').count() > 1
    }
}

#[cfg(test)]
mod tests;
