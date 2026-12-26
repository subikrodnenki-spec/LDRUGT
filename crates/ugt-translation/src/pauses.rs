//! Паузы и команды игры внутри реплик: `\!`, `\>`, `\et[1]`, `{w}`. Смысла для
//! перевода в них нет, но модель их теряет, и строку приходилось переводить
//! несколько раз. Поэтому модель их не видит, а UGT возвращает на место сама.

use crate::colors::color;
use crate::lines::BREAK;
use crate::markup::{self, Piece};

/// Знаки, после которых в речи бывает остановка.
const SIGNS: [char; 9] = ['.', ',', '!', '?', '…', ':', ';', '—', '»'];

/// Спрятанные коды одной строки.
#[derive(Debug, Default)]
struct Hidden {
    /// Что стояло на краях строки, вместе с пробелами.
    start: String,
    end: String,
    inside: Vec<Pause>,
    /// Сколько в строке видимых знаков.
    length: usize,
}

#[derive(Debug)]
struct Pause {
    code: String,
    /// Сколько видимых знаков было до неё.
    place: usize,
    after_sign: bool,
    side: Side,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// Вплотную к прошлому слову.
    Left,
    /// Вплотную к следующему слову.
    Right,
    /// Пробелы с обеих сторон.
    Apart,
}

/// Только остановка: её место внутри фразы можно выбрать примерно.
fn is_pause(code: &str) -> bool {
    matches!(
        code,
        "\\!" | "\\." | "\\|" | "\\>" | "\\<" | "\\^" | "{w}" | "{nw}" | "{fast}" | "<>"
    ) || code.starts_with("{w=")
}

/// Своя команда игры. Посреди фразы её лучше не двигать, а на краю её место
/// известно точно.
fn is_command(code: &str) -> bool {
    code.starts_with('\\') && markup::is_silent(code) && !markup::is_formatting(code)
}

/// Текст без кодов и всё нужное, чтобы их вернуть.
pub struct Pauses(Vec<Hidden>);

impl Pauses {
    pub fn hide(text: &str) -> (String, Self) {
        let mut shown = String::with_capacity(text.len());
        let mut lines = Vec::new();
        // Единственный цвет обычно стоит в начале и красит всю реплику.
        let colors = markup::split(text)
            .iter()
            .filter(|piece| matches!(piece, Piece::Markup(code) if color(code).is_some()))
            .count();
        for (index, line) in text.split(BREAK).enumerate() {
            if index > 0 {
                shown.push(BREAK);
            }
            let (line, hidden) = hide_in_line(line, colors == 1);
            shown.push_str(&line);
            lines.push(hidden);
        }
        (shown, Self(lines))
    }

    /// `None`, если строк в ответе другое количество.
    pub fn restore(&self, answer: &str) -> Option<String> {
        let is_empty =
            |line: &Hidden| line.start.is_empty() && line.end.is_empty() && line.inside.is_empty();
        if self.0.iter().all(is_empty) {
            return Some(answer.to_owned());
        }
        let lines: Vec<_> = answer.split(BREAK).collect();
        if lines.len() != self.0.len() {
            return None;
        }
        let lines: Vec<_> = lines
            .into_iter()
            .zip(&self.0)
            .map(|(line, hidden)| restore_in_line(line, hidden))
            .collect();
        Some(lines.join(&BREAK.to_string()))
    }
}

fn hide_in_line(line: &str, is_lone_color: bool) -> (String, Hidden) {
    let mut pieces = markup::split(line);
    let mut hidden = Hidden::default();
    let is_blank = |piece: &Piece<'_>| match piece {
        Piece::Text(text) => text.trim().is_empty(),
        Piece::Markup(code) => {
            is_pause(code) || is_command(code) || (is_lone_color && color(code).is_some())
        }
    };
    let is_code = |piece: &Piece<'_>| matches!(piece, Piece::Markup(_));
    let first = pieces.iter().take_while(|piece| is_blank(piece)).count();
    if pieces[..first].iter().any(is_code) {
        hidden.start = pieces.drain(..first).map(raw).collect();
        if let Some(Piece::Text(text)) = pieces.first_mut() {
            let word = text.trim_start();
            hidden.start.push_str(&text[..text.len() - word.len()]);
            *text = word;
        }
    }
    let last = pieces
        .iter()
        .rev()
        .take_while(|piece| is_blank(piece))
        .count();
    let last = pieces.len() - last;
    if pieces[last..].iter().any(is_code) {
        hidden.end = pieces.drain(last..).map(raw).collect();
        if let Some(Piece::Text(text)) = pieces.last_mut() {
            let word = text.trim_end();
            hidden.end.insert_str(0, &text[word.len()..]);
            *text = word;
        }
    }

    let mut shown = String::with_capacity(line.len());
    // Пробел после паузы, перед которой он тоже был, модели ни к чему.
    let mut skip_space = false;
    for (index, piece) in pieces.iter().enumerate() {
        match piece {
            Piece::Text(text) => {
                let text = if skip_space { &text[1..] } else { text };
                skip_space = false;
                hidden.length += text.chars().count();
                shown.push_str(text);
            }
            Piece::Markup(code) if is_pause(code) => {
                let next = pieces[index + 1..]
                    .iter()
                    .find(|piece| !matches!(piece, Piece::Markup(code) if is_pause(code)));
                let next = matches!(next, Some(Piece::Text(text)) if text.starts_with(' '));
                let side = match (shown.ends_with(' '), next) {
                    (true, true) => {
                        skip_space = true;
                        Side::Apart
                    }
                    (true, false) => Side::Right,
                    (false, _) => Side::Left,
                };
                hidden.inside.push(Pause {
                    code: (*code).to_owned(),
                    place: hidden.length,
                    after_sign: shown.trim_end().ends_with(SIGNS),
                    side,
                });
            }
            Piece::Markup(code) => shown.push_str(code),
        }
    }
    (shown, hidden)
}

