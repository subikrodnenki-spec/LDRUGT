//! Строки из кода игры на .NET. Небольшие студии часто пишут весь текст прямо
//! в коде. Файл только читается: менять его нельзя.

use crate::FormatError;

/// С этих букв начинаются описания внутри сборки.
const METADATA: &[u8] = b"BSJB";
/// Список строк, записанных в коде в кавычках.
const USER_STRINGS: &[u8] = b"#US";

/// Все строки сборки в том порядке, в каком они встречаются в коде.
pub fn strings(assembly: &[u8]) -> Result<Vec<String>, FormatError> {
    memchr::memmem::find_iter(assembly, METADATA)
        .find_map(|start| read(&assembly[start..]))
        .ok_or_else(|| FormatError::new("в файле нет строк .NET"))
}

fn read(metadata: &[u8]) -> Option<Vec<String>> {
    let version = usize::try_from(number(metadata, 12)?).ok()?;
    // Те же четыре буквы могут встретиться и случайно, а здесь стоит `v4.0…`.
    if metadata.get(16) != Some(&b'v') {
        return None;
    }
    let mut at = 16_usize.checked_add(version)?;
    let count = u16::from_le_bytes(metadata.get(at + 2..at + 4)?.try_into().ok()?);
    at += 4;
    for _ in 0..count {
        let start = usize::try_from(number(metadata, at)?).ok()?;
        let size = usize::try_from(number(metadata, at + 4)?).ok()?;
        let name = metadata.get(at + 8..)?;
        let name = &name[..name.iter().position(|byte| *byte == 0)?];
        if name == USER_STRINGS {
            return list(metadata.get(start..start.checked_add(size)?)?);
        }
        at += 8 + (name.len() + 1).next_multiple_of(4);
    }
    // В коде нет ни одной строки.
    Some(Vec::new())
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let part = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(part.try_into().ok()?))
}

/// Перед каждой строкой записана её длина, а за ней стоит служебный байт.
fn list(mut heap: &[u8]) -> Option<Vec<String>> {
    let mut found = Vec::new();
    while let [first, rest @ ..] = heap {
        let (length, rest) = match first {
            0..0x80 => (usize::from(*first), rest),
            0x80..0xC0 => {
                let [second, rest @ ..] = rest else { break };
                (usize::from(first & 0x3F) << 8 | usize::from(*second), rest)
            }
            _ => {
                let [second, third, fourth, rest @ ..] = rest else {
                    break;
                };
                let bytes = [first & 0x1F, *second, *third, *fourth];
                (usize::try_from(u32::from_be_bytes(bytes)).ok()?, rest)
            }
        };
        let text = rest.get(..length)?;
        heap = &rest[length..];
        let units: Vec<_> = text
            .as_chunks()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        // Обрывки букв бывают в шифрованных таблицах, текста там нет.
        if let Ok(text) = String::from_utf16(&units)
            && !text.is_empty()
        {
            found.push(text);
        }
    }
    Some(found)
}

/// Сборка, в которой есть только строки: для тестов.
#[cfg(any(test, feature = "samples"))]
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn sample(texts: &[&str]) -> Vec<u8> {
    let mut heap = vec![0];
    for text in texts {
        let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let length = units.len() + 1;
        if length < 0x80 {
            heap.push(length as u8);
        } else {
            heap.extend((length as u16 | 0x8000).to_be_bytes());
        }
        heap.extend(units);
        heap.push(0);
    }
    let mut bytes = b"MZ, BSJB".to_vec();
    bytes.extend(METADATA);
    bytes.extend([1, 0, 1, 0, 0, 0, 0, 0, 4, 0, 0, 0]);
    bytes.extend(b"v4.0\0\0\x02\0");
    // Два списка: пустой и сами строки.
    for (start, size, name) in [
        (56_u32, 0_u32, &b"#Strings\0\0\0\0"[..]),
        (56, heap.len() as u32, b"#US\0"),
    ] {
        bytes.extend(start.to_le_bytes());
        bytes.extend(size.to_le_bytes());
        bytes.extend(name);
    }
    bytes.extend(heap);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_of_the_code_are_read_in_order() {
        let long = "Очень длинная строка. ".repeat(20);
        let texts = ["Gold Axe", "", "You found it!", &long];
        let found = strings(&sample(&texts)).expect("сборка читается");
        assert_eq!(found, ["Gold Axe", "You found it!", &long]);
    }

    #[test]
    fn other_and_damaged_files_are_refused() {
        assert!(strings(b"MZ").is_err());
        let whole = sample(&["Gold Axe", "You found it!"]);
        for length in 0..whole.len() - 1 {
            assert!(strings(&whole[..length]).is_err(), "{length}");
        }
    }
}
