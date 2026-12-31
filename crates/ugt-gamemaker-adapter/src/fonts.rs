//! Шрифты GameMaker. Буквы в них уже нарисованы на странице с картинками, а
//! рядом записано, где какая. UGT рисует недостающие русские буквы на новой
//! странице и дописывает их в список.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use ugt_core::{GameFiles, InspectError};
use ugt_font_engine::{BUNDLED, Pen, RUSSIAN, similar};

use crate::data::{FILE, Part, Section, find, number, short};
use crate::letters::{Shape, Sizes, THICKEST, TWINS, shape, with_dots};
use crate::page::{Kind, Page, decode};

/// Буква: место на странице, ширина вместе с промежутком и сдвиг.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Glyph {
    /// Где она записана в файле.
    at: usize,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    step: u16,
    shift: u16,
}

struct Font {
    /// Номер в списке шрифтов.
    index: usize,
    at: usize,
    family: usize,
    /// Место списка букв от начала записи.
    list: usize,
    glyphs: Vec<(char, Glyph)>,
    /// Сколько байт занимает буква без особых промежутков.
    record: usize,
    /// Где записано, на какой странице шрифт.
    place: usize,
}

/// Запись о картинке: место на странице, размеры и номер страницы.
const PLACE: usize = 22;

/// Буква в новом списке.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// Прежняя, по месту в файле.
    Old(usize),
    New(Vec<u8>),
}

pub struct NewFont {
    pub index: usize,
    /// Всё, что идёт перед списком букв.
    pub header: Vec<u8>,
    pub items: Vec<Item>,
}

/// Всё, что нужно дописать в файл, чтобы в шрифтах появились русские буквы.
#[derive(Default)]
pub struct NewFonts {
    pub fonts: Vec<NewFont>,
    /// Новые записи о картинках на место прежних.
    pub places: Vec<(usize, Vec<u8>)>,
    pub pages: Vec<(Page, Kind)>,
}

/// Что со шрифтами игры.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Русские буквы уже есть во всех нужных.
    Ready,
    /// Буквы можно дорисовать.
    Extendable,
    /// Шрифт устроен так, что дорисовать их нельзя.
    Unknown,
}

pub fn state(files: &dyn GameFiles, sections: &[Section]) -> Result<State, InspectError> {
    let Some(part) = find(sections, *b"FONT") else {
        return Ok(State::Unknown);
    };
    let part = Part::read(files, part)?;
    let Some(fonts) = read(&part) else {
        return Ok(State::Unknown);
    };
    let wanting = fonts.iter().filter(|font| needs_letters(font)).count();
    if wanting == 0 {
        return Ok(State::Ready);
    }
    let pages = Pages::read(files, sections)?;
    let is_ready = pages.is_some() && wanting > 0;
    Ok(if is_ready {
        State::Extendable
    } else {
        State::Unknown
    })
}

/// Есть английские буквы и нет русских. Шрифты только с цифрами или с
/// иероглифами английский текст не показывают.
fn needs_letters(font: &Font) -> bool {
    let has = |letter: char| {
        font.glyphs
            .binary_search_by_key(&letter, |(own, _)| *own)
            .is_ok()
    };
    "HEX".chars().all(has) && !has('あ') && !RUSSIAN.chars().all(has)
}

fn read(part: &Part) -> Option<Vec<Font>> {
    part.list()?
        .into_iter()
        .enumerate()
        .map(|(index, at)| font(part, index, at))
        .collect()
}

