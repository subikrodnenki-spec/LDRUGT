//! Игра целиком: текст и шрифты из `data.win`.

use ugt_core::layout::Room;
use ugt_core::{
    GameFiles, InspectError, LocalizeError, Script, SourceString, StringId, Translations,
};

use crate::code::{Code, literals};
use crate::data::{FILE, Part, Section, find, sections};
use crate::fonts::{NewFonts, Pages, State, extend, state};
use crate::room;
use crate::text::Style;
use crate::write::{is_movable, write};

/// Строка, которую видит игрок.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    index: usize,
    key: String,
    speaker: Option<String>,
    /// Как она записана в игре.
    source: String,
    pub text: String,
}

pub enum Text {
    Known(Vec<Shown>),
    /// Кода в файле нет: он собран внутри программы.
    Compiled,
    Unknown,
}

pub struct Game {
    sections: Vec<Section>,
    style: Style,
    pub text: Text,
}

/// Файл, который уже прочитан.
struct Loaded<'a>(&'a [u8]);

impl GameFiles for Loaded<'_> {
    fn read(&self, _: &str) -> Result<Vec<u8>, InspectError> {
        Ok(self.0.to_vec())
    }

    fn size(&self, _: &str) -> Result<u64, InspectError> {
        Ok(self.0.len() as u64)
    }

    fn list(&self, _: &str) -> Result<Vec<String>, InspectError> {
        Ok(vec![FILE.to_owned()])
    }

    fn read_part(&self, _: &str, start: u64, length: usize) -> Result<Vec<u8>, InspectError> {
        let size = self.0.len();
        let start = usize::try_from(start).unwrap_or(size).min(size);
        Ok(self.0[start..start.saturating_add(length).min(size)].to_vec())
    }
}

impl Game {
    /// `None`: это не файл GameMaker, или в нём нет строк.
    pub fn read(files: &dyn GameFiles) -> Result<Option<Self>, InspectError> {
        let Some(sections) = sections(files)? else {
            return Ok(None);
        };
        let part = |name| {
            find(&sections, name)
                .filter(|section| section.size > 0)
                .map(|section| Part::read(files, section))
                .transpose()
        };
        let (Some(head), Some(strings)) = (part(*b"GEN8")?, part(*b"STRG")?) else {
            return Ok(None);
        };
        let version = head.bytes.get(1).copied().unwrap_or(0);
        let (mut style, mut text) = (Style::default(), Text::Compiled);
        if let (Some(code), Some(functions)) = (part(*b"CODE")?, part(*b"FUNC")?) {
            let found = literals(&Code {
                code: &code,
                functions: &functions,
                strings: &strings,
                version,
            });
            let list = strings.list();
            text = match (found, list) {
                (Some(found), Some(list)) if is_writable(&sections) => {
                    let own: Vec<_> = found
                        .into_iter()
                        .filter_map(|literal| {
                            let source = strings.text(list.get(literal.index)? + 4)?;
                            Some((literal, source))
                        })
                        .collect();
                    style = Style::of(own.iter().map(|(_, source)| *source));
                    let shown = own.into_iter().filter_map(|(literal, source)| {
                        let text = style.parse(source)?.text;
                        (Script::of(&text) == Some(Script::Latin)).then(|| Shown {
                            index: literal.index,
                            key: literal.place,
                            speaker: literal.speaker,
                            source: source.to_owned(),
                            text,
                        })
                    });
                    Text::Known(shown.collect())
                }
                _ => Text::Unknown,
            };
        }
        Ok(Some(Self {
            sections,
            style,
            text,
        }))
    }

    fn shown(&self) -> &[Shown] {
        match &self.text {
            Text::Known(shown) => shown,
            _ => &[],
        }
    }

    /// Рисует буквы по-настоящему: отказать нужно до перевода, а не после.
    pub fn letters(&self, files: &dyn GameFiles) -> Result<State, InspectError> {
        let state = state(files, &self.sections)?;
        if state == State::Extendable
            && (!is_writable(&self.sections) || extend(files, &self.sections)?.is_none())
        {
            return Ok(State::Unknown);
        }
        Ok(state)
    }

    /// Сколько места у каждой строки, если это известно.
    pub fn rooms(&self) -> Vec<(StringId, Room)> {
        let shown = self.shown();
        let rooms = room::rooms(&self.style, shown.iter().map(|shown| shown.source.as_str()));
        (shown.iter().zip(rooms))
            .filter_map(|(shown, room)| Some((id(shown.key.clone()), room?)))
            .collect()
    }

    pub fn strings(self) -> Vec<SourceString> {
        let Text::Known(shown) = self.text else {
            return Vec::new();
        };
        shown
            .into_iter()
            .map(|shown| SourceString {
                id: id(shown.key),
                text: shown.text,
                context: shown.speaker,
            })
            .collect()
    }

