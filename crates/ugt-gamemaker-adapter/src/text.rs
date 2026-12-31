//! Служебные знаки внутри текста GameMaker. У движка их почти нет, их
//! придумывают авторы игр, но с Undertale привычки у многих общие: `^1` это
//! пауза, `&` или `#` перенос, `/` и `%` в конце ждут нажатия, `\E3` меняет лицо.
//! Какие из них есть в этой игре, видно по всему её тексту сразу.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use ugt_core::layout::typical_width;

/// Привычки одной игры.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Style {
    ampersand: bool,
    hash: bool,
    pauses: bool,
    /// `\E3`: одна буква и один знак.
    codes: bool,
    /// `~1`: сюда игра подставит имя или число.
    values: bool,
    /// `/` и `%` в конце.
    endings: bool,
    /// Знак после обратной кавычки игра показывает как есть.
    escapes: bool,
    /// Длинные строки игра переносит сама.
    wraps: bool,
    /// Обычная длина строки, если переносы расставлены вручную.
    width: usize,
}

/// Где на экране стоит строка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Реплика в окне и её слова без служебных знаков.
    Spoken { has_codes: bool, words: String },
    /// Переносы расставлены вручную.
    Broken { width: usize, rows: usize },
    /// Надпись: пункт меню, имя, предмет.
    Label { length: usize },
}

/// Текст для перевода и то, что нужно, чтобы вернуть его в игру.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub text: String,
    paragraphs: Vec<Paragraph>,
    end: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Paragraph {
    /// Коды, отступы и звёздочка перед первым словом.
    start: String,
    /// Чем он отделён от прошлого.
    separator: String,
    /// Отступ продолжения, если строки перенесены вручную.
    indent: Option<String>,
    longest: usize,
    /// Каким знаком в этой строке игры отмечен перенос.
    sign: Option<String>,
}

macro_rules! pattern {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($text).expect("выражение проверено тестами"));
    };
}

pattern!(PAUSE, r"\^(\d)");
pattern!(CODE, r"\\([A-Za-z])([A-Za-z0-9])");
pattern!(VALUE, r"~(\d)");
// Пауза перед последней точкой многоточия.
pattern!(SPLIT_DOTS, r"\.\.\^(\d)\.");
pattern!(HIDDEN_PAUSE, r"\{w=(\d)\}");
pattern!(HIDDEN_CODE, r"\\gm\[([A-Za-z])([A-Za-z0-9])\]");
pattern!(HIDDEN_COLOR, r"\\c\[(\d+)\]");
pattern!(HIDDEN, r"\{[^}]*\}|\\[a-z]+\[[^\]]*\]");
pattern!(HIDDEN_VALUE, r"\{~(\d)\}");

/// Наименьшая ширина, до которой сжимается перенесённый вручную текст: слова
/// длиннее и так не разорвать.
const NARROWEST: usize = 10;
const USUAL: usize = 33;

