//! Шрифты GameMaker: в `data.win` лежат уже нарисованные буквы, а рядом
//! записано, какие. Недостающие русские буквы дорисовывает
//! `ugt-gamemaker-adapter`, а здесь видно, где их не хватает.

use std::collections::HashSet;

use ugt_core::{GameFiles, InspectError};

use crate::GameFont;
use crate::check::RUSSIAN;

const FILE: &str = "data.win";
/// Разделов в файле немного, их имена состоят из четырёх букв.
const MAX_SECTIONS: usize = 64;
const MAX_SECTION: usize = 64 << 20;

/// `None`: файл устроен необычно, и что в нём за шрифты, неизвестно.
pub fn fonts(files: &dyn GameFiles) -> Result<Option<Vec<GameFont>>, InspectError> {
    let Some((start, section)) = section(files, *b"FONT")? else {
        return Ok(None);
    };
    let Some(found) = parse(&section, start) else {
        return Ok(None);
    };
    let mut fonts = Vec::new();
    for (name_at, letters) in found {
        // Шрифты с одними цифрами или иероглифами английский текст не
        // показывают, и русские буквы в них не нужны.
        let has = |letter| letters.contains(&letter);
        if !"ABC".chars().all(has) || has('あ') {
            continue;
        }
        let Some(name) = name(files, name_at)? else {
            return Ok(None);
        };
        fonts.push(GameFont {
            name,
            has_russian: Some(RUSSIAN.chars().all(|letter| letters.contains(&letter))),
            replacement: None,
        });
    }
    Ok(Some(fonts))
}

fn number(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
}

/// Раздел файла и место, где начинается его содержимое.
fn section(
    files: &dyn GameFiles,
    wanted: [u8; 4],
) -> Result<Option<(usize, Vec<u8>)>, InspectError> {
    if !files.read_part(FILE, 0, 4)?.starts_with(b"FORM") {
        return Ok(None);
    }
    let mut at = 8_u64;
    for _ in 0..MAX_SECTIONS {
        let header = files.read_part(FILE, at, 8)?;
        let Some(size) = number(&header, 4) else {
            return Ok(None);
        };
        at += 8;
        if header.starts_with(&wanted) {
            let start = usize::try_from(at).unwrap_or(usize::MAX);
            return Ok(if size > MAX_SECTION {
                None
            } else {
                Some((start, files.read_part(FILE, at, size)?))
            });
        }
        at += size as u64;
    }
    Ok(None)
}

/// Где записано имя шрифта и какие в нём буквы. Все места считаются от начала
/// файла, а не раздела.
fn parse(section: &[u8], start: usize) -> Option<Vec<(usize, HashSet<char>)>> {
    let count = number(section, 0)?;
    let mut fonts = Vec::new();
    for index in 0..count {
        let font = number(section, 4 + index * 4)?.checked_sub(start)?;
        let name = number(section, font)?;
        // В разных версиях перед буквами разное число настроек. Список букв
        // узнаётся по тому, что первая стоит сразу за ним.
        let letters = (24..=80).step_by(4).find_map(|shift| {
            let list = font + shift;
            let count = number(section, list).filter(|count| (1..=70_000).contains(count))?;
            let first = number(section, list + 4)?.checked_sub(start)?;
            if first != list + 4 + count * 4 {
                return None;
            }
            (0..count)
                .map(|index| {
                    let letter = number(section, list + 4 + index * 4)?.checked_sub(start)?;
                    let code = section.get(letter..letter.checked_add(2)?)?;
                    let code = u32::from(u16::from_le_bytes([code[0], code[1]]));
                    Some(char::from_u32(code).unwrap_or('\u{fffd}'))
                })
                .collect::<Option<HashSet<_>>>()
        })?;
        fonts.push((name, letters));
    }
    Some(fonts)
}

fn name(files: &dyn GameFiles, at: usize) -> Result<Option<String>, InspectError> {
    let Some(length_at) = at.checked_sub(4) else {
        return Ok(None);
    };
    let length = number(&files.read_part(FILE, length_at as u64, 4)?, 0);
    let Some(length) = length.filter(|length| *length < 1000) else {
        return Ok(None);
    };
    let bytes = files.read_part(FILE, at as u64, length)?;
    Ok(String::from_utf8(bytes).ok())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use ugt_core::DiskFiles;

    fn data(fonts: &[(&str, &str)]) -> Vec<u8> {
        let mut bytes = b"FORM\0\0\0\0GEN8\x04\0\0\0abcdFONT\0\0\0\0".to_vec();
        let start = bytes.len();
        let put = |bytes: &mut Vec<u8>, at: usize, number: usize| {
            let number = u32::try_from(number).expect("мало").to_le_bytes();
            bytes[at..at + 4].copy_from_slice(&number);
        };
        bytes.resize(start + 4 + fonts.len() * 4, 0);
        put(&mut bytes, start, fonts.len());
        let mut names = Vec::new();
        for (index, (name, letters)) in fonts.iter().enumerate() {
            let font = bytes.len();
            put(&mut bytes, start + 4 + index * 4, font);
            names.push((font, *name));
            let count = letters.chars().count();
            let list = font + 48;
            bytes.resize(list + 4 + count * 4, 0);
            put(&mut bytes, list, count);
            for (index, letter) in letters.chars().enumerate() {
                let at = bytes.len();
                put(&mut bytes, list + 4 + index * 4, at);
                bytes.extend(
                    u16::try_from(u32::from(letter))
                        .expect("мало")
                        .to_le_bytes(),
                );
                bytes.extend([0; 14]);
            }
        }
        let size = bytes.len() - start;
        put(&mut bytes, start - 4, size);
        for (font, name) in names {
            let length = u32::try_from(name.len()).expect("мало");
            bytes.extend(length.to_le_bytes());
            let at = bytes.len();
            put(&mut bytes, font, at);
            bytes.extend(name.as_bytes());
        }
        bytes
    }

    fn fonts(bytes: &[u8]) -> Option<Vec<GameFont>> {
        let dir = tempfile::tempdir().expect("временная папка");
        fs::write(dir.path().join(FILE), bytes).expect("файл пишется");
        super::fonts(&DiskFiles { root: dir.path() }).expect("файл читается")
    }

    #[test]
    fn letters_of_every_font_are_checked() {
        let font = |name: &str, has_russian| GameFont {
            name: name.to_owned(),
            has_russian: Some(has_russian),
            replacement: None,
        };
        assert_eq!(
            fonts(&data(&[
                ("small", "ABCЯ"),
                ("big", &format!("ABC{RUSSIAN}")),
                ("digits", "0123")
            ])),
            Some(vec![font("small", false), font("big", true)])
        );
    }

    #[test]
    fn unusual_files_are_not_guessed() {
        let bytes = data(&[("small", "ABC")]);
        assert_eq!(fonts(b"something"), None);
        assert_eq!(fonts(&bytes[..60]), None);
    }
}
