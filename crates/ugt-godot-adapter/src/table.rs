//! Таблица переводов Godot, файл `.translation`. Ключей в ней нет, только их
//! контрольные суммы, поэтому русский текст записывается в копию английской
//! таблицы на место прежнего: так находится каждая строка.

use std::collections::BTreeMap;

use crate::smaz;
use crate::text::unpacked_resource;

const STRING: usize = 5;
const BYTES: usize = 31;
const NUMBERS: usize = 32;
/// Свободное место в таблице сумм.
const EMPTY: usize = 0xFFFF_FFFF;

pub struct Table {
    /// Файл без сжатия.
    bytes: Vec<u8>,
    /// Где лежат три части: суммы, описания строк и сами строки.
    hashes: Part,
    buckets: Part,
    strings: Part,
}

#[derive(Clone, Copy)]
struct Part {
    /// Место первого числа, перед ним записана длина.
    start: usize,
    length: usize,
}

/// Строка таблицы: место её описания и текст.
#[derive(Debug, PartialEq, Eq)]
pub struct Message {
    pub place: usize,
    pub text: String,
}

fn number(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
}

/// Конец строки, которая начинается со своей длины.
fn after_string(bytes: &[u8], at: usize) -> Option<usize> {
    (at + 4)
        .checked_add(number(bytes, at)?)
        .filter(|end| *end <= bytes.len())
}

fn string(bytes: &[u8], at: usize) -> Option<&str> {
    let text = bytes.get(at + 4..after_string(bytes, at)?)?;
    std::str::from_utf8(text)
        .ok()
        .map(|text| text.trim_end_matches('\0'))
}

