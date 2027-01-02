//! Персонажи игры. Кто из них женщина, а кто мужчина, видно по самому тексту:
//! рядом с именем стоят «she» и «his», «Miss» и «Mr.». Написание по-русски и
//! сомнительные случаи подсказывает модель.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::atomic::AtomicBool;
use std::thread;

use regex::Regex;
use ugt_core::{Character, Gender};

use crate::gender::mentions;
use crate::{Line, LineProvider, japanese, speaker};

const INSTRUCTIONS: &str = include_str!("cast.txt");

/// Обращения сами по себе не имена: «Dr. Lee» это персонаж Lee.
const TITLES: [&str; 7] = ["Mr", "Mrs", "Ms", "Miss", "Dr", "Sir", "Lady"];

/// Реже встречается случайное слово с большой буквы, а не имя.
const MIN_MENTIONS: usize = 3;
/// В просьбе стоят только те, о ком в ней речь, но спросить надо обо всех.
const MAX_NAMES: usize = 120;
const NAMES_IN_QUESTION: usize = 12;
const SAMPLES: usize = 2;
/// Столько свидетельств хватает, чтобы не спрашивать модель.
const ENOUGH: usize = 3;
/// А столько перевесит и её ответ «это не имя».
const BEYOND_DOUBT: usize = 10;

static NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{\w*[Nn]ame\w*\}|\\[Nn]\[\d+\]|[A-Za-z]+(?:-[A-Za-z]+)*")
        .expect("выражение проверено тестами")
});
static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("<[^>]*>").expect("выражение проверено тестами"));
static TITLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(Miss|Ms\.?|Mrs\.?|Lady|Aunt|Queen|Princess|Mr\.?|Sir|Uncle|Lord|King|Prince)\s+([A-Z][a-z]+)")
        .expect("выражение проверено тестами")
});

/// Имя и то, что о нём видно из текста.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    name: String,
    mentions: usize,
    woman: usize,
    man: usize,
    samples: Vec<String>,
}

impl Candidate {
    fn is_label(&self) -> bool {
        self.name.starts_with(['{', '\\'])
    }

    /// Род, о котором говорит сам текст.
    fn gender(&self, enough: usize) -> Option<Gender> {
        let (most, gender) = if self.woman > self.man {
            (self.woman, Gender::Woman)
        } else {
            (self.man, Gender::Man)
        };
        (most >= enough && most * 4 >= (self.woman + self.man) * 3).then_some(gender)
    }
}

