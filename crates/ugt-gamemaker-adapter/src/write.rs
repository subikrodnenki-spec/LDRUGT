//! Сборка нового `data.win`. Прежние места внутри файла не двигаются: новые
//! строки и буквы дописываются за последней строкой, а раздел с картинками и
//! раздел со звуком сдвигаются целиком. Всё, что указывает внутрь них, лежит в
//! них же самих.

use crate::data::{Section, find, number, put};
use crate::fonts::{Item, NewFonts, Pages};
use crate::page::encode;

/// Картинки и звук движок ждёт на местах, кратных этому числу.
const STEP: usize = 128;

/// Можно ли дописать что-то за строками: дальше должны идти только разделы,
/// которые UGT умеет сдвигать.
pub fn is_movable(sections: &[Section]) -> bool {
    let names: Vec<_> = sections.iter().map(|section| &section.name).collect();
    names
        .iter()
        .position(|name| *name == b"STRG")
        .is_some_and(|at| {
            names[at + 1..]
                .iter()
                .all(|name| matches!(*name, b"TXTR" | b"AUDO"))
        })
}

struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn align(&mut self, step: usize) {
        self.bytes
            .resize(self.bytes.len().next_multiple_of(step), 0);
    }

    /// Дополняет раздел нулями так, чтобы следующий встал относительно шага
    /// там же, где стоял после прежнего.
    fn finish(&mut self, old_end: usize) {
        while self.bytes.len() % STEP != old_end % STEP {
            self.bytes.push(0);
        }
    }

    /// Дописывает байты и возвращает их место.
    fn add(&mut self, bytes: &[u8]) -> usize {
        self.align(4);
        let at = self.bytes.len();
        self.bytes.extend_from_slice(bytes);
        at
    }

    fn put(&mut self, at: usize, value: usize) -> Option<()> {
        put(&mut self.bytes, at, value)
    }
}

/// Новый файл. `strings`: номера строк и их новый текст.
pub fn write(
    old: &[u8],
    sections: &[Section],
    strings: &[(usize, String)],
    fonts: &NewFonts,
    pages: Option<&Pages>,
) -> Option<Vec<u8>> {
    let own = find(sections, *b"STRG")?;
    if !is_movable(sections) {
        return None;
    }
    let mut new = Writer {
        bytes: Vec::with_capacity(old.len() + (8 << 20)),
    };
    new.bytes.extend_from_slice(&old[..own.end()]);
    for (index, text) in strings {
        let mut bytes = u32::try_from(text.len()).ok()?.to_le_bytes().to_vec();
        bytes.extend(text.as_bytes());
        bytes.push(0);
        let at = new.add(&bytes);
        new.put(own.start + 4 + index * 4, at)?;
    }
    add_fonts(&mut new, sections, fonts)?;
    new.finish(own.end());
    let size = new.bytes.len() - own.start;
    new.put(own.start - 4, size)?;

    for section in sections
        .iter()
        .skip_while(|section| section.start <= own.start)
    {
        if section.name == *b"TXTR" && !fonts.pages.is_empty() {
            add_pages(&mut new, old, *section, fonts, pages?)?;
        } else {
            move_section(&mut new, old, *section)?;
        }
    }
    let size = new.bytes.len() - 8;
    // Движок считает места числами со знаком.
    i32::try_from(size).ok()?;
    new.put(4, size)?;
    Some(new.bytes)
}

fn add_fonts(new: &mut Writer, sections: &[Section], fonts: &NewFonts) -> Option<()> {
    let list = find(sections, *b"FONT")?.start + 4;
    for font in &fonts.fonts {
        let mut places = Vec::with_capacity(font.items.len());
        for item in &font.items {
            places.push(match item {
                Item::Old(at) => *at,
                Item::New(bytes) => new.add(bytes),
            });
        }
        let mut bytes = font.header.clone();
        bytes.extend(u32::try_from(places.len()).ok()?.to_le_bytes());
        for place in places {
            bytes.extend(u32::try_from(place).ok()?.to_le_bytes());
        }
        let at = new.add(&bytes);
        new.put(list + font.index * 4, at)?;
    }
    for (at, bytes) in &fonts.places {
        new.bytes
            .get_mut(*at..at + bytes.len())?
            .copy_from_slice(bytes);
    }
    Some(())
}

