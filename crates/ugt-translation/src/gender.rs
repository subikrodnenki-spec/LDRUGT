//! Мужской и женский род. Модель иногда склоняет женское имя как мужское
//! («у Рина» вместо «у Рин») или пишет «он» о героине. Первое исправляется
//! само, второе видно, если сравнить перевод с оригиналом.

use ugt_core::{Cast, Character, Gender};

use crate::japanese;
use crate::markup::{self, Piece};

/// Окончания, с которыми склоняют мужские имена на согласный и женские на «а».
const ENDINGS: [&str; 8] = ["а", "у", "ом", "ем", "е", "ы", "и", "ой"];

/// Слова, которые бывают между именем и глаголом: «Рин уже ушла».
const BETWEEN: [&str; 21] = [
    "не",
    "уже",
    "всё",
    "все",
    "ещё",
    "еще",
    "тоже",
    "просто",
    "только",
    "наконец",
    "снова",
    "тайно",
    "быстро",
    "очень",
    "так",
    "вдруг",
    "никогда",
    "всегда",
    "давно",
    "сразу",
    "бы",
];

/// Похожи на глаголы прошедшего времени, но это не глаголы.
const NOT_VERBS: [&str; 34] = [
    "стол",
    "пол",
    "зал",
    "угол",
    "узел",
    "отдел",
    "журнал",
    "канал",
    "сигнал",
    "персонал",
    "материал",
    "идеал",
    "потенциал",
    "бокал",
    "скандал",
    "финал",
    "подвал",
    "металл",
    "раздел",
    "дел",
    "сил",
    "тел",
    "балл",
    "футбол",
    "сила",
    "дела",
    "тела",
    "школа",
    "стрела",
    "скала",
    "пчела",
    "игла",
    "мила",
    "мил",
];

struct Word<'a> {
    text: &'a str,
    start: usize,
    /// Перед словом стоят только пробелы и теги, без знаков препинания.
    follows: bool,
}

fn words(text: &str) -> Vec<Word<'_>> {
    let mut words = Vec::new();
    let mut offset = 0;
    let mut follows = false;
    for piece in markup::split(text) {
        let piece = match piece {
            Piece::Text(piece) => piece,
            Piece::Markup(code) => {
                offset += code.len();
                follows &= code.starts_with('<');
                continue;
            }
        };
        let mut rest = piece;
        while let Some(c) = rest.chars().next() {
            let end = if c.is_alphabetic() {
                let end = rest
                    .find(|c: char| !c.is_alphabetic())
                    .unwrap_or(rest.len());
                words.push(Word {
                    text: &rest[..end],
                    start: offset,
                    follows,
                });
                follows = true;
                end
            } else {
                follows &= c == ' ';
                c.len_utf8()
            };
            offset += end;
            rest = &rest[end..];
        }
    }
    words
}

/// Есть ли имя в тексте отдельным словом. Имя может быть и меткой игры.
pub fn mentions(text: &str, name: &str) -> bool {
    if japanese::is_japanese(name) {
        return japanese::has_word(text, name);
    }
    text.match_indices(name).any(|(start, _)| {
        let is_letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        !is_letter(text[..start].chars().next_back())
            && !is_letter(text[start + name.len()..].chars().next())
    })
}

/// «Rin's door», «Rin Nakano's door»: глагол после имени будет не о человеке.
fn owns(source: &str, name: &str) -> bool {
    source.match_indices(name).any(|(start, _)| {
        let rest = &source[start + name.len()..];
        let surname = rest.strip_prefix(' ').and_then(|rest| {
            let end = rest.find(|c: char| !c.is_alphabetic())?;
            rest.starts_with(char::is_uppercase).then(|| &rest[end..])
        });
        [Some(rest), surname]
            .into_iter()
            .flatten()
            .any(|rest| rest.starts_with("'s") || rest.starts_with("’s"))
    })
}

/// Женское имя на согласный в русском не меняется: «с Рин», «для Энн».
pub fn is_fixed(character: &Character) -> bool {
    character.gender == Some(Gender::Woman)
        && character.translation.as_deref().is_some_and(|name| {
            !name.contains(' ') && name.ends_with(|c: char| "бвгджзйклмнпрстфхцчшщ".contains(c))
        })
}

/// Возвращает женским именам неизменяемую форму.
pub fn fix_names(source: &str, translation: &str, cast: &Cast) -> String {
    let mut text = translation.to_owned();
    for character in cast.characters.iter().filter(|c| is_fixed(c)) {
        let Some(name) = character.translation.as_deref() else {
            continue;
        };
        if !mentions(source, &character.name) {
            continue;
        }
        let extra: Vec<_> = words(&text)
            .into_iter()
            .filter(|word| {
                word.text
                    .strip_prefix(name)
                    .is_some_and(|ending| ENDINGS.contains(&ending))
                    // «Рина» может быть и другим персонажем.
                    && !cast
                        .characters
                        .iter()
                        .any(|other| other.translation.as_deref() == Some(word.text))
            })
            .map(|word| word.start + name.len()..word.start + word.text.len())
            .collect();
        for range in extra.into_iter().rev() {
            text.replace_range(range, "");
        }
    }
    text
}

