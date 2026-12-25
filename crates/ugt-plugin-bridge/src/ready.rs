//! Перевод, готовый ещё до запуска игры: UGT взял строки из её файлов.
//!
//! Мод получает его файлом и показывает сразу, ничего не спрашивая. Остаются
//! строки, в которые игра подставляет имена и числа: их узнаёт сервер UGT.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use ugt_core::BuiltFile;

/// Мод читает все файлы `.txt` из этой папки, а свои черновики держит в другом
/// файле, у которого приоритет ниже.
const FILE: &str = "BepInEx/Translation/ru/Text/UGT.txt";

/// Место, куда игра подставит значение: `{Name}`, `{0}`, `{3:00}`. Условия
/// вида `{count:plural:one|many}` меняют сам текст, их UGT не разбирает.
static PLACE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{[^{}:|]*(?::[^{}:|]*)?\}").expect("выражение проверено тестами")
});
/// Место или число: мод присылает числа метками `{#C}`.
static PART: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{[^{}:|]*(?::[^{}:|]*)?\}|\d+(?:[.,]\d+)*").expect("выражение проверено тестами")
});
static LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{#([C-\\])\}").expect("выражение проверено тестами"));
const NUMBER: &str = r"(\{#[C-\\]\}|\d+(?:[.,]\d+)*)";
/// Короткий образец вроде «{0} left» подошёл бы и к чужим строкам.
const MIN_LETTERS: usize = 12;

/// Файл перевода для мода.
#[must_use]
pub fn ready_file(translations: &[(String, String)]) -> BuiltFile {
    let mut text = String::from("// Перевод, который UGT сделал до запуска игры\n");
    for (source, translation) in translations {
        // Так мод отмечает правила, а не обычные строки.
        let is_rule = source.starts_with("r:") || source.starts_with("sr:");
        if !is_rule && !PLACE.is_match(&LABEL.replace_all(source, "")) {
            // Запись в строку не может закончиться ошибкой.
            let (source, translation) = (with_mod_labels(source), with_mod_labels(translation));
            let _ = writeln!(text, "{}={}", escape(&source), escape(&translation));
        }
    }
    BuiltFile {
        relative_path: FILE.to_owned(),
        bytes: text.into_bytes(),
    }
}

/// Место числа в файлах мода обозначено `{{A}}`, а в вопросах к серверу эта же
/// буква сдвинута на две: `ZMCZ`, у нас `{#C}`.
fn with_mod_labels(text: &str) -> Cow<'_, str> {
    LABEL.replace_all(text, |found: &Captures<'_>| {
        let letter = char::from(found[1].as_bytes()[0] - 2);
        format!("{{{{{letter}}}}}")
    })
}

/// Запись, которую понимает `TextHelper.ReadTranslationLineAndDecode` мода.
fn escape(text: &str) -> String {
    let mut line = String::with_capacity(text.len() + 8);
    for (place, c) in text.char_indices() {
        match c {
            '\\' => line.push_str(r"\\"),
            '=' => line.push_str(r"\="),
            '\n' => line.push_str(r"\n"),
            '\r' => line.push_str(r"\r"),
            // «//» начинает примечание, а «#» в начале строки команду.
            '/' if text[place..].starts_with("//") || text[..place].ends_with('/') => {
                line.push_str(r"\u002f");
            }
            '#' if place == 0 => line.push_str(r"\u0023"),
            _ => line.push(c),
        }
    }
    line
}

/// Готовые переводы игры для сервера.
#[derive(Default)]
pub struct Ready {
    exact: HashMap<String, String>,
    patterns: Vec<Pattern>,
}

struct Pattern {
    text: Regex,
    /// Что стояло в исходной строке на месте каждой группы.
    parts: Vec<String>,
    translation: String,
    letters: usize,
}

impl Ready {
    pub fn new(translations: Vec<(String, String)>) -> Self {
        let mut ready = Self::default();
        for (source, translation) in translations {
            if source.contains('{') {
                ready.patterns.extend(Pattern::new(&source, translation));
            } else {
                ready
                    .exact
                    .entry(source.trim().to_owned())
                    .or_insert(translation);
            }
        }
        // Сначала самые точные образцы.
        ready
            .patterns
            .sort_by_key(|pattern| std::cmp::Reverse(pattern.letters));
        ready
    }

    pub fn find(&self, text: &str) -> Option<String> {
        let text = text.trim();
        self.exact.get(text).cloned().or_else(|| {
            self.patterns
                .iter()
                .find_map(|pattern| pattern.fill(text, &self.exact))
        })
    }
}