/// Начинает раздел и возвращает место его содержимого.
fn start(new: &mut Writer, name: [u8; 4]) -> usize {
    new.bytes.extend(name);
    new.bytes.extend([0; 4]);
    new.bytes.len()
}

/// Сдвигает раздел: список мест в начале, у картинок ещё и места в записях.
fn move_section(new: &mut Writer, old: &[u8], section: Section) -> Option<()> {
    let content = old.get(section.start..section.end())?;
    let at = start(new, section.name);
    new.bytes.extend_from_slice(content);
    let shift = at - section.start;
    let count = number(content, 0)?;
    let record = if section.name == *b"TXTR" && count > 0 {
        let first = number(content, 4)?;
        Some(match number(content, 8) {
            Some(second) if count > 1 => second.checked_sub(first)?,
            _ => record_of_single(content, first.checked_sub(section.start)?, section)?,
        })
    } else {
        None
    };
    for index in 0..count {
        let place = at + 4 + index * 4;
        let entry = number(&new.bytes, place)?;
        new.put(place, entry + shift)?;
        if let Some(record) = record {
            let blob = entry + shift + record - 4;
            let value = number(&new.bytes, blob)?;
            // Ноль: картинка лежит в отдельном файле.
            if value != 0 {
                new.put(blob, value + shift)?;
            }
        }
    }
    new.put(at - 4, section.size)
}

/// Размер записи, если картинка одна и сравнить не с чем.
fn record_of_single(content: &[u8], entry: usize, section: Section) -> Option<usize> {
    [8, 12, 16, 28].into_iter().find(|record| {
        number(content, entry + record - 4).is_some_and(|blob| {
            blob.checked_sub(section.start)
                .and_then(|at| content.get(at..at + 4))
                .is_some_and(|start| matches!(start, b"\x89PNG" | b"fioq" | b"2zoq"))
        })
    })
}

/// Раздел с картинками, к которым добавились новые.
fn add_pages(
    new: &mut Writer,
    old: &[u8],
    section: Section,
    fonts: &NewFonts,
    pages: &Pages,
) -> Option<()> {
    let pictures = fonts
        .pages
        .iter()
        .map(|(page, kind)| encode(page, *kind))
        .collect::<Option<Vec<_>>>()?;
    let at = start(new, section.name);
    let count = pages.entries.len() + pictures.len();
    new.bytes.extend(u32::try_from(count).ok()?.to_le_bytes());
    let entries = at + 4 + count * 4;
    for index in 0..count {
        let place = u32::try_from(entries + index * pages.record).ok()?;
        new.bytes.extend(place.to_le_bytes());
    }
    for entry in &pages.entries {
        new.bytes
            .extend_from_slice(old.get(*entry..entry + pages.record)?);
    }
    let sample = old.get(pages.entries[0]..pages.entries[0] + pages.record)?;
    for ((page, _), picture) in fonts.pages.iter().zip(&pictures) {
        let mut entry = sample.to_vec();
        if pages.record >= 16 {
            put(&mut entry, 8, picture.len())?;
        }
        if pages.record == 28 {
            put(&mut entry, 12, page.width)?;
            put(&mut entry, 16, page.height)?;
        }
        new.bytes.extend(entry);
    }

    new.align(STEP);
    // Прежние картинки остаются друг относительно друга на своих местах.
    let first = pages.blobs[0];
    let blobs = new.bytes.len() + first % STEP;
    new.bytes.resize(blobs, 0);
    new.bytes.extend_from_slice(old.get(first..section.end())?);
    for (index, blob) in pages.blobs.iter().enumerate() {
        new.put(
            entries + (index + 1) * pages.record - 4,
            blob - first + blobs,
        )?;
    }
    for (index, picture) in (pages.entries.len()..).zip(&pictures) {
        new.align(STEP);
        let place = new.bytes.len();
        new.bytes.extend(picture);
        new.put(entries + (index + 1) * pages.record - 4, place)?;
    }
    new.finish(section.end());
    let size = new.bytes.len() - at;
    new.put(at - 4, size)
}