const fn raw<'a>(piece: Piece<'a>) -> &'a str {
    match piece {
        Piece::Text(text) | Piece::Markup(text) => text,
    }
}

/// Место между словами.
struct Gap {
    /// Где стоит пробел, или конец строки.
    position: usize,
    place: usize,
    after_sign: bool,
}

fn restore_in_line(answer: &str, hidden: &Hidden) -> String {
    // Модель могла вспомнить паузы из прошлых ответов.
    let mut text: String = markup::split(answer)
        .into_iter()
        .filter(|piece| !matches!(piece, Piece::Markup(code) if is_pause(code)))
        .map(raw)
        .collect();
    if !hidden.start.is_empty() {
        text = text.trim_start().to_owned();
    }
    if !hidden.end.is_empty() {
        text.truncate(text.trim_end().len());
    }
    if !hidden.inside.is_empty() {
        let (gaps, length) = gaps(&text);
        let mut first = 0;
        let mut chosen = Vec::new();
        for pause in &hidden.inside {
            let target = pause.place * length / hidden.length.max(1);
            let nearest = |only_signs: bool| {
                (first..gaps.len())
                    .filter(|gap| !only_signs || gaps[*gap].after_sign)
                    .min_by_key(|gap| gaps[*gap].place.abs_diff(target))
            };
            // Остановка у знака препинания лучше, но не на другом конце строки.
            let at_sign = nearest(true)
                .filter(|gap| pause.after_sign && gaps[*gap].place.abs_diff(target) * 3 <= length);
            let best = at_sign.or_else(|| nearest(false)).unwrap_or(first);
            chosen.push((gaps[best].position, pause));
            first = best;
        }
        let end = text.len();
        for (position, pause) in chosen.into_iter().rev() {
            match pause.side {
                Side::Right if position < end => text.insert_str(position + 1, &pause.code),
                Side::Apart => text.insert_str(position, &format!(" {}", pause.code)),
                Side::Left | Side::Right => text.insert_str(position, &pause.code),
            }
        }
    }
    format!("{}{text}{}", hidden.start, hidden.end)
}

/// Все места между словами и длина видимого текста. Внутри кодов мест нет.
fn gaps(text: &str) -> (Vec<Gap>, usize) {
    let mut gaps = Vec::new();
    let (mut position, mut place) = (0, 0);
    let mut last = ' ';
    for piece in markup::split(text) {
        if let Piece::Text(text) = piece {
            for (index, c) in text.char_indices() {
                if c == ' ' && last != ' ' {
                    gaps.push(Gap {
                        position: position + index,
                        place,
                        after_sign: SIGNS.contains(&last),
                    });
                }
                last = c;
                place += 1;
            }
        }
        position += raw(piece).len();
    }
    gaps.push(Gap {
        position,
        place,
        after_sign: SIGNS.contains(&last),
    });
    (gaps, place)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(source: &str, shown: &str, answer: &str) -> String {
        let (text, pauses) = Pauses::hide(source);
        assert_eq!(text, shown);
        pauses.restore(answer).expect("строк столько же")
    }

    #[test]
    fn pauses_return_to_the_same_places() {
        assert_eq!(
            round(
                "\\>\\et[1]I am a combat expert!\\!⏎Think of me as your teacher! \\!",
                "I am a combat expert!⏎Think of me as your teacher!",
                "Я эксперт в бою! ⏎ Считай меня учителем!"
            ),
            "\\>\\et[1]Я эксперт в бою!\\!⏎ Считай меня учителем! \\!"
        );
        assert_eq!(
            round(
                "Y'know, \\! at first, I didn't want it,\\! Helen, \\!but it's fun.",
                "Y'know, at first, I didn't want it, Helen, but it's fun.",
                "Знаешь, сначала я не хотела, Хелен, но это весело."
            ),
            "Знаешь, \\! сначала я не хотела,\\! Хелен, \\!но это весело."
        );
        assert_eq!(
            round(
                "Wait...\\.\\. \\c[2]Shield\\c[0]? {w=0.5}No.",
                "Wait... \\c[2]Shield\\c[0]? No.",
                "Стой... \\c[2]Щит\\c[0]? Нет."
            ),
            "Стой...\\.\\. \\c[2]Щит\\c[0]? {w=0.5}Нет."
        );
        assert_eq!(
            round(
                "A loud beep.<>⏎⏎A pod lands nearby.<>",
                "A loud beep.⏎⏎A pod lands nearby.",
                "Громкий писк.⏎⏎Рядом садится капсула."
            ),
            "Громкий писк.<>⏎⏎Рядом садится капсула.<>"
        );
    }

    #[test]
    fn everything_else_is_left_to_the_model() {
        for text in ["\\c[2]Fire\\c[0] deals %1", "\\N[1] met <b>Ann</b>", " A⏎ "] {
            assert_eq!(round(text, text, "что угодно"), "что угодно");
        }
        assert_eq!(round("\\!⏎Yes\\!", "⏎Yes", "⏎Да \\!"), "\\!⏎Да\\!");
        assert!(Pauses::hide("One\\!⏎two").1.restore("Одно").is_none());
        assert_eq!(
            round(
                "\\c[6]You and \\N[1] won!",
                "You and \\N[1] won!",
                "Вы и \\N[1] победили!"
            ),
            "\\c[6]Вы и \\N[1] победили!"
        );
        // Мест между словами может не хватить: коды встают в конец.
        assert_eq!(
            round("One, \\!two, \\!go", "One, two, go", "Да"),
            "Да\\!\\!"
        );
    }
}
