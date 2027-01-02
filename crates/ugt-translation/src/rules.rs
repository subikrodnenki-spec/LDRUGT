//! Всё, что можно проверить в переводе, зная игру: род персонажей, словарь и
//! длину строки.

use ugt_core::layout::{self, Room};
use ugt_core::{
    Cast, GameId, LengthLimits, LocalizationStore, Origin, Recalled, ReviewStatus, Rules,
    SourceString, StorageError, StoredTranslation, Term,
};

use crate::markup::{self, Piece};
use crate::{Issue, check, check_human, gender, japanese, polish};

/// Такой перевод помещается почти всегда: «OK» и «Хорошо».
const ALWAYS_FITS: usize = 10;

/// Прежняя версия программы ошиблась там, где эта уже знает ответ.
fn is_outdated(source: &str, translation: &str) -> bool {
    polish::common(source).is_some_and(|known| known != translation)
        || polish::keep_letters_at_numbers(source, translation.to_owned()) != translation
}

/// Проверка готовых переводов одной игры.
#[derive(Debug, Clone, Copy)]
pub struct Checker<'a> {
    pub cast: &'a Cast,
    pub rules: &'a Rules,
}

impl Checker<'_> {
    /// Самое важное из того, что не так с переводом.
    #[must_use]
    pub fn issue(
        &self,
        source: &str,
        speaker: Option<&str>,
        room: Option<Room>,
        translation: &str,
    ) -> Option<Issue> {
        check(source, translation)
            .or_else(|| {
                gender::is_wrong(source, translation, speaker, self.cast).then_some(Issue::Gender)
            })
            .or_else(|| {
                self.breaks_a_term(source, translation)
                    .then_some(Issue::Term)
            })
            .or_else(|| {
                let is_long = match room {
                    Some(room) => !fits(translation, room),
                    None => is_too_long(&self.rules.length, source, translation),
                };
                is_long.then_some(Issue::Length)
            })
    }

    /// Перевод из памяти. Она тоже может ошибаться, поэтому переменные
    /// проверяются и у неё, а проверенному человеком замечания не нужны.
    #[must_use]
    pub fn known(
        &self,
        source: &str,
        speaker: Option<&str>,
        found: Recalled,
    ) -> Option<StoredTranslation> {
        let issue = if found.status == ReviewStatus::Reviewed {
            check_human(source, &found.text).ok()?;
            None
        } else if crate::lines::is_key(source) {
            // Прежние версии переводили и названия кнопок.
            return None;
        } else if found.origin == Origin::Model && is_outdated(source, &found.text) {
            return None;
        } else {
            let issue = self.issue(source, speaker, None, &found.text);
            if issue.is_some_and(Issue::is_fatal) {
                return None;
            }
            issue
        };
        Some(StoredTranslation {
            text: found.text,
            issue: issue.map(|issue| issue.describe().to_owned()),
            model: None,
            origin: found.origin,
            status: found.status,
        })
    }

    /// Готовые переводы строк, которые прошли проверку. Негодный перевод другого
    /// игрока больше не предлагается, и строка получает следующий по порядку.
    pub fn recall<'s>(
        &self,
        store: &dyn LocalizationStore,
        game: GameId,
        strings: &'s [SourceString],
        speaker: &dyn Fn(&'s SourceString) -> Option<&'s str>,
        best: Option<&str>,
    ) -> Result<Vec<Option<StoredTranslation>>, StorageError> {
        let known =
            |string: &'s SourceString, found| self.known(&string.text, speaker(string), found);
        let mut unfit = Vec::new();
        let mut ready = Vec::with_capacity(strings.len());
        for (index, found) in store.recall(game, strings, best)?.into_iter().enumerate() {
            let is_shared = matches!(&found, Some(found) if found.origin == Origin::Import);
            let good = found.and_then(|found| known(&strings[index], found));
            if is_shared && good.is_none() {
                unfit.push(index);
            }
            ready.push(good);
        }
        if unfit.is_empty() {
            return Ok(ready);
        }
        tracing::warn!(count = unfit.len(), "строки чужого перевода не подошли");
        let refused: Vec<_> = unfit.iter().map(|index| &strings[*index]).collect();
        store.skip_shared(game, &refused)?;
        for index in unfit {
            let string = &strings[index];
            let next = store.recall(game, std::slice::from_ref(string), best)?;
            ready[index] = next
                .into_iter()
                .flatten()
                .next()
                .and_then(|found| known(string, found));
        }
        Ok(ready)
    }

    fn breaks_a_term(&self, source: &str, translation: &str) -> bool {
        self.rules
            .terms
            .iter()
            .any(|term| has_term(source, &term.source) && !keeps(term, translation))
            || self.cast.characters.iter().any(|character| {
                character.by_user
                    && gender::mentions(source, &character.name)
                    && character
                        .translation
                        .as_ref()
                        .is_some_and(|name| !has_forms_of(name, translation))
            })
    }
}

