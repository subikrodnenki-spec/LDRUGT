//! Текст ЦЕЛИКОМ ЗАГЛАВНЫМИ. Модели видели его мало и на нём выдумывают
//! слова, поэтому получают такую строку обычными буквами, а в игру перевод
//! возвращается снова заглавными.

use std::borrow::Cow;
use std::collections::HashMap;

use ugt_core::Cast;

use crate::markup::{self, Piece};
use crate::{Line, japanese};

/// Сокращения, в которых есть гласная. Без гласных (HP, XP, NPC) они видны сами.
const SHORT: [&str; 20] = [
    "ai", "aoe", "ap", "api", "atk", "ceo", "dna", "eu", "gui", "id", "ip", "ok", "tv", "ufo",
    "ui", "uk", "usa", "usb", "vip", "wasd",
];
/// Слова без гласных, которые сокращениями не являются.
const WORDS: [&str; 12] = [
    "brr", "dr", "grr", "hm", "hmm", "mr", "mrs", "ms", "pfft", "psst", "shh", "tsk",
];
/// «PRESS A TO JUMP»: здесь A это кнопка, а не артикль.
const PRESS: [&str; 5] = ["hit", "hold", "press", "push", "tap"];
const AFTER_BUTTON: [&str; 6] = ["", "and", "for", "or", "to", "when"];
/// Реже слово с большой буквы оказывается случайностью, а не именем.
const MIN_MENTIONS: usize = 2;
/// Самое длинное окончание в падежах: «Джеком», «Клариными».
const LONGEST_ENDING: usize = 4;

/// Имена и названия игры: обычными буквами они пишутся с большой.
#[derive(Debug, Default)]
pub struct Names {
    english: HashMap<String, String>,
    russian: Vec<String>,
}

impl Names {
    /// Берёт имена из списка персонажей и из строк, написанных обычными буквами.
    pub fn find(lines: &[Line<'_>], cast: &Cast) -> Self {
        let mut counts: HashMap<String, (HashMap<&str, usize>, usize)> = HashMap::new();
        for line in lines.iter().filter(|line| !is_shout(line.text)) {
            let mut inside = false;
            for (word, before) in words(line.text) {
                let (capital, lower) = counts.entry(word.to_lowercase()).or_default();
                if word.starts_with(char::is_lowercase) {
                    *lower += 1;
                } else if inside && before == " " && word.chars().any(char::is_lowercase) {
                    *capital.entry(word).or_default() += 1;
                }
                inside = word.ends_with(char::is_lowercase);
            }
        }
        let mut english: HashMap<_, _> = counts
            .into_iter()
            .filter_map(|(word, (capital, lower))| {
                let total: usize = capital.values().sum();
                let (name, _) = capital
                    .into_iter()
                    .max_by(|left, right| left.1.cmp(&right.1).then(right.0.cmp(left.0)))?;
                (total >= MIN_MENTIONS && lower * 10 <= total).then(|| (word, name.to_owned()))
            })
            .collect();
        // Одно имя бывает записано по-разному. `Lilith` лучше, чем `LILITH`, а
        // хуже всего `lilith`: оно побеждает, только если других нет.
        let mut spelled: Vec<_> = cast
            .characters
            .iter()
            .flat_map(|character| words(&character.name))
            .map(|(word, _)| {
                let is_capital = word.starts_with(char::is_uppercase);
                let is_usual = is_capital && word.chars().any(char::is_lowercase);
                (is_capital, is_usual, word)
            })
            .collect();
        spelled.sort_unstable();
        for (is_capital, _, word) in spelled {
            let lower = word.to_lowercase();
            let name = if is_capital {
                word.to_owned()
            } else {
                capitalized(&lower)
            };
            english.insert(lower, name);
        }
        let mut russian = Vec::new();
        for character in &cast.characters {
            for (word, _) in character.translation.iter().flat_map(|name| words(name)) {
                russian.push(word.to_lowercase());
            }
        }
        Self { english, russian }
    }

    /// Строка обычными буквами: первая буква предложения и имена большие.
    /// Обычная строка не меняется.
    pub fn quiet<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if !is_shout(text) {
            return Cow::Borrowed(text);
        }
        let all: Vec<_> = words(text).collect();
        lowered(text, |index, word| {
            let lower = word.to_lowercase();
            let near = |index: Option<usize>| {
                index
                    .and_then(|index| all.get(index))
                    .map_or(String::new(), |(word, _)| word.to_lowercase())
            };
            let after_apostrophe = all[index].1.ends_with(['\'', '’']);
            let is_button = lower == "a"
                && PRESS.contains(&near(index.checked_sub(1)).as_str())
                && AFTER_BUTTON.contains(&near(Some(index + 1)).as_str());
            if let Some(name) = self.english.get(&lower) {
                Some(name.clone())
            } else if lower == "i" || is_button || (!after_apostrophe && is_short_form(&lower)) {
                Some(word.to_owned())
            } else {
                None
            }
        })
        .into()
    }