impl Style {
    pub fn of<'a>(texts: impl Iterator<Item = &'a str> + Clone) -> Self {
        let count = |is: &dyn Fn(&str) -> bool| texts.clone().filter(|text| is(text)).count();
        let glued = |sign: char| {
            move |text: &str| {
                text.split(sign).skip(1).any(|next| {
                    next.starts_with(|c: char| c.is_ascii_alphabetic() || c == '*' || c == '(')
                })
            }
        };
        let mut style = Self {
            ampersand: count(&glued('&')) >= 10,
            hash: count(&glued('#')) >= 10,
            pauses: count(&|text| PAUSE.is_match(text)) >= 10,
            codes: count(&|text| CODE.is_match(text)) >= 10,
            values: count(&|text| VALUE.is_match(text)) >= 3,
            endings: count(&|text| text.ends_with('/') || text.ends_with("/%")) >= 10,
            escapes: count(&|text| text.contains("`%") || text.contains("`/")) >= 1,
            wraps: false,
            width: USUAL,
        };
        let mut lengths = Vec::new();
        let mut unbroken = Vec::new();
        for text in texts {
            let lines = style.lines(text);
            let longest = lines
                .iter()
                .map(|(_, line)| style.length(line))
                .max()
                .unwrap_or(0);
            if lines.len() > 1 {
                lengths.push(longest);
            } else {
                unbroken.push(longest);
            }
        }
        // Самые длинные из перенесённых строк. Если много и таких, где строка
        // намного длиннее обычной, переносит их сама игра.
        style.width = typical_width(lengths, USUAL).max(NARROWEST);
        let long = |limit: usize| unbroken.iter().filter(|length| **length > limit).count();
        style.wraps =
            long(60) * 50 > unbroken.len() || long(style.width * 3 / 2) * 20 > unbroken.len();
        style
    }

    /// Строки текста и то, чем каждая отделена от прошлой.
    fn lines<'a>(&self, text: &'a str) -> Vec<(&'a str, &'a str)> {
        let mut lines = Vec::new();
        let (mut start, mut separator) = (0, "");
        for (at, sign) in text.char_indices() {
            let is_break = match sign {
                '&' => self.ampersand,
                '#' => self.hash,
                '\n' => true,
                _ => false,
            };
            let is_escaped = matches!(text[..at].chars().next_back(), Some('\\' | '`'));
            if is_break && !is_escaped {
                lines.push((separator, &text[start..at]));
                separator = &text[at..at + sign.len_utf8()];
                start = at + sign.len_utf8();
            }
        }
        lines.push((separator, &text[start..]));
        lines
    }

    /// Сколько знаков строки видно.
    fn length(&self, line: &str) -> usize {
        let line = self.without_end(line).0;
        let mut length = line.chars().count();
        if self.pauses {
            length -= PAUSE.find_iter(line).count() * 2;
        }
        if self.codes {
            length -= CODE.find_iter(line).count() * 3;
        }
        length
    }

    /// Отделяет знаки конца вместе с паузами перед ними.
    fn without_end<'a>(&self, text: &'a str) -> (&'a str, &'a str) {
        let mut rest = text;
        loop {
            let before = rest;
            rest = rest.trim_end();
            if self.endings
                && let Some(shorter) = rest.strip_suffix(['/', '%'])
                && !(self.escapes && shorter.ends_with('`'))
                && !(rest.ends_with('%') && is_number(shorter))
            {
                rest = shorter;
            }
            if self.pauses
                && let Some(found) = PAUSE.find_iter(rest).last()
                && found.end() == rest.len()
            {
                rest = &rest[..found.start()];
            }
            if self.codes
                && let Some(found) = CODE.find_iter(rest).last()
                && found.end() == rest.len()
                && !found.as_str().starts_with("\\c")
            {
                rest = &rest[..found.start()];
            }
            if rest == before {
                return text.split_at(rest.len());
            }
        }
    }

    /// Отделяет от абзаца коды, отступы и звёздочку в начале.
    fn without_start<'a>(&self, line: &'a str) -> (&'a str, &'a str) {
        let mut rest = line;
        loop {
            let before = rest;
            rest = rest.trim_start();
            rest = rest.strip_prefix('*').unwrap_or(rest);
            let mut skip = |is_used: bool, pattern: &Regex| {
                if is_used
                    && let Some(found) = pattern.find(rest)
                    && found.start() == 0
                    && !found.as_str().starts_with("\\c")
                {
                    rest = &rest[found.end()..];
                }
            };
            skip(self.pauses, &PAUSE);
            skip(self.codes, &CODE);
            if rest == before {
                return line.split_at(line.len() - rest.len());
            }
        }
    }

    /// `None`: переводить нечего.
    pub fn parse(&self, source: &str) -> Option<Parsed> {
        let (body, end) = self.without_end(source);
        let mut parsed = Parsed {
            text: String::new(),
            paragraphs: Vec::new(),
            end: end.to_owned(),
        };
        // Пустые строки в начале это место надписи на экране.
        let mut waiting = String::new();
        for (separator, line) in self.lines(body) {
            let (start, mut words) = self.without_start(line);
            if words.is_empty() {
                waiting.push_str(separator);
                waiting.push_str(line);
                continue;
            }
            let is_new = start.contains('*') || start.contains('\\') || !waiting.is_empty();
            let length = self.length(line);
            match parsed.paragraphs.last_mut() {
                Some(last) if !is_new => {
                    last.indent.get_or_insert_with(|| start.to_owned());
                    last.longest = last.longest.max(length);
                    last.sign = Some(separator.to_owned());
                    parsed.text.truncate(parsed.text.trim_end().len());
                    // Слово, разорванное между строками: `bliss-&-fully`.
                    if let (Some(word), Some(rest)) =
                        (parsed.text.strip_suffix('-'), words.strip_prefix('-'))
                    {
                        parsed.text.truncate(word.len());
                        words = rest;
                    } else {
                        parsed.text.push(' ');
                    }
                }
                last => {
                    if last.is_some() {
                        parsed.text.push('\n');
                    }
                    waiting.push_str(separator);
                    let sign = waiting.chars().next_back().map(String::from);
                    parsed.paragraphs.push(Paragraph {
                        sign: sign.filter(|_| !separator.is_empty()),
                        start: start.to_owned(),
                        separator: std::mem::take(&mut waiting),
                        indent: None,
                        longest: length,
                    });
                }
            }
            parsed.text.push_str(&self.shown(words));
        }
        // Пустые строки после текста остаются на своём месте.
        parsed.end.insert_str(0, &waiting);
        parsed
            .text
            .chars()
            .any(char::is_alphabetic)
            .then_some(parsed)
    }

    /// Реплика из окна, а не надпись: в окне игра понимает служебные знаки.
    fn is_spoken(source: &str, parsed: &Parsed) -> bool {
        parsed.end.contains(['/', '%'])
            || source.contains('`')
            || (parsed.paragraphs.iter()).any(|paragraph| paragraph.start.contains(['*', '\\']))
    }

    /// `None`: переводить нечего.
    pub fn place(&self, source: &str) -> Option<Place> {
        let parsed = self.parse(source)?;
        let words = HIDDEN.replace_all(&parsed.text, "").into_owned();
        let paragraphs = &parsed.paragraphs;
        if paragraphs
            .iter()
            .any(|paragraph| paragraph.indent.is_some())
        {
            return Some(Place::Broken {
                width: paragraphs.iter().map(|paragraph| paragraph.longest).max()?,
                rows: self.lines(source).len(),
            });
        }
        if self.endings && Self::is_spoken(source, &parsed) {
            return Some(Place::Spoken {
                has_codes: paragraphs[0].start.contains('\\'),
                words,
            });
        }
        let length = words.split_whitespace().collect::<Vec<_>>().join(" ");
        Some(Place::Label {
            length: length.chars().count(),
        })
    }

    /// Коды в том виде, в каком их понимает переводчик.
    fn shown(&self, words: &str) -> String {
        let mut text = words.to_owned();
        if self.pauses {
            text = SPLIT_DOTS.replace_all(&text, "...^$1").into_owned();
            text = PAUSE.replace_all(&text, "{w=$1}").into_owned();
        }
        if self.values {
            text = VALUE.replace_all(&text, "{~$1}").into_owned();
        }
        if self.codes {
            text = CODE
                .replace_all(&text, |found: &Captures<'_>| {
                    let sign = found[2].as_bytes()[0];
                    match (&found[1], sign) {
                        ("c", b'0' | b'W') => "\\c[0]".to_owned(),
                        ("c", sign) => format!("\\c[{sign}]"),
                        (letter, _) => format!("\\gm[{letter}{}]", &found[2]),
                    }
                })
                .into_owned();
        }
        if self.escapes {
            text = text.replace('`', "");
        }
        text
    }

    /// Перевод в том виде, в каком его ждёт игра.
    pub fn build(&self, source: &str, translation: &str) -> Option<String> {
        let parsed = self.parse(source)?;
        // Каким знаком в этой строке заканчивается цвет.
        let white = if source.contains("\\c0") {
            "\\c0"
        } else {
            "\\cW"
        };
        let is_spoken = Self::is_spoken(source, &parsed);
        let mut lines: Vec<_> = translation.split('\n').map(str::to_owned).collect();
        let count = parsed.paragraphs.len();
        if lines.len() > count {
            let rest = lines.split_off(count);
            if let Some(last) = lines.last_mut() {
                for line in rest {
                    last.push(' ');
                    last.push_str(&line);
                }
            }
        }
        let mut built = String::new();
        for (paragraph, line) in parsed.paragraphs.iter().zip(&lines) {
            built.push_str(&paragraph.separator);
            built.push_str(&paragraph.start);
            let line = self.escaped(line.trim(), white, is_spoken);
            let room = match &paragraph.indent {
                Some(_) => Some(paragraph.longest.max(NARROWEST)),
                None if self.wraps => None,
                // Перевод вышел длиннее самой длинной строки игры.
                None => Some(self.width.max(paragraph.longest)),
            };
            match room {
                Some(room) => {
                    let indent = paragraph.indent.as_deref().unwrap_or("");
                    let first = self.length(&paragraph.start);
                    built.push_str(&self.wrapped(
                        &line,
                        room,
                        first,
                        indent,
                        paragraph.sign.as_deref(),
                    ));
                }
                None => built.push_str(&line),
            }
        }
        built.push_str(&parsed.end);
        Some(built)
    }

    fn wrapped(
        &self,
        line: &str,
        room: usize,
        first: usize,
        indent: &str,
        sign: Option<&str>,
    ) -> String {
        let sign = sign.unwrap_or(if self.ampersand {
            "&"
        } else if self.hash {
            "#"
        } else {
            "\n"
        });
        let mut built = String::new();
        let mut used = first;
        for word in line.split(' ') {
            let length = self.length(word);
            if built.is_empty() {
                used += length;
            } else if used + 1 + length <= room {
                built.push(' ');
                used += 1 + length;
            } else {
                built.push_str(sign);
                built.push_str(indent);
                used = self.length(indent) + length;
            }
            built.push_str(word);
        }
        built
    }

    /// Возвращает коды, а знаки, которые игра поняла бы как команду, заменяет.
    fn escaped(&self, line: &str, white: &str, is_spoken: bool) -> String {
        let mut text = String::with_capacity(line.len());
        let mut end = 0;
        // Готовые коды остаются как есть, меняется только текст между ними.
        static ANY: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"\{w=\d\}|\{~\d\}|\\gm\[[A-Za-z][A-Za-z0-9]\]|\\c\[\d+\]")
                .expect("выражение проверено тестами")
        });
        for found in ANY.find_iter(line) {
            self.plain(&line[end..found.start()], is_spoken, &mut text);
            text.push_str(found.as_str());
            end = found.end();
        }
        self.plain(&line[end..], is_spoken, &mut text);

        if self.pauses {
            text = HIDDEN_PAUSE.replace_all(&text, "^$1").into_owned();
        }
        if self.values {
            text = HIDDEN_VALUE.replace_all(&text, "~$1").into_owned();
        }
        if self.codes {
            text = HIDDEN_CODE.replace_all(&text, r"\$1$2").into_owned();
            text = HIDDEN_COLOR
                .replace_all(&text, |found: &Captures<'_>| match found[1].parse::<u8>() {
                    Ok(sign) if sign > 0 => format!("\\c{}", char::from(sign)),
                    _ => white.to_owned(),
                })
                .into_owned();
        }
        text
    }

    fn plain(&self, words: &str, is_spoken: bool, text: &mut String) {
        for letter in words.chars() {
            match letter {
                '«' | '»' | '“' | '”' | '„' => text.push('"'),
                '’' | '‘' => text.push('\''),
                '—' | '–' => text.push('-'),
                '…' => text.push_str("..."),
                '№' => text.push('N'),
                '\u{a0}' => text.push(' '),
                '&' if self.ampersand => text.push('и'),
                '#' if self.hash => text.push('N'),
                '^' if self.pauses => {}
                '~' if self.values => text.push('-'),
                '\\' if self.codes => text.push('|'),
                // Надпись игра рисует как есть, и знак перед чертой был бы виден.
                '/' | '%' if !is_spoken => text.push(letter),
                '/' | '%' if self.escapes => {
                    text.push('`');
                    text.push(letter);
                }
                '/' if self.endings => text.push('|'),
                _ => text.push(letter),
            }
        }
    }
}

