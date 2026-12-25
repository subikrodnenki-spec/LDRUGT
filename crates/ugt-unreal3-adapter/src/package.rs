//! Архив ресурсов Unreal Engine 3 (`.upk`): названия, список ресурсов и место
//! каждого в файле.

use crate::lzo::{Packing, is_packed, unpack};

const TAG: u32 = 0x9E2A_83C1;
/// У этих версий движка одинаковое устройство архива.
const VERSIONS: std::ops::RangeInclusive<u32> = 700..=900;
/// Больше записей в исправном архиве не бывает.
const MOST: usize = 2_000_000;

pub struct Package {
    pub bytes: Vec<u8>,
    /// Части внутри архива не сжаты, и его можно записать таким, как он здесь.
    is_plain: bool,
    names: Vec<String>,
    classes: Vec<String>,
    exports: Vec<Export>,
}

#[derive(Clone)]
pub struct Export {
    pub class: String,
    pub name: String,
    pub start: usize,
    pub size: usize,
    /// Где в архиве записаны размер и начало ресурса.
    pub record: usize,
}

/// Свойство ресурса.
pub struct Property<'a> {
    pub name: &'a str,
    pub start: usize,
    pub size: usize,
}

/// Последовательное чтение чисел.
pub struct Reader<'a> {
    pub bytes: &'a [u8],
    pub at: usize,
}

impl Reader<'_> {
    pub fn int(&mut self) -> Option<i32> {
        let part = self.bytes.get(self.at..self.at.checked_add(4)?)?;
        self.at += 4;
        Some(i32::from_le_bytes(part.try_into().ok()?))
    }

    pub fn size(&mut self) -> Option<usize> {
        usize::try_from(self.int()?).ok()
    }

    fn count(&mut self) -> Option<usize> {
        self.size().filter(|count| *count <= MOST)
    }

    fn text(&mut self) -> Option<String> {
        let length = self.int()?;
        let is_wide = length < 0;
        let bytes = usize::try_from(length.unsigned_abs()).ok()? * if is_wide { 2 } else { 1 };
        let part = self.bytes.get(self.at..self.at.checked_add(bytes)?)?;
        self.at += bytes;
        let text: String = if is_wide {
            let units: Vec<_> = part
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            String::from_utf16_lossy(&units)
        } else {
            part.iter().map(|byte| char::from(*byte)).collect()
        };
        Some(text.trim_end_matches('\0').to_owned())
    }
}

impl Package {
    /// `None`: это не архив, он испорчен или устроен незнакомо.
    pub fn parse(bytes: Vec<u8>) -> Option<Self> {
        let bytes = if is_packed(&bytes) {
            unpack(&bytes, 0, Packing::Lzo).or_else(|| unpack(&bytes, 0, Packing::Zlib))?
        } else {
            bytes
        };
        let mut head = Reader {
            bytes: &bytes,
            at: 0,
        };
        if head.int()?.cast_unsigned() != TAG
            || !VERSIONS.contains(&(head.int()?.cast_unsigned() & 0xFFFF))
        {
            return None;
        }
        head.int()?;
        head.text()?;
        head.int()?;
        let (name_count, names_at) = (head.count()?, head.size()?);
        let (export_count, exports_at) = (head.count()?, head.size()?);
        let (import_count, imports_at) = (head.count()?, head.size()?);
        // Дальше место зависимостей, таблица ссылок и номер архива.
        head.at += 4 + 16 + 16;
        head.at += 12 * head.count()?;
        head.at += 8;
        let packing = head.int()?;
        let chunks = head.count()?;
        let bytes = if chunks > 0 {
            let packing = match packing {
                1 => Packing::Zlib,
                2 => Packing::Lzo,
                _ => return None,
            };
            let mut full = Vec::new();
            for _ in 0..chunks {
                let (to, _, from, _) = (head.size()?, head.size()?, head.size()?, head.size()?);
                if full.is_empty() {
                    full.extend_from_slice(bytes.get(..to)?);
                }
                if full.len() != to {
                    return None;
                }
                full.extend(unpack(&bytes, from, packing)?);
            }
            full
        } else {
            bytes
        };

        let mut names = Vec::with_capacity(name_count);
        let mut reader = Reader {
            bytes: &bytes,
            at: names_at,
        };
        for _ in 0..name_count {
            names.push(reader.text()?);
            reader.at += 8;
        }
        let mut classes = Vec::with_capacity(import_count);
        for index in 0..import_count {
            reader.at = imports_at + 28 * index + 20;
            classes.push(names.get(reader.size()?)?.clone());
        }
        reader.at = exports_at;
        let mut exports = Vec::with_capacity(export_count);
        for _ in 0..export_count {
            let record = reader.at;
            let class = reader.int()?;
            // Ссылка на класс из другого архива записана отрицательным числом.
            let class = usize::try_from(-i64::from(class) - 1)
                .ok()
                .and_then(|index| classes.get(index))
                .cloned()
                .unwrap_or_default();
            reader.at += 8;
            let name = names.get(reader.size()?)?.clone();
            reader.at = record + 32;
            let (size, start) = (reader.size()?, reader.size()?);
            reader.at += 4;
            reader.at += 4 * reader.count()? + 20;
            bytes.get(start..start.checked_add(size)?)?;
            exports.push(Export {
                class,
                name,
                start,
                size,
                record: record + 32,
            });
        }
        Some(Self {
            bytes,
            is_plain: chunks == 0,
            names,
            classes,
            exports,
        })
    }

    /// Архив, который можно положить в игру под другим названием. Ресурсы с
    /// пометкой «обязательный» движок относит к архиву, где они были до сборки
    /// игры, и под новым названием их не нашёл бы, поэтому пометка снимается.
    pub fn standalone(mut self) -> Option<Self> {
        const REQUIRED: u8 = 1;
        for export in &self.exports {
            // Пометки записаны сразу после размера и начала ресурса.
            *self.bytes.get_mut(export.record + 8)? &= !REQUIRED;
        }
        self.is_plain.then_some(self)
    }

    pub fn exports(&self, class: &str) -> Vec<&Export> {
        if !self.classes.iter().any(|name| name == class) {
            return Vec::new();
        }
        self.exports
            .iter()
            .filter(|export| export.class == class)
            .collect()
    }

    /// Ресурс по номеру из ссылки. Нумерация идёт с единицы.
    pub fn export(&self, number: usize) -> Option<&Export> {
        self.exports.get(number.checked_sub(1)?)
    }

    /// Название, номер которого записан в этом месте.
    pub fn name_at(&self, at: usize) -> Option<&str> {
        let mut reader = Reader {
            bytes: &self.bytes,
            at,
        };
        self.names.get(reader.size()?).map(String::as_str)
    }

    /// Свойства ресурса и место, где они кончились.
    pub fn properties(&self, export: &Export) -> Option<(Vec<Property<'_>>, usize)> {
        let mut reader = Reader {
            bytes: &self.bytes[..export.start + export.size],
            at: export.start + 4,
        };
        let mut found = Vec::new();
        loop {
            let name = self.names.get(reader.size()?)?;
            reader.at += 4;
            if name == "None" {
                return Some((found, reader.at));
            }
            let kind = self.names.get(reader.size()?)?;
            reader.at += 4;
            let mut size = reader.size()?;
            reader.at += 4;
            match kind.as_str() {
                "StructProperty" | "ByteProperty" => reader.at += 8,
                "BoolProperty" => size = 1,
                _ => {}
            }
            found.push(Property {
                name,
                start: reader.at,
                size,
            });
            reader.at = reader.at.checked_add(size)?;
        }
    }
}