    /// Перевод строки `source` обычными буквами, если она вся заглавными.
    pub fn quiet_translation<'a>(&self, source: &str, translation: &'a str) -> Cow<'a, str> {
        if !is_shout(source) {
            return Cow::Borrowed(translation);
        }
        lowered(translation, |_, word| {
            let lower = word.to_lowercase();
            let is_name = self.russian.iter().any(|name| {
                let stem = name.trim_end_matches(['а', 'я', 'ь', 'й']);
                lower
                    .strip_prefix(stem)
                    .is_some_and(|ending| ending.chars().count() <= LONGEST_ENDING)
                    && stem.chars().count() > 2
            });
            if is_name {
                Some(capitalized(&lower))
            } else {
                (word.is_ascii() || (word.chars().count() > 1 && !has_vowel(&lower)))
                    .then(|| word.to_owned())
            }
        })
        .into()
    }
}

/// Возвращает переводу заглавные буквы, если оригинал был написан ими.
/// Переменные и теги не меняются.
pub fn raise(source: &str, translation: String) -> String {
    if is_shout(source) {
        loud(&translation)
    } else {
        translation
    }
}

/// Тот же текст заглавными. Переменные и теги не меняются.
#[must_use]
pub fn loud(text: &str) -> String {
    markup::split(text)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => Cow::Owned(text.to_uppercase()),
            Piece::Markup(code) => Cow::Borrowed(code),
        })
        .collect()
}

/// Написан ли текст целиком заглавными. Короткие сокращения вроде HP не
/// считаются.
pub fn is_shout(text: &str) -> bool {
    // В японском заглавных букв нет.
    if japanese::is_japanese(text) {
        return false;
    }
    let mut short = 0;
    for piece in markup::split(text) {
        let Piece::Text(piece) = piece else { continue };
        if piece.chars().any(char::is_lowercase) {
            return false;
        }
        for word in piece.split(|c: char| !c.is_alphabetic()) {
            match word.chars().count() {
                0 | 1 => {}
                2 | 3 => short += usize::from(!is_short_form(&word.to_lowercase())),
                _ => short += 2,
            }
        }
    }
    short >= 2
}

fn is_short_form(lower: &str) -> bool {
    SHORT.contains(&lower) || !(has_vowel(lower) || WORDS.contains(&lower) || lower == "a")
}

fn has_vowel(lower: &str) -> bool {
    lower.contains(|c: char| !c.is_ascii() && c < '\u{0250}' || "aeiouyаеёиоуыэюя".contains(c))
}

/// Слова текста и то, что стоит перед каждым из них после прошлого слова.
fn words(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut found = Vec::new();
    for piece in markup::split(text) {
        let Piece::Text(mut piece) = piece else {
            continue;
        };
        while let Some(start) = piece.find(char::is_alphabetic) {
            let word = &piece[start..];
            let end = word
                .find(|c: char| !c.is_alphabetic())
                .unwrap_or(word.len());
            found.push((&word[..end], &piece[..start]));
            piece = &word[end..];
        }
    }
    found.into_iter()
}

