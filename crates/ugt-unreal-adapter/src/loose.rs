//! Строки, для которых UGT создаёт новый файл перевода: в самой игре его нет.

use crate::inline;
use crate::locres::{NewLine, sum};

/// С этого знака начинается номер такой строки.
pub const MARK: char = '#';
/// Таблицы строк больше не бывают, а искать их долго.
const LARGEST_TABLE: usize = 8 << 20;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Loose {
    pub asset: String,
    pub section: String,
    pub key: String,
    pub text: String,
}

impl Loose {
    /// Номер строки. Сумма исходного текста нужна движку, а заодно меняет
    /// номер, если разработчик поправил строку.
    pub fn id(&self) -> String {
        format!(
            "{MARK}{:08x}/{}/{}/{}",
            sum(&self.text),
            self.section.len(),
            self.section,
            self.key
        )
    }
}

/// Строка файла перевода по её номеру.
pub fn new_line<'a>(id: &'a str, text: &'a str) -> Option<NewLine<'a>> {
    let (sum, rest) = id.strip_prefix(MARK)?.split_once('/')?;
    let (length, rest) = rest.split_once('/')?;
    let (section, key) = rest.split_at_checked(length.parse().ok()?)?;
    Some((
        section,
        key.strip_prefix('/')?,
        u32::from_str_radix(sum, 16).ok()?,
        text,
    ))
}

/// Ресурсы самого движка игрок не видит. А названия перечислений лучше не
/// менять: по ним игра иногда сравнивает значения.
pub fn is_wanted(asset: &str) -> bool {
    let name = asset.rsplit('/').next().unwrap_or(asset);
    let letters: Vec<_> = name.chars().take(3).collect();
    let is_enum = name.starts_with("E_")
        || name.to_ascii_lowercase().starts_with("enum")
        || matches!(letters[..], ['E', b, c] if b.is_ascii_uppercase() && c.is_ascii_lowercase());
    !asset.starts_with("Engine/") && !is_enum
}

/// Похоже ли название на ресурс с текстом: таблицу строк, меню или диалог.
pub fn is_likely(asset: &str) -> bool {
    const WORDS: [&str; 10] = [
        "st_", "string", "text", "dialog", "localiz", "ui", "menu", "widget", "wbp", "quest",
    ];
    let name = asset.to_ascii_lowercase();
    WORDS.iter().any(|word| name.contains(word))
}

/// Надписи, которые редактор ставит сам. Разработчики оставляют их в местах,
/// куда игра потом подставляет другой текст.
const DEFAULTS: [&str; 3] = ["Text Block", "Enter some text", "Text"];

pub fn lines(asset: &str, bytes: &[u8]) -> Vec<Loose> {
    let mut found = inline::find(bytes);
    if bytes.len() <= LARGEST_TABLE {
        found.extend(inline::table(bytes));
    }
    found
        .into_iter()
        .filter(|line| !DEFAULTS.contains(&line.text.as_str()) && !is_service(&line.text))
        .map(|line| Loose {
            asset: asset.to_owned(),
            section: line.section,
            key: line.key,
            text: line.text,
        })
        .collect()
}

/// Служебное название, путь или число.
pub fn is_service(text: &str) -> bool {
    !text.contains(' ')
        && (text.contains(['_', '/', '\\'])
            || text.contains("::")
            || text.chars().any(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_keeps_everything_the_file_needs() {
        let line = Loose {
            asset: String::new(),
            section: "UI/Main".to_owned(),
            key: "a/b".to_owned(),
            text: "Start".to_owned(),
        };
        let id = line.id();
        let expected = ("UI/Main", "a/b", sum("Start"), "Начать");
        assert_eq!(new_line(&id, "Начать"), Some(expected));
        for broken in ["", "#", "#zz/1/a/b", "#00/9/a/b", "0/Line"] {
            assert_eq!(new_line(broken, "Начать"), None, "{broken}");
        }
    }

    #[test]
    fn engine_and_lists_of_values_are_skipped() {
        for asset in [
            "Game/UI/Menu.uasset",
            "Game/EVT_01.uasset",
            "Game/Ending.uasset",
        ] {
            assert!(is_wanted(asset), "{asset}");
        }
        for asset in [
            "Engine/A.uasset",
            "Game/E_Mode.uasset",
            "Game/EPostProcess.uasset",
        ] {
            assert!(!is_wanted(asset), "{asset}");
        }
    }
}
