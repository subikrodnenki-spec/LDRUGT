//! Перевод, готовый ещё до запуска игры: UGT взял строки из её файлов.
//!
//! Мод получает его файлом и показывает сразу, ничего не спрашивая. Остаются
//! строки, в которые игра подставляет имена и числа: их узнаёт сервер UGT.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use ugt_core::BuiltFile;
use ugt_translation::loud;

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
/// Заглавными игры пишут названия кнопок и настроек, а не целые абзацы.
const LONGEST_LOUD: usize = 80;

/// Файл перевода для мода.
#[must_use]
pub fn ready_file(translations: &[(String, String)]) -> BuiltFile {
    let mut text = String::from("// Перевод, который UGT сделал до запуска игры\n");
    // Так мод отмечает правила, а не обычные строки.
    let is_rule = |source: &str| source.starts_with("r:") || source.starts_with("sr:");
    let mut write = |source: &str, translation: &str| {
        if !is_rule(source) && !PLACE.is_match(&LABEL.replace_all(source, "")) {
            // Запись в строку не может закончиться ошибкой.
            let (source, translation) = (with_mod_labels(source), with_mod_labels(translation));
            let _ = writeln!(text, "{}={}", escape(&source), escape(&translation));
        }
    };
    let mut written: HashSet<Cow<'_, str>> = HashSet::new();
    for (source, translation) in translations {
        write(source, translation);
        written.insert(Cow::Borrowed(source));
    }
    // В файле игры «Weapon Position», а на экране бывает «WEAPON POSITION».
    for (source, translation) in translations {
        let is_label = source.chars().count() <= LONGEST_LOUD && !is_rule(source);
        if is_label && written.insert(Cow::Owned(loud(source))) {
            write(&loud(source), &loud(translation));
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
    /// Те же строки, если игра напишет их заглавными.
    loud: HashMap<String, String>,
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
                    .loud
                    .entry(source.trim().to_uppercase())
                    .or_insert_with(|| loud(&translation));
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
        self.whole(text).map(str::to_owned).or_else(|| {
            let is_loud = loud(text) == text;
            self.patterns.iter().find_map(|pattern| {
                let filled = pattern.fill(text, |value| self.whole(value))?;
                Some(if is_loud { loud(&filled) } else { filled })
            })
        })
    }

    fn whole(&self, text: &str) -> Option<&str> {
        let exact = self.exact.get(text);
        let found = exact.or_else(|| {
            let is_loud = loud(text) == text;
            is_loud.then(|| self.loud.get(&text.to_uppercase()))?
        });
        found.map(String::as_str)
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
        let mut text = String::from("(?si)^");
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
    fn fill<'a>(
        &self,
        text: &'a str,
        known: impl Fn(&'a str) -> Option<&'a str>,
    ) -> Option<String> {
        let found = self.text.captures(text)?;
        let mut values: HashMap<&str, &'a str> = HashMap::new();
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
            known(value).unwrap_or(value).to_owned()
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
                r"A \= B\\c=А \= Б",
                r"ONE\r\nTWO=РАЗ\nДВА",
                r"SEE HTTPS:\u002f\u002fSITE=СМОТРИ HTTPS:\u002f\u002fSITE",
                r"\u00231 FAN=\u00231",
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
    fn text_written_in_capitals_by_the_game_is_known() {
        let ready = ready(&[
            ("Parry <b>Flash</b>", "Вспышка <b>парирования</b>"),
            ("Intern", "Стажёр"),
            ("Required position: {State}", "Нужная должность: {State}"),
            ("BACK", "СПИНА"),
            ("Back", "Назад"),
        ]);
        let find = |text| ready.find(text);
        assert_eq!(
            find("PARRY <b>FLASH</b>").as_deref(),
            Some("ВСПЫШКА <b>ПАРИРОВАНИЯ</b>")
        );
        assert_eq!(
            find("REQUIRED POSITION: INTERN").as_deref(),
            Some("НУЖНАЯ ДОЛЖНОСТЬ: СТАЖЁР")
        );
        assert_eq!(find("BACK").as_deref(), Some("СПИНА"));
        assert_eq!(find("parry <b>flash</b>"), None);
        let file = ready_file(&[
            ("Weapon Position".to_owned(), "Положение оружия".to_owned()),
            ("WEAPON POSITION".to_owned(), "ГДЕ ОРУЖИЕ".to_owned()),
        ]);
        let text = String::from_utf8(file.bytes).expect("это текст");
        assert_eq!(text.lines().count(), 3, "{text}");
        assert!(text.ends_with("WEAPON POSITION=ГДЕ ОРУЖИЕ\n"));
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