/// Пишет слова маленькими буквами, а начало предложения с большой. `keep`
/// получает номер слова и само слово и может вернуть готовое написание.
fn lowered(text: &str, keep: impl Fn(usize, &str) -> Option<String>) -> String {
    let mut result = String::with_capacity(text.len());
    let mut is_start = true;
    let mut index = 0;
    for piece in markup::split(text) {
        let mut piece = match piece {
            Piece::Text(piece) => piece,
            Piece::Markup(code) => {
                result.push_str(code);
                continue;
            }
        };
        while !piece.is_empty() {
            let start = piece.find(char::is_alphabetic).unwrap_or(piece.len());
            let (between, word) = piece.split_at(start);
            result.push_str(between);
            is_start |= between.contains(['.', '!', '?', '…']);
            let end = word
                .find(|c: char| !c.is_alphabetic())
                .unwrap_or(word.len());
            let (word, rest) = word.split_at(end);
            piece = rest;
            if word.is_empty() {
                continue;
            }
            match keep(index, word) {
                Some(ready) => result.push_str(&ready),
                None if is_start => result.push_str(&capitalized(&word.to_lowercase())),
                None => result.push_str(&word.to_lowercase()),
            }
            is_start = false;
            index += 1;
        }
    }
    result
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use ugt_core::{Character, Gender};

    use super::*;

    fn names() -> Names {
        let cast = Cast {
            hero: None,
            characters: ["clara", "Clara", "CLARA", "TINA"]
                .map(|name| Character {
                    name: name.to_owned(),
                    translation: Some("Клара".to_owned()),
                    gender: Some(Gender::Woman),
                    by_user: false,
                })
                .to_vec(),
        };
        let lines = [
            "Welcome to Pandora, stranger.",
            "We left Pandora and the Old gate",
            "This old Gate is an old gate",
        ];
        Names::find(&lines.map(Line::new), &cast)
    }

    #[test]
    fn shout_is_told_from_abbreviations() {
        for text in [
            "GAME OVER",
            "WHO ARE YOU?",
            "<b>WARNING</b>",
            "\\c[2]START {count}",
            "GO ON",
        ] {
            assert!(is_shout(text), "{text}");
        }
        for text in [
            "HP",
            "HP / MP",
            "OK",
            "A",
            "XP 5",
            "Game OVER",
            "",
            "[E]",
            "TV",
        ] {
            assert!(!is_shout(text), "{text}");
        }
    }

    #[test]
    fn shout_becomes_an_ordinary_sentence() {
        for (source, expected) in [
            ("WHAT DID I DO? I'M SORRY!", "What did I do? I'm sorry!"),
            ("DON'T TOUCH CLARA'S BED", "Don't touch Clara's bed"),
            ("WHERE IS TINA?", "Where is TINA?"),
            ("PANDORA HAS AN OLD GATE", "Pandora has an old gate"),
            ("PRESS A TO JUMP", "Press A to jump"),
            ("PRESS A BUTTON", "Press a button"),
            ("PRESS LB: +5 HP", "Press LB: +5 HP"),
            ("YOUR DNA, MR. FOX", "Your DNA, mr. Fox"),
            (
                "<b>DO NOT</b> LEAVE {Name}\nNOW",
                "<b>Do not</b> leave {Name}\nnow",
            ),
            ("Quiet LINE", "Quiet LINE"),
        ] {
            assert_eq!(names().quiet(source), expected);
        }
    }

    #[test]
    fn translation_goes_there_and_back() {
        let source = "CLARA IS HERE. <color=red>RUN</color> {Name}, +5 HP";
        let loud = "КЛАРУ ВИДЕЛИ. <color=red>БЕГИ</color> {Name}, +5 HP";
        let quiet = "Клару видели. <color=red>Беги</color> {Name}, +5 HP";
        assert_eq!(names().quiet_translation(source, loud), quiet);
        assert_eq!(raise(source, quiet.to_owned()), loud);
        assert_eq!(raise("Quiet", "Тихо".to_owned()), "Тихо");
        assert_eq!(names().quiet_translation("Quiet", "ДНК"), "ДНК");
    }
}