/// `50%` это проценты, а не конец реплики. В `^1%` число от паузы.
fn is_number(text: &str) -> bool {
    text.ends_with(|sign: char| sign.is_ascii_digit())
        && !PAUSE.find_iter(text).any(|found| found.end() == text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> Style {
        Style {
            ampersand: true,
            hash: true,
            pauses: true,
            codes: true,
            values: true,
            endings: true,
            escapes: true,
            wraps: true,
            width: 33,
        }
    }

    fn check(source: &str, text: &str, translation: &str, built: &str) {
        let style = style();
        assert_eq!(style.parse(source).expect("есть текст").text, text);
        assert_eq!(style.build(source, translation).as_deref(), Some(built));
    }

    #[test]
    fn labels_keep_their_signs() {
        check(
            "HP  ~1 / ~2",
            "HP  {~1} / {~2}",
            "ОЗ {~1} / {~2}",
            "ОЗ ~1 / ~2",
        );
        check("Heals 50%", "Heals 50%", "Лечит 50%", "Лечит 50%");
        // В окне те же знаки были бы командами.
        check("* Half off./", "Half off.", "Минус 50%/", "* Минус 50`%`//");
    }

    #[test]
    fn untranslated_text_returns_as_it_was() {
        for source in [
            "\\E3* oh^1, i get it./",
            "* You held the cards^1.&* They felt flimsy.../%",
            "#Yes",
            "\\M0YOU MUST CREATE^6 IT^4.\\M1 ^6 %%",
            "* (It is \\cYvery^1, bad\\c0 about it.)/",
            "* ~1 used the CD BAGEL!/%",
            "* The \\cYDARK WORLD\\cW form./",
            "\\m1\t\t*I'm Sweet.&\\m3\tCap'n!&\\m2\tK_K!/",
            "100`% mercy.../",
        ] {
            let parsed = style().parse(source).expect("есть текст");
            assert_eq!(style().build(source, &parsed.text).as_deref(), Some(source));
        }
    }

    #[test]
    fn codes_are_shown_to_the_translator_in_its_own_way() {
        check(
            "\\E7* Well^1, Kris?&* The \\cYPrince\\cW is ~1.../%",
            "Well{w=1}, Kris?\nThe \\c[89]Prince\\c[0] is {~1}...",
            "Что{w=1}, Крис?\n\\c[89]Принц\\c[0] — это {~1}…",
            "\\E7* Что^1, Крис?&* \\cYПринц\\cW - это ~1.../%",
        );
    }

    #[test]
    fn words_moved_by_hand_are_joined_and_moved_again() {
        check(
            "Fall before&the chain&of justice!/%",
            "Fall before the chain of justice!",
            "Склонись перед цепью правосудия!",
            "Склонись&перед цепью&правосудия!/%",
        );
        check(
            "Hee hee!&I'm bliss-&-fully&ignorant!",
            "Hee hee! I'm blissfully ignorant!",
            "Хи!",
            "Хи!",
        );
    }

    #[test]
    fn pause_does_not_break_an_ellipsis() {
        check(
            "..^1. okay./",
            "...{w=1} okay.",
            "...{w=1} ладно.",
            "...^1 ладно./",
        );
    }

    #[test]
    fn signs_with_a_meaning_do_not_get_into_the_text() {
        check(
            "* Give me it./",
            "Give me it.",
            "Дай 50% & 1/2 №3 «это» ^~",
            "* Дай 50`% и 1`/2 N3 \"это\" -/",
        );
    }

    #[test]
    fn extra_lines_do_not_get_lost() {
        check(
            "* Hi there./",
            "Hi there.",
            "Привет.\nТы тут?",
            "* Привет. Ты тут?/",
        );
        assert_eq!(style().parse(" ^9 ^8 %"), None);
        assert_eq!(style().parse("* .../"), None);
    }

    #[test]
    fn habits_are_seen_from_the_whole_text() {
        let plain = ["Save & Quit", "Item #1", "50%", "and/or"];
        let found = Style::of(plain.iter().copied());
        assert!(!found.ampersand && !found.hash && !found.endings && !found.wraps);
        assert_eq!(
            found.build("Save & Quit", "Сохранить & выйти"),
            Some("Сохранить & выйти".to_owned())
        );

        let long = "* You wouldn't know a scary thing if it came^1 up and bit you in the face./";
        let mut texts = vec![long; 12];
        texts.extend(["\\E1* One^1.&* Two./"; 12]);
        let found = Style::of(texts.iter().copied());
        assert!(found.ampersand && found.pauses && found.codes && found.endings && found.wraps);
    }

    #[test]
    fn long_translation_is_broken_where_the_game_does_not_do_it() {
        let style = Style {
            wraps: false,
            hash: false,
            endings: false,
            width: 20,
            ..style()
        };
        assert_eq!(
            style.build("Do you accept it?", "Вы согласны принять это прямо сейчас?"),
            Some("Вы согласны принять&это прямо сейчас?".to_owned())
        );
        // Перенос отмечен тем же знаком, что и в самой строке.
        let style = self::style();
        assert_eq!(
            style
                .build("#We know it#Already", "Мы уже знаем это")
                .as_deref(),
            Some("#Мы уже#знаем это")
        );
    }
}
