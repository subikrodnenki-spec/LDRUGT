//! Архив Ren'Py (`.rpa`): список файлов и их содержимое.
//!
//! Формат открытый, он описан в исходном коде самого движка. Архивы с чужой
//! защитой сюда не подходят и не читаются.

use std::io::Read;

use flate2::read::ZlibDecoder;
use ugt_core::{GameFiles, InspectError};

use crate::pickle::{Pickle, Value};

/// Длина первой строки архива с запасом.
const HEADER: usize = 100;
/// Больше этого список файлов и сценарий не бывают: защита от «бомб» zlib.
const LARGEST: u64 = 512 << 20;

pub struct Entry {
    pub name: String,
    start: u64,
    length: usize,
    prefix: Vec<u8>,
}

pub struct Archive<'a> {
    files: &'a dyn GameFiles,
    path: &'a str,
    pub entries: Vec<Entry>,
}

impl<'a> Archive<'a> {
    /// `None`: это архив незнакомого вида.
    pub fn open(files: &'a dyn GameFiles, path: &'a str) -> Result<Option<Self>, InspectError> {
        let header = files.read_part(path, 0, HEADER)?;
        let Some((offset, key)) = header_fields(&header) else {
            return Ok(None);
        };
        let index = files.read_part(path, offset, usize::MAX)?;
        let entries = unzip(&index).and_then(|index| entries(&index, key));
        Ok(entries.map(|entries| Self {
            files,
            path,
            entries,
        }))
    }

    pub fn read(&self, entry: &Entry) -> Result<Vec<u8>, InspectError> {
        let mut bytes = entry.prefix.clone();
        bytes.extend(self.files.read_part(self.path, entry.start, entry.length)?);
        Ok(bytes)
    }
}

/// Где лежит список файлов и число, которым изменены адреса в нём:
/// `RPA-3.0 00000001c1460111 42424242`.
fn header_fields(header: &[u8]) -> Option<(u64, u64)> {
    let end = header.iter().position(|byte| *byte == b'\n')?;
    let line = std::str::from_utf8(&header[..end]).ok()?;
    let mut words = line.split_ascii_whitespace();
    let version = words.next()?;
    let offset = u64::from_str_radix(words.next()?, 16).ok()?;
    match version {
        "RPA-2.0" => Some((offset, 0)),
        "RPA-3.0" => {
            let mut key = 0;
            for word in words {
                key ^= u64::from_str_radix(word, 16).ok()?;
            }
            Some((offset, key))
        }
        _ => None,
    }
}

fn entries(index: &[u8], key: u64) -> Option<Vec<Entry>> {
    let pickle = Pickle::parse(index)?;
    let Value::Dict(items) = &pickle.values[pickle.root] else {
        return None;
    };
    let mut entries = Vec::with_capacity(items.len());
    for (name, parts) in items {
        // Частей может быть несколько, но движок всегда пишет одну.
        let part = pickle.list(*pickle.list(*parts).first()?);
        let number = |index: usize| -> Option<u64> {
            Some(u64::try_from(pickle.int(*part.get(index)?)?).ok()? ^ key)
        };
        let prefix = match part.get(2).map(|id| &pickle.values[*id]) {
            Some(Value::Bytes(bytes)) => bytes.clone(),
            // Каждый знак такой строки это один байт.
            Some(Value::Text(text)) => text
                .chars()
                .map(|letter| u8::try_from(u32::from(letter)).ok())
                .collect::<Option<_>>()?,
            _ => Vec::new(),
        };
        let length = usize::try_from(number(1)?).ok()?;
        entries.push(Entry {
            name: pickle.text(*name)?.replace('\\', "/"),
            start: number(0)?,
            length: length.checked_sub(prefix.len())?,
            prefix,
        });
    }
    entries.sort_unstable_by(|left, right| left.name.cmp(&right.name));
    Some(entries)
}

/// `None`, если данные не сжаты zlib или повреждены.
pub fn unzip(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut unpacked = Vec::new();
    ZlibDecoder::new(bytes)
        .take(LARGEST)
        .read_to_end(&mut unpacked)
        .ok()?;
    Some(unpacked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_standard_archives_are_accepted() {
        assert_eq!(
            header_fields(b"RPA-3.0 00000001c1460111 42424242\nrest"),
            Some((0x1_C146_0111, 0x4242_4242))
        );
        assert_eq!(header_fields(b"RPA-2.0 00000000000000ff\n"), Some((255, 0)));
        for header in [
            &b"RPA-3.2 00 00 42\n"[..],
            b"ZiX-12B 00\n",
            b"RPA-3.0 ff",
            b"",
        ] {
            assert_eq!(header_fields(header), None);
        }
    }
}
