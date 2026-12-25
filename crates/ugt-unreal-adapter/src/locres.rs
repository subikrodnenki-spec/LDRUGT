//! Файл перевода Unreal Engine (`.locres`): строки по разделам и ключам.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use crate::bytes::{Reader, put_count, put_string};

const MAGIC: [u8; 16] = [
    0x0E, 0x14, 0x74, 0x75, 0x67, 0x4A, 0x03, 0xFC, 0x4A, 0x15, 0x90, 0x9D, 0xC3, 0x37, 0x7F, 0x1B,
];

pub struct Locres<'a> {
    bytes: &'a [u8],
    /// Начало общего списка строк. В самых старых файлах его нет, и строки
    /// лежат прямо рядом с ключами.
    table: Option<usize>,
    counts_uses: bool,
    pub lines: Vec<Line>,
}

pub struct Line {
    pub section: String,
    pub key: String,
    pub text: String,
    /// Где записана строка или её номер в списке.
    place: Range<usize>,
}

impl<'a> Locres<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let mut reader = Reader::new(bytes);
        let mut version = 0;
        let mut table = None;
        if bytes.starts_with(&MAGIC) {
            reader.at = MAGIC.len();
            version = reader.byte()?;
            table = Some(reader.size()?);
        }
        if version > 3 {
            return None;
        }
        let mut texts = Vec::new();
        if let Some(start) = table {
            let mut list = Reader::new(bytes);
            list.at = start;
            for _ in 0..list.count()? {
                texts.push(list.string()?);
                if version >= 2 {
                    list.u32()?;
                }
            }
            if !list.is_done() {
                return None;
            }
        }
        // С версии 2 перед каждым ключом записан его хеш.
        if version >= 2 {
            reader.u32()?;
        }
        let key = |reader: &mut Reader<'_>| {
            if version >= 2 {
                reader.u32()?;
            }
            reader.string()
        };
        let mut lines = Vec::new();
        for _ in 0..reader.count()? {
            let section = key(&mut reader)?;
            for _ in 0..reader.count()? {
                let key = key(&mut reader)?;
                reader.u32()?;
                let start = reader.at;
                let text = if table.is_some() {
                    texts.get(reader.count()?)?.clone()
                } else {
                    reader.string()?
                };
                lines.push(Line {
                    section: section.clone(),
                    key,
                    text,
                    place: start..reader.at,
                });
            }
        }
        (reader.at == table.unwrap_or(bytes.len())).then_some(Self {
            bytes,
            table,
            counts_uses: version >= 2,
            lines,
        })
    }

    /// Тот же файл, где строка заменена, если `edit` вернула для неё другую.
    pub fn replace(&self, edit: &mut dyn FnMut(&Line) -> Option<String>) -> Option<Vec<u8>> {
        let mut result = Vec::with_capacity(self.bytes.len());
        let mut copied = 0;
        let mut texts: Vec<(String, u32)> = Vec::new();
        let mut known: HashMap<String, usize> = HashMap::new();
        for line in &self.lines {
            let text = edit(line).unwrap_or_else(|| line.text.clone());
            result.extend(&self.bytes[copied..line.place.start]);
            copied = line.place.end;
            if self.table.is_none() {
                put_string(&mut result, &text)?;
                continue;
            }
            let index = *known.entry(text.clone()).or_insert_with(|| {
                texts.push((text, 0));
                texts.len() - 1
            });
            texts[index].1 += 1;
            put_count(&mut result, index)?;
        }
        result.extend(&self.bytes[copied..self.table.unwrap_or(self.bytes.len())]);
        if self.table.is_some() {
            put_count(&mut result, texts.len())?;
            for (text, uses) in &texts {
                put_string(&mut result, text)?;
                if self.counts_uses {
                    result.extend(uses.to_le_bytes());
                }
            }
        }
        Some(result)
    }
}

/// Сумма исходного текста, как её считает движок: CRC-32, где каждая буква
/// занимает четыре байта.
pub fn sum(text: &str) -> u32 {
    let mut sum = u32::MAX;
    for byte in text
        .encode_utf16()
        .flat_map(|unit| u32::from(unit).to_le_bytes())
    {
        sum ^= u32::from(byte);
        for _ in 0..8 {
            sum = sum >> 1 ^ if sum & 1 == 1 { 0xEDB8_8320 } else { 0 };
        }
    }
    !sum
}

/// Строка нового файла: раздел, ключ, сумма исходного текста и перевод.
pub type NewLine<'a> = (&'a str, &'a str, u32, &'a str);