/// Слова из словаря, которые есть в строке.
pub fn terms_in<'a>(terms: &'a [Term], source: &str) -> Vec<&'a Term> {
    terms
        .iter()
        .filter(|term| has_term(source, &term.source))
        .collect()
}

/// Строка состоит из одного слова из словаря: спрашивать модель не нужно.
pub fn whole_term(terms: &[Term], source: &str) -> Option<String> {
    let body = source.trim();
    let term = terms
        .iter()
        .find(|term| term.source.trim().to_lowercase() == body.to_lowercase())?;
    let Some(translation) = &term.translation else {
        return Some(source.to_owned());
    };
    let is_shout = body.chars().count() > 1
        && body.chars().any(char::is_uppercase)
        && !body.chars().any(char::is_lowercase);
    let translation = if is_shout {
        translation.to_uppercase()
    } else {
        translation.clone()
    };
    Some(source.replacen(body, &translation, 1))
}

/// Есть ли в строке это слово, а в английской и во множественном числе.
#[must_use]
pub fn has_term(source: &str, term: &str) -> bool {
    let (source, term) = (plain(source), plain(term));
    if term.is_empty() {
        return false;
    }
    if japanese::is_japanese(&term) {
        return japanese::has_word(&source, &term);
    }
    source.match_indices(&term).any(|(start, _)| {
        let is_letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        if is_letter(source[..start].chars().next_back()) {
            return false;
        }
        let rest = &source[start + term.len()..];
        ["", "s", "es"].iter().any(|ending| {
            rest.strip_prefix(ending)
                .is_some_and(|rest| !is_letter(rest.chars().next()))
        })
    })
}

fn keeps(term: &Term, translation: &str) -> bool {
    match &term.translation {
        Some(expected) => has_forms_of(expected, translation),
        None => plain(translation).contains(&plain(&term.source)),
    }
}

/// Есть ли в переводе все слова в любой форме: «зелье» есть и в «трёх зелий».
fn has_forms_of(expected: &str, translation: &str) -> bool {
    let translation = plain(translation);
    let words: Vec<&str> = translation
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    plain(expected)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .all(|word| {
            let stem = stem(word);
            words.iter().any(|other| other.starts_with(&stem))
        })
}

/// Часть слова, которая не меняется в падежах. Беглая гласная тоже
/// отбрасывается: «клинок», «клинка».
fn stem(word: &str) -> String {
    let mut letters: Vec<char> = word.chars().collect();
    let is_ending = |c: &char| "аеиоуыэюяйь".contains(*c);
    for _ in 0..2 {
        if letters.len() > 2 && letters.last().is_some_and(is_ending) {
            letters.pop();
        }
    }
    let before_last = letters.len().checked_sub(2).map(|index| letters[index]);
    if letters.len() >= 4 && matches!(before_last, Some('о' | 'е')) {
        letters.truncate(letters.len() - 2);
    }
    letters.into_iter().collect()
}

/// Текст без тегов и лишних пробелов, маленькими буквами.
fn plain(text: &str) -> String {
    let words: Vec<String> = markup::split(text)
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Text(text) => Some(text),
            Piece::Markup(_) => None,
        })
        .flat_map(str::split_whitespace)
        .map(|word| word.to_lowercase().replace('ё', "е"))
        .collect();
    words.join(" ")
}

fn is_too_long(limits: &LengthLimits, source: &str, translation: &str) -> bool {
    widest_line(translation) > longest_allowed(limits, source)
}

/// Сколько знаков помещается на месте этой строки. Японские названия из двух
/// или трёх иероглифов намного короче места, которое для них отведено, и длинные
/// фразы тоже плотнее русских.
pub fn longest_allowed(limits: &LengthLimits, source: &str) -> usize {
    let (source, always_fits) = if japanese::is_japanese(source) {
        let dense = widest_line(source) * 5 / 4;
        (dense, ALWAYS_FITS.max(limits.short_percent / 10))
    } else {
        (widest_line(source), ALWAYS_FITS)
    };
    let percent = if source <= limits.short_up_to {
        limits.short_percent
    } else {
        limits.long_percent
    };
    (source * percent / 100).max(always_fits)
}

/// Сколько знаков перевода видно на экране во всех строках вместе.
pub fn visible(text: &str) -> usize {
    text.lines().map(|line| plain(line).chars().count()).sum()
}

/// Помещается ли перевод на своё место, если оно известно.
#[must_use]
pub fn fits(translation: &str, room: Room) -> bool {
    let lines: Vec<_> = translation.lines().map(plain).collect();
    room.fits(&lines.join("\n"))
}

