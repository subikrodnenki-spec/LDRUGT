//! Архив RPG Maker XP, VX и VX Ace (`.rgssad`, `.rgss2a`, `.rgss3a`).
//!
//! Содержимое в нём перемешано, но это обычный формат движка: числа для чтения
//! записаны в самом архиве или одинаковы у всех игр. Ключей от чужой защиты
//! здесь нет, и подбирать их UGT не пытается.

use std::collections::HashMap;
use std::ops::Range;

const SIGNATURE: &[u8] = b"RGSSAD\0";
const FIRST_KEY: u32 = 0xDEAD_CAFE;

struct Entry {
    name: String,
    /// Имя так, как оно записано.
    raw_name: Vec<u8>,
    data: Range<usize>,
    key: u32,
}

pub struct Archive {
    bytes: Vec<u8>,
    /// Третья версия хранит список файлов отдельно, в начале.
    has_table: bool,
    entries: Vec<Entry>,
}

impl Archive {
    /// `None`, если архив повреждён или устроен необычно.
    pub fn parse(bytes: Vec<u8>) -> Option<Self> {
        let version = *bytes.strip_prefix(SIGNATURE)?.first()?;
        let (has_table, entries) = match version {
            1 | 2 => (false, sequence(&bytes)?),
            3 => (true, table(&bytes)?),
            _ => return None,
        };
        (!entries.is_empty()).then_some(Self {
            bytes,
            has_table,
            entries,
        })
    }

    /// Имена файлов через `/`, например `Data/Map001.rvdata2`.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|entry| entry.name.as_str())
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let entry = self.entries.iter().find(|entry| entry.name == name)?;
        let mut data = self.bytes[entry.data.clone()].to_vec();
        mix(&mut data, entry.key);
        Some(data)
    }

    /// Такой же архив, в котором часть файлов заменена. Остальные файлы
    /// переносятся как есть.
    pub fn replace(&self, changed: &HashMap<String, Vec<u8>>) -> Option<Vec<u8>> {
        let contents: Vec<_> = self
            .entries
            .iter()
            .map(|entry| match changed.get(&entry.name) {
                Some(data) => {
                    let mut data = data.clone();
                    mix(&mut data, entry.key);
                    data
                }
                None => self.bytes[entry.data.clone()].to_vec(),
            })
            .collect();
        if self.has_table {
            self.with_table(&contents)
        } else {
            self.in_sequence(&contents)
        }
    }

    fn with_table(&self, contents: &[Vec<u8>]) -> Option<Vec<u8>> {
        let key = table_key(&self.bytes)?;
        let table: usize = self.entries.iter().map(|e| 16 + e.raw_name.len()).sum();
        let mut offset = 12 + table + 16;
        let mut result = self.bytes[..12].to_vec();
        for (entry, data) in self.entries.iter().zip(contents) {
            for number in [
                u32::try_from(offset).ok()?,
                u32::try_from(data.len()).ok()?,
                entry.key,
                u32::try_from(entry.raw_name.len()).ok()?,
            ] {
                result.extend((number ^ key).to_le_bytes());
            }
            result.extend(&entry.raw_name);
            offset += data.len();
        }
        // Нулевой адрес означает конец списка.
        result.extend(key.to_le_bytes().repeat(4));
        contents.iter().for_each(|data| result.extend(data));
        Some(result)
    }

    /// Числа в старых архивах зависят только от порядка, и он не меняется.
    fn in_sequence(&self, contents: &[Vec<u8>]) -> Option<Vec<u8>> {
        let mut result = self.bytes[..8].to_vec();
        let mut key = FIRST_KEY;
        for (entry, data) in self.entries.iter().zip(contents) {
            let length = u32::try_from(entry.raw_name.len()).ok()?;
            result.extend((length ^ key).to_le_bytes());
            result.extend(&entry.raw_name);
            for _ in 0..=length {
                key = next(key);
            }
            result.extend((u32::try_from(data.len()).ok()? ^ key).to_le_bytes());
            key = next(key);
            result.extend(data);
        }
        Some(result)
    }
}

