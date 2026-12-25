//! Файлы языка Unreal Engine 3: `[Раздел]`, а под ним `Ключ="Текст"`.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use ugt_core::layout;

/// Файл языка по строкам. Концы строк остаются в самих строках.
pub struct Text {
    lines: Vec<String>,
}

/// Кусок строки файла, который видит игрок.
pub struct Phrase {
    pub key: String,
    pub text: String,
    line: usize,
    range: Range<usize>,
}

impl Text {
    pub fn parse(bytes: &[u8]) -> Self {
        let text = match bytes {
            [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
            [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
            _ => bytes.iter().map(|byte| western(*byte)).collect(),
        };
        Self {
            lines: text.split('\n').map(str::to_owned).collect(),
        }
    }

    /// Движок читает русские буквы только в UTF-16.
    pub fn into_bytes(self) -> Vec<u8> {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in self.lines.join("\n").encode_utf16() {
            bytes.extend(unit.to_le_bytes());
        }
        bytes
    }

    pub fn phrases(&self) -> Vec<Phrase> {
        self.find(|_, raw| is_wanted(raw))
    }

    fn find(&self, is_wanted: impl Fn(&str, &str) -> bool) -> Vec<Phrase> {
        let mut section = "";
        let mut seen: HashMap<(&str, &str), usize> = HashMap::new();
        let mut found = Vec::new();
        for (index, line) in self.lines.iter().enumerate() {
            if let Some(name) = section_name(line) {
                section = name;
                continue;
            }
            let Some((key, start)) = split(line) else {
                continue;
            };
            let number = seen.entry((section, key)).or_default();
            let repeat = *number;
            *number += 1;
            if is_service_section(section) {
                continue;
            }
            for (part, range) in ranges(line, start).into_iter().enumerate() {
                let raw = &line[range.clone()];
                let mut id = format!("{section}/{key}");
                if repeat > 0 {
                    id += &format!("#{repeat}");
                }
                if part > 0 {
                    id += &format!(":{part}");
                }
                if !is_wanted(&id, raw) {
                    continue;
                }
                found.push(Phrase {
                    key: id,
                    text: joined(&readable(raw)).0,
                    line: index,
                    range,
                });
            }
        }
        found
    }

    /// Тот же файл с новыми фразами.
    pub fn with(mut self, translation: impl Fn(&str) -> Option<String>) -> Self {
        // С конца, чтобы места остальных фраз не сдвигались.
        for phrase in self.phrases().into_iter().rev() {
            if let Some(text) = translation(&phrase.key) {
                let line = &mut self.lines[phrase.line];
                let text = match joined(&readable(&line[phrase.range.clone()])).1 {
                    Some(width) => layout::wrap(&text, width).concat().join("\n"),
                    None => text,
                };
                line.replace_range(phrase.range, &written(&text));
            }
        }
        self
    }

    #[cfg(test)]
    /// Значения раздела: ключ и значение.
    pub fn section(&self, wanted: &str) -> Vec<(String, String)> {
        let mut is_inside = false;
        let mut found = Vec::new();
        for line in &self.lines {
            if let Some(name) = section_name(line) {
                is_inside = name.eq_ignore_ascii_case(wanted);
            } else if is_inside && let Some((key, start)) = split(line) {
                found.push((key.to_owned(), line[start..].trim().to_owned()));
            }
        }
        found
    }

    /// Меняет значения в разделе.
    pub fn replace_in(&mut self, wanted: &str, change: impl Fn(&str) -> Option<String>) {
        let mut is_inside = false;
        for line in &mut self.lines {
            if let Some(name) = section_name(line) {
                is_inside = name.eq_ignore_ascii_case(wanted);
            } else if is_inside && let Some((_, start)) = split(line) {
                let end = line.trim_end().len().max(start);
                if let Some(value) = change(line[start..end].trim()) {
                    line.replace_range(start..end, &value);
                }
            }
        }
    }

    /// Что останется от файла, если убрать из него эти фразы и названия шрифтов.
    pub fn skeleton(mut self, phrases: &HashSet<String>) -> Vec<String> {
        for phrase in self.find(|key, _| phrases.contains(key)).into_iter().rev() {
            self.lines[phrase.line].replace_range(phrase.range, "");
        }
        self.replace_in(FONTS, |_| Some(String::new()));
        self.lines
    }
}

/// Раздел, где меню игры узнаёт, какими шрифтами писать.
pub const FONTS: &str = "Fonts";

fn wide(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units: Vec<_> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| unit(*pair))
        .collect();
    String::from_utf16_lossy(&units)
}

/// Буква западной кодировки Windows.
fn western(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

fn section_name(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']')
}

/// Ключ и место, где начинается значение.
fn split(line: &str) -> Option<(&str, usize)> {
    if line.trim_start().starts_with(';') {
        return None;
    }
    let (key, value) = line.split_once('=')?;
    let spaces = value.len() - value.trim_start().len();
    Some((key.trim(), key.len() + 1 + spaces))
}

/// Где в строке лежит текст: целиком, в кавычках или в полях структуры
/// `(Text="...",Time=0)`.
fn ranges(line: &str, start: usize) -> Vec<Range<usize>> {
    let end = line.trim_end().len().max(start);
    let value = &line[start..end];
    if let Some(inside) = value.strip_prefix('"') {
        let end = inside.rfind('"').unwrap_or(inside.len());
        return std::iter::once(start + 1..start + 1 + end).collect();
    }
    if !value.starts_with('(') {
        return std::iter::once(start..end).collect();
    }
    static FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"="((?:[^"\\]|\\.)*)"\s*[,)]"#).expect("выражение проверено тестами")
    });
    FIELD
        .captures_iter(value)
        .filter_map(|found| found.get(1))
        .map(|text| start + text.start()..start + text.end())
        .collect()
}

/// Разделы, которые читает сама программа: шрифты, названия клавиш, справка для
/// разработчиков.
fn is_service_section(section: &str) -> bool {
    const NAMES: [&str; 7] = [
        "fontlib",
        "fonts",
        "ime",
        "translation",
        "language",
        "buttonfont",
        "gamemappedstrings",
    ];
    let section = section.to_ascii_lowercase();
    NAMES.contains(&section.as_str()) || section.contains("commandlet")
}

/// Текст это или служебное значение.
fn is_wanted(raw: &str) -> bool {
    static MARKUP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"<[^<>]*>|\[-?[a-z_]+\]|%\w+%|%[a-zA-Z]\d*\b|`\w+|\\.")
            .expect("выражение проверено тестами")
    });
    let text = MARKUP.replace_all(raw, " ");
    let text = text.trim();
    let has_word = text
        .as_bytes()
        .windows(2)
        .any(|pair| pair.iter().all(u8::is_ascii_alphabetic));
    let is_value = ["true", "false", "none"].contains(&text.to_ascii_lowercase().as_str());
    let is_name = !text.contains(' ')
        && (text.contains(['_', '/', '\\', ':'])
            || text
                .trim_end_matches('.')
                .split('.')
                .filter(|part| !part.is_empty())
                .count()
                > 1);
    has_word && !is_value && !is_name
}

