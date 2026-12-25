//! Цвет в играх на RPG Maker: `\c[2]Щит\c[0]`. Модель привыкла к парным тегам
//! и часто переделывает такие коды в `<b>Щит</b>`. Поэтому она сразу видит
//! `<c2>Щит</c2>`, а в игру возвращается прежний код.

use crate::markup::{self, Piece};

/// Начало и конец цвета: какой тег вместо какого кода.
type Pair = [(String, String); 2];

#[derive(Default)]
pub struct Colors {
    pairs: Vec<Pair>,
    /// Код конца, которого в игре нет: цвет идёт до конца строки, а модели он
    /// показан закрытым.
    added_end: Option<String>,
}

/// Номер цвета в коде `\c[2]`.
pub fn color(code: &str) -> Option<&str> {
    let number = code
        .strip_prefix("\\c[")
        .or_else(|| code.strip_prefix("\\C["))?
        .strip_suffix(']')?;
    (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())).then_some(number)
}

impl Colors {
    /// Цвета текста. Список пуст, если они не стоят парами: тогда лучше
    /// оставить всё как есть.
    fn find(text: &str) -> Self {
        let added_end = missing_end(text);
        let closed = added_end.as_ref().map(|end| format!("{text}{end}"));
        Self {
            pairs: Self::pairs(closed.as_deref().unwrap_or(text)),
            added_end,
        }
    }

    fn pairs(text: &str) -> Vec<Pair> {
        let pieces = markup::split(text);
        let codes = pieces.iter().filter_map(|piece| match piece {
            Piece::Markup(code) => Some((*code, color(code)?)),
            Piece::Text(_) => None,
        });
        let codes: Vec<_> = codes.collect();
        let (pairs, rest) = codes.as_chunks::<2>();
        let is_paired = rest.is_empty()
            && pairs
                .iter()
                .all(|[(_, start), (_, end)]| *start != "0" && *end == "0");
        if !is_paired || text.contains("<c") {
            return Vec::new();
        }
        let mut found: Vec<Pair> = Vec::new();
        for [(start, number), (end, _)] in pairs {
            let pair = [
                (format!("<c{number}>"), (*start).to_owned()),
                (format!("</c{number}>"), (*end).to_owned()),
            ];
            match found.iter().find(|known| known[0].0 == pair[0].0) {
                // Один цвет записан по-разному: обратно его не вернуть.
                Some(known) if *known != pair => return Vec::new(),
                Some(_) => {}
                None => found.push(pair),
            }
        }
        found
    }

    pub fn hide(text: &str) -> (String, Self) {
        let colors = Self::find(text);
        if colors.pairs.is_empty() {
            return (text.to_owned(), Self::default());
        }
        let mut is_open = false;
        let mut number = "";
        let mut shown = String::with_capacity(text.len());
        for piece in markup::split(text) {
            match piece {
                Piece::Markup(code) if color(code).is_some() => {
                    is_open = !is_open;
                    if is_open {
                        number = color(code).unwrap_or_default();
                        shown.push_str(&format!("<c{number}>"));
                    } else {
                        shown.push_str(&format!("</c{number}>"));
                    }
                }
                Piece::Markup(other) | Piece::Text(other) => shown.push_str(other),
            }
        }
        if colors.added_end.is_some() {
            shown.push_str(&format!("</c{number}>"));
        }
        (shown, colors)
    }

    pub fn restore(&self, answer: &str) -> String {
        let mut text = self
            .pairs
            .iter()
            .flatten()
            .fold(answer.to_owned(), |text, (tag, code)| {
                text.replace(tag, code)
            });
        if let Some(end) = &self.added_end
            && let Some(at) = text.rfind(end.as_str())
        {
            text.replace_range(at..at + end.len(), "");
        }
        text
    }
}

/// Чем закрыть последний цвет, если он идёт до конца строки: `Ты \C[3]герой.`
/// Когда так покрашена вся строка, код стоит в начале, и модель его не теряет.
fn missing_end(text: &str) -> Option<String> {
    let mut has_text = false;
    let mut open = None;
    for piece in markup::split(text) {
        match piece {
            Piece::Markup(code) => {
                if let Some(number) = color(code) {
                    open = (number != "0" && has_text).then(|| code.replace(number, "0"));
                }
            }
            Piece::Text(words) => has_text |= !words.trim().is_empty(),
        }
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_become_tags_and_come_back() {
        let source = r"\c[2]Bows\c[0] beat \C[14]Magic\C[0] and \c[2]Shields\c[0]";
        let (shown, colors) = Colors::hide(source);
        assert_eq!(
            shown,
            "<c2>Bows</c2> beat <c14>Magic</c14> and <c2>Shields</c2>"
        );
        assert_eq!(colors.restore(&shown), source);
        assert_eq!(
            colors.restore("<c2>Луки</c2> сильнее"),
            r"\c[2]Луки\c[0] сильнее"
        );
    }

    #[test]
    fn color_up_to_the_end_is_shown_closed() {
        let source = r"You \c[5]liar\c[0]. No, you're a \C[3]hero.";
        let (shown, _) = Colors::hide(source);
        assert_eq!(shown, "You <c5>liar</c5>. No, you're a <c3>hero.</c3>");
        let source = r"Maybe you're a \C[3]hero.";
        let (shown, colors) = Colors::hide(source);
        assert_eq!(shown, "Maybe you're a <c3>hero.</c3>");
        assert_eq!(colors.restore(&shown), source);
        assert_eq!(
            colors.restore("Может, ты <c3>герой</c3>."),
            r"Может, ты \C[3]герой."
        );
    }

    #[test]
    fn unusual_colors_stay_as_they_are() {
        for text in [
            r"\c[2]All of it",
            r"All of it\c[0]",
            r"\c[2]One \c[3]two\c[0]",
            r"\c[2]One\c[0] <c1>two</c1>",
            r"\c[2]One\c[0] \C[2]two\C[0]",
            r"\c[x]One\c[0]",
        ] {
            assert_eq!(Colors::hide(text).0, text);
        }
    }
}
