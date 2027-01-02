//! Слова мира игры: места, компании, прозвища. Модель видит только несколько
//! строк сразу и без подсказки переводит одно и то же название по-разному.
//! Поэтому перевод таких слов выбирается один раз, до начала работы.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::sync::atomic::AtomicBool;
use std::thread;

use regex::Regex;
use ugt_core::{Character, Term};

use crate::{Line, LineProvider, japanese, shout, speaker};

const INSTRUCTIONS: &str = include_str!("world.txt");

/// Реже встречающееся слово разнобоя почти не даёт.
const MIN_MENTIONS: usize = 5;
const MAX_TERMS: usize = 60;
/// Выражения с общим словом должны попасть в один вопрос, поэтому он длинный.
const TERMS_IN_QUESTION: usize = 20;
const SAMPLES: usize = 2;
const LONGEST_TRANSLATION: usize = 40;

static EXPRESSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b[A-Z][a-z]+(?:-[A-Z]?[a-z]+)?(?: [A-Z][a-z]+(?:-[A-Z]?[a-z]+)?){0,2}\b")
        .expect("выражение проверено тестами")
});
static CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<[^>]*>|\{[^}]*\}|\[[^\]]*\]|\\[A-Za-z]+(?:\[\d+\])?")
        .expect("выражение проверено тестами")
});

#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    text: String,
    mentions: usize,
    samples: Vec<String>,
}