fn font(part: &Part, index: usize, at: usize) -> Option<Font> {
    // В разных версиях перед буквами разное число настроек. Список узнаётся по
    // тому, что первая буква стоит сразу за ним.
    let (list, places) = (40..=80).step_by(4).find_map(|list| {
        let count = part
            .number(at + list)
            .filter(|count| (1..=70_000).contains(count))?;
        let places = (0..count)
            .map(|index| part.number(at + list + 4 + index * 4))
            .collect::<Option<Vec<_>>>()?;
        (places[0] == at + list + 4 + count * 4).then_some((list, places))
    })?;
    // Четвёртая настройка из добавленных включает особый вид букв, у которых
    // вместо рисунка записано расстояние до края.
    if list >= 56 && part.number(at + 52)? != 0 {
        return None;
    }
    let mut glyphs = Vec::with_capacity(places.len());
    for place in &places {
        let from = place.checked_sub(part.start)?;
        let value = |index: usize| short(&part.bytes, from + index * 2);
        let letter = char::from_u32(u32::from(value(0)?)).unwrap_or('\u{fffd}');
        glyphs.push((
            letter,
            Glyph {
                at: *place,
                x: usize::from(value(1)?),
                y: usize::from(value(2)?),
                width: usize::from(value(3)?),
                height: usize::from(value(4)?),
                step: value(5)?,
                shift: value(6)?,
            },
        ));
    }
    let record = places
        .windows(2)
        .filter_map(|pair| pair[1].checked_sub(pair[0]))
        .min();
    let record = record.unwrap_or(16);
    let is_sorted = glyphs.windows(2).all(|pair| pair[0].0 <= pair[1].0);
    (is_sorted && (16..=20).contains(&record)).then_some(Font {
        index,
        at,
        family: part.number(at + 4)?,
        list,
        glyphs,
        record,
        place: part.number(at + 28)?,
    })
}

/// Страницы с картинками.
pub struct Pages {
    /// Где лежит запись о каждой странице.
    pub entries: Vec<usize>,
    /// Сколько байт занимает запись: место самой картинки в ней последнее.
    pub record: usize,
    pub blobs: Vec<usize>,
    pub end: usize,
}

impl Pages {
    /// `None`: страницы записаны незнакомо или лежат отдельными файлами.
    pub fn read(files: &dyn GameFiles, sections: &[Section]) -> Result<Option<Self>, InspectError> {
        let Some(section) = find(sections, *b"TXTR") else {
            return Ok(None);
        };
        let part = |start: usize, size: usize| {
            files
                .read_part(FILE, start as u64, size)
                .map(|bytes| Part { start, bytes })
        };
        let count = part(section.start, 4)?.number(section.start).unwrap_or(0);
        if count == 0 || count > 4096 {
            return Ok(None);
        }
        let table = part(section.start, 4 + count * 4)?;
        let Some(entries) = table.list() else {
            return Ok(None);
        };
        let records = match entries.get(1) {
            Some(second) => vec![second.saturating_sub(entries[0])],
            None => vec![8, 12, 16, 28],
        };
        for record in records {
            if !matches!(record, 8 | 12 | 16 | 28) {
                continue;
            }
            let table = part(entries[0], count * record)?;
            let blobs: Option<Vec<_>> = entries
                .iter()
                .map(|at| table.number(at + record - 4))
                .collect();
            let Some(blobs) = blobs else { continue };
            let is_inside = blobs.windows(2).all(|pair| pair[0] < pair[1])
                && blobs[0] >= entries[0] + count * record
                && blobs[count - 1] < section.end();
            if is_inside && is_picture(&files.read_part(FILE, blobs[0] as u64, 4)?) {
                return Ok(Some(Self {
                    entries,
                    record,
                    blobs,
                    end: section.end(),
                }));
            }
        }
        Ok(None)
    }

    pub fn blob(&self, index: usize) -> Option<(usize, usize)> {
        let start = *self.blobs.get(index)?;
        let end = self.blobs.get(index + 1).copied().unwrap_or(self.end);
        Some((start, end - start))
    }
}

fn is_picture(start: &[u8]) -> bool {
    matches!(start, b"\x89PNG" | b"fioq" | b"2zoq")
}

/// Рисунок шрифта вместе с новыми буквами.
struct Block {
    font: Font,
    place: Vec<u16>,
    page: Page,
    items: Vec<(char, Item)>,
    kind: Kind,
}