/// Находит персонажей. Без модели остаются только те, о ком всё сказал текст.
pub fn find_characters(
    lines: &[Line<'_>],
    provider: Option<&dyn LineProvider>,
    stop: &AtomicBool,
) -> Vec<Character> {
    let lines: Vec<_> = lines.iter().map(speaker::bare).collect();
    let candidates = candidates(&lines);
    let mut answers = vec![None; candidates.len()];
    if let Some(provider) = provider {
        let ask = |names: &[Candidate], answers: &mut [Option<Answer>]| {
            match provider.ask(INSTRUCTIONS, &question(names), names.len() * 24, stop) {
                Ok(text) => read_answers(&text, answers),
                // Без подсказок перевод тоже возможен.
                Err(error) => tracing::warn!(%error, "персонажи не определены"),
            }
        };
        // Вопросов не больше десяти, поэтому они задаются сразу все.
        thread::scope(|scope| {
            for (names, answers) in candidates
                .chunks(NAMES_IN_QUESTION)
                .zip(answers.chunks_mut(NAMES_IN_QUESTION))
            {
                scope.spawn(|| ask(names, answers));
            }
        });
    }
    candidates
        .iter()
        .zip(answers)
        .filter_map(|(candidate, answer)| decide(candidate, answer))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Answer {
    is_name: bool,
    gender: Option<Gender>,
    translation: Option<String>,
}

fn decide(candidate: &Candidate, answer: Option<Answer>) -> Option<Character> {
    let certain = candidate.gender(ENOUGH);
    let (gender, translation) = match answer {
        // Слово вроде «Friday» могло случайно оказаться рядом с «she». Но если
        // так почти всегда, ошиблась модель: фамилию она принимает за место.
        Some(answer)
            if !answer.is_name
                && !candidate.is_label()
                && candidate.gender(BEYOND_DOUBT).is_none() =>
        {
            return None;
        }
        Some(answer) => {
            let hint = answer.gender.filter(|gender| match gender {
                Gender::Woman => candidate.man == 0,
                Gender::Man => candidate.woman == 0,
            });
            (certain.or(hint), answer.translation)
        }
        None => (certain, None),
    };
    if gender.is_none() && translation.is_none() {
        return None;
    }
    Some(Character {
        name: candidate.name.clone(),
        translation: translation
            .filter(|name| !candidate.is_label() && sounds_like(&candidate.name, name)),
        gender,
        by_user: false,
    })
}

fn candidates(lines: &[Line<'_>]) -> Vec<Candidate> {
    let texts: Vec<String> = lines
        .iter()
        .map(|line| TAG.replace_all(line.text, "").into_owned())
        .collect();
    let mut capital: HashMap<&str, usize> = HashMap::new();
    let mut lower: HashMap<String, usize> = HashMap::new();
    for text in &texts {
        for word in japanese::katakana(text) {
            *capital.entry(word).or_default() += 1;
        }
        for found in NAME.find_iter(text) {
            let word = found.as_str();
            if word.starts_with(|c: char| c.is_ascii_lowercase()) {
                *lower.entry(word.to_owned()).or_default() += 1;
                continue;
            }
            let is_label = !word.starts_with(|c: char| c.is_ascii_uppercase());
            let is_name = word.len() > 1 && word[1..].chars().any(|c| c.is_ascii_lowercase());
            // В начале предложения с большой буквы пишется любое слово.
            let before = text[..found.start()].trim_end_matches([' ', '"', '“', '‘', '\'', '(']);
            let inside = before.ends_with(|c: char| c.is_lowercase() || c == ',')
                || ["Mr.", "Mrs.", "Ms.", "Dr."]
                    .iter()
                    .any(|t| before.ends_with(t));
            if is_label || (is_name && inside) {
                *capital.entry(word).or_default() += 1;
            }
        }
    }
    for speaker in lines.iter().filter_map(|line| line.speaker) {
        *capital.entry(speaker).or_default() += MIN_MENTIONS;
    }
    let mut names: Vec<(&str, usize)> = capital
        .into_iter()
        .filter(|(name, count)| {
            *count >= MIN_MENTIONS
                && !TITLES.contains(name)
                && lower.get(&name.to_lowercase()).copied().unwrap_or(0) * 10 <= *count
        })
        .collect();
    names.sort_unstable_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(right.0)));
    names.truncate(MAX_NAMES);

    let mut candidates: Vec<_> = names
        .into_iter()
        .map(|(name, mentions)| Candidate {
            name: name.to_owned(),
            mentions,
            woman: 0,
            man: 0,
            samples: Vec::new(),
        })
        .collect();
    let mut seen = std::collections::HashSet::new();
    for text in texts.iter().filter(|text| seen.insert(text.as_str())) {
        collect_evidence(text, &mut candidates);
    }
    candidates
}

fn collect_evidence(text: &str, candidates: &mut [Candidate]) {
    let here: Vec<usize> = (0..candidates.len())
        .filter(|index| mentions(text, &candidates[*index].name))
        .collect();
    for title in TITLE.captures_iter(text) {
        for index in &here {
            if candidates[*index].name == title[2] {
                if matches!(
                    title[1].trim_end_matches('.'),
                    "Miss" | "Ms" | "Mrs" | "Lady" | "Aunt" | "Queen" | "Princess"
                ) {
                    candidates[*index].woman += ENOUGH;
                } else {
                    candidates[*index].man += ENOUGH;
                }
            }
        }
    }
    for index in &here {
        let candidate = &mut candidates[*index];
        if candidate.samples.len() < SAMPLES && (20..=160).contains(&text.len()) {
            candidate.samples.push(text.replace(['\n', '\r'], " "));
        }
    }
    // Если имён несколько, не понять, о ком из них местоимение.
    let [only] = here[..] else { return };
    let (mut she, mut he) = (false, false);
    for word in text.split(|c: char| !c.is_alphabetic()) {
        match word.to_ascii_lowercase().as_str() {
            "she" | "her" | "hers" | "herself" => she = true,
            "he" | "him" | "his" | "himself" => he = true,
            _ => {}
        }
    }
    candidates[only].woman += usize::from(she && !he);
    candidates[only].man += usize::from(he && !she);
}

fn question(names: &[Candidate]) -> String {
    let mut text = String::new();
    for (index, candidate) in names.iter().enumerate() {
        text.push_str(&format!("{}| {}\n", index + 1, candidate.name));
        for sample in &candidate.samples {
            text.push_str(&format!("   {sample}\n"));
        }
    }
    text
}

/// Разбирает строки вида `1| woman | Рин`. Непонятные пропускает.
fn read_answers(text: &str, answers: &mut [Option<Answer>]) {
    for line in text.lines() {
        let mut parts = line.split('|').map(str::trim);
        let (Some(number), Some(kind)) = (parts.next(), parts.next()) else {
            continue;
        };
        let Some(answer) = number
            .parse::<usize>()
            .ok()
            .and_then(|number| answers.get_mut(number.checked_sub(1)?))
        else {
            continue;
        };
        *answer = Some(Answer {
            is_name: kind != "none",
            gender: Gender::from_name(kind),
            translation: parts
                .next()
                .filter(|name| is_russian_name(name))
                .map(str::to_owned),
        });
    }
}

fn is_russian_name(name: &str) -> bool {
    let is_russian = |c: char| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё');
    name.starts_with(|c: char| is_russian(c) && c.is_uppercase())
        && name.chars().count() <= 40
        && name.chars().all(|c| is_russian(c) || c == ' ' || c == '-')
}

/// Похоже ли русское написание на имя. Модель иногда дописывает к фамилии имя
/// («Takahashi» → «Ичика Такахаси») или отвечает фамилией вместо имени.
fn sounds_like(name: &str, translation: &str) -> bool {
    if name.split(' ').count() != translation.split(' ').count() {
        return false;
    }
    let (left, right) = (skeleton(name), skeleton(translation));
    left.is_empty() || right.is_empty() || common(&left, &right) * 2 >= left.len().max(right.len())
}

/// Согласные, огрублённые до четырёх видов: точнее чтение не угадать.
fn skeleton(name: &str) -> Vec<char> {
    let mut kinds: Vec<char> = name
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            'b' | 'f' | 'p' | 'v' | 'w' | 'б' | 'в' | 'п' | 'ф' => Some('p'),
            'm' | 'n' | 'м' | 'н' => Some('n'),
            'l' | 'r' | 'л' | 'р' => Some('r'),
            'c' | 'd' | 'g' | 'j' | 'k' | 'q' | 's' | 't' | 'x' | 'z' => Some('t'),
            'г' | 'д' | 'ж' | 'з' | 'к' | 'с' | 'т' | 'х' | 'ц' | 'ч' | 'ш' | 'щ' => {
                Some('t')
            }
            _ => None,
        })
        .collect();
    kinds.dedup();
    kinds
}