const fn next(key: u32) -> u32 {
    key.wrapping_mul(7).wrapping_add(3)
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn table_key(bytes: &[u8]) -> Option<u32> {
    Some(number(bytes, 8)?.wrapping_mul(9).wrapping_add(3))
}

fn table(bytes: &[u8]) -> Option<Vec<Entry>> {
    let key = table_key(bytes)?;
    let mut entries = Vec::new();
    let mut at = 12;
    loop {
        let field = |index: usize| Some(number(bytes, at + index * 4)? ^ key);
        let offset = field(0)? as usize;
        if offset == 0 {
            return Some(entries);
        }
        let (size, own_key, length) = (field(1)? as usize, field(2)?, field(3)? as usize);
        at += 16;
        let raw_name = bytes.get(at..at.checked_add(length)?)?.to_vec();
        at += length;
        let name: Vec<u8> = raw_name
            .iter()
            .zip(key.to_le_bytes().iter().cycle())
            .map(|(byte, key)| byte ^ key)
            .collect();
        entries.push(entry(bytes, &name, raw_name, offset, size, own_key)?);
    }
}

fn sequence(bytes: &[u8]) -> Option<Vec<Entry>> {
    let mut entries = Vec::new();
    let mut key = FIRST_KEY;
    let mut at = 8;
    while at < bytes.len() {
        let length = (number(bytes, at)? ^ key) as usize;
        key = next(key);
        at += 4;
        let raw_name = bytes.get(at..at.checked_add(length)?)?.to_vec();
        at += length;
        let mut name = raw_name.clone();
        for byte in &mut name {
            *byte ^= key.to_le_bytes()[0];
            key = next(key);
        }
        let size = (number(bytes, at)? ^ key) as usize;
        key = next(key);
        at += 4;
        entries.push(entry(bytes, &name, raw_name, at, size, key)?);
        at += size;
    }
    Some(entries)
}

fn entry(
    bytes: &[u8],
    name: &[u8],
    raw_name: Vec<u8>,
    offset: usize,
    size: usize,
    key: u32,
) -> Option<Entry> {
    let data = offset..offset.checked_add(size)?;
    bytes.get(data.clone())?;
    // Имена картинок бывают в старой японской кодировке: важны только данные.
    let name = String::from_utf8_lossy(name).replace('\\', "/");
    Some(Entry {
        name,
        raw_name,
        data,
        key,
    })
}

/// Перемешивает и возвращает обратно: это одно и то же действие.
fn mix(data: &mut [u8], mut key: u32) {
    for chunk in data.chunks_mut(4) {
        for (byte, key) in chunk.iter_mut().zip(key.to_le_bytes()) {
            *byte ^= key;
        }
        key = next(key);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Архив с такими файлами.
    pub fn pack(version: u8, files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut bytes = SIGNATURE.to_vec();
        bytes.push(version);
        let has_table = version == 3;
        if has_table {
            bytes.extend(77_u32.to_le_bytes());
        }
        let mut sequence_key = FIRST_KEY;
        let entries = files
            .iter()
            .map(|(name, _)| {
                let name = name.replace('/', "\\").into_bytes();
                let mut raw_name = name.clone();
                let mut key = 1234;
                if has_table {
                    let key = table_key(&bytes).expect("ключ записан");
                    for (byte, key) in raw_name.iter_mut().zip(key.to_le_bytes().iter().cycle()) {
                        *byte ^= key;
                    }
                } else {
                    sequence_key = next(sequence_key);
                    for byte in &mut raw_name {
                        *byte ^= sequence_key.to_le_bytes()[0];
                        sequence_key = next(sequence_key);
                    }
                    sequence_key = next(sequence_key);
                    key = sequence_key;
                }
                Entry {
                    name: String::from_utf8_lossy(&name).replace('\\', "/"),
                    raw_name,
                    data: 0..0,
                    key,
                }
            })
            .collect();
        let empty = Archive {
            bytes,
            has_table,
            entries,
        };
        let files = files
            .iter()
            .map(|(name, data)| ((*name).to_owned(), data.to_vec()))
            .collect();
        empty.replace(&files).expect("архив собирается")
    }

    #[test]
    fn files_are_read_and_replaced_in_every_version() {
        for version in 1..=3 {
            let bytes = pack(
                version,
                &[("Data/A.rxdata", b"first"), ("b.png", b"picture!!")],
            );
            let archive = Archive::parse(bytes.clone()).expect("архив читается");
            assert_eq!(
                archive.names().collect::<Vec<_>>(),
                ["Data/A.rxdata", "b.png"]
            );
            assert_eq!(
                archive.read("Data/A.rxdata").as_deref(),
                Some(&b"first"[..])
            );
            assert_eq!(archive.replace(&HashMap::new()), Some(bytes));

            let changed = HashMap::from([("Data/A.rxdata".to_owned(), b"longer text".to_vec())]);
            let bytes = archive.replace(&changed).expect("архив собирается");
            let archive = Archive::parse(bytes).expect("архив читается");
            assert_eq!(archive.read("Data/A.rxdata"), Some(b"longer text".to_vec()));
            assert_eq!(archive.read("b.png"), Some(b"picture!!".to_vec()));
        }
    }

    #[test]
    fn damaged_archives_are_refused() {
        let bytes = pack(3, &[("Data/A.rvdata2", b"text")]);
        assert!(Archive::parse(bytes[..bytes.len() - 1].to_vec()).is_none());
        assert!(Archive::parse(bytes[..20].to_vec()).is_none());
        assert!(Archive::parse(b"RGSSAD\0\x09....".to_vec()).is_none());
        assert!(Archive::parse(b"something else".to_vec()).is_none());
    }
}