/// Дорисовывает русские буквы. `None`: хотя бы один шрифт для этого не годится.
pub fn extend(
    files: &dyn GameFiles,
    sections: &[Section],
) -> Result<Option<NewFonts>, InspectError> {
    let (Some(fonts), Some(pictures), Some(strings), Some(pages)) = (
        find(sections, *b"FONT"),
        find(sections, *b"TPAG"),
        find(sections, *b"STRG"),
        Pages::read(files, sections)?,
    ) else {
        return Ok(None);
    };
    let part = Part::read(files, fonts)?;
    let pictures = Part::read(files, pictures)?;
    let strings = Part::read(files, strings)?;
    let Some(fonts) = read(&part) else {
        return Ok(None);
    };
    let mut known = HashMap::new();
    let mut blocks = Vec::new();
    for font in fonts.into_iter().filter(needs_letters) {
        let place: Option<Vec<u16>> = font.place.checked_sub(pictures.start).and_then(|at| {
            (0..PLACE / 2)
                .map(|index| short(&pictures.bytes, at + index * 2))
                .collect()
        });
        let Some(place) = place else { return Ok(None) };
        let index = usize::from(place[10]);
        if let Entry::Vacant(place) = known.entry(index) {
            let Some((start, size)) = pages.blob(index) else {
                return Ok(None);
            };
            let Some(page) = decode(&files.read_part(FILE, start as u64, size)?) else {
                return Ok(None);
            };
            place.insert(page);
        }
        let (page, kind) = &known[&index];
        let family = strings.text(font.family).unwrap_or_default();
        let Some(block) = block(font, place, page, *kind, family) else {
            return Ok(None);
        };
        blocks.push(block);
    }
    Ok(assemble(&part, blocks, pages.entries.len()))
}

fn block(font: Font, place: Vec<u16>, page: &Page, kind: Kind, family: &str) -> Option<Block> {
    let size = |index: usize| usize::from(place[index]);
    // Картинка уменьшена или обрезана: места букв с ней не сойдутся.
    if (size(2), size(3)) != (size(6), size(7)) || size(4) + size(5) != 0 {
        return None;
    }
    let (left, top, width, height) = (size(0), size(1), size(2), size(3));
    if left + width > page.width || top + height > page.height {
        return None;
    }
    let old = Picture {
        page,
        left,
        top,
        font: &font,
    };
    let letters = old.letters(family)?;

    // Новые буквы встают рядами под прежними.
    let broadest = letters.iter().map(|letter| letter.width).max().unwrap_or(0);
    let room = width.max((broadest + GAP) * 8).max(64);
    let (mut x, mut y, mut line) = (0, height + GAP, 0);
    let mut spots = Vec::new();
    for letter in &letters {
        if x + letter.width > room {
            x = 0;
            y += line + GAP;
            line = 0;
        }
        spots.push((x, y));
        x += letter.width + GAP;
        line = line.max(letter.height);
    }
    let mut drawn = Page::new(room, y + line, [255, 255, 255, 0]);
    for row in 0..height {
        for column in 0..width {
            drawn.set(column, row, page.at(left + column, top + row));
        }
    }
    let mut items: Vec<_> = font
        .glyphs
        .iter()
        .filter(|(letter, _)| !RUSSIAN.contains(*letter))
        .map(|(letter, glyph)| (*letter, Item::Old(glyph.at)))
        .collect();
    for (letter, (x, y)) in letters.iter().zip(spots) {
        for row in 0..letter.height {
            for column in 0..letter.width {
                let pixel = letter.pixels[row * letter.width + column];
                drawn.set(x + column, y + row, pixel);
            }
        }
        let numbers = [
            u16::try_from(u32::from(letter.letter)).ok()?,
            u16::try_from(x).ok()?,
            u16::try_from(y).ok()?,
            u16::try_from(letter.width).ok()?,
            u16::try_from(letter.height).ok()?,
            letter.step,
            letter.shift,
        ];
        let mut bytes: Vec<u8> = numbers.into_iter().flat_map(u16::to_le_bytes).collect();
        // Особых промежутков с соседями у новых букв нет.
        bytes.resize(font.record, 0);
        items.push((letter.letter, Item::New(bytes)));
    }
    items.sort_by_key(|(letter, _)| *letter);
    Some(Block {
        font,
        place,
        page: drawn,
        items,
        kind,
    })
}

const GAP: usize = 2;

/// Готовая новая буква.
struct Drawn {
    letter: char,
    width: usize,
    height: usize,
    step: u16,
    shift: u16,
    pixels: Vec<[u8; 4]>,
}

