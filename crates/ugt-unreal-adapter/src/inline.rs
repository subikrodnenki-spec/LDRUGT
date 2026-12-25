//! Текст для игрока внутри ресурсов, у которых не записаны названия свойств.
//! Каждый такой текст хранится вместе со своим ключом из 32 знаков, и по нему
//! движок ищет перевод в `.locres`. Поэтому ресурс можно не разбирать.

use memchr::memmem;

use crate::bytes::Reader;

/// Длина ключа.
const KEY: usize = 32;
/// Разделы длиннее не бывают.
const LONGEST_SECTION: usize = 256;
/// Обычная строка и строка из двухбайтовых букв в скрипте.
const PLAIN: u8 = 0x1F;
const WIDE: u8 = 0x34;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Inline {
    pub section: String,
    pub key: String,
    pub text: String,
}

pub fn find(bytes: &[u8]) -> Vec<Inline> {
    let mut found = Vec::new();
    // Перед ключом стоит его длина вместе с нулём на конце.
    let length = 33_u32.to_le_bytes();
    for at in memmem::find_iter(bytes, &length) {
        if let Some(key) = key(bytes, at + 4)
            && let Some(text) = property(bytes, at, key)
        {
            found.push(text);
        }
    }
    for at in memchr::memchr_iter(PLAIN, bytes) {
        if let Some(key) = key(bytes, at + 1)
            && let Some(text) = script(bytes, at, key)
        {
            found.push(text);
        }
    }
    found
}

/// Таблица строк: раздел, количество и пары из ключа и текста до самого конца
/// ресурса. Где она начинается, без названий свойств не видно, поэтому подходит
/// то место, с которого вся таблица читается целиком.
pub fn table(bytes: &[u8]) -> Vec<Inline> {
    /// Перед таблицей лежат описание ресурса и его имя.
    const HEADER: usize = 64;
    (HEADER..bytes.len().saturating_sub(16))
        .find_map(|start| {
            let length = u32::from_le_bytes(bytes.get(start..start + 4)?.try_into().ok()?);
            if !(2..256).contains(&length) {
                return None;
            }
            table_at(bytes, start)
        })
        .unwrap_or_default()
}

fn table_at(bytes: &[u8], start: usize) -> Option<Vec<Inline>> {
    /// После таблицы без пометок ресурс сразу кончается.
    const TAIL: usize = 16;
    /// Столько верных строк подряд случайно не бывает.
    const ENOUGH: usize = 3;
    let mut reader = Reader::new(bytes);
    reader.at = start;
    let is_clean = |text: &String| !text.is_empty() && !text.chars().any(char::is_control);
    let section = reader.string().filter(is_clean)?;
    let mut found = Vec::new();
    for _ in 0..reader.count().filter(|count| *count > 0)? {
        found.push(Inline {
            section: section.clone(),
            key: reader.string().filter(is_clean)?,
            text: reader.string()?,
        });
    }
    let has_notes = reader.u32()? != 0;
    let is_end = !has_notes && bytes.len() - reader.at <= TAIL;
    (is_end || found.len() >= ENOUGH).then_some(found)
}

fn key(bytes: &[u8], at: usize) -> Option<&str> {
    let key = bytes.get(at..at + KEY + 1)?;
    let is_key = key[KEY] == 0
        && key[..KEY]
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'A'..=b'F'));
    is_key
        .then(|| std::str::from_utf8(&key[..KEY]).ok())
        .flatten()
}

/// Свойство: раздел, ключ и текст подряд.
fn property(bytes: &[u8], at: usize, key: &str) -> Option<Inline> {
    let mut reader = Reader::new(bytes);
    reader.at = at + 4 + KEY + 1;
    let text = reader.string()?;
    Some(Inline {
        section: section_before(bytes, at)?,
        key: key.to_owned(),
        text,
    })
}

/// Раздел заканчивается на месте `end`, а где он начинается, видно по длине.
fn section_before(bytes: &[u8], end: usize) -> Option<String> {
    let number = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if number(end.checked_sub(4)?)? == 0 {
        return Some(String::new());
    }
    (2..LONGEST_SECTION).find_map(|length| {
        let start = end.checked_sub(length + 4)?;
        if number(start)? as usize != length {
            return None;
        }
        let mut reader = Reader::new(bytes);
        reader.at = start;
        reader
            .string()
            .filter(|section| !section.chars().any(char::is_control))
    })
}

