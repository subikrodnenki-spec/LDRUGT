//! Деление строки на фразы. Модель обучена на отдельных предложениях и, если
//! дать ей сразу несколько, часть из них теряет.

use crate::japanese;
use crate::markup::{self, Piece};

/// Часть строки: либо остаётся как есть, либо переводится.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Keep(String),
    /// Служебный код, который стоял внутри фразы.
    Code(String),
    Phrase(Phrase),
}

impl Part {
    pub const fn is_phrase(&self) -> bool {
        matches!(self, Self::Phrase(_))
    }
}

/// Фраза без служебных кодов: на их месте метки `[1]`, `[2]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phrase {
    pub text: String,
    /// Обычный текст и коды по очереди, как в оригинале.
    pieces: Vec<Part>,
}

impl Phrase {
    /// Обычно это одна фраза, но если метки ненадёжны, сразу её кусочки.
    fn from_pieces(pieces: &[Piece<'_>]) -> Vec<Part> {
        let mut text = String::new();
        let mut codes = 0;
        for piece in pieces {
            match piece {
                Piece::Text(piece) => text.push_str(piece),
                Piece::Markup(_) => {
                    text.push_str(&label(codes));
                    codes += 1;
                }
            }
        }
        // В тексте самой игры тоже может стоять `[1]`: тогда метки ненадёжны.
        let ambiguous = (0..codes).any(|index| text.matches(&label(index)).count() > 1);
        let parts = if codes == 0 { Vec::new() } else { cut(pieces) };
        if ambiguous {
            parts
        } else {
            vec![Part::Phrase(Self {
                text,
                pieces: parts,
            })]
        }
    }

    /// Возвращает коды на места меток. `None`, если модель потеряла или
    /// повторила хоть одну.
    pub fn restore(&self, translation: &str) -> Option<String> {
        let mut result = translation.to_owned();
        let codes = self.pieces.iter().filter_map(|piece| match piece {
            Part::Code(code) => Some(code),
            Part::Keep(_) | Part::Phrase(_) => None,
        });
        for (index, code) in codes.enumerate() {
            let label = label(index);
            if result.matches(&label).count() != 1 {
                return None;
            }
            if markup::is_silent(code) {
                result = self.fit_spaces(&result, &label);
            }
            result = result.replace(&label, code);
        }
        Some(result)
    }

    /// Модель окружает метки пробелами. Если в оригинале код стоял вплотную к
    /// слову, лишний пробел с этой стороны убирается.
    fn fit_spaces(&self, translation: &str, label: &str) -> String {
        let (Some((source_before, source_after)), Some((before, after))) =
            (self.text.split_once(label), translation.split_once(label))
        else {
            return translation.to_owned();
        };
        let before = if source_before.ends_with(' ') {
            before
        } else {
            before.trim_end_matches(' ')
        };
        let after = if source_after.starts_with(' ') {
            after
        } else {
            after.trim_start_matches(' ')
        };
        format!("{before}{label}{after}")
    }

    /// Фраза, разрезанная по кодам: переведённая так, она не потеряет ни одного.
    /// Если резать негде, остаётся как есть.
    pub fn into_pieces(self) -> Vec<Part> {
        if self.pieces.is_empty() {
            vec![Part::Phrase(self)]
        } else {
            self.pieces
        }
    }
}

fn cut(pieces: &[Piece<'_>]) -> Vec<Part> {
    let mut parts = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Text(_) => finish(&mut parts, vec![*piece]),
            Piece::Markup(code) => parts.push(Part::Code((*code).to_owned())),
        }
    }
    parts
}

fn label(index: usize) -> String {
    format!("[{}]", index + 1)
}

pub fn split(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut current: Vec<Piece<'_>> = Vec::new();
    for piece in markup::split(text) {
        let Piece::Text(mut text) = piece else {
            current.push(piece);
            continue;
        };
        // «Привет!\c[0] Как дела»: конец фразы может стоять перед кодом.
        while let Some(end) = boundary(text, ends_sentence(&current)) {
            current.push(Piece::Text(&text[..end]));
            finish(&mut parts, std::mem::take(&mut current));
            text = &text[end..];
        }
        if !text.is_empty() {
            current.push(Piece::Text(text));
        }
    }
    finish(&mut parts, std::mem::take(&mut current));
    parts
}