/// Шрифт на странице игры.
struct Picture<'a> {
    page: &'a Page,
    left: usize,
    top: usize,
    font: &'a Font,
}

impl Picture<'_> {
    fn glyph(&self, letter: char) -> Option<Glyph> {
        let glyphs = &self.font.glyphs;
        let index = glyphs.binary_search_by_key(&letter, |(own, _)| *own).ok()?;
        Some(glyphs[index].1)
    }

    fn pixel(&self, glyph: Glyph, x: usize, y: usize) -> [u8; 4] {
        self.page
            .at(self.left + glyph.x + x, self.top + glyph.y + y)
    }

    fn dots(&self, glyph: Glyph) -> Vec<Vec<bool>> {
        (0..glyph.height)
            .map(|y| {
                (0..glyph.width)
                    .map(|x| self.pixel(glyph, x, y)[3] > 127)
                    .collect()
            })
            .collect()
    }

    /// Во сколько раз увеличены точки. `None`: края букв сглажены.
    fn scale(&self) -> Option<usize> {
        let glyphs: Vec<_> = "HEOSXaenx"
            .chars()
            .filter_map(|letter| self.glyph(letter))
            .collect();
        let is_sharp = glyphs.iter().all(|glyph| {
            (0..glyph.height * glyph.width).all(|index| {
                matches!(
                    self.pixel(*glyph, index % glyph.width, index / glyph.width)[3],
                    0 | 255
                )
            })
        });
        if !is_sharp {
            return None;
        }
        (1..=8).rev().find(|scale| {
            glyphs.iter().all(|glyph| {
                let dots = self.dots(*glyph);
                glyph.width % scale == 0
                    && dots.iter().enumerate().all(|(y, row)| {
                        row.iter()
                            .enumerate()
                            .all(|(x, dot)| *dot == dots[y / scale * scale][x / scale * scale])
                    })
            })
        })
    }

    fn letters(&self, family: &str) -> Option<Vec<Drawn>> {
        let capital = self.glyph('H')?;
        let dots = self.dots(capital);
        let first = dots.iter().position(|row| row.contains(&true))?;
        let last = dots.iter().rposition(|row| row.contains(&true))?;
        let stem = dots[first]
            .iter()
            .skip_while(|dot| !**dot)
            .take_while(|dot| **dot)
            .count();
        let color = (0..capital.width)
            .map(|x| self.pixel(capital, x, first))
            .find(|pixel| pixel[3] > 127)?;
        let look = Look {
            capital: last + 1 - first,
            room: last + 1,
            stem,
            color: [color[0], color[1], color[2]],
        };
        match self.scale() {
            Some(scale) if look.stem <= THICKEST * scale && look.capital <= 14 * scale => {
                self.sharp(&look, scale, capital)
            }
            Some(_) => self.smooth(&look, family, true),
            None => self.smooth(&look, family, false),
        }
    }

    /// Буквы из крупных точек.
    fn sharp(&self, look: &Look, scale: usize, capital: Glyph) -> Option<Vec<Drawn>> {
        let height = |letter: char| {
            let dots = self.dots(self.glyph(letter)?);
            let first = dots.iter().position(|row| row.contains(&true))?;
            Some(dots.iter().rposition(|row| row.contains(&true))? + 1 - first)
        };
        let small = height('x').map(|height| height / scale);
        let widest = self.glyph('M').map_or(0, |glyph| glyph.width);
        let mut sizes = Sizes {
            capital: look.capital / scale,
            small: small.unwrap_or(0),
            room: look.room / scale,
            width: capital.width / scale,
            widest: widest / scale,
            stem: (look.stem / scale).max(1),
        };
        // Строчные буквы нарисованы как заглавные, или их нет совсем.
        let has_small = sizes.small > 0 && sizes.small < sizes.capital;
        if !has_small {
            sizes.small = sizes.capital;
        }
        let mut letters = Vec::new();
        for letter in RUSSIAN.chars() {
            let pattern = if has_small {
                letter
            } else {
                letter.to_uppercase().next()?
            };
            let base = match pattern {
                'Ё' => 'Е',
                'ё' => 'е',
                other => other,
            };
            let twin = TWINS.iter().find(|(own, _)| *own == base);
            let (own, step, shift) = if let Some((_, twin)) = twin {
                let glyph = self.glyph(*twin)?;
                (
                    self.shape(glyph, scale, sizes.room),
                    glyph.step,
                    glyph.shift,
                )
            } else {
                let shape = shape(pattern, &sizes)?;
                let width = shape.rows.first().map_or(0, Vec::len) * scale;
                let space = usize::from(capital.step).saturating_sub(capital.width);
                (shape, u16::try_from(width + space).ok()?, capital.shift)
            };
            let own = if base == pattern {
                own
            } else {
                with_dots(own, &sizes)
            };
            letters.push(look.sharp(letter, &own, scale, step, shift));
        }
        Some(letters)
    }

    /// Рисунок буквы игры в её точках, без пустых рядов сверху.
    fn shape(&self, glyph: Glyph, scale: usize, room: usize) -> Shape {
        let mut rows: Vec<Vec<bool>> = self
            .dots(glyph)
            .into_iter()
            .step_by(scale)
            .map(|row| row.into_iter().step_by(scale).collect())
            .collect();
        let empty = rows.iter().take_while(|row| !row.contains(&true)).count();
        let empty = empty.min(room);
        rows.drain(..empty.min(rows.len()));
        Shape {
            rows,
            above: room - empty,
        }
    }

    /// Обычные буквы: берутся из похожего свободного шрифта.
    fn smooth(&self, look: &Look, family: &str, is_sharp: bool) -> Option<Vec<Drawn>> {
        let name = match similar(family) {
            "PTSans.ttf" if look.stem * 5 > look.capital => "PTSans-Bold.ttf",
            // Крупные точки здесь уже не к месту: такой шрифт рисуется контуром.
            "PressStart2P.ttf" if !is_sharp => "PTSans-Bold.ttf",
            name => name,
        };
        let (_, bytes) = BUNDLED.iter().find(|(file, _)| *file == name)?;
        let pen = Pen::new(bytes, look.capital)?;
        RUSSIAN
            .chars()
            .map(|letter| look.smooth(letter, &pen.draw(letter)?, is_sharp))
            .collect()
    }
}

