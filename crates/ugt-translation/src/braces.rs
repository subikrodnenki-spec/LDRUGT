//! Слова в фигурных скобках: `Ты находишь \\c[3]{Beer}\\c[0]`. В других играх так
//! пишут переменные, а в RPG Maker для них есть `\\v[1]` и `\\n[1]`, и такие
//! скобки игра показывает как есть. Поэтому слова внутри переводятся.
//!
//! Модель привыкла, что в `{…}` ничего трогать нельзя, и видит `[Beer]`.

use std::sync::LazyLock;

use regex::Regex;

use crate::markup::{self, Piece};

/// Коды RPG Maker и цвет, каким его видит модель.
static RPG_MAKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\[A-Za-z]+\[\d+\]|</?c\d+>").expect("выражение проверено тестами")
});

/// Обычные ли это слова в скобках, а не переменная. Имена переменных пишут с
/// маленькой буквы, а названия вещей с большой. Русские буквы бывают только в
/// переводе.
pub fn are_text(line: &str, markup: &str) -> bool {
    let Some(words) = markup
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
    else {
        return false;
    };
    let is_russian = |letter: char| matches!(letter, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё');
    (words.starts_with(|first: char| first.is_ascii_uppercase()) || words.contains(is_russian))
        && RPG_MAKER.is_match(line)
}

/// Показывает такие скобки квадратными.
pub fn hide(text: &str) -> String {
    if can_be_hidden(text) {
        in_text(text, |words| words.replace('{', "[").replace('}', "]"))
    } else {
        text.to_owned()
    }
}

/// Возвращает в перевод скобки, которые стояли в оригинале.
pub fn restore(source: &str, translation: String) -> String {
    if can_be_hidden(source) {
        in_text(&translation, |words| {
            words.replace('[', "{").replace(']', "}")
        })
    } else {
        translation
    }
}

/// Сколько скобок стоит в самом тексте.
pub fn count(text: &str) -> usize {
    words(text).map(|words| words.matches('{').count()).sum()
}

/// Если в строке есть и свои квадратные скобки, их было бы не отличить.
fn can_be_hidden(text: &str) -> bool {
    count(text) > 0 && !words(text).any(|words| words.contains(['[', ']']))
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    markup::split(text)
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Text(words) => Some(words),
            Piece::Markup(_) => None,
        })
}

fn in_text(text: &str, change: impl Fn(&str) -> String) -> String {
    markup::split(text)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(words) => change(words),
            Piece::Markup(code) => code.to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_things_are_text_and_keep_their_braces() {
        let source = r"Find \V[1] \C[3]{Healing Spray}\C[0].";
        assert_eq!(hide(source), r"Find \V[1] \C[3][Healing Spray]\C[0].");
        assert_eq!(
            restore(
                source,
                r"Найдите \V[1] \C[3][Лечебный спрей]\C[0].".to_owned()
            ),
            r"Найдите \V[1] \C[3]{Лечебный спрей}\C[0]."
        );
    }

    #[test]
    fn variables_stay_variables() {
        for text in [
            r"\c[6]{playerName}\c[0] is here",
            "Hello, {Name}!",
            r"\c[6]{0}\c[0] coins",
        ] {
            assert_eq!(count(text), 0, "{text}");
            assert_eq!(hide(text), text);
        }
    }
}
