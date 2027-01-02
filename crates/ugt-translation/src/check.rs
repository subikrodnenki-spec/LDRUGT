use ugt_core::{Language, layout};

use crate::{japanese, markup, speaker};

/// Что не так с готовым переводом. Такие строки отмечаются для исправления.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    Empty,
    LostVariable,
    Stutter,
    LeftoverEnglish,
    LeftoverJapanese,
    TooLong,
    /// Род не совпал с оригиналом: «он» вместо «она».
    Gender,
    /// Слово из словаря переведено иначе.
    Term,
    /// Строка заметно длиннее оригинала.
    Length,
}

impl Issue {
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Empty => "перевод пустой",
            Self::LostVariable => "изменились переменные или теги",
            Self::Stutter => "модель много раз повторила одно и то же",
            Self::LeftoverEnglish => "часть текста осталась на английском",
            Self::LeftoverJapanese => "часть текста осталась на японском",
            Self::TooLong => "перевод намного длиннее оригинала",
            Self::Gender => "возможно, перепутан мужской и женский род",
            Self::Term => "слово из словаря переведено иначе",
            Self::Length => "может не поместиться на экране",
        }
    }

    /// Часть этой строки осталась без перевода.
    pub(crate) fn left_from(source: &str) -> Self {
        match Language::of(source) {
            Language::English => Self::LeftoverEnglish,
            Language::Japanese => Self::LeftoverJapanese,
        }
    }

    pub(crate) const fn is_leftover(self) -> bool {
        matches!(self, Self::LeftoverEnglish | Self::LeftoverJapanese)
    }

    /// С такой ошибкой перевод нельзя ставить в игру.
    #[must_use]
    pub const fn is_fatal(self) -> bool {
        matches!(self, Self::Empty | Self::LostVariable | Self::Stutter)
    }

    /// Вторая попытка модели может это исправить.
    pub(crate) const fn is_worth_asking(self) -> bool {
        matches!(
            self,
            Self::Gender
                | Self::Term
                | Self::Length
                | Self::LeftoverEnglish
                | Self::LeftoverJapanese
        )
    }
}

/// Проверяет сам перевод, ничего не зная об игре.
#[must_use]
pub fn check(source: &str, translation: &str) -> Option<Issue> {
    let (source, translation) = speaker::bodies(source, translation);
    if translation.trim().is_empty() {
        return Some(Issue::Empty);
    }
    if markup::inventory(source) != markup::inventory(translation) {
        return Some(Issue::LostVariable);
    }
    if stutters(source, translation) {
        return Some(Issue::Stutter);
    }
    if translation.chars().count() > layout::width(source) * 3 + 30 {
        return Some(Issue::TooLong);
    }
    if japanese::is_japanese(source) && japanese::is_left_in(translation) {
        return Some(Issue::LeftoverJapanese);
    }
    has_leftover_english(translation).then_some(Issue::LeftoverEnglish)
}

/// Проверяет перевод, который написал или одобрил человек: стиль и длину он
/// выбрал сам, а без переменных игра сломается. Возвращает, что не так.
pub fn check_human(source: &str, translation: &str) -> Result<(), String> {
    let (source, translation) = speaker::bodies(source, translation);
    if translation.trim().is_empty() {
        return Err("перевод пустой".to_owned());
    }
    let (expected, found) = (markup::inventory(source), markup::inventory(translation));
    let lost = difference(&expected, &found);
    let extra = difference(&found, &expected);
    let mut problems = Vec::new();
    if !lost.is_empty() {
        problems.push(format!("не хватает {}", lost.join(" ")));
    }
    if !extra.is_empty() {
        problems.push(format!("лишнее {}", extra.join(" ")));
    }
    if problems.is_empty() {
        return Ok(());
    }
    Err(format!("в переводе {}", problems.join(", ")))
}