impl Pattern {
    fn new(source: &str, translation: String) -> Option<Self> {
        let source = source.trim();
        let rest = PLACE.replace_all(source, "");
        let letters = rest.chars().filter(|c| c.is_alphabetic()).count();
        if letters < MIN_LETTERS || rest.contains(['{', '}']) {
            return None;
        }
        let mut text = String::from("(?s)^");
        let mut parts = Vec::new();
        let mut copied = 0;
        for part in PART.find_iter(source) {
            text.push_str(&regex::escape(&source[copied..part.start()]));
            text.push_str(if part.as_str().starts_with('{') {
                "(.+?)"
            } else {
                NUMBER
            });
            parts.push(part.as_str().to_owned());
            copied = part.end();
        }
        text.push_str(&regex::escape(&source[copied..]));
        text.push('$');
        Some(Self {
            text: Regex::new(&text).ok()?,
            parts,
            translation,
            letters,
        })
    }

    /// Подставляет в перевод то, что игра подставила в строку.
    fn fill(&self, text: &str, known: &HashMap<String, String>) -> Option<String> {
        let found = self.text.captures(text)?;
        let mut values: HashMap<&str, &str> = HashMap::new();
        for (part, value) in self.parts.iter().zip(found.iter().skip(1)) {
            let value = value?.as_str();
            if *values.entry(part).or_insert(value) != value {
                return None;
            }
        }
        let mut used = 0;
        let filled = PART.replace_all(&self.translation, |place: &regex::Captures<'_>| {
            let Some(value) = values.get(&place[0]) else {
                return place[0].to_owned();
            };
            used += 1;
            known.get(*value).map_or(*value, String::as_str).to_owned()
        });
        // Потерянное число или имя хуже, чем ещё один вопрос модели.
        (used >= values.len()).then(|| filled.into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(pairs: &[(&str, &str)]) -> Ready {
        Ready::new(
            pairs
                .iter()
                .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                .collect(),
        )
    }

    #[test]
    fn file_is_written_in_the_format_of_the_mod() {
        let pairs = [
            ("a = b\\c", "а = б"),
            ("One\r\nTwo", "Раз\nДва"),
            ("See https://site", "Смотри https://site"),
            ("#1 fan", "#1"),
            ("r:text", "правило"),
            ("Hi {Name}", "Привет, {Name}"),
        ]
        .map(|(a, b)| (a.to_owned(), b.to_owned()));
        let file = ready_file(&pairs);
        let text = String::from_utf8(file.bytes).expect("это текст");
        let lines: Vec<_> = text.lines().skip(1).collect();
        assert_eq!(
            lines,
            [
                r"a \= b\\c=а \= б",
                r"One\r\nTwo=Раз\nДва",
                r"See https:\u002f\u002fsite=Смотри https:\u002f\u002fsite",
                r"\u00231 fan=\u00231",
            ]
        );
    }

    #[test]
    fn names_and_numbers_are_put_into_the_ready_translation() {
        let ready = ready(&[
            ("Settings", "Настройки"),
            ("Intern", "Стажёр"),
            ("{Name} joined the group", "{Name} теперь в группе"),
            ("Required position: {State}", "Нужная должность: {State}"),
            (
                "You worked 3 days, {Name}! {Name}, rest",
                "{Name}, прошло 3 дня",
            ),
        ]);
        let find = |text| ready.find(text);
        assert_eq!(find(" Settings\n").as_deref(), Some("Настройки"));
        assert_eq!(
            find("Bob{#C} joined the group").as_deref(),
            Some("Bob{#C} теперь в группе")
        );
        assert_eq!(
            find("Required position: Intern").as_deref(),
            Some("Нужная должность: Стажёр")
        );
        assert_eq!(
            find("You worked {#C} days, Bob! Bob, rest").as_deref(),
            Some("Bob, прошло {#C} дня")
        );
        assert_eq!(find("You worked {#C} days, Bob! Ann, rest"), None);
        assert_eq!(find("Something else joined"), None);
    }

    #[test]
    fn unclear_patterns_are_not_used() {
        let ready = ready(&[
            ("{0} left", "Осталось {0}"),
            (
                "You have {n:plural:one apple|many apples}",
                "У вас {n:plural:яблоко|яблоки}",
            ),
            ("The number 5 for {0} is gone", "Число для {0} пропало"),
        ]);
        assert_eq!(ready.find("Turn left"), None);
        assert_eq!(ready.find("You have one apple"), None);
        assert_eq!(ready.find("The number {#C} for Bob is gone"), None);
    }
}