/// Разработчик переносит длинные тексты вручную. По обрывкам фраз хорошо не
/// перевести, поэтому перенесённые строки соединяются, а перевод раскладывается
/// заново по той же ширине. Без вынужденных переносов ширины нет.
fn joined(text: &str) -> (String, Option<usize>) {
    /// Уже этого бывают только надписи, где каждый перенос осмысленный.
    const NARROW: usize = 25;
    let lines: Vec<_> = text.split('\n').collect();
    let width = lines
        .iter()
        .map(|line| layout::visible_length(line))
        .max()
        .unwrap_or_default();
    // В узкой надписи продолжением считается только строка с маленькой буквы.
    let limit = if width < NARROW {
        usize::MAX / 10
    } else {
        width
    };
    let mut parts: Vec<Vec<&str>> = Vec::new();
    for line in lines {
        // Пункт списка или черта из знаков прежнюю строку не продолжает.
        let is_separate = line.starts_with(['-', '*', '•', '=', '#'])
            || !line.contains(|c: char| c.is_alphanumeric());
        match parts.last_mut() {
            Some(part) if !is_separate => part.push(line),
            _ => parts.push(vec![line]),
        }
    }
    let joined = parts
        .into_iter()
        .map(|part| layout::join(part, limit))
        .collect::<Vec<_>>()
        .join("\n");
    let is_changed = joined != text;
    (joined, is_changed.then_some(width))
}