/// Где заканчивается фраза: после знака конца предложения с пробелом, переноса
/// строки или знака, которого нет в обычном тексте (【, ♪).
fn boundary(text: &str, mut ended: bool) -> Option<usize> {
    let mut word = 0;
    for (index, c) in text.char_indices() {
        let after = index + c.len_utf8();
        // «Привет！？」Идём»: знаки после конца предложения остаются с ним.
        if japanese::ends_sentence(c)
            && !text[after..].starts_with(|next| "。！？!?…」』）♪♥".contains(next))
        {
            return Some(after);
        }
        if !is_ordinary(c) {
            return Some(after);
        }
        match c {
            '!' | '?' | '…' | '~' => ended = true,
            // «Mr. Smith» и «exp. points» не конец предложения.
            '.' => {
                let next = text[after..].trim_start_matches(' ').chars().next();
                let ellipsis = text[..index].ends_with('.');
                let continues = !ellipsis && next.is_some_and(char::is_lowercase);
                ended = ended || !(continues || is_abbreviation(&text[word..index]));
            }
            // «(Смеётся) Привет»: пояснение и реплику модель вместе не осилит.
            ')' if text.trim_start().starts_with('(') => ended = true,
            '"' | '”' | '’' | '\'' | ')' | '*' => {}
            ' ' if ended => return Some(after),
            ' ' => word = after,
            _ => ended = false,
        }
    }
    None
}

