//! Имя говорящего, записанное в начале самой реплики. Модель получает реплику
//! без него, но знает, кто говорит, а перевод имени везде одинаковый.

use std::collections::HashMap;

use ugt_core::{Cast, NameTag, Rules};

use crate::{Issue, Line, Translated, rules};

/// Строка без имени говорящего в тексте.
pub fn bare<'a>(line: &Line<'a>) -> Line<'a> {
    let Some(tag) = NameTag::find(line.text) else {
        return *line;
    };
    Line {
        text: tag.body,
        speaker: line.speaker.or_else(|| tag.speaker()),
        known: line.known.map(body),
        rejected: line.rejected.map(body),
        ..*line
    }
}

pub fn body(text: &str) -> &str {
    NameTag::find(text).map_or(text, |tag| tag.body)
}

/// Оригинал и перевод без имён, если оформлены имена одинаково. Иначе перевод
/// испортил оформление, и проверка должна это увидеть.
pub fn bodies<'a>(source: &'a str, translation: &'a str) -> (&'a str, &'a str) {
    match (NameTag::find(source), NameTag::find(translation)) {
        (Some(old), Some(new)) if old.is_like(&new) => (old.body, new.body),
        _ => (source, translation),
    }
}

/// Имена, которые нужно перевести вместе с репликами.
pub struct Speakers<'a> {
    known: HashMap<&'a str, String>,
    pub unknown: Vec<&'a str>,
}

impl<'a> Speakers<'a> {
    pub fn find(lines: &[Line<'a>], cast: &Cast, rules: &Rules) -> Self {
        let mut before = HashMap::new();
        for line in lines {
            if let Some(tag) = NameTag::find(line.text)
                && let Some(known) = line.known.and_then(NameTag::find)
                && known.name != tag.name
            {
                before.entry(tag.name).or_insert(known.name);
            }
        }
        let mut speakers = Self {
            known: HashMap::new(),
            unknown: Vec::new(),
        };
        for line in lines.iter().filter(|line| line.known.is_none()) {
            let Some(name) = NameTag::find(line.text).and_then(|tag| tag.speaker()) else {
                continue;
            };
            if speakers.known.contains_key(name) || speakers.unknown.contains(&name) {
                continue;
            }
            let of_character = || {
                let same = cast.characters.iter().find(|one| one.name == name)?;
                same.translation.clone()
            };
            let ready = rules::whole_term(&rules.terms, name)
                .or_else(of_character)
                .or_else(|| before.get(name).map(|name| (*name).to_owned()));
            match ready {
                Some(translation) => {
                    speakers.known.insert(name, translation);
                }
                None => speakers.unknown.push(name),
            }
        }
        speakers
    }

    pub fn add(&mut self, name: &'a str, translated: Translated) {
        if !translated.issue.is_some_and(Issue::is_fatal) {
            self.known.insert(name, translated.text);
        }
    }

    /// Возвращает имя на место.
    pub fn restore(&self, source: &str, translated: Translated) -> Translated {
        let Some(tag) = NameTag::find(source) else {
            return translated;
        };
        let text = if translated.issue.is_some() && translated.text == tag.body {
            source.to_owned()
        } else {
            let name = self.known.get(tag.name).map_or(tag.name, String::as_str);
            tag.with(name, &translated.text)
        };
        Translated { text, ..translated }
    }
}
