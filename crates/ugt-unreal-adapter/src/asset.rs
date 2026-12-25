//! Ресурс Unreal Engine 4: описание (`.uasset`) и содержимое (`.uexp`).
//! Меняется только содержимое, описание подгоняется под новые размеры.

use std::ops::Range;

use crate::bytes::Reader;

const TAG: u32 = 0x9E2A_83C1;
/// Свойства записаны без названий: разобрать их нельзя.
const UNVERSIONED: u32 = 0x2000;
const NAME_HASH: usize = 4;
const IMPORT: usize = 28;

pub struct Asset<'a> {
    header: &'a [u8],
    pub body: &'a [u8],
    pub names: Vec<String>,
    /// До этого места в описании записаны размеры.
    names_at: usize,
    pub objects: Vec<Object>,
}

pub struct Object {
    pub class: String,
    /// Место содержимого в `.uexp`.
    pub data: Range<usize>,
    /// Где в описании записаны размер и место.
    record: usize,
}

/// Не разобрать ли такой ресурс по названиям свойств: их либо нет, либо это
/// Unreal Engine 5, где описание устроено иначе.
pub fn is_unreadable(header: &[u8]) -> bool {
    let read = || {
        let mut reader = Reader::new(header);
        if reader.u32()? != TAG {
            return None;
        }
        if reader.i32()? < -7 {
            return Some(true);
        }
        reader.take(12)?;
        let versions = reader.count()?;
        reader.take(versions.checked_mul(20)?)?;
        reader.count()?;
        reader.string()?;
        Some(reader.u32()? & UNVERSIONED != 0)
    };
    read().unwrap_or_default()
}

impl<'a> Asset<'a> {
    pub fn parse(header: &'a [u8], body: &'a [u8]) -> Option<Self> {
        let mut reader = Reader::new(header);
        if reader.u32()? != TAG {
            return None;
        }
        // Описание Unreal Engine 5 (-8 и ниже) устроено иначе.
        let kind = reader.i32()?;
        if !(-7..=-5).contains(&kind) {
            return None;
        }
        reader.take(12)?;
        let versions = reader.count()?;
        reader.take(versions.checked_mul(20)?)?;
        let size = reader.count()?;
        reader.string()?;
        if reader.u32()? & UNVERSIONED != 0 || size != header.len() {
            return None;
        }
        let mut table = || Some((reader.count()?, reader.count()?));
        let (name_count, names_at) = table()?;
        table()?;
        let (object_count, objects_at) = table()?;
        let (import_count, imports_at) = table()?;
        let after_objects = reader.count()?;

        let mut reader = Reader::new(header);
        reader.at = names_at;
        let mut names = Vec::new();
        for _ in 0..name_count {
            names.push(reader.string()?);
            reader.take(NAME_HASH)?;
        }

        reader.at = imports_at;
        let mut imports = Vec::new();
        for _ in 0..import_count {
            let mut import = Reader::new(reader.take(IMPORT)?);
            import.take(20)?;
            imports.push(names.get(import.count()?)?.as_str());
        }

        let record = after_objects
            .checked_sub(objects_at)?
            .checked_div(object_count)?;
        let mut objects = Vec::new();
        for index in 0..object_count {
            let start = objects_at + index * record;
            let mut object = Reader::new(header.get(start..start.checked_add(record)?)?);
            let class = object.i32()?;
            object.take(24)?;
            let (size, at) = (object.size()?, object.size()?);
            let at = at.checked_sub(header.len())?;
            let data = at..at.checked_add(size)?;
            body.get(data.clone())?;
            let class = match usize::try_from(-i64::from(class)) {
                Ok(import) if import > 0 => (*imports.get(import - 1)?).to_owned(),
                _ => String::new(),
            };
            objects.push(Object {
                class,
                data,
                record: start + 28,
            });
        }
        Some(Self {
            header,
            body,
            names,
            names_at,
            objects,
        })
    }

    /// Ресурс, в котором заменено содержимое части объектов.
    pub fn rebuild(&self, changed: &[Option<Vec<u8>>]) -> Option<(Vec<u8>, Vec<u8>)> {
        let mut header = self.header.to_vec();
        let mut body = Vec::with_capacity(self.body.len());
        let mut order: Vec<_> = self.objects.iter().zip(changed).collect();
        order.sort_by_key(|(object, _)| object.data.start);
        let mut copied = 0;
        for (object, new) in order {
            body.extend(self.body.get(copied..object.data.start)?);
            copied = object.data.end;
            let start = body.len();
            match new {
                Some(data) => body.extend(data),
                None => body.extend(&self.body[object.data.clone()]),
            }
            let size = body.len() - start;
            for (place, number) in [
                (object.record, size),
                (object.record + 8, start + header.len()),
            ] {
                header
                    .get_mut(place..place + 8)?
                    .copy_from_slice(&(number as u64).to_le_bytes());
            }
        }
        let old_end = (copied + header.len()) as u64;
        let new_end = (body.len() + header.len()) as u64;
        body.extend(&self.body[copied..]);
        self.move_end(&mut header, old_end, new_end);
        Some((header, body))
    }

    /// В описании записано, где кончаются объекты. Точное место этого числа
    /// зависит от версии движка, зато само оно известно.
    fn move_end(&self, header: &mut [u8], old: u64, new: u64) {
        let old = old.to_le_bytes();
        let sizes = &mut header[..self.names_at];
        if let Some(at) = sizes.windows(8).position(|part| part == old) {
            sizes[at..at + 8].copy_from_slice(&new.to_le_bytes());
        }
    }
}
