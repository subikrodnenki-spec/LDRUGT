//! Русские буквы в шрифтах игры. Новых букв UGT не рисует: он берёт шрифт
//! самой игры, в котором они уже есть, например японский или турецкий.

use std::collections::HashMap;

use flate2::read::ZlibDecoder;
use ugt_core::InspectError;

use crate::package::{Export, Package, Reader};

const RUSSIAN: std::ops::RangeInclusive<u16> = 0x410..=0x44F;

/// Нарисованный шрифт: у каждой буквы своё место на картинке.
struct Drawn {
    export: Export,
    family: String,
    has_russian: bool,
    /// Средняя ширина и наибольшая высота латинских букв.
    width: usize,
    height: usize,
}

impl Drawn {
    fn read(package: &Package, export: &Export) -> Option<Self> {
        let (properties, end) = package.properties(export)?;
        let letters = properties.iter().find(|own| own.name == "Characters")?;
        let (at, size) = (letters.start, letters.size);
        let mut reader = Reader {
            bytes: &package.bytes,
            at,
        };
        let count = reader.size()?;
        // Место буквы (4 числа), номер картинки и сдвиг по высоте.
        if count == 0 || size != 4 + count * LETTER {
            return None;
        }
        let mut letters = Vec::with_capacity(count);
        for index in 0..count {
            reader.at = at + 4 + index * LETTER + 8;
            let (width, height) = (reader.size()?, reader.size()?);
            reader.at += 1;
            letters.push((width, height, reader.int()?));
        }
        reader.at = end;
        let mut places = HashMap::new();
        for _ in 0..reader.size()? {
            let [a, b, c, d] = reader.int()?.to_le_bytes();
            places.insert(
                u16::from_le_bytes([a, b]),
                usize::from(u16::from_le_bytes([c, d])),
            );
        }
        let find = |code: u16| {
            let index = if places.is_empty() {
                usize::from(code)
            } else {
                *places.get(&code)?
            };
            letters.get(index).copied()
        };
        let russian: Vec<_> = RUSSIAN.filter_map(find).collect();
        // Если буквы в шрифте нет, вместо неё ставится пустышка, у всех
        // одинаковая. У настоящих букв размеры разные.
        let mut sizes: Vec<_> = russian.iter().map(|(w, h, _)| (w, h)).collect();
        sizes.sort_unstable();
        sizes.dedup();
        let latin: Vec<_> = (0x41..=0x5A).chain(0x61..=0x7A).filter_map(find).collect();
        if latin.len() < 52 {
            return None;
        }
        Some(Self {
            export: export.clone(),
            family: family(&export.name).to_owned(),
            has_russian: russian.len() == RUSSIAN.count() && sizes.len() > 4,
            width: latin.iter().map(|(width, ..)| width).sum::<usize>() / latin.len(),
            height: latin
                .iter()
                .map(|(_, height, shift)| height.saturating_add_signed(*shift as isize))
                .max()?,
        })
    }

    fn distance(&self, other: &Self) -> usize {
        self.width.abs_diff(other.width) + self.height.abs_diff(other.height)
    }
}

pub const LETTER: usize = 21;

/// `F_Style_14_TUR` и `F_Style` это одно семейство.
fn family(name: &str) -> &str {
    let mut name = name;
    while let Some((start, end)) = name.rsplit_once('_') {
        let is_language = end.len() == 3 && end.chars().all(|c| c.is_ascii_uppercase());
        if start.is_empty() || !(is_language || end.chars().all(|c| c.is_ascii_digit())) {
            break;
        }
        name = start;
    }
    name
}

/// Значки кнопок тоже записаны как шрифт.
pub fn is_icons(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["icon", "ps3", "ps4", "xbox", "glyph", "button"]
        .iter()
        .any(|word| name.contains(word))
}

fn drawn(package: &Package) -> Vec<Drawn> {
    package
        .exports("Font")
        .into_iter()
        .filter(|export| !is_icons(&export.name))
        .filter_map(|export| Drawn::read(package, export))
        .collect()
}

/// Есть ли в архиве и шрифт с русскими буквами, и шрифт без них.
pub fn can_replace(package: &Package) -> bool {
    let fonts = drawn(package);
    fonts.iter().any(|font| font.has_russian) && fonts.iter().any(|font| !font.has_russian)
}

/// Архив, в котором каждый шрифт без русских букв заменён похожим из того же
/// архива. Ничего не удаляется: новые шрифты дописаны в конец.
pub fn replaced(package: &Package) -> Option<Vec<u8>> {
    let fonts = drawn(package);
    let mut bytes = package.bytes.clone();
    for font in fonts.iter().filter(|font| !font.has_russian) {
        let donor = donor(font, &fonts)?;
        let start = bytes.len();
        // Первое число это номер ресурса, он остаётся прежним.
        bytes.extend_from_within(font.export.start..font.export.start + 4);
        bytes.extend_from_within(donor.export.start + 4..donor.export.start + donor.export.size);
        let record = font.export.record;
        bytes[record..record + 4]
            .copy_from_slice(&u32::try_from(donor.export.size).ok()?.to_le_bytes());
        bytes[record + 4..record + 8].copy_from_slice(&u32::try_from(start).ok()?.to_le_bytes());
    }
    (bytes.len() > package.bytes.len()).then_some(bytes)
}