/// Записывает переменные так, чтобы их узнал переводчик: `%NAME%` как
/// `{%NAME%}`, а `[skill]` как `<#[skill]>`. Перенос строки становится обычным.
fn readable(raw: &str) -> String {
    static OWN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"\\n|\\"|<[^<>]*>|(\[-?[a-z_]+\])|(%\w+%|%[a-zA-Z]\d*\b|`\w+)"#)
            .expect("выражение проверено тестами")
    });
    OWN.replace_all(raw, |found: &Captures<'_>| {
        if let Some(tag) = found.get(1) {
            format!("<#{}>", tag.as_str())
        } else if let Some(variable) = found.get(2) {
            format!("{{{}}}", variable.as_str())
        } else {
            match &found[0] {
                "\\n" => "\n".to_owned(),
                "\\\"" => "\"".to_owned(),
                tag => tag.to_owned(),
            }
        }
    })
    .into_owned()
}

/// Обратное к [`readable`]. Кавычки внутри текста сломали бы запись, поэтому
/// вне тегов они становятся одинарными.
fn written(text: &str) -> String {
    static OWN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"<#(\[-?[a-z_]+\])>|\{(%\w+%|%[a-zA-Z]\d*|`\w+)\}|<[^<>]*>|[\n\r"«»„“”—]"#)
            .expect("выражение проверено тестами")
    });
    OWN.replace_all(text, |found: &Captures<'_>| {
        if let Some(own) = found.get(1).or_else(|| found.get(2)) {
            return own.as_str().to_owned();
        }
        match &found[0] {
            "\n" => "\\n",
            "\r" => "",
            "—" => "-",
            tag if tag.starts_with('<') => tag,
            _ => "'",
        }
        .to_owned()
    })
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "; note = Not a text\r\n[Menu]\r\nPlay=Press <Key:A> to [skill]play[-skill]\r\n\
        Quit=\"Quit?\\n\\nThe <font color=\"#fff\">game</font> of %NAME% is \\\"saved\\\"\"\r\n\
        Path=WillowGame.Player\r\nIsOn=True\r\nPlay=Second time \r\n\
        Lines[0]=(Text=\"Hello, `p!\",Time=0,Title=\"Good day\")\r\n\
        [Fonts]\r\nBody=Main Font,normal\r\n[HelpCommandlet]\r\nUsage=Run the tool";

    fn phrases(text: &Text) -> Vec<(String, String)> {
        text.phrases()
            .into_iter()
            .map(|phrase| (phrase.key, phrase.text))
            .collect()
    }

    #[test]
    fn only_visible_text_is_found_and_variables_are_marked() {
        let expected = [
            ("Menu/Play", "Press <Key:A> to <#[skill]>play<#[-skill]>"),
            (
                "Menu/Quit",
                "Quit?\n\nThe <font color=\"#fff\">game</font> of {%NAME%} is \"saved\"",
            ),
            ("Menu/Play#1", "Second time"),
            ("Menu/Lines[0]", "Hello, {`p}!"),
            ("Menu/Lines[0]:1", "Good day"),
        ];
        let found = phrases(&Text::parse(FILE.as_bytes()));
        let found: Vec<_> = found
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn translation_changes_only_the_text() {
        let new = Text::parse(FILE.as_bytes()).with(|key| {
            Some(match key {
                "Menu/Quit" => {
                    "Выйти?\n«Игра» <font color=\"#fff\">{%NAME%}</font> — тут".to_owned()
                }
                "Menu/Play" => "Нажмите <Key:A>, <#[skill]>играть<#[-skill]>".to_owned(),
                "Menu/Lines[0]" => "Привет, {`p}!".to_owned(),
                _ => return None,
            })
        });
        let bytes = new.into_bytes();
        assert_eq!(bytes[..2], [0xFF, 0xFE]);
        let new = Text::parse(&bytes);
        assert_eq!(
            new.lines[2],
            "Play=Нажмите <Key:A>, [skill]играть[-skill]\r"
        );
        assert_eq!(
            new.lines[3],
            "Quit=\"Выйти?\\n'Игра' <font color=\"#fff\">%NAME%</font> - тут\"\r"
        );
        assert_eq!(
            new.lines[7],
            "Lines[0]=(Text=\"Привет, `p!\",Time=0,Title=\"Good day\")\r"
        );
        let old = Text::parse(FILE.as_bytes());
        assert_eq!(old.lines.len(), new.lines.len());
    }

    #[test]
    fn hand_wrapped_text_is_joined_and_wrapped_again() {
        let note = "It has been only days since the\\nremarkable breakthrough.\\n\\n\
            Things I need to buy tomorrow:\\n- soap\\n- a mop\\n==========";
        let file = format!(
            "[Note]\nText=\"{note}\"\nTitle=\"Janitor\\nof the day\"\nHead=\"News\\nNinja\""
        );
        let text = Text::parse(file.as_bytes());
        let found: Vec<_> = text
            .phrases()
            .into_iter()
            .map(|phrase| phrase.text)
            .collect();
        assert_eq!(
            found,
            [
                "It has been only days since the remarkable breakthrough.\n\n\
                 Things I need to buy tomorrow:\n- soap\n- a mop\n==========",
                "Janitor of the day",
                "News\nNinja",
            ]
        );
        let new = text.with(|key| {
            Some(match key {
                "Note/Text" => {
                    "Прошло всего несколько дней с великого открытия.\n\nКупить:\n- мыло".to_owned()
                }
                "Note/Head" => "Новости очень-очень длинные\nНиндзя".to_owned(),
                _ => return None,
            })
        });
        assert_eq!(
            new.lines[1],
            "Text=\"Прошло всего несколько дней с\\nвеликого открытия.\\n\\nКупить:\\n- мыло\""
        );
        assert_eq!(
            new.lines[3],
            "Head=\"Новости очень-очень длинные\\nНиндзя\""
        );
    }

    #[test]
    fn fonts_are_replaced_only_in_their_section() {
        let mut text = Text::parse(FILE.as_bytes());
        assert_eq!(
            text.section("fonts"),
            [("Body".to_owned(), "Main Font,normal".to_owned())]
        );
        text.replace_in(FONTS, |_| Some("Other,normal".to_owned()));
        assert_eq!(text.lines[9], "Body=Other,normal\r");
        let none = HashSet::new();
        let changed = Text::parse(&text.into_bytes()).skeleton(&none);
        assert_eq!(changed, Text::parse(FILE.as_bytes()).skeleton(&none));
    }

    #[test]
    fn old_encodings_and_broken_ends_are_read() {
        assert_eq!(
            Text::parse(b"[A]\nB=It\x92s caf\xe9").section("A")[0].1,
            "It’s café"
        );
        let mut bytes = Text::parse(b"[A]\nB=Text").into_bytes();
        bytes.push(b'"');
        assert_eq!(Text::parse(&bytes).section("A")[0].1, "Text");
    }
}
