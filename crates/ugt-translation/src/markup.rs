//! Переменные и теги внутри текста: `\c[6]`, `%1`, `{name}`, `<color=red>`.
//! Модель их портит, поэтому на время перевода они заменяются метками `[1]`.

use std::sync::LazyLock;

use regex::Regex;

use crate::braces;

static MARKUP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\\[A-Za-z]+(?:\[[^\]\n]*\]|<[^>\n]*>)?", // \c[6], \N[1], \G, \say[key]
        r"|\\[^A-Za-z\s]",                         // \!, \., \|, \{
        r"|%(?:\d+\$)?[-+0#]*\d*(?:\.\d+)?[sdifuxXc]\b", // %s, %02d
        r"|%\d+",                                  // %1
        r"|\$?\{[^{}\n]*\}",                       // {name}, ${name}
        r"|</?[A-Za-z#][^<>\n]*>",                 // <color=red>, </b>
        r"|</?>",                                  // конец любого тега в Unreal, пауза
        r"|\$[A-Za-z]\b",                          // $A: значок в RPG Maker 2000
    ))
    .expect("выражение проверено тестами")
});

/// Кусок текста: обычный или служебный.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    Markup(&'a str),
}

pub fn split(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut end = 0;
    let mut from = 0;
    while let Some(found) = MARKUP.find_at(text, from) {
        if braces::are_text(text, found.as_str()) {
            from = found.end();
            continue;
        }
        if found.start() > end {
            pieces.push(Piece::Text(&text[end..found.start()]));
        }
        let markup = without_next_word(found.as_str());
        pieces.push(Piece::Markup(markup));
        end = found.start() + markup.len();
        from = end;
    }
    if end < text.len() {
        pieces.push(Piece::Text(&text[end..]));
    }
    pieces
}

/// Перенос строки бывает записан двумя знаками, `\n`, и слово стоит вплотную:
/// `\nTry again`. У кодов RPG Maker на эту букву всегда есть скобки: `\n[1]`.
fn without_next_word(markup: &str) -> &str {
    if markup.starts_with("\\n") && !markup.ends_with([']', '>']) {
        &markup[..2]
    } else {
        markup
    }
}

/// Меняет только вид текста: цвет, размер, паузу. Такие коды на краю фразы
/// можно вынести за неё, а вместо остальных игра подставит слово или число.
pub fn is_formatting(markup: &str) -> bool {
    if markup.starts_with('<') {
        return true;
    }
    let Some(code) = markup.strip_prefix('\\') else {
        return false;
    };
    let name = code.split(['[', '<']).next().unwrap_or_default();
    !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "c" | "i" | "fs" | "fb" | "fi" | "px" | "py"
        )
}

/// Код, вместо которого игра ничего не пишет: оформление или своя команда игры,
/// например `\et[1]`. Имя, число или готовую фразу подставляют только эти.
pub fn is_silent(markup: &str) -> bool {
    let Some(code) = markup.strip_prefix('\\') else {
        return is_formatting(markup);
    };
    let name = code.split(['[', '<']).next().unwrap_or_default();
    !matches!(
        name.to_ascii_lowercase().as_str(),
        "n" | "v" | "p" | "g" | "say"
    )
}

/// Переменные и теги строки по алфавиту: перевод обязан содержать те же.
pub fn inventory(text: &str) -> Vec<&str> {
    let mut markup: Vec<_> = split(text)
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Markup(markup) => Some(markup),
            Piece::Text(_) => None,
        })
        .collect();
    markup.sort_unstable();
    markup
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_kinds_of_variables_are_found() {
        let text = "\\c[6]{playerName}\\c[0] has %s, %1 and <color=red>${coins}</color>\\!<>";
        let mut expected = vec![
            "\\c[6]",
            "{playerName}",
            "\\c[0]",
            "%s",
            "%1",
            "<color=red>",
            "${coins}",
            "</color>",
            "\\!",
            "<>",
        ];
        expected.sort_unstable();
        assert_eq!(inventory(text), expected);
    }

    #[test]
    fn a_written_line_break_does_not_swallow_the_next_word() {
        assert_eq!(
            split("Nothing.\\n\\nTry again, \\n[1] and \\nc<Ann>"),
            [
                Piece::Text("Nothing."),
                Piece::Markup("\\n"),
                Piece::Markup("\\n"),
                Piece::Text("Try again, "),
                Piece::Markup("\\n[1]"),
                Piece::Text(" and "),
                Piece::Markup("\\nc<Ann>"),
            ]
        );
    }

    #[test]
    fn ordinary_signs_are_not_variables() {
        for text in [
            "20% off",
            "100%!",
            "I <3 you",
            "a < b > c",
            "[Save]",
            "50% damage",
        ] {
            assert_eq!(inventory(text), [""; 0], "{text}");
        }
    }

    #[test]
    fn colors_are_formatting_and_names_are_not() {
        for markup in ["\\c[6]", "\\!", "</b>", "\\I[5]"] {
            assert!(is_formatting(markup) && is_silent(markup), "{markup}");
        }
        assert!(is_silent("\\et[1]") && !is_formatting("\\et[1]"));
        for markup in ["\\N[1]", "\\v[3]", "%1", "{name}", "\\say[a]"] {
            assert!(!is_formatting(markup), "{markup}");
            assert!(!is_silent(markup), "{markup}");
        }
    }
}