/// Находит слова мира игры и выбирает для каждого один перевод. `characters`
/// уже найдены: их имена сюда не входят, а прозвища вместе с именем входят.
pub fn find_terms(
    lines: &[Line<'_>],
    characters: &[Character],
    game: &str,
    provider: &dyn LineProvider,
    stop: &AtomicBool,
) -> Vec<Term> {
    let lines: Vec<_> = lines.iter().map(speaker::bare).collect();
    let candidates = candidates(&lines, characters);
    let ask_once = |part: &[Candidate]| {
        let length = part.len() * 24;
        match provider.ask(INSTRUCTIONS, &question(game, part), length, stop) {
            Ok(text) => read_answers(&text, part),
            // Без подсказок перевод тоже возможен.
            Err(error) => {
                tracing::warn!(%error, "слова мира игры не определены");
                Vec::new()
            }
        }
    };
    let ask = |part: &[Candidate]| {
        let (mut ready, unclear): (Vec<_>, Vec<_>) = ask_once(part)
            .into_iter()
            .partition(|term| term.translation.is_some());
        // Иногда модель отвечает по-английски. Со второго раза обычно выходит.
        if !unclear.is_empty() {
            let again: Vec<_> = part
                .iter()
                .filter(|candidate| unclear.iter().any(|term| term.source == candidate.text))
                .cloned()
                .collect();
            ready.extend(ask_once(&again));
            ready.retain(|term| term.translation.is_some());
        }
        ready
    };
    let mut terms: Vec<Term> = thread::scope(|scope| {
        let parts: Vec<_> = candidates
            .chunks(TERMS_IN_QUESTION)
            .map(|part| scope.spawn(move || ask(part)))
            .collect();
        parts
            .into_iter()
            .flat_map(|part| {
                part.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    remove_extra_words(&mut terms);
    terms
}

/// «Gwendolyn» модель может перевести как «Кабинет Гвендолин», если в примере
/// речь о кабинете. Рядом есть «Gwendolyn Birch», «Гвендолин Бирч»: слов там
/// поровну, поэтому видно, какое из них имя.
fn remove_extra_words(terms: &mut [Term]) {
    let words = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();
    let mut clean = HashMap::new();
    for term in terms.iter() {
        let (source, translation) = (
            words(&term.source),
            words(term.translation.as_deref().unwrap_or_default()),
        );
        if source.len() > 1 && source.len() == translation.len() {
            clean.extend(source.into_iter().zip(translation));
        }
    }
    for term in terms {
        let Some(name) = clean.get(&term.source) else {
            continue;
        };
        if let Some(translation) = &mut term.translation
            && translation.contains(' ')
            && translation.split(' ').any(|word| word == name)
        {
            translation.clone_from(name);
        }
    }
}

fn candidates(lines: &[Line<'_>], characters: &[Character]) -> Vec<Candidate> {
    let mut seen = HashSet::new();
    let texts: Vec<String> = lines
        .iter()
        .filter(|line| seen.insert(line.text) && !shout::is_shout(line.text))
        .map(|line| CODE.replace_all(line.text, " ").replace(['\n', '\r'], " "))
        .collect();
    let mut found: HashMap<&str, usize> = HashMap::new();
    let mut lower: HashMap<&str, usize> = HashMap::new();
    let mut first = Vec::new();
    for text in &texts {
        for word in japanese::katakana(text) {
            *found.entry(word).or_default() += 1;
        }
        for word in text.split(|c: char| !c.is_ascii_alphabetic()) {
            if word.starts_with(|c: char| c.is_ascii_lowercase()) {
                *lower.entry(word).or_default() += 1;
            }
        }
        for expression in EXPRESSION.find_iter(text) {
            let before = text[..expression.start()].trim_end();
            if before.ends_with(|c: char| c.is_lowercase() || c == ',') {
                *found.entry(expression.as_str()).or_default() += 1;
            } else {
                first.push(expression.as_str());
            }
        }
    }
    // В начале предложения с большой буквы пишется любое слово, поэтому оттуда
    // берутся только уже известные выражения: «Every Vault Hunter».
    for expression in first {
        let rest = expression.split_once(' ').map(|(_, rest)| rest);
        for known in [Some(expression), rest].into_iter().flatten() {
            if let Some(mentions) = found.get_mut(known) {
                *mentions += 1;
                break;
            }
        }
    }
    let names: HashSet<String> = characters
        .iter()
        .flat_map(|character| character.name.split(' '))
        .map(str::to_lowercase)
        .collect();
    let is_ordinary = |text: &str, mentions: usize| {
        !text.contains(' ')
            && lower
                .get(text.to_lowercase().as_str())
                .copied()
                .unwrap_or(0)
                * 4
                > mentions
    };
    let mut all: Vec<(&str, usize)> = found
        .into_iter()
        .filter(|(text, mentions)| {
            *mentions >= MIN_MENTIONS
                && !is_ordinary(text, *mentions)
                && !text
                    .split(' ')
                    .all(|word| names.contains(&word.to_lowercase()))
        })
        .collect();
    // Множественное число узнаётся и по единственному, второй перевод ему вреден.
    let known: HashSet<&str> = all.iter().map(|(text, _)| *text).collect();
    all.retain(|(text, _)| {
        !["s", "es"].iter().any(|ending| {
            text.strip_suffix(ending)
                .is_some_and(|one| known.contains(one))
        })
    });
    all.sort_unstable_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(right.0)));
    all.truncate(MAX_TERMS);
    side_by_side(all)
        .into_iter()
        .map(|(text, mentions)| Candidate {
            text: text.to_owned(),
            mentions,
            samples: texts
                .iter()
                .filter(|line| (20..=160).contains(&line.len()) && line.contains(text))
                .take(SAMPLES)
                .cloned()
                .collect(),
        })
        .collect()
}

/// Ставит рядом выражения с общим словом: «Vault», «Vault Key».
fn side_by_side(mut left: Vec<(&str, usize)>) -> Vec<(&str, usize)> {
    let mut ordered = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let first = left.remove(0);
        let (same, other): (Vec<_>, Vec<_>) = left.into_iter().partition(|(text, _)| {
            text.split(' ')
                .any(|word| first.0.split(' ').any(|own| own == word))
        });
        ordered.push(first);
        ordered.extend(same);
        left = other;
    }
    ordered
}

fn question(game: &str, terms: &[Candidate]) -> String {
    let mut text = if game.is_empty() {
        String::new()
    } else {
        format!("Game: {game}\n")
    };
    for (index, candidate) in terms.iter().enumerate() {
        text.push_str(&format!("{}| {}\n", index + 1, candidate.text));
        for sample in &candidate.samples {
            text.push_str(&format!("   {sample}\n"));
        }
    }
    text
}

/// Разбирает строки вида `1| term | Хранилище`. Непонятные пропускает. Перевод
/// пуст, если это слово игры, но написано оно не по-русски.
fn read_answers(text: &str, asked: &[Candidate]) -> Vec<Term> {
    let mut answered = HashSet::new();
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split('|').map(str::trim);
            let number: usize = parts.next()?.parse().ok()?;
            let candidate = asked.get(number.checked_sub(1)?)?;
            let is_term = parts.next()? == "term";
            let translation = parts
                .next()
                .filter(|text| is_russian(text) && !has_words_of_neighbours(text, &candidate.text));
            (is_term && answered.insert(number)).then(|| Term {
                source: candidate.text.clone(),
                translation: translation.map(str::to_owned),
            })
        })
        .collect()
}

fn is_russian(text: &str) -> bool {
    text.starts_with(|c: char| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё'))
        && text.chars().count() <= LONGEST_TRANSLATION
        && text
            .chars()
            .all(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё' | ' ' | '-'))
}

/// Модель переводит иногда не само выражение, а всё название из примера:
/// «Honko» как «Большое путешествие Хонко». Одно лишнее слово бывает и нужно:
/// «Moonstone» это «Лунный камень».
fn has_words_of_neighbours(translation: &str, source: &str) -> bool {
    let words = |text: &str| text.split([' ', '-']).count();
    words(translation) > words(source) + 1
}

/// Какие из найденных слов подсказать для этого текста. «Vault» внутри «Vault
/// Hunter» отдельно не подсказывается: у всего выражения свой перевод.
pub fn hints<'a>(found: &'a [Term], own: &[&Term], text: &str) -> Vec<&'a Term> {
    let mut left = text.to_lowercase();
    let mut hide = |term: &Term| {
        let is_here = crate::rules::has_term(&left, &term.source);
        if is_here {
            left = left.replace(&term.source.to_lowercase(), "|");
        }
        is_here
    };
    for term in own {
        hide(term);
    }
    let mut ordered: Vec<&Term> = found.iter().collect();
    ordered.sort_by_key(|term| Reverse(term.source.len()));
    ordered.retain(|term| hide(term));
    ordered
}

#[cfg(test)]
mod tests {
    use super::*;

    fn term(source: &str, translation: &str) -> Term {
        Term {
            source: source.to_owned(),
            translation: Some(translation.to_owned()),
        }
    }

    #[test]
    fn only_repeated_words_of_the_world_are_asked_about() {
        let mut texts = Vec::new();
        for number in 0..6 {
            texts.push(format!("They say the Vault is near, day {number}"));
            texts.push(format!("Every Vault Hunter wants money, all {number}"));
            texts.push(format!("We need all Vault Hunters, now {number}"));
            texts.push(format!("I hate Handsome Jack, he took {number}"));
            texts.push(format!("Ask Jack about it, or ask Jack {number}"));
            texts.push(format!("Open the Door and close the door {number}"));
            texts.push(format!("However it is over {number}"));
        }
        texts.push("Welcome to Sanctuary".to_owned());
        texts.push("You are a Vault Hunter".to_owned());
        let lines: Vec<_> = texts.iter().map(|text| Line::new(text)).collect();
        let jack = Character {
            name: "Jack".to_owned(),
            translation: None,
            gender: None,
            by_user: false,
        };
        let found = candidates(&lines, &[jack]);
        let names: Vec<_> = found.iter().map(|found| found.text.as_str()).collect();
        assert_eq!(names, ["Vault Hunter", "Vault", "Handsome Jack"]);
        assert_eq!(found[0].samples.len(), SAMPLES);
    }

    #[test]
    fn answers_that_are_not_terms_are_skipped() {
        let asked: Vec<_> = ["Vault", "Friday", "Hyperion", "Pandora"]
            .into_iter()
            .map(|text| Candidate {
                text: text.to_owned(),
                mentions: 9,
                samples: vec![],
            })
            .collect();
        let answer = "1| term | Хранилище\n2| none | Пятница\n3| term | Hyperion\n\
                      4| term | Пандора (планета)\n9| term | Лишнее\nчто-то";
        let unclear = |source: &str| Term {
            source: source.to_owned(),
            translation: None,
        };
        assert_eq!(
            read_answers(answer, &asked),
            [
                term("Vault", "Хранилище"),
                unclear("Hyperion"),
                unclear("Pandora")
            ]
        );
    }

    #[test]
    fn answer_with_words_of_the_whole_title_is_not_taken() {
        assert!(has_words_of_neighbours(
            "Большое путешествие Хонко",
            "Honko"
        ));
        assert!(has_words_of_neighbours("Лабиринты и Волшебники", "Mazes"));
        assert!(!has_words_of_neighbours("Лунный камень", "Moonstone"));
        assert!(!has_words_of_neighbours(
            "Искатель Хранилища",
            "Vault Hunter"
        ));
    }

    #[test]
    fn extra_word_is_removed_when_the_full_name_shows_it() {
        let mut terms = [
            term("Gwendolyn", "Кабинет Гвендолин"),
            term("Gwendolyn Birch", "Гвендолин Бирч"),
            term("Moonstone", "Лунный камень"),
            term("Moonstone Cave", "Пещера Самоцветов"),
        ];
        remove_extra_words(&mut terms);
        assert_eq!(terms[0], term("Gwendolyn", "Гвендолин"));
        assert_eq!(terms[2], term("Moonstone", "Лунный камень"));
    }

    struct Stubborn(std::sync::Mutex<Vec<String>>);

    impl LineProvider for Stubborn {
        fn translate_lines(
            &self,
            _: &crate::LineRequest,
            _: &AtomicBool,
        ) -> Result<Vec<String>, crate::TranslationError> {
            Ok(Vec::new())
        }

        fn ask(
            &self,
            _: &str,
            question: &str,
            _: usize,
            _: &AtomicBool,
        ) -> Result<String, crate::TranslationError> {
            let mut asked = self.0.lock().expect("вопросы записываются");
            asked.push(question.to_owned());
            Ok(match asked.len() {
                1 => "1| term | Свод\n2| term | Hyperion".to_owned(),
                _ => "1| term | Гиперион".to_owned(),
            })
        }
    }

    #[test]
    fn answer_in_english_is_asked_again() {
        let texts: Vec<_> = (0..6)
            .flat_map(|n| {
                [
                    format!("see the Vault, the Vault {n}"),
                    format!("from Hyperion {n}"),
                ]
            })
            .collect();
        let lines: Vec<_> = texts.iter().map(|text| Line::new(text)).collect();
        let model = Stubborn(std::sync::Mutex::default());
        let found = find_terms(&lines, &[], "Game", &model, &AtomicBool::new(false));
        assert_eq!(found, [term("Vault", "Свод"), term("Hyperion", "Гиперион")]);
        let asked = model.0.into_inner().expect("вопросы читаются");
        assert_eq!(asked.len(), 2);
        assert!(asked[1].contains("1| Hyperion") && !asked[1].contains("Vault"));
    }

    #[test]
    fn longest_expression_wins_and_word_of_the_user_comes_first() {
        let found = [
            term("Vault", "Хранилище"),
            term("Vault Hunter", "Искатель Хранилища"),
        ];
        let sources = |own: &[&Term], text: &str| -> Vec<String> {
            hints(&found, own, text)
                .into_iter()
                .map(|term| term.source.clone())
                .collect()
        };
        assert_eq!(sources(&[], "Hey, vault hunters!"), ["Vault Hunter"]);
        assert_eq!(
            sources(&[], "A Vault Hunter in the Vault"),
            ["Vault Hunter", "Vault"]
        );
        let own = term("Vault Hunter", "Охотник");
        assert!(sources(&[&own], "Hey, Vault Hunter").is_empty());
        assert!(sources(&[], "Nothing here").is_empty());
    }
}