    pub fn build(
        bytes: &[u8],
        translations: &Translations,
    ) -> Result<Option<Vec<u8>>, LocalizeError> {
        let files = Loaded(bytes);
        let Some(game) = Self::read(&files)? else {
            return Ok(None);
        };
        let mut strings = Vec::new();
        for shown in game.shown() {
            if let Some(translation) = translations.get(&id(shown.key.clone()))
                && let Some(text) = game.style.build(&shown.source, translation)
                && text != shown.source
            {
                strings.push((shown.index, text));
            }
        }
        let fonts = match state(&files, &game.sections)? {
            State::Extendable => match extend(&files, &game.sections)? {
                Some(fonts) => fonts,
                None => return Ok(None),
            },
            _ => NewFonts::default(),
        };
        if strings.is_empty() && fonts.fonts.is_empty() {
            return Ok(Some(bytes.to_vec()));
        }
        let pages = Pages::read(&files, &game.sections)?;
        Ok(write(
            bytes,
            &game.sections,
            &strings,
            &fonts,
            pages.as_ref(),
        ))
    }

    /// Изменились только видимые строки и шрифты, а всё остальное то же.
    pub fn is_same(old: &[u8], new: &[u8]) -> Result<bool, LocalizeError> {
        let (old_files, new_files) = (Loaded(old), Loaded(new));
        let (Some(game), Some(own)) = (Self::read(&old_files)?, sections(&new_files)?) else {
            return Ok(false);
        };
        if own.len() != game.sections.len() || state(&new_files, &own)? == State::Extendable {
            return Ok(false);
        }
        for (before, after) in game.sections.iter().zip(&own) {
            let is_same = before.name == after.name
                && match &before.name {
                    b"FONT" | b"TPAG" => before == after,
                    b"STRG" => same_strings(old, new, *before, *after, game.shown()),
                    b"TXTR" => same_pages(old, new, *before, *after)?,
                    b"AUDO" => same_sounds(old, new, *before, *after),
                    _ => {
                        before == after
                            && old[before.start..before.end()] == new[after.start..after.end()]
                    }
                };
            if !is_same {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Места в файле движок считает числами со знаком, и новому тексту тоже нужно
/// куда-то поместиться.
fn is_writable(sections: &[Section]) -> bool {
    const LARGEST: usize = 2_000_000_000;
    is_movable(sections) && sections.last().is_some_and(|last| last.end() < LARGEST)
}

fn part(bytes: &[u8], section: Section) -> Part {
    Part {
        start: section.start,
        bytes: bytes[section.start..section.end()].to_vec(),
    }
}

fn same_strings(old: &[u8], new: &[u8], before: Section, after: Section, shown: &[Shown]) -> bool {
    let (old, new) = (part(old, before), part(new, after));
    let (Some(was), Some(now)) = (old.list(), new.list()) else {
        return false;
    };
    let mut may_change = vec![false; was.len()];
    for shown in shown {
        may_change[shown.index] = true;
    }
    was.len() == now.len()
        && was
            .iter()
            .zip(&now)
            .zip(may_change)
            .all(|((was, now), may)| {
                let now = new.text(now + 4);
                now.is_some() && (may || old.text(was + 4) == now)
            })
}

fn same_pages(
    old: &[u8],
    new: &[u8],
    before: Section,
    after: Section,
) -> Result<bool, InspectError> {
    let read = |bytes, section| Pages::read(&Loaded(bytes), &[section]);
    let (Some(was), Some(now)) = (read(old, before)?, read(new, after)?) else {
        return Ok(before.size == after.size);
    };
    Ok(was.blobs.len() <= now.blobs.len()
        && (0..was.blobs.len()).all(|index| {
            let (Some((start, size)), Some((place, _))) = (was.blob(index), now.blob(index)) else {
                return false;
            };
            new.get(place..place + size) == Some(&old[start..start + size])
        }))
}

/// У каждого звука сначала записан его размер.
fn same_sounds(old: &[u8], new: &[u8], before: Section, after: Section) -> bool {
    let (Some(was), Some(now)) = (part(old, before).list(), part(new, after).list()) else {
        return false;
    };
    let sound = |bytes: &'_ [u8], at: usize| -> Option<std::ops::Range<usize>> {
        let size = crate::data::number(bytes, at)?;
        Some(at..at.checked_add(size)?.checked_add(4)?)
    };
    was.len() == now.len()
        && was.iter().zip(&now).all(|(was, now)| {
            let (Some(was), Some(now)) = (sound(old, *was), sound(new, *now)) else {
                return false;
            };
            old.get(was).is_some_and(|own| new.get(now) == Some(own))
        })
}

fn id(key: String) -> StringId {
    StringId {
        resource: FILE.to_owned(),
        key,
    }
}