/// Закончилось ли предложение перед кодами оформления, которыми кончаются куски.
fn ends_sentence(pieces: &[Piece<'_>]) -> bool {
    pieces
        .iter()
        .rev()
        .find(|piece| !matches!(piece, Piece::Markup(code) if markup::is_formatting(code)))
        .is_some_and(
            |piece| matches!(piece, Piece::Text(text) if text.ends_with(['.', '!', '?', '…', '~'])),
        )
}

fn is_abbreviation(word: &str) -> bool {
    let word = word.trim_start_matches(|c: char| !c.is_alphanumeric());
    matches!(word, "Mr" | "Mrs" | "Ms" | "Dr" | "St" | "vs")
        || (word.len() == 1 && word != "I" && word.chars().all(|c| c.is_ascii_uppercase()))
}

/// Знаки, которые модель понимает.
fn is_ordinary(c: char) -> bool {
    match c {
        '\n' => false,
        '’' | '‘' | '“' | '”' | '…' | '–' | '—' | '«' | '»' => true,
        '、' | '。' | '！' | '？' | '・' | 'ー' | '「' | '」' | '『' | '』' => true,
        c => c.is_ascii() || c.is_alphabetic() && c < '\u{0250}' || ugt_core::is_japanese_letter(c),
    }
}

/// Превращает накопленные куски в фразу, вынося с краёв всё лишнее: пробелы,
/// кавычки, скобки и коды оформления.
fn finish(parts: &mut Vec<Part>, mut pieces: Vec<Piece<'_>>) {
    let mut tail = Vec::new();

    let mut start = 0;
    while start < pieces.len() {
        match pieces[start] {
            Piece::Markup(code) if markup::is_formatting(code) => {
                keep(parts, code);
                start += 1;
            }
            Piece::Text(text) => {
                let body = text.trim_start_matches(is_edge);
                keep(parts, &text[..text.len() - body.len()]);
                if !body.is_empty() {
                    pieces[start] = Piece::Text(body);
                    break;
                }
                start += 1;
            }
            Piece::Markup(_) => break,
        }
    }
    pieces.drain(..start);
    while let Some(last) = pieces.pop() {
        match last {
            Piece::Markup(code) if markup::is_formatting(code) => tail.push(code),
            Piece::Text(text) => {
                let body = text.trim_end_matches(is_edge);
                tail.push(&text[body.len()..]);
                if !body.is_empty() {
                    pieces.push(Piece::Text(body));
                    break;
                }
            }
            Piece::Markup(_) => {
                pieces.push(last);
                break;
            }
        }
    }

    let has_words = pieces
        .iter()
        .any(|piece| matches!(piece, Piece::Text(text) if has_letters(text)));
    if has_words {
        parts.extend(Phrase::from_pieces(&pieces));
    } else {
        for piece in pieces {
            let (Piece::Text(text) | Piece::Markup(text)) = piece;
            keep(parts, text);
        }
    }
    tail.iter().rev().for_each(|text| keep(parts, text));
}

fn is_edge(c: char) -> bool {
    c.is_whitespace()
        || !is_ordinary(c)
        || matches!(
            c,
            '"' | '“'
                | '”'
                | '‘'
                | '«'
                | '»'
                | '('
                | ')'
                | '['
                | ']'
                | '*'
                | '~'
                | '-'
                | '–'
                | '—'
                | ':'
                | ';'
                | ','
                | '/'
                | '|'
                | '_'
                | '='
                | '+'
                | '#'
        )
}

fn has_letters(text: &str) -> bool {
    text.chars().any(char::is_alphabetic)
}

/// Соседние неизменяемые куски склеиваются.
fn keep(parts: &mut Vec<Part>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(Part::Keep(last)) = parts.last_mut() {
        last.push_str(text);
    } else {
        parts.push(Part::Keep(text.to_owned()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn describe(text: &str) -> Vec<String> {
        split(text)
            .into_iter()
            .map(|part| match part {
                Part::Keep(text) | Part::Code(text) => format!("={text}"),
                Part::Phrase(phrase) => phrase.text,
            })
            .collect()
    }

    #[test]
    fn sentences_brackets_and_edge_codes_are_separated() {
        assert_eq!(
            describe("\\c[6]【Final Choice】\\c[0] Stay with \\N[1]? No-Face! \"Yes...\""),
            [
                "=\\c[6]【",
                "Final Choice",
                "=】\\c[0] ",
                "Stay with [1]?",
                "= ",
                "No-Face!",
                "= \"",
                "Yes...",
                "=\"",
            ]
        );
    }

    #[test]
    fn abbreviations_and_numbers_do_not_end_a_sentence() {
        assert_eq!(
            describe("Mr. Smith paid 1.5 coins."),
            ["Mr. Smith paid 1.5 coins."]
        );
        assert_eq!(describe("So do I. Bye"), ["So do I.", "= ", "Bye"]);
        assert_eq!(
            describe("Earn 6% exp. per job. Huh... what?"),
            ["Earn 6% exp. per job.", "= ", "Huh...", "= ", "what?"]
        );
    }

    #[test]
    fn sentence_can_end_before_a_code() {
        assert_eq!(
            describe("\\c[6]Hi, \\N[1]!\\c[0] How are you?"),
            ["=\\c[6]", "Hi, [1]!", "=\\c[0] ", "How are you?"]
        );
        assert_eq!(describe("I am \\N[1] Smith"), ["I am [1] Smith"]);
        assert_eq!(
            describe("(Smiles at me) Okay (maybe) then."),
            ["=(", "Smiles at me", "=) ", "Okay (maybe) then."]
        );
    }

    #[test]
    fn text_without_words_is_kept() {
        assert_eq!(describe("...\\N[1]!"), ["=...\\N[1]!"]);
        assert_eq!(describe("100% ♪"), ["=100% ♪"]);
    }

    #[test]
    fn all_parts_together_give_the_original() {
        for text in [
            "\\c[6]Old School\\c[0]: +20% (max)\nI'm \\N[1]~ ♪ “Hi,” she said. [1] \\v[2]",
            "",
            " a ",
            "Room [1] has \\N[4]",
        ] {
            let joined: String = split(text)
                .into_iter()
                .map(|part| match part {
                    Part::Keep(text) | Part::Code(text) => text,
                    Part::Phrase(phrase) => phrase.restore(&phrase.text).expect("метки на месте"),
                })
                .collect();
            assert_eq!(joined, text);
        }
    }

    #[test]
    fn spaces_around_colors_are_like_in_the_original() {
        let Some(Part::Phrase(phrase)) = split("Every \\c[6]\\v[1]\\c[0] days").pop() else {
            panic!("это одна фраза");
        };
        assert_eq!(
            phrase.restore("Каждые [1] [2] [3] дней").as_deref(),
            Some("Каждые \\c[6]\\v[1]\\c[0] дней")
        );
    }

    #[test]
    fn own_command_of_a_game_stays_close_to_the_word() {
        let Some(Part::Phrase(phrase)) = split("\\et[1]Okay, go").pop() else {
            panic!("это одна фраза");
        };
        assert_eq!(
            phrase.restore("[1] Ладно, иди").as_deref(),
            Some("\\et[1]Ладно, иди")
        );
    }

    #[test]
    fn lost_or_repeated_label_is_noticed_and_cutting_keeps_all() {
        let Some(Part::Phrase(phrase)) = split("Give %1 to {b}.").pop() else {
            panic!("это одна фраза");
        };
        assert_eq!(
            phrase.restore("Отдай [2] [1]."),
            Some("Отдай {b} %1.".to_owned())
        );
        assert_eq!(phrase.restore("Отдай [1]."), None);
        assert_eq!(phrase.restore("Отдай [1] [1] [2]."), None);
        assert_eq!(phrase.into_pieces().len(), 8);
    }
}