/// Что есть в первом списке и чего нет во втором, с учётом повторов.
fn difference<'a>(left: &[&'a str], right: &[&str]) -> Vec<&'a str> {
    let mut right = right.to_vec();
    left.iter()
        .filter(|item| {
            let place = right.iter().position(|other| other == *item);
            place.map(|index| right.swap_remove(index)).is_none()
        })
        .copied()
        .collect()
}

/// Модель зациклилась: «бла-бла-бла-бла-бла». Если повторы есть и в оригинале
/// («Work, work, work»), это не ошибка.
pub fn stutters(source: &str, translation: &str) -> bool {
    let repeats = longest_repeat(translation);
    repeats >= 5 && repeats > longest_repeat(source) + 2
}

/// Сколько раз подряд встречается одно и то же слово или сочетание до трёх слов.
fn longest_repeat(text: &str) -> usize {
    let text = text.to_lowercase();
    // Отдельные буквы не считаются: «А-а-а-а-а!» это крик.
    let words: Vec<_> = text
        .split(|c: char| !c.is_alphabetic())
        .filter(|word| word.chars().count() > 1)
        .collect();
    (1..=3)
        .flat_map(|size| (0..size).map(move |start| (size, start)))
        .filter_map(|(size, start)| {
            let groups: Vec<_> = words.get(start..)?.chunks_exact(size).collect();
            groups
                .chunk_by(|left, right| left == right)
                .map(<[_]>::len)
                .max()
        })
        .max()
        .unwrap_or(0)
}

/// Слова с маленькой буквы на английском: имена и сокращения пишутся с большой.
fn has_leftover_english(translation: &str) -> bool {
    markup::split(translation)
        .iter()
        .filter_map(|piece| match piece {
            markup::Piece::Text(text) => Some(*text),
            markup::Piece::Markup(_) => None,
        })
        .flat_map(|text| text.split(|c: char| !c.is_alphabetic()))
        .any(|word| word.len() >= 3 && word.bytes().all(|b| b.is_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_are_named() {
        for (source, translation, expected) in [
            ("Hi, \\N[1]", "Привет, \\N[1]", None),
            ("Hi, \\N[1]", "Привет", Some(Issue::LostVariable)),
            ("Hi %1", "Привет %1 %1", Some(Issue::LostVariable)),
            ("Hi", " ", Some(Issue::Empty)),
            ("Hi TX Group", "Привет, TX Group", None),
            ("Hi there", "Привет there", Some(Issue::LeftoverEnglish)),
            ("勇者よ", "О 勇者", Some(Issue::LeftoverJapanese)),
            ("\\n<Ann>Go!", "\\n<Энн>Иди!", None),
            ("\\n<Ann>Go!", "Иди!", Some(Issue::LostVariable)),
            ("Please stop itぅぅ", "Хватит, прошуぅぅ", None),
        ] {
            assert_eq!(check(source, translation), expected, "{translation}");
        }
        assert_eq!(check("Hi", &"да нет ".repeat(20)), Some(Issue::Stutter));
        assert_eq!(check("Hi", &"абвгд".repeat(20)), Some(Issue::TooLong));
    }

    #[test]
    fn only_new_repeats_are_a_mistake() {
        assert!(stutters("It is a play", "Нет-бла-бла-бла-бла-бла"));
        assert!(stutters("Go", &"и вот так ".repeat(5)));
        assert!(!stutters("Yes, yes, yes, yes!", "Да, да, да, да, да!"));
        assert!(!stutters("Ahhh!", "А-а-а-а-а-а!"));
        assert!(!stutters("Work, work, work", "Работа, работа, работа"));
    }

    #[test]
    fn human_may_write_anything_but_must_keep_variables() {
        assert_eq!(check_human("Hi, {name}", "Ну ты и {name}!"), Ok(()));
        assert_eq!(check_human("Ha", "ха ха ха ха ха ха ха"), Ok(()));
        assert!(check_human("Hi", " ").is_err());
        let error = check_human("<b>{0}</b> {0}", "<b>{0} {1}").expect_err("ошибка видна");
        assert_eq!(error, "в переводе не хватает </b> {0}, лишнее {1}");
    }
}