/// Как выглядят буквы игры. Всё в точках экрана.
struct Look {
    capital: usize,
    /// Место от верха строки до низа букв.
    room: usize,
    stem: usize,
    color: [u8; 3],
}

impl Look {
    const fn pixel(&self, light: u8) -> [u8; 4] {
        let [red, green, blue] = self.color;
        [red, green, blue, light]
    }

    fn sharp(&self, letter: char, shape: &Shape, scale: usize, step: u16, shift: u16) -> Drawn {
        let width = shape.rows.first().map_or(0, Vec::len) * scale;
        let empty = self.room - (shape.above * scale).min(self.room);
        let height = empty + shape.rows.len() * scale;
        let mut pixels = vec![self.pixel(0); width * height];
        for (index, pixel) in pixels.iter_mut().enumerate().skip(empty * width) {
            let (x, y) = (index % width, index / width - empty);
            if shape.rows[y / scale][x / scale] {
                *pixel = self.pixel(255);
            }
        }
        Drawn {
            letter,
            width,
            height,
            step,
            shift,
            pixels,
        }
    }

    fn smooth(&self, letter: char, own: &ugt_font_engine::Letter, is_sharp: bool) -> Option<Drawn> {
        let above = usize::try_from(own.above).ok()?;
        // Чёрточка выше строки обрезается: места над строкой у шрифта нет.
        let (empty, cut) = (
            self.room.saturating_sub(above),
            above.saturating_sub(self.room),
        );
        let height = empty + own.height.checked_sub(cut)?;
        let mut pixels = vec![self.pixel(0); own.width * height];
        for (pixel, light) in pixels[empty * own.width..]
            .iter_mut()
            .zip(&own.pixels[cut * own.width..])
        {
            *pixel = self.pixel(match (is_sharp, *light) {
                (false, light) => light,
                (true, 0..=127) => 0,
                (true, _) => 255,
            });
        }
        Some(Drawn {
            letter,
            width: own.width,
            height,
            step: u16::try_from(own.width).ok()?,
            shift: 0,
            pixels,
        })
    }
}