impl Table {
    /// `None`: это не таблица или она устроена необычно.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let bytes = unpacked_resource(bytes)?;
        if !bytes.starts_with(b"RSRC") {
            return None;
        }
        // Заголовок: подпись, пять чисел, вид ресурса и запас в 64 байта.
        let mut at = after_string(&bytes, 24)? + 64;
        let mut names = Vec::new();
        let count = number(&bytes, at)?;
        at += 4;
        for _ in 0..count {
            names.push(string(&bytes, at)?.to_owned());
            at = after_string(&bytes, at)?;
        }
        // Чужих ресурсов у таблицы нет, а своя запись одна.
        if number(&bytes, at)? != 0 || number(&bytes, at + 4)? != 1 {
            return None;
        }
        at = number(&bytes, after_string(&bytes, at + 8)?)?;
        if !matches!(
            string(&bytes, at)?,
            "OptimizedTranslation" | "PHashTranslation"
        ) {
            return None;
        }
        at = after_string(&bytes, at)?;
        let count = number(&bytes, at)?;
        at += 4;
        let mut parts = BTreeMap::new();
        for _ in 0..count {
            let name = names.get(number(&bytes, at)?)?.as_str();
            let kind = number(&bytes, at + 4)?;
            at += 8;
            match kind {
                // Пусто: например, у таблицы нет своего сценария.
                1 => {}
                STRING => at = after_string(&bytes, at)?,
                BYTES | NUMBERS => {
                    let size = if kind == BYTES { 1 } else { 4 };
                    let length = number(&bytes, at)?.checked_mul(size)?;
                    let part = Part {
                        start: at + 4,
                        length,
                    };
                    at = part
                        .start
                        .checked_add(length.checked_next_multiple_of(4)?)?;
                    if part.start + length > bytes.len() {
                        return None;
                    }
                    parts.insert(name, part);
                }
                _ => return None,
            }
        }
        let table = Self {
            hashes: *parts.get("hash_table")?,
            buckets: *parts.get("bucket_table")?,
            strings: *parts.get("strings")?,
            bytes,
        };
        table.messages()?;
        Some(table)
    }

    fn bucket(&self, index: usize) -> Option<usize> {
        let at = index.checked_mul(4)?;
        (at + 4 <= self.buckets.length)
            .then(|| number(&self.bytes, self.buckets.start + at))
            .flatten()
    }

    fn text(&self, place: usize) -> Option<String> {
        let start = self.strings.start.checked_add(self.bucket(place + 1)?)?;
        let packed = self.bucket(place + 2)?;
        let end = start.checked_add(packed)?;
        if end > self.strings.start + self.strings.length {
            return None;
        }
        let bytes = self.bytes.get(start..end)?;
        let text = if packed == self.bucket(place + 3)? {
            bytes.to_vec()
        } else {
            smaz::unpack(bytes)?
        };
        let text = String::from_utf8(text).ok()?;
        Some(text.trim_end_matches('\0').to_owned())
    }

    /// Все строки по порядку. `None`: таблица испорчена.
    pub fn messages(&self) -> Option<Vec<Message>> {
        let mut found = Vec::new();
        for index in 0..self.hashes.length / 4 {
            let bucket = number(&self.bytes, self.hashes.start + index * 4)?;
            if bucket == EMPTY {
                continue;
            }
            for item in 0..self.bucket(bucket)? {
                let place = item.checked_mul(4)?.checked_add(bucket + 2)?;
                found.push(Message {
                    place,
                    text: self.text(place)?,
                });
            }
        }
        Some(found)
    }

    /// Есть ли в таблице такой ключ.
    pub fn has_key(&self, key: &str) -> bool {
        fn sum(start: u32, key: &str) -> u32 {
            let start = if start == 0 { 0x0100_0193 } else { start };
            key.bytes().fold(start, |sum, byte| {
                sum.wrapping_mul(0x0100_0193) ^ i32::from(byte.cast_signed()).cast_unsigned()
            })
        }
        let find = || {
            let index = (sum(0, key) as usize).checked_rem(self.hashes.length / 4)?;
            let bucket = number(&self.bytes, self.hashes.start + index * 4)?;
            if bucket == EMPTY {
                return None;
            }
            let wanted = sum(u32::try_from(self.bucket(bucket + 1)?).ok()?, key) as usize;
            (0..self.bucket(bucket)?)
                .find(|item| self.bucket(bucket + 2 + item * 4) == Some(wanted))
        };
        find().is_some()
    }

    /// Та же таблица с новым текстом. `None`: она вышла слишком большой.
    pub fn with(&self, translation: impl Fn(usize) -> Option<String>) -> Option<Vec<u8>> {
        let mut bytes = self.bytes.clone();
        let mut strings = Vec::new();
        for message in self.messages()? {
            let text = translation(message.place).unwrap_or(message.text);
            let size = u32::try_from(text.len() + 1).ok()?.to_le_bytes();
            // Одинаковые размеры значат, что строка не сжата.
            let start = u32::try_from(strings.len()).ok()?.to_le_bytes();
            let at = self.buckets.start + (message.place + 1) * 4;
            bytes
                .get_mut(at..at + 12)?
                .copy_from_slice(&[start, size, size].concat());
            strings.extend(text.as_bytes());
            strings.push(0);
        }
        let length = u32::try_from(strings.len()).ok()?.to_le_bytes();
        strings.resize(strings.len().next_multiple_of(4), 0);
        let end = self.strings.start + self.strings.length.next_multiple_of(4);
        Some(
            [
                bytes.get(..self.strings.start - 4)?,
                &length,
                &strings,
                bytes.get(end..)?,
            ]
            .concat(),
        )
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn put(bytes: &mut Vec<u8>, number: usize) {
        bytes.extend(u32::try_from(number).expect("мало").to_le_bytes());
    }

    fn put_string(bytes: &mut Vec<u8>, text: &str) {
        put(bytes, text.len() + 1);
        bytes.extend(text.as_bytes());
        bytes.push(0);
    }

    /// Сумма ключа `START`, посчитанная так же, как в движке.
    fn sum(key: &str) -> usize {
        key.bytes().fold(0x0100_0193_u32, |sum, byte| {
            sum.wrapping_mul(0x0100_0193) ^ u32::from(byte)
        }) as usize
    }

    /// Таблица с одним ключом `START`. Текст в ней сжат.
    pub fn table() -> Vec<u8> {
        let packed = [1, 0, 254, b'E', 9, 30, 254, 0];
        let text = "the End \0".len();
        let mut bytes = b"RSRC".to_vec();
        for number in [0, 0, 4, 3, 6] {
            put(&mut bytes, number);
        }
        put_string(&mut bytes, "OptimizedTranslation");
        bytes.extend([0; 64]);
        let names = ["hash_table", "bucket_table", "strings", "script"];
        put(&mut bytes, names.len());
        for name in names {
            put_string(&mut bytes, name);
        }
        put(&mut bytes, 0);
        put(&mut bytes, 1);
        put_string(&mut bytes, "local://1");
        let start = bytes.len() + 8;
        put(&mut bytes, start);
        put(&mut bytes, 0);
        put_string(&mut bytes, "OptimizedTranslation");
        put(&mut bytes, 4);
        // Две суммы: вторая свободна или занята, смотря куда попал ключ.
        let mut hashes = [EMPTY, EMPTY];
        hashes[sum("START") % 2] = 0;
        for number in [0, NUMBERS, 2, hashes[0], hashes[1]] {
            put(&mut bytes, number);
        }
        for number in [1, NUMBERS, 6, 1, 0, sum("START"), 0, packed.len(), text] {
            put(&mut bytes, number);
        }
        for number in [2, BYTES, packed.len()] {
            put(&mut bytes, number);
        }
        bytes.extend(packed);
        put(&mut bytes, 3);
        put(&mut bytes, 1);
        bytes.extend(b"RSRC");
        bytes
    }

    #[test]
    fn text_is_replaced_and_keys_stay() {
        let bytes = table();
        let table = Table::parse(&bytes).expect("таблица читается");
        let message = |text: &str| Message {
            place: 2,
            text: text.to_owned(),
        };
        assert_eq!(table.messages(), Some(vec![message("the End ")]));
        assert!(table.has_key("START") && !table.has_key("STOP"));

        let new = table
            .with(|_| Some("Конец".to_owned()))
            .expect("собирается");
        assert!(new.ends_with(b"RSRC"));
        let new = Table::parse(&new).expect("таблица читается");
        assert_eq!(new.messages(), Some(vec![message("Конец")]));
        assert!(new.has_key("START"));
    }

    #[test]
    fn damaged_tables_are_refused() {
        let bytes = table();
        for length in [0, 30, 100, bytes.len() - 20] {
            assert!(Table::parse(&bytes[..length]).is_none(), "{length}");
        }
    }
}