/// Сколько букв идёт в обоих словах в одном порядке.
fn common(left: &[char], right: &[char]) -> usize {
    let mut row = vec![0; right.len() + 1];
    for a in left {
        let mut corner = 0;
        for (index, b) in right.iter().enumerate() {
            let above = row[index + 1];
            row[index + 1] = if a == b {
                corner + 1
            } else {
                above.max(row[index])
            };
            corner = above;
        }
    }
    row[right.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXTS: [&str; 11] = [
        "I saw <b>Rin</b> and she smiled",
        "Go to Rin and tell her",
        "This is about Rin. She left",
        "He asked Mr. Taren",
        "It was Mr. Lee",
        "To Mr. Lee, Mr. Kim",
        "Thanks, Taren!",
        "Ask Taren about the key",
        "See you on Friday",
        "It was a Friday",
        "Every Friday she leaves",
    ];

    fn lines() -> Vec<Line<'static>> {
        TEXTS.iter().map(|text| Line::new(text)).collect()
    }

    #[test]
    fn gender_comes_from_the_text_itself() {
        let found = candidates(&lines());
        let of = |name: &str| {
            found
                .iter()
                .find(|candidate| candidate.name == name)
                .unwrap_or_else(|| panic!("{name} найдено"))
        };
        assert_eq!(of("Rin").gender(ENOUGH), Some(Gender::Woman));
        assert_eq!(of("Taren").gender(ENOUGH), Some(Gender::Man));
        assert_eq!(of("Friday").gender(ENOUGH), None);

        let alone = find_characters(&lines(), None, &AtomicBool::new(false));
        let mut names: Vec<_> = alone.iter().map(|c| c.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Rin", "Taren"]);
    }

    #[test]
    fn answer_of_the_model_cannot_argue_with_the_text() {
        let candidate = |woman, man| Candidate {
            name: "Rin".to_owned(),
            mentions: 5,
            woman,
            man,
            samples: vec![],
        };
        let mut answers = [None, None, None];
        read_answers(
            "1| man | Рин\n2| none | Пятница\nчто-то\n9| man | А",
            &mut answers,
        );
        let man = answers[0].clone().expect("ответ понят");
        assert_eq!(man.translation.as_deref(), Some("Рин"));
        let none = answers[1].clone();
        assert_eq!(answers[2], None);

        let gender = |candidate, answer| decide(&candidate, answer).and_then(|c| c.gender);
        assert_eq!(
            gender(candidate(5, 0), Some(man.clone())),
            Some(Gender::Woman)
        );
        assert_eq!(gender(candidate(1, 0), Some(man.clone())), None, "не ясно");
        assert_eq!(gender(candidate(0, 0), Some(man)), Some(Gender::Man));
        assert_eq!(decide(&candidate(2, 0), none.clone()), None, "это не имя");
        assert_eq!(gender(candidate(20, 1), none), Some(Gender::Woman));

        let mut long = [None];
        read_answers("1| woman | Рин Сато", &mut long);
        let character = decide(&candidate(5, 0), long[0].clone()).expect("персонаж");
        assert_eq!(character.translation, None, "приписана лишняя фамилия");
    }

    #[test]
    fn speakers_and_labels_are_characters_too() {
        let mut spoken = Line::new("Hello there");
        spoken.speaker = Some("Old Witch");
        let label = Line::new("Tell {PlayerName} that he won, {PlayerName}, {PlayerName}");
        let found = candidates(&[spoken, label]);
        assert!(found.iter().any(|c| c.name == "Old Witch"), "{found:?}");
        assert!(found.iter().any(|c| c.name == "{PlayerName}" && c.man == 1));
    }

    #[test]
    fn spelling_must_sound_like_the_name() {
        for (name, translation) in [
            ("Rin", "Рин"),
            ("Michelle", "Мишель"),
            ("Ethan", "Итан"),
            ("Yong", "Ён"),
            ("Hoshino", "Хошино"),
            ("Wang", "Ван"),
            ("Himari", "Химари"),
            ("Iori", "Иори"),
            ("Theodore", "Теодор"),
            ("Old Witch", "Старая Ведьма"),
        ] {
            assert!(sounds_like(name, translation), "{name} {translation}");
        }
        for (name, translation) in [("Wakari", "Уэсуги"), ("Takahashi", "Ичика Такахаси")]
        {
            assert!(!sounds_like(name, translation), "{name} {translation}");
        }
    }

    #[test]
    fn only_russian_spelling_is_taken() {
        assert!(is_russian_name("Анна-Мария"));
        for wrong in ["Rin", "рин", "", "Рин (женщина)"] {
            assert!(!is_russian_name(wrong), "{wrong}");
        }
    }
}