/// Самая большая страница, которую понимает любая видеокарта.
const LARGEST: usize = 4096;

/// Раскладывает шрифты по новым страницам.
fn assemble(part: &Part, blocks: Vec<Block>, first: usize) -> Option<NewFonts> {
    let mut new = NewFonts::default();
    if blocks.is_empty() {
        return Some(new);
    }
    let kind = blocks[0].kind;
    let sizes: Vec<_> = blocks
        .iter()
        .map(|block| (block.page.width, block.page.height))
        .collect();
    let (spots, pages) = spread(&sizes)?;
    for (width, height) in pages {
        new.pages
            .push((Page::new(width, height, [255, 255, 255, 0]), kind));
    }
    for (block, (index, left, top)) in blocks.into_iter().zip(spots) {
        let (page, _) = &mut new.pages[index];
        for y in 0..block.page.height {
            for x in 0..block.page.width {
                page.set(left + x, top + y, block.page.at(x, y));
            }
        }
        let mut place = block.place;
        for (at, value) in [
            (0, left),
            (1, top),
            (2, block.page.width),
            (3, block.page.height),
            (6, block.page.width),
            (7, block.page.height),
            (8, block.page.width),
            (9, block.page.height),
            (10, first + index),
        ] {
            place[at] = u16::try_from(value).ok()?;
        }
        // Два шрифта на одной записи: второй затёр бы первый.
        if new.places.iter().any(|(at, _)| *at == block.font.place) {
            return None;
        }
        new.places.push((
            block.font.place,
            place.into_iter().flat_map(u16::to_le_bytes).collect(),
        ));

        let from = block.font.at - part.start;
        let mut header = part.bytes.get(from..from + block.font.list)?.to_vec();
        let last = number(&header, 24)?.max(block.items.last()?.0 as usize);
        crate::data::put(&mut header, 24, last)?;
        new.fonts.push(NewFont {
            index: block.font.index,
            header,
            items: block.items.into_iter().map(|(_, item)| item).collect(),
        });
    }
    Some(new)
}

/// Номер страницы и место каждого прямоугольника, а потом размеры страниц.
type Spread = (Vec<(usize, usize, usize)>, Vec<(usize, usize)>);

fn spread(sizes: &[(usize, usize)]) -> Option<Spread> {
    let widest = sizes.iter().map(|(width, _)| *width).max()?;
    let highest = sizes.iter().map(|(_, height)| *height).max()?;
    if widest.max(highest) > LARGEST {
        return None;
    }
    // Самая маленькая страница, на которую помещается всё; если такой нет,
    // несколько самых больших.
    let mut side = widest.max(highest).next_power_of_two().max(256);
    loop {
        let (mut spots, mut heights) = (Vec::new(), vec![0]);
        let (mut x, mut y, mut line) = (0, 0, 0);
        for (width, height) in sizes {
            if x + width > side {
                (x, y, line) = (0, y + line + GAP, 0);
            }
            if y + height > side {
                (x, y, line) = (0, 0, 0);
                heights.push(0);
            }
            let page = heights.len() - 1;
            spots.push((page, x, y));
            x += width + GAP;
            line = line.max(*height);
            heights[page] = heights[page].max(y + height);
        }
        if heights.len() == 1 || side == LARGEST {
            let pages = heights
                .into_iter()
                .map(|height: usize| (side, height.next_power_of_two()))
                .collect();
            return Some((spots, pages));
        }
        side *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_are_spread_over_pages() {
        let (spots, pages) = spread(&[(100, 50), (200, 60), (100, 20)]).expect("помещается");
        assert_eq!(spots, [(0, 0, 0), (0, 0, 52), (0, 0, 114)]);
        assert_eq!(pages, [(256, 256)]);
        let (spots, pages) = spread(&[(4000, 3000), (4000, 3000)]).expect("помещается");
        assert_eq!(spots, [(0, 0, 0), (1, 0, 0)]);
        assert_eq!(pages, [(4096, 4096), (4096, 4096)]);
        assert!(spread(&[(5000, 10)]).is_none());
    }
}