/// Похожий шрифт: сначала из того же семейства, а если там русских букв нет, из
/// ближайшего по размеру. Все размеры одного семейства меняются на одно и то же.
fn donor<'a>(font: &Drawn, fonts: &'a [Drawn]) -> Option<&'a Drawn> {
    let nearest = |to: &Drawn, family: &str| {
        fonts
            .iter()
            .filter(|other| other.has_russian && other.family == family)
            .min_by_key(|other| to.distance(other))
    };
    if let Some(own) = nearest(font, &font.family) {
        return Some(own);
    }
    let relatives: Vec<_> = fonts
        .iter()
        .filter(|other| other.family == font.family)
        .collect();
    let family = fonts
        .iter()
        .filter(|other| other.has_russian)
        .map(|other| other.family.as_str())
        .min_by_key(|family| {
            relatives
                .iter()
                .filter_map(|relative| Some(relative.distance(nearest(relative, family)?)))
                .sum::<usize>()
        })?;
    nearest(font, family)
}

/// Изменились ли в архиве только шрифты.
pub fn is_same_except_fonts(old: &Package, new: &[u8]) -> bool {
    let Some(kept) = new.get(..old.bytes.len()) else {
        return false;
    };
    let mut kept = kept.to_vec();
    for export in old.exports("Font") {
        let place = export.record..export.record + 8;
        kept[place.clone()].copy_from_slice(&old.bytes[place]);
    }
    kept == old.bytes
        && Package::parse(new.to_vec())
            .is_some_and(|new| drawn(&new).iter().all(|font| font.has_russian))
}

/// Шрифты меню Scaleform: название и есть ли в нём все русские буквы.
pub fn menu_fonts(package: &Package) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    for export in package.exports("SwfMovie") {
        let bytes = &package.bytes[export.start..export.start + export.size];
        let head = bytes
            .windows(8)
            .position(|part| matches!(part, [b'G' | b'C', b'F', b'X', 6..=20, ..]));
        if let Some(fonts) = head.and_then(|at| movie_fonts(&bytes[at..])) {
            found.extend(fonts);
        }
    }
    found
}

fn movie_fonts(movie: &[u8]) -> Option<Vec<(String, bool)>> {
    use std::io::Read;
    let size = u64::from(u32::from_le_bytes(movie.get(4..8)?.try_into().ok()?));
    let body = movie.get(8..)?;
    let mut data = Vec::new();
    if movie[0] == b'C' {
        ZlibDecoder::new(body)
            .take(size)
            .read_to_end(&mut data)
            .ok()?;
    } else {
        body.take(size).read_to_end(&mut data).ok()?;
    }
    // Рамка кадра записана битами, за ней скорость и число кадров.
    let bits = usize::from(*data.first()? >> 3);
    let mut at = (5 + 4 * bits).div_ceil(8) + 4;
    let mut found = Vec::new();
    while let Some(head) = data.get(at..at + 2) {
        let head = u16::from_le_bytes([head[0], head[1]]);
        at += 2;
        let mut length = usize::from(head & 63);
        if length == 63 {
            length =
                usize::try_from(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?)).ok()?;
            at += 4;
        }
        let tag = data.get(at..at.checked_add(length)?)?;
        at += length;
        match head >> 6 {
            0 => break,
            COMPACT_FONT => found.extend(compact(tag)),
            _ => {}
        }
    }
    Some(found)
}

/// Шрифт, который Scaleform сжал по-своему.
const COMPACT_FONT: u16 = 1005;

/// Название шрифта и таблица букв в конце его записи.
fn compact(tag: &[u8]) -> Option<(String, bool)> {
    let name_end = 2 + tag.get(2..)?.iter().position(|byte| *byte == 0)?;
    let name = String::from_utf8_lossy(&tag[2..name_end]).into_owned();
    // Признаки, размер и три высоты, потом число букв и длина их рисунков.
    let mut reader = Reader {
        bytes: tag,
        at: name_end + 11,
    };
    let (count, drawings) = (reader.size()?, reader.size()?);
    let table = tag
        .get(reader.at + drawings..)?
        .get(..count.checked_mul(8)?)?;
    let russian = table
        .as_chunks::<8>()
        .0
        .iter()
        .filter(|row| RUSSIAN.contains(&u16::from_le_bytes([row[0], row[1]])))
        .count();
    Some((name, russian == RUSSIAN.count()))
}

/// Ошибка чтения не мешает проверить остальные архивы.
pub fn open(read: Result<Vec<u8>, InspectError>) -> Option<Package> {
    Package::parse(read.ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_languages_belong_to_one_family() {
        for (name, expected) in [
            ("F_Style_14_TUR", "F_Style"),
            ("F_Style", "F_Style"),
            ("F_Type2", "F_Type2"),
            ("Menu_Big", "Menu_Big"),
            ("_12", "_12"),
        ] {
            assert_eq!(family(name), expected);
        }
        assert!(is_icons("Font_Xbox18"));
        assert!(!is_icons("F_Style"));
    }

    #[test]
    fn compact_font_tells_which_letters_it_has() {
        let font = |codes: &[u16]| {
            let mut tag = b"\x01\0Main\0".to_vec();
            tag.extend([0; 10]);
            tag.extend(u32::try_from(codes.len()).expect("мало букв").to_le_bytes());
            tag.extend(3_u32.to_le_bytes());
            tag.extend([7; 3]);
            for code in codes {
                tag.extend(code.to_le_bytes());
                tag.extend([0; 6]);
            }
            tag
        };
        let russian: Vec<_> = RUSSIAN.collect();
        assert_eq!(compact(&font(&russian)), Some(("Main".to_owned(), true)));
        assert_eq!(compact(&font(&[65, 66])), Some(("Main".to_owned(), false)));
        assert_eq!(compact(&font(&russian)[..40]), None);
    }
}
