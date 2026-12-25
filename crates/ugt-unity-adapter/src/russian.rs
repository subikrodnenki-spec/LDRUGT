//! Есть ли в игре готовый русский текст от разработчика.

use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;

use ugt_core::InspectError;

/// Общие ресурсы, где игры хранят свои таблицы с текстом.
const FILES: [&str; 3] = [
    "resources.assets",
    "sharedassets0.assets",
    "globalgamemanagers.assets",
];
/// Столько русских букв не наберётся из списка языков или таблицы символов
/// шрифта: это несколько страниц текста.
const ENOUGH: usize = 20_000;
const CHUNK: usize = 1 << 20;

pub fn has_text(data: &Path) -> Result<bool, InspectError> {
    for name in FILES {
        let path = data.join(name);
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(InspectError::at(&path)(error)),
        };
        let mut chunk = vec![0; CHUNK];
        let mut letters = 0;
        loop {
            let read = file.read(&mut chunk).map_err(InspectError::at(&path))?;
            if read == 0 {
                break;
            }
            letters += letters_in_words(&chunk[..read]);
            if letters >= ENOUGH {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Русские буквы UTF-8, которые стоят хотя бы по четыре подряд. В картинках и
/// звуке такие байты тоже встречаются, но не словами.
fn letters_in_words(bytes: &[u8]) -> usize {
    const WORD: usize = 4;
    let (mut total, mut run, mut index) = (0, 0, 0);
    while index < bytes.len() {
        let is_letter = matches!(
            bytes.get(index..index + 2),
            Some([0xD0, 0x90..=0xBF] | [0xD1, 0x80..=0x8F])
        );
        if is_letter {
            run += 1;
            index += 2;
        } else {
            if run >= WORD {
                total += run;
            }
            run = 0;
            index += 1;
        }
    }
    if run >= WORD { total + run } else { total }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_words_are_counted() {
        assert_eq!(letters_in_words("Новая игра, да! New".as_bytes()), 9);
        assert_eq!(letters_in_words(&[0xD0, 0x90, 0, 0xD0, 0x90, 0xD0]), 0);
    }

    #[test]
    fn text_is_told_from_a_list_of_languages() {
        let dir = tempfile::tempdir().expect("временная папка");
        let write = |text: String| {
            std::fs::write(dir.path().join("resources.assets"), text).expect("файл пишется");
            has_text(dir.path()).expect("файл читается")
        };
        assert!(!write("Русский Українська English".to_owned()));
        assert!(write("Начать новую игру. ".repeat(2_000)));
        assert!(!has_text(&dir.path().join("нет")).expect("пустая папка"));
    }
}
