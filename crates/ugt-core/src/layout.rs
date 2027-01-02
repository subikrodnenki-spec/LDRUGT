//! Перенос строк. Во многих играх текст сам не переносится: разработчик
//! расставляет переносы вручную, и для перевода их нужно расставить заново.

use crate::{Language, is_japanese_letter};

/// Японская буква или знак шириной в две обычные буквы.
const fn is_wide(c: char) -> bool {
    is_japanese_letter(c)
        || matches!(c, '\u{3000}'..='\u{30FF}' | '\u{FF01}'..='\u{FF60}' | '…' | '―')
}

/// Сколько обычных букв занял бы на экране этот текст без кодов. Японская буква
/// вдвое шире русской. Широкие знаки в английском тексте («Wow！») считаются как
/// все: их мало.
#[must_use]
pub fn width(text: &str) -> usize {
    let letters = text.chars().count();
    if Language::of(text) == Language::Japanese {
        letters + text.chars().filter(|c| is_wide(*c)).count()
    } else {
        letters
    }
}

/// Длина видимого текста: управляющие коды вроде `\c[6]` места не занимают,
/// а вместо `\N[1]` игра подставит имя.
#[must_use]
pub fn visible_length(line: &str) -> usize {
    const NAME: usize = 6;
    let mut length = 0;
    let mut rest = line;
    while let Some(start) = rest.find('\\') {
        length += width(&rest[..start]);
        rest = &rest[start + 1..];
        let code = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        if matches!(&rest[..code], "N" | "n" | "P" | "p" | "V" | "v") {
            length += NAME;
        }
        rest = &rest[code..];
        if rest.starts_with('[')
            && let Some(end) = rest.find(']')
        {
            rest = &rest[end + 1..];
        } else if code == 0 {
            // Код из одного знака: `\!`, `\.`, `\|`.
            rest = rest
                .get(rest.chars().next().map_or(0, char::len_utf8)..)
                .unwrap_or("");
        }
    }
    length + width(rest)
}

/// Расставляет переносы так, чтобы строки были не длиннее `limit`. Переносы,
/// которые уже есть в тексте, сохраняются. Слово длиннее `limit` не рвётся.
#[must_use]
pub fn wrap(text: &str, limit: usize) -> Vec<Vec<String>> {
    text.split('\n')
        .map(|paragraph| {
            let mut lines = vec![String::new()];
            for word in paragraph.split(' ') {
                let line = lines.last_mut().expect("в абзаце есть строка");
                if line.is_empty() {
                    line.push_str(word);
                } else if visible_length(line) + 1 + visible_length(word) <= limit {
                    line.push(' ');
                    line.push_str(word);
                } else {
                    lines.push(word.to_owned());
                }
            }
            lines
        })
        .collect()
}

/// Сколько строк займёт обычный текст без кодов.
#[must_use]
pub fn rows(text: &str, width: usize) -> usize {
    wrap(text, width).iter().map(Vec::len).sum()
}

/// Место строки на экране.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    /// Знаков в строке.
    pub width: usize,
    pub rows: usize,
}

impl Room {
    /// Поместится ли текст без кодов.
    #[must_use]
    pub fn fits(self, text: &str) -> bool {
        rows(text, self.width) <= self.rows && (self.rows > 1 || text.chars().count() <= self.width)
    }

    /// Сколько знаков войдёт вместе с потерями на переносах.
    #[must_use]
    pub const fn about(self) -> usize {
        if self.rows == 1 {
            self.width
        } else {
            self.width * self.rows * 85 / 100
        }
    }
}

/// Соединяет вручную перенесённые строки в сплошной текст.
///
/// Перенос считается вынужденным, если строка почти заняла всю ширину или
/// следующая продолжает её с маленькой буквы. Остальные переносы осмысленные.
#[must_use]
pub fn join<'a>(lines: impl IntoIterator<Item = &'a str>, limit: usize) -> String {
    let mut text = String::new();
    let mut previous_length = None;
    for line in lines {
        if let Some(length) = previous_length {
            let is_japanese = Language::of(line) == Language::Japanese
                && text.chars().next_back().is_some_and(is_wide);
            let continues = line.chars().next().is_some_and(char::is_lowercase)
                || (is_japanese && goes_on(&text));
            let full = length * 10 >= limit * 6 && !(is_japanese && has_ended(&text));
            if (continues || full) && length > 0 && !line.is_empty() {
                text.truncate(text.trim_end_matches(' ').len());
                // В японском пробелов между словами нет.
                if !is_japanese {
                    text.push(' ');
                }
                text.push_str(line.trim_start_matches(' '));
            } else {
                text.push('\n');
                text.push_str(line);
            }
        } else {
            text.push_str(line);
        }
        previous_length = Some(visible_length(line));
    }
    text
}

