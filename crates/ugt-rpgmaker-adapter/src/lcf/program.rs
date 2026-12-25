//! Что где лежит в программе игры или её библиотеке (файлы `.exe`, `.dll`).

use std::ops::Range;

/// Имя ресурса: бывает словом или номером.
#[derive(Debug, Clone, Copy)]
pub enum Name {
    Text(&'static str),
    Number(usize),
}

pub fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

pub fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
}

/// Части программы: где начинается в памяти, где в файле и сколько занимает.
fn sections(program: &[u8]) -> Option<(usize, Vec<[usize; 3]>)> {
    let header = u32_at(program, 0x3C)?;
    if program.get(..2)? != b"MZ" || program.get(header..header + 4)? != b"PE\0\0" {
        return None;
    }
    let first = header + 24 + usize::from(u16_at(program, header + 20)?);
    let sections = (0..usize::from(u16_at(program, header + 6)?)).map(|index| {
        let at = first + index * 40;
        Some([
            u32_at(program, at + 12)?,
            u32_at(program, at + 20)?,
            u32_at(program, at + 16)?,
        ])
    });
    Some((header, sections.collect::<Option<_>>()?))
}

/// Переводит адрес в памяти в место в файле.
fn place(sections: &[[usize; 3]], address: usize) -> Option<usize> {
    sections.iter().find_map(|[memory, file, size]| {
        let inside = address.checked_sub(*memory)?;
        (inside < *size).then_some(file + inside)
    })
}

/// Где в файле лежит то, на что указывает код программы.
pub fn pointed(program: &[u8], pointer: usize) -> Option<usize> {
    let (header, sections) = sections(program)?;
    place(
        &sections,
        pointer.checked_sub(u32_at(program, header + 52)?)?,
    )
}

/// Где в файле программы лежит ресурс с таким именем.
pub fn resource(program: &[u8], name: Name) -> Option<Range<usize>> {
    let (header, sections) = sections(program)?;
    // 32-битная программа: таблица ресурсов третья в списке.
    let base = place(&sections, u32_at(program, header + 24 + 96 + 16)?)?;
    let data = find(program, base, base, name, 0)?;
    let start = place(&sections, u32_at(program, data)?)?;
    Some(start..start + u32_at(program, data + 4)?)
}

const IS_FOLDER: usize = 1 << 31;

/// Ресурсы вложены на три уровня: вид, имя, язык.
fn find(program: &[u8], base: usize, folder: usize, name: Name, level: u8) -> Option<usize> {
    let count = u16_at(program, folder + 12)? + u16_at(program, folder + 14)?;
    (0..usize::from(count)).find_map(|index| {
        let id = u32_at(program, folder + 16 + index * 8)?;
        let target = u32_at(program, folder + 20 + index * 8)?;
        if level == 1 && !is_named(program, base, id, name) {
            return None;
        }
        let place = base + (target & !IS_FOLDER);
        if target & IS_FOLDER == 0 {
            return (level == 2).then_some(place);
        }
        (level < 2).then(|| find(program, base, place, name, level + 1))?
    })
}

fn is_named(program: &[u8], base: usize, id: usize, name: Name) -> bool {
    let name = match name {
        Name::Text(name) => name,
        Name::Number(number) => return id == number,
    };
    let at = base + (id & !IS_FOLDER);
    id & IS_FOLDER != 0
        && u16_at(program, at) == u16::try_from(name.len()).ok()
        && name
            .bytes()
            .enumerate()
            .all(|(index, byte)| u16_at(program, at + 2 + index * 2) == Some(byte.into()))
}