/// Текст в скрипте: сначала сам текст, затем ключ и раздел.
fn script(bytes: &[u8], at: usize, key: &str) -> Option<Inline> {
    /// Вид выражения: текст с ключом.
    const TEXT: [u8; 2] = [0x29, 1];
    const LONGEST: usize = 4096;
    let section_at = at + 1 + KEY + 1;
    if *bytes.get(section_at)? != PLAIN {
        return None;
    }
    let section = bytes.get(section_at + 1..)?;
    let section = &section[..section.iter().take(LONGEST_SECTION).position(|b| *b == 0)?];
    let start = bytes.get(at.saturating_sub(LONGEST)..at)?;
    let start = memmem::rfind(start, &TEXT)?;
    let text = &bytes[at.saturating_sub(LONGEST) + start + 2..at];
    let text = match *text.first()? {
        PLAIN => {
            let (last, text) = text[1..].split_last()?;
            (*last == 0 && !text.contains(&0))
                .then(|| text.iter().map(|byte| char::from(*byte)).collect())?
        }
        WIDE => {
            let units: Vec<_> = text[1..]
                .as_chunks()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            let (last, units) = units.split_last()?;
            (*last == 0 && !units.contains(&0))
                .then(|| String::from_utf16(units).ok())
                .flatten()?
        }
        _ => return None,
    };
    Some(Inline {
        section: std::str::from_utf8(section).ok()?.to_owned(),
        key: key.to_owned(),
        text,
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::bytes::{put_count, put_string};

    pub const ONE: &str = "0123456789ABCDEF0123456789ABCDEF";
    const TWO: &str = "FFFF456789ABCDEF0123456789ABCDEF";

    fn line(section: &str, key: &str, text: &str) -> Inline {
        Inline {
            section: section.to_owned(),
            key: key.to_owned(),
            text: text.to_owned(),
        }
    }

    /// Свойство с текстом, а вокруг него посторонние байты.
    pub fn text(section: &str, key: &str, text: &str) -> Vec<u8> {
        let mut bytes = vec![7; 9];
        bytes.extend([0; 5]);
        for part in [section, key, text] {
            put_string(&mut bytes, part).expect("пишется");
        }
        bytes.extend([7; 9]);
        bytes
    }

    #[test]
    fn properties_and_scripts_are_found() {
        let mut bytes = text("", ONE, "Start");
        bytes.extend(text("Menu", TWO, "Café — über"));
        bytes.extend([0x29, 1, WIDE]);
        "Да\0"
            .encode_utf16()
            .for_each(|unit| bytes.extend(unit.to_le_bytes()));
        for part in [ONE, "Script"] {
            bytes.push(PLAIN);
            bytes.extend(part.as_bytes());
            bytes.push(0);
        }
        bytes.extend([0x29, 1, PLAIN]);
        bytes.extend(b"Go on\0");
        for part in [TWO, ""] {
            bytes.push(PLAIN);
            bytes.extend(part.as_bytes());
            bytes.push(0);
        }
        assert_eq!(
            find(&bytes),
            [
                line("", ONE, "Start"),
                line("Menu", TWO, "Café — über"),
                line("Script", ONE, "Да"),
                line("", TWO, "Go on"),
            ]
        );
        for length in 0..bytes.len() {
            find(&bytes[..length]);
        }
    }

    /// Ресурс с таблицей строк.
    pub fn words(lines: &[(&str, &str)]) -> Vec<u8> {
        let mut bytes = vec![3; 90];
        put_string(&mut bytes, "ST_Menu").expect("пишется");
        put_count(&mut bytes, lines.len()).expect("пишется");
        for (key, text) in lines {
            put_string(&mut bytes, key).expect("пишется");
            put_string(&mut bytes, text).expect("пишется");
        }
        bytes.extend([0; 4]);
        bytes
    }

    #[test]
    fn table_is_found_only_when_it_is_whole() {
        let bytes = words(&[("start", "Start"), ("quit", "Quit")]);
        let lines = [
            line("ST_Menu", "start", "Start"),
            line("ST_Menu", "quit", "Quit"),
        ];
        assert_eq!(table(&bytes), lines);
        assert_eq!(table(&bytes[..bytes.len() - 6]), []);
        // За двумя строками лежит что-то ещё: похоже на случайное совпадение.
        assert_eq!(table(&[bytes, vec![9; 40]].concat()), []);
    }
}