/// Перенос начинает новую строку на экране, поэтому считается самая длинная.
pub fn widest_line(text: &str) -> usize {
    text.lines()
        .map(|line| layout::width(&plain(line)))
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use ugt_core::{Character, Gender};

    use super::*;

    fn term(source: &str, translation: Option<&str>) -> Term {
        Term {
            source: source.to_owned(),
            translation: translation.map(str::to_owned),
        }
    }

    #[test]
    fn known_room_is_stricter_than_the_usual_limit() {
        let (cast, rules) = (Cast::default(), Rules::default());
        let checker = Checker {
            cast: &cast,
            rules: &rules,
        };
        let issue = |room, translation| checker.issue("End Program", None, room, translation);
        let room = Some(Room { width: 16, rows: 1 });
        assert_eq!(issue(None, "Завершить программу"), None);
        assert_eq!(issue(room, "Завершить программу"), Some(Issue::Length));
        assert_eq!(issue(room, "Выход"), None);
    }

    #[test]
    fn term_is_found_as_a_whole_word() {
        for source in ["A potion", "Potions!", "<b>Potion</b>", "the POTION's glow"] {
            assert!(has_term(source, "Potion"), "{source}");
        }
        assert!(has_term("Meet the Dark  <b>Lord</b>", "dark lord"));
        for source in ["Potionless", "A lotion", ""] {
            assert!(!has_term(source, "Potion"), "{source}");
        }
        assert!(!has_term("anything", " "));
    }

    #[test]
    fn term_may_be_in_any_case() {
        for (expected, translation) in [
            ("Зелье", "Выпей три зелья"),
            ("Зелье", "Пять ЗЕЛИЙ"),
            ("Клинок", "Нет клинка"),
            ("Тёмный лорд", "Письмо темному <b>лорду</b>"),
            ("Щит", "Со щитом"),
            ("Огонь", "Без огня"),
        ] {
            assert!(
                has_forms_of(expected, translation),
                "{expected}: {translation}"
            );
        }
        for (expected, translation) in [("Зелье", "Микстура"), ("Тёмный лорд", "Лорд")]
        {
            assert!(!has_forms_of(expected, translation), "{expected}");
        }
        assert!(keeps(&term("Kiwi Wiki", None), "Сайт kiwi wiki"));
        assert!(!keeps(&term("Kiwi Wiki", None), "Сайт Киви Вики"));
    }

    #[test]
    fn line_of_one_term_needs_no_model() {
        let terms = [term("Burn", Some("Горение")), term("Kiwi", None)];
        assert_eq!(whole_term(&terms, "burn").as_deref(), Some("Горение"));
        assert_eq!(whole_term(&terms, " BURN\n").as_deref(), Some(" ГОРЕНИЕ\n"));
        assert_eq!(whole_term(&terms, "Kiwi").as_deref(), Some("Kiwi"));
        assert_eq!(whole_term(&terms, "Burn it"), None);
    }

    #[test]
    fn long_lines_are_only_marked() {
        let limits = LengthLimits::default();
        for (source, translation, long) in [
            ("OK", "Хорошо", false),
            ("Settings", "Настройки", false),
            ("Load", "Загрузить сохранение", true),
            ("<b>Load</b> game", "<b>Загрузить</b> игру", false),
            ("a".repeat(40).as_str(), "б".repeat(60).as_str(), false),
            ("a".repeat(40).as_str(), "б".repeat(61).as_str(), true),
            ("Load game\nnow", "Загрузить\nигру\nпрямо сейчас", false),
        ] {
            assert_eq!(is_too_long(&limits, source, translation), long, "{source}");
        }
    }

    #[test]
    fn most_important_issue_is_shown_first() {
        let cast = Cast {
            hero: None,
            characters: vec![Character {
                name: "Rin".to_owned(),
                translation: Some("Рин".to_owned()),
                gender: Some(Gender::Woman),
                by_user: true,
            }],
        };
        let rules = Rules {
            found: Vec::new(),
            terms: vec![term("Potion", Some("Зелье"))],
            length: LengthLimits::default(),
        };
        let checker = Checker {
            cast: &cast,
            rules: &rules,
        };
        for (source, translation, issue) in [
            ("Rin took a potion", "Рин взяла зелье", None),
            ("Rin took a potion", "Рин взял зелье", Some(Issue::Gender)),
            ("Rin took a potion", "Рин взяла отвар", Some(Issue::Term)),
            ("Rin left", "Ринка ушла", None),
            ("Rin left", "Лин ушла", Some(Issue::Term)),
            ("Potion", "Зелье из пустых бутылок", Some(Issue::Length)),
            ("Potion {0}", "Отвар", Some(Issue::LostVariable)),
        ] {
            assert_eq!(
                checker.issue(source, None, None, translation),
                issue,
                "{translation}"
            );
        }
    }
}