/// Новый файл. Первая версия устроена проще всех, и её читают все движки
/// с этим форматом.
pub fn create(lines: &[NewLine<'_>]) -> Option<Vec<u8>> {
    let mut sections: BTreeMap<&str, Vec<&NewLine<'_>>> = BTreeMap::new();
    for line in lines {
        sections.entry(line.0).or_default().push(line);
    }
    let mut result = MAGIC.to_vec();
    result.push(1);
    let place = result.len();
    result.extend([0; 8]);
    put_count(&mut result, sections.len())?;
    let mut texts = Vec::new();
    for (section, lines) in sections {
        put_string(&mut result, section)?;
        put_count(&mut result, lines.len())?;
        for (_, key, sum, text) in lines {
            put_string(&mut result, key)?;
            result.extend(sum.to_le_bytes());
            put_count(&mut result, texts.len())?;
            texts.push(*text);
        }
    }
    let table = result.len() as u64;
    result[place..place + 8].copy_from_slice(&table.to_le_bytes());
    put_count(&mut result, texts.len())?;
    for text in texts {
        put_string(&mut result, text)?;
    }
    Some(result)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Файл с одним разделом.
    pub fn locres(version: u8, lines: &[(&str, &str)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        if version > 0 {
            bytes.extend(MAGIC);
            bytes.push(version);
            bytes.extend([0; 8]);
        }
        let number = |bytes: &mut Vec<u8>| {
            if version >= 2 {
                bytes.extend(7_u32.to_le_bytes());
            }
        };
        number(&mut bytes);
        put_count(&mut bytes, 1).expect("пишется");
        number(&mut bytes);
        put_string(&mut bytes, "Menu").expect("пишется");
        put_count(&mut bytes, lines.len()).expect("пишется");
        for (index, (key, text)) in lines.iter().enumerate() {
            number(&mut bytes);
            put_string(&mut bytes, key).expect("пишется");
            bytes.extend(9_u32.to_le_bytes());
            if version > 0 {
                put_count(&mut bytes, index).expect("пишется");
            } else {
                put_string(&mut bytes, text).expect("пишется");
            }
        }
        if version > 0 {
            let table = bytes.len() as u64;
            bytes[17..25].copy_from_slice(&table.to_le_bytes());
            put_count(&mut bytes, lines.len()).expect("пишется");
            for (_, text) in lines {
                put_string(&mut bytes, text).expect("пишется");
                if version >= 2 {
                    bytes.extend(1_u32.to_le_bytes());
                }
            }
        }
        bytes
    }

    #[test]
    fn lines_are_replaced_in_every_version() {
        for version in 0..=3 {
            let bytes = locres(version, &[("start", "Start"), ("quit", "Quit")]);
            let file = Locres::parse(&bytes).expect("файл читается");
            assert_eq!(
                file.replace(&mut |_| None),
                Some(bytes.clone()),
                "{version}"
            );
            let changed = file
                .replace(&mut |line| (line.key == "start").then(|| "Начать".to_owned()))
                .expect("файл собирается");
            let changed = Locres::parse(&changed).expect("файл читается");
            let texts: Vec<_> = changed
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect();
            assert_eq!(texts, ["Начать", "Quit"]);
            assert_eq!(changed.lines[0].section, "Menu");
        }
    }

    #[test]
    fn new_file_is_read_back() {
        let bytes = create(&[
            ("", "A1", sum("Start"), "Начать"),
            ("Menu", "B2", 5, "Выход"),
        ])
        .expect("файл собирается");
        let file = Locres::parse(&bytes).expect("файл читается");
        let lines: Vec<_> = file
            .lines
            .iter()
            .map(|line| (&*line.section, &*line.key, &*line.text))
            .collect();
        assert_eq!(lines, [("", "A1", "Начать"), ("Menu", "B2", "Выход")]);
        // Сумма из настоящей игры стоит сразу за ключом.
        let place = [&b"A1\0"[..], &sum("Start").to_le_bytes()].concat();
        assert!(bytes.windows(place.len()).any(|part| part == place));
    }

    #[test]
    fn damaged_files_are_refused() {
        let bytes = locres(3, &[("start", "Start")]);
        assert!(Locres::parse(&bytes[..bytes.len() - 1]).is_none());
        assert!(Locres::parse(&locres(9, &[])).is_none());
        assert!(Locres::parse(b"text").is_none());
    }
}