/// Спорит ли род в переводе с тем, что известно из оригинала.
pub fn is_wrong(source: &str, translation: &str, speaker: Option<&str>, cast: &Cast) -> bool {
    let words = words(translation);
    let gender_of = |name: &str| {
        cast.characters
            .iter()
            .find(|character| character.name == name)
            .and_then(|character| character.gender)
    };
    pronoun_is_wrong(source, &words)
        || speaker
            .and_then(gender_of)
            .is_some_and(|gender| verb_is_wrong(&words, "я", gender))
        || cast.characters.iter().any(|character| {
            let (Some(gender), Some(name)) = (character.gender, character.translation.as_deref())
            else {
                return false;
            };
            mentions(source, &character.name)
                && !owns(source, &character.name)
                && verb_is_wrong(&words, name, gender)
        })
}

/// В оригинале только «she», а в переводе только «он», или наоборот.
fn pronoun_is_wrong(source: &str, translation: &[Word<'_>]) -> bool {
    let (mut she, mut he) = (false, false);
    for word in self::words(source) {
        match word.text.to_ascii_lowercase().as_str() {
            "she" | "her" | "hers" | "herself" => she = true,
            "he" | "him" | "his" | "himself" => he = true,
            // «Он» в переводе может быть о предмете: «it» и есть «он».
            "it" | "its" | "itself" => return false,
            _ => {}
        }
    }
    let has = |pronoun: &str| {
        translation
            .iter()
            .any(|word| word.text.to_lowercase() == pronoun)
    };
    she != he && has(if she { "он" } else { "она" }) && !has(if she { "она" } else { "он" })
}

/// Стоит ли после слова глагол прошедшего времени в другом роде.
fn verb_is_wrong(words: &[Word<'_>], subject: &str, gender: Gender) -> bool {
    words.iter().enumerate().any(|(index, word)| {
        let is_subject = if subject == "я" {
            word.text == "я" || word.text == "Я"
        } else {
            // «Иори Сато стала»: по фамилии пол не виден, он виден по имени.
            word.text == subject
                && !(word.follows
                    && index > 0
                    && words[index - 1].text.starts_with(char::is_uppercase))
        };
        is_subject
            && words[index + 1..]
                .iter()
                .take_while(|next| next.follows)
                .find(|next| !BETWEEN.contains(&next.text))
                .and_then(|next| verb_gender(next.text))
                .is_some_and(|verb| verb != gender)
    })
}

fn verb_gender(word: &str) -> Option<Gender> {
    if word.chars().count() < 3 || word.starts_with(char::is_uppercase) || NOT_VERBS.contains(&word)
    {
        return None;
    }
    if word.ends_with("ла") || word.ends_with("лась") {
        Some(Gender::Woman)
    } else if word.ends_with('л') || word.ends_with("лся") {
        Some(Gender::Man)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cast() -> Cast {
        let character = |name: &str, translation: &str, gender| Character {
            name: name.to_owned(),
            translation: Some(translation.to_owned()),
            gender: Some(gender),
            by_user: false,
        };
        Cast {
            hero: None,
            characters: vec![
                character("Rin", "Рин", Gender::Woman),
                character("Iori", "Иори", Gender::Woman),
                character("Taren", "Тарен", Gender::Man),
            ],
        }
    }

    #[test]
    fn womans_name_is_not_declined() {
        let cast = cast();
        for (source, translation, expected) in [
            ("Rin's door", "Дверь Рина", "Дверь Рин"),
            (
                "Talk to <b>Rin</b> and Taren",
                "Поговорите с <b>Рином</b> и Тареном",
                "Поговорите с <b>Рин</b> и Тареном",
            ),
            ("A ring", "Рина кольцо", "Рина кольцо"),
            ("Rin is in the ring", "Рин на ринге", "Рин на ринге"),
        ] {
            assert_eq!(fix_names(source, translation, &cast), expected, "{source}");
        }
        let mut two = cast.clone();
        two.characters.push(Character {
            name: "Rina".to_owned(),
            translation: Some("Рина".to_owned()),
            gender: Some(Gender::Woman),
            by_user: false,
        });
        assert_eq!(fix_names("Rin and Rina", "Рин и Рина", &two), "Рин и Рина");
    }

    #[test]
    fn wrong_gender_is_noticed() {
        let cast = cast();
        for (source, translation, speaker, wrong) in [
            ("Rin left.", "Рин ушёл.", None, true),
            ("Rin already left.", "Рин уже ушел.", None, true),
            ("Rin left.", "Рин ушла.", None, false),
            ("Rin, he left", "Рин, он ушёл", None, false),
            ("Taren left.", "Тарен ушла.", None, true),
            ("Taren left.", "Тарен ушёл.", None, false),
            ("Iori Taren left.", "Иори Тарен ушла.", None, false),
            ("Rin's fear faded", "Страх Рин пропал", None, false),
            (
                "Rin Taren's fear faded",
                "Страх Рин Тарен пропал",
                None,
                false,
            ),
            ("Iori's desk", "Иори стол", None, false),
            ("She is here", "Он здесь", None, true),
            ("Her room", "Её комната", None, false),
            ("She took it", "Он взял это", None, false),
            ("She and he", "Он здесь", None, false),
            ("He is here", "Она здесь", None, true),
            ("I am tired", "Я устал", Some("Rin"), true),
            ("I am tired", "Я так устала", Some("Rin"), false),
            ("I am tired", "Я устал", None, false),
            ("I am tired", "Я устал", Some("Bob"), false),
        ] {
            assert_eq!(
                is_wrong(source, translation, speaker, &cast),
                wrong,
                "{source} => {translation}"
            );
        }
    }

    #[test]
    fn names_are_found_only_as_whole_words() {
        assert!(mentions("Rin's room", "Rin"));
        assert!(mentions("Hi, {Name}!", "{Name}"));
        assert!(!mentions("Ring", "Rin"));
        assert!(!mentions("drink", "rin"));
    }
}