/// Продолжается ли японский текст на следующей строке: она кончилась знаком
/// препинания или частицей, на которой фраза не заканчивается. Короткие фразы
/// писали на разных строках только ради красоты, окно разобьёт их заново.
fn goes_on(text: &str) -> bool {
    text.ends_with([
        '、', 'は', 'が', 'を', 'に', 'で', 'と', 'も', 'の', 'へ', 'て', '。', '！', '？', '…',
    ])
}

/// После имени и закрытой кавычки всегда новая строка.
fn has_ended(text: &str) -> bool {
    text.ends_with(['」', '』', '】', '♪', '）'])
}

/// Ширина окна, найденная по длинам строк игры: почти самая длинная, чтобы
/// единичные ошибки разработчика на неё не влияли.
#[must_use]
pub fn typical_width(mut lengths: Vec<usize>, default: usize) -> usize {
    const FEW: usize = 20;
    lengths.sort_unstable();
    if lengths.len() < FEW {
        return lengths
            .last()
            .map_or(default, |longest| (*longest).max(default));
    }
    lengths[(lengths.len() - 1) * 98 / 100].max(20)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_counts_rows_and_letters() {
        let label = Room { width: 7, rows: 1 };
        assert!(label.fits("ОЗ 1/2") && !label.fits("Здоровье"));
        let window = Room { width: 10, rows: 2 };
        assert!(window.fits("Привет, друг мой") && !window.fits("Да\nНет\nНе знаю"));
        assert_eq!((label.about(), window.about()), (7, 17));
    }

    #[test]
    fn codes_take_no_space_but_names_do() {
        assert_eq!(visible_length("\\c[6]Сила\\c[0]"), 4);
        assert_eq!(visible_length("\\N[10], привет"), 14);
        assert_eq!(visible_length("Стой\\!\\."), 4);
        assert_eq!(visible_length("конец\\"), 5);
    }

    #[test]
    fn text_is_wrapped_by_words_within_limit() {
        assert_eq!(
            wrap("раз два три\nчетыре", 7),
            [vec!["раз два", "три"], vec!["четыре"]]
        );
        assert_eq!(wrap("длинноеслово я", 5), [["длинноеслово", "я"]]);
        assert_eq!(wrap("\\c[1]раз\\c[0] два", 7), [["\\c[1]раз\\c[0] два"]]);
    }

    #[test]
    fn forced_breaks_are_joined_and_meaningful_ones_stay() {
        assert_eq!(
            join(["A long line here", "And more"], 18),
            "A long line here And more"
        );
        assert_eq!(join(["Yes", "and no"], 40), "Yes and no");
        assert_eq!(join(["Title", "Text"], 40), "Title\nText");
    }

    #[test]
    fn japanese_letters_are_twice_as_wide_and_need_no_spaces() {
        assert_eq!(visible_length("\\c[2]勇者\\c[0]よ！"), 8);
        assert_eq!(visible_length("Wow！"), 4);
        assert_eq!(
            join(["この城には、", "誰もいない。"], 50),
            "この城には、誰もいない。"
        );
        assert_eq!(join(["【王様】", "よく来た。"], 50), "【王様】\nよく来た。");
        assert_eq!(
            join(["夜になった。", "「寝よう」", "彼は言った"], 14),
            "夜になった。「寝よう」\n彼は言った"
        );
    }

    #[test]
    fn width_ignores_rare_long_lines() {
        let mut lengths = vec![50; 200];
        lengths.push(130);
        assert_eq!(typical_width(lengths, 40), 50);
        assert_eq!(typical_width(vec![12], 40), 40);
    }
}
