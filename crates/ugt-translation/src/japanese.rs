//! Особенности японского: слова в нём не разделены пробелами, числа и знаки
//! бывают широкими, а в меню почти всех игр стоят одни и те же слова.

use std::collections::HashMap;
use std::sync::LazyLock;

use ugt_core::{Language, is_japanese_letter};

/// Слова меню и боя, которые движок RPG Maker ставит в каждую игру.
static COMMON: LazyLock<HashMap<String, &str>> = LazyLock::new(|| {
    include_str!("japanese.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once(" = "))
        .map(|(source, translation)| (plain_signs(source), translation))
        .collect()
});

pub fn is_japanese(text: &str) -> bool {
    Language::of(text) == Language::Japanese
}

/// Готовый перевод слова из меню. Обычные «HP» и «MP» сюда не попадают: что это
/// японская игра, по ним не видно. Широкие «ＨＰ» бывают только в ней.
pub fn common(source: &str) -> Option<String> {
    let word = plain_signs(source);
    if !is_japanese(source) && word == source {
        return None;
    }
    COMMON.get(word.trim()).map(|text| (*text).to_owned())
}

/// Широкие буквы, цифры и знаки в обычном виде: `ＨＰ１０` это `HP10`.
pub fn plain_signs(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => {
                char::from_u32(u32::from(c) - 0xFF01 + u32::from('!')).unwrap_or(c)
            }
            '\u{3000}' => ' ',
            c => c,
        })
        .collect()
}

/// Знаки препинания, которые модель иногда переносит из оригинала, по-русски.
pub fn russian_signs(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut signs = plain_signs(text)
        .chars()
        .collect::<Vec<_>>()
        .into_iter()
        .peekable();
    while let Some(c) = signs.next() {
        let sign = match c {
            '「' | '『' => '«',
            '」' | '』' => '»',
            '。' => '.',
            '、' => ',',
            '・' => '·',
            '〜' => '~',
            c => c,
        };
        result.push(sign);
        let needs_space =
            matches!(c, '。' | '、') && signs.peek().is_some_and(|next| next.is_alphabetic());
        if needs_space {
            result.push(' ');
        }
    }
    result
}

/// Вид буквы: слово из катаканы или иероглифов кончается там, где он меняется.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Katakana,
    Kanji,
    Other,
}

const fn kind(c: char) -> Kind {
    match c {
        '\u{30A1}'..='\u{30FA}' | 'ー' => Kind::Katakana,
        '\u{3005}' | '\u{3400}'..='\u{9FFF}' => Kind::Kanji,
        _ => Kind::Other,
    }
}

/// Значимые слова: названия катаканой и сочетания иероглифов.
pub fn words(text: &str) -> Vec<&str> {
    runs(text)
        .filter(|(kind, word)| {
            *kind != Kind::Other && word.chars().count() > 1 && !word.starts_with('ー')
        })
        .map(|(_, word)| word)
        .collect()
}

/// Слова катаканой: так пишут имена и придуманные названия.
pub fn katakana(text: &str) -> Vec<&str> {
    runs(text)
        .filter(|(kind, word)| {
            *kind == Kind::Katakana && word.chars().count() > 1 && !word.starts_with('ー')
        })
        .map(|(_, word)| word)
        .collect()
}

fn runs(text: &str) -> impl Iterator<Item = (Kind, &str)> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let own = kind(rest.chars().next()?);
        let end = rest.find(|c| kind(c) != own).unwrap_or(rest.len());
        let (word, left) = rest.split_at(end);
        rest = left;
        Some((own, word))
    })
}

/// Есть ли слово в строке. «ルー» внутри «ルール» это другое слово.
pub fn has_word(text: &str, word: &str) -> bool {
    let (Some(first), Some(last)) = (word.chars().next(), word.chars().next_back()) else {
        return false;
    };
    let goes_on = |own: char, next: Option<char>| {
        kind(own) != Kind::Other && next.is_some_and(|next| kind(next) == kind(own))
    };
    text.match_indices(word).any(|(start, _)| {
        !goes_on(first, text[..start].chars().next_back())
            && !goes_on(last, text[start + word.len()..].chars().next())
    })
}

/// Написаны ли в строке числа иероглифами. Тогда цифр в оригинале нет, а в
/// переводе они могут быть.
pub fn has_numerals(text: &str) -> bool {
    text.contains(|c| "一二三四五六七八九十百千万".contains(c))
}

/// Остались ли в переводе японские буквы.
pub fn is_left_in(translation: &str) -> bool {
    translation.contains(is_japanese_letter)
}

/// Кончается ли предложение этим знаком: пробела после него в японском нет.
pub const fn ends_sentence(c: char) -> bool {
    matches!(c, '。' | '！' | '？')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_words_are_known_in_any_width() {
        assert_eq!(common("ニューゲーム").as_deref(), Some("Новая игра"));
        assert_eq!(common("最大ＨＰ").as_deref(), Some("Макс. ОЗ"));
        assert_eq!(common("ＨＰ").as_deref(), Some("ОЗ"));
        assert_eq!(
            common("%1は %2 のダメージを受けた！").as_deref(),
            Some("%1 получает урон: %2!")
        );
        assert_eq!(common("HP"), None);
        assert_eq!(common("勇者"), None);
    }

    /// Опечатка в списке испортила бы сообщения сразу во всех играх.
    #[test]
    fn known_phrases_keep_their_codes() {
        let codes = |text: &str| {
            let mut found: Vec<_> = ["%1", "%2", "%3", "\\G"]
                .into_iter()
                .filter(|code| text.contains(code))
                .collect();
            found.sort_unstable();
            found
        };
        assert!(COMMON.len() > 130);
        for (source, translation) in COMMON.iter() {
            assert_eq!(codes(source), codes(translation), "{source}");
            assert!(!is_left_in(translation), "{source}");
        }
    }

    #[test]
    fn signs_become_ordinary() {
        assert_eq!(
            russian_signs("「Привет、друг！」Это１０。Да"),
            "«Привет, друг!»Это10. Да"
        );
    }

    #[test]
    fn words_are_found_without_spaces() {
        assert_eq!(
            words("勇者はエルフの森へ行くー"),
            ["勇者", "エルフ"],
            "одиночные иероглифы ни о чём не говорят"
        );
        assert_eq!(katakana("勇者アレンとルル"), ["アレン", "ルル"]);
        assert!(has_word("ルーは寝た", "ルー"));
        assert!(!has_word("ルールを守れ", "ルー"));
        assert!(has_word("ゆきが来た", "ゆき"));
        assert!(!has_word("そう", ""));
    }
}
