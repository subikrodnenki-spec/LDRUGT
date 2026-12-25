//! Русские буквы для нарисованных шрифтов. Если русского шрифта в игре нет
//! вовсе, UGT дорисовывает буквы на свободное место картинки. Так в Borderlands 2
//! появляются субтитры роликов: их рисует сам движок, а не меню.

use std::cmp::Reverse;
use std::ops::Range;

use ugt_font_engine::{BUNDLED, Letter, Pen, RUSSIAN, similar};

use crate::fonts::{LETTER, is_icons};
use crate::package::{Export, Package, Reader};

/// Квадрат картинки DXT5: 4 на 4 точки, 8 байтов яркости и 8 байтов цвета.
const SIDE: usize = 4;
const SQUARE: usize = 16;
const WHITE: [u8; 8] = [0xFF, 0xFF, 0xFF, 0xFF, 0xAA, 0xAA, 0xAA, 0xAA];
/// Пустое место вокруг буквы, чтобы соседние не просвечивали.
const GAP: usize = 2;
/// Картинку выше этой старые видеокарты не покажут.
const TALLEST: usize = 2048;

/// Код буквы А.
const FIRST: usize = 0x410;

struct Font<'a> {
    export: &'a Export,
    /// Где записан список букв: его число и сами буквы.
    letters: Range<usize>,
    count: usize,
    /// Где кончились свойства и начался список кодов букв.
    codes: usize,
    /// Списка кодов нет: номер буквы и есть её код.
    is_direct: bool,
    pages: Vec<Page>,
    capital: usize,
    baseline: i32,
}

/// Картинка с буквами.
struct Page {
    width: usize,
    height: usize,
    /// Где начинаются точки.
    start: usize,
    /// Где записана высота картинки: по одной из них движок считает место букв.
    heights: Vec<usize>,
    /// Весь ресурс и запись о нём в списке.
    whole: Range<usize>,
    record: usize,
}

impl Page {
    fn row(&self, row: usize) -> Range<usize> {
        let size = self.width / SIDE * SQUARE;
        row * size..(row + 1) * size
    }

    fn pixels(&self) -> Range<usize> {
        self.start..self.start + self.width * self.height
    }

    /// Какие строки точек заняты в этом месте картинки.
    fn ink(&self, bytes: &[u8], columns: Range<usize>, rows: Range<usize>) -> Option<Range<usize>> {
        const VISIBLE: u8 = 128;
        if columns.end > self.width || rows.end > self.height {
            return None;
        }
        let pixels = &bytes[self.pixels()];
        let is_drawn = |row: &usize| {
            let squares = pixels[self.row(row / SIDE)].as_chunks::<SQUARE>().0;
            columns.clone().any(|column| {
                let points = unpack(&squares[column / SIDE]);
                points[row % SIDE * SIDE + column % SIDE] >= VISIBLE
            })
        };
        let first = rows.clone().find(is_drawn)?;
        Some(first..rows.rev().find(is_drawn)? + 1)
    }

    /// Тот же ресурс с картинкой побольше. `at`: где он будет лежать в архиве.
    fn grown(&self, bytes: &[u8], pixels: &[u8], at: usize) -> Option<Vec<u8>> {
        let height = number(pixels.len() / self.width)?;
        let size = number(pixels.len())?;
        let shift = self.start - self.whole.start;
        let mut new = bytes[self.whole.start..self.start].to_vec();
        let mut set = |place: usize, value: [u8; 4]| new[place..place + 4].copy_from_slice(&value);
        for place in &self.heights {
            set(place - self.whole.start, height);
        }
        // Перед точками: длина, она же без сжатия, и место точек в архиве.
        set(shift - 12, size);
        set(shift - 8, size);
        set(shift - 4, number(at + shift)?);
        new.extend(pixels);
        // После точек ещё раз записаны ширина и высота.
        let rest = self.pixels().end;
        new.extend(&bytes[rest..rest + 4]);
        new.extend(height);
        new.extend(&bytes[rest + 8..self.whole.end]);
        Some(new)
    }

    /// С какой строки точек и до конца картинка пуста.
    fn free_from(&self, bytes: &[u8]) -> usize {
        let pixels = &bytes[self.pixels()];
        let is_empty = |row: &usize| {
            pixels[self.row(*row)]
                .as_chunks::<SQUARE>()
                .0
                .iter()
                .all(is_empty)
        };
        let rows = self.height / SIDE;
        (rows - (0..rows).rev().take_while(is_empty).count()) * SIDE
    }
}

fn number(value: usize) -> Option<[u8; 4]> {
    Some(i32::try_from(value).ok()?.to_le_bytes())
}

/// Добавляет ресурс в конец архива и меняет его адрес в списке.
fn append(bytes: &mut Vec<u8>, record: usize, resource: Vec<u8>) -> Option<()> {
    let start = number(bytes.len())?;
    bytes[record..record + 4].copy_from_slice(&number(resource.len())?);
    bytes[record + 4..record + 8].copy_from_slice(&start);
    bytes.extend(resource);
    Some(())
}

fn page(package: &Package, export: &Export) -> Option<Page> {
    let (properties, end) = package.properties(export)?;
    let find = |name: &str| properties.iter().find(|own| own.name == name);
    let number = |at: usize| {
        Reader {
            bytes: &package.bytes,
            at,
        }
        .size()
    };
    if package.name_at(find("Format")?.start)? != "PF_DXT5" {
        return None;
    }
    let (width, height) = (number(find("SizeX")?.start)?, number(find("SizeY")?.start)?);
    let heights: Vec<_> = ["SizeY", "OriginalSizeY"]
        .iter()
        .filter_map(|name| find(name))
        .map(|own| own.start)
        .collect();
    let is_same_height = heights.iter().all(|place| number(*place) == Some(height));
    // Одна картинка без уменьшенных копий, записанная прямо здесь.
    let head = end + 16;
    let start = head + 20;
    let is_plain = is_same_height
        && number(head)? == 1
        && number(head + 4)? == 0
        && number(head + 8)? == width * height
        && number(head + 12)? == width * height
        && number(head + 16)? == start
        && width % SIDE == 0
        && height % SIDE == 0
        && start + width * height + 8 <= export.start + export.size
        && number(start + width * height)? == width
        && number(start + width * height + 4)? == height;
    is_plain.then_some(Page {
        width,
        height,
        start,
        heights,
        whole: export.start..export.start + export.size,
        record: export.record,
    })
}

fn read<'a>(package: &Package, export: &'a Export) -> Option<Font<'a>> {
    let (properties, codes) = package.properties(export)?;
    let find = |name: &str| properties.iter().find(|own| own.name == name);
    let own = find("Characters")?;
    let letters = own.start..own.start + own.size;
    let mut reader = Reader {
        bytes: &package.bytes,
        at: own.start,
    };
    let count = reader.size()?;
    if own.size != 4 + count * LETTER {
        return None;
    }
    reader.at = find("Textures")?.start;
    let mut pages = Vec::new();
    for _ in 0..reader.size()? {
        pages.push(page(package, package.export(reader.size()?)?)?);
    }
    reader.at = codes;
    let known = reader.size()?;
    let is_direct = known == 0;
    if is_direct && count > FIRST {
        return None;
    }
    let mut capital = is_direct.then_some(usize::from(b'H'));
    for _ in 0..known {
        let [a, b, c, d] = reader.int()?.to_le_bytes();
        let code = u16::from_le_bytes([a, b]);
        if (0x410..=0x44F).contains(&code) {
            return None;
        }
        if code == u16::from(b'H') {
            capital = Some(usize::from(u16::from_le_bytes([c, d])));
        }
    }
    reader.at = letters.start + 4 + capital.filter(|index| *index < count)? * LETTER;
    let (x, y) = (reader.size()?, reader.size()?);
    let (width, height) = (reader.size()?, reader.size()?);
    let page = pages.get(usize::from(*package.bytes.get(reader.at)?))?;
    reader.at += 1;
    let shift = reader.int()?;
    // Клетка буквы бывает выше её самой, поэтому меряется то, что нарисовано.
    let ink = page.ink(&package.bytes, x..x + width, y..y + height)?;
    let capital = ink.len();
    let baseline = shift + i32::try_from(ink.end - y).ok()?;
    ((6..=64).contains(&capital)).then_some(Font {
        export,
        letters,
        count,
        codes,
        is_direct,
        pages,
        capital,
        baseline,
    })
}

/// Шрифты, куда можно дорисовать буквы. Шрифты других языков не нужны: игра
/// на английском ими не пишет.
fn fonts(package: &Package) -> Vec<Font<'_>> {
    package
        .exports("Font")
        .into_iter()
        .filter(|export| !is_icons(&export.name) && !is_foreign(&export.name))
        .filter_map(|export| read(package, export))
        .collect()
}

fn is_foreign(name: &str) -> bool {
    name.rsplit_once('_').is_some_and(|(_, end)| {
        end.len() == 3 && end != "INT" && end.chars().all(|c| c.is_ascii_uppercase())
    })
}

/// Архив, в котором у шрифта `name` есть русские буквы. `None`: такого шрифта
/// здесь нет или букв в нём не разместить.
pub fn drawn(package: &Package, name: &str) -> Option<Vec<u8>> {
    let font = fonts(package)
        .into_iter()
        .find(|font| font.export.name.eq_ignore_ascii_case(name))?;
    let mut bytes = package.bytes.clone();
    if draw(package, &font, &mut bytes).is_none() {
        tracing::warn!(font = font.export.name, "русские буквы не поместились");
        return None;
    }
    Some(bytes)
}

fn draw(package: &Package, font: &Font<'_>, bytes: &mut Vec<u8>) -> Option<()> {
    let own = similar(&font.export.name);
    let (_, file) = BUNDLED.iter().find(|(name, _)| *name == own)?;
    let pen = Pen::new(file, font.capital)?;
    let mut letters: Vec<_> = RUSSIAN
        .chars()
        .map(|letter| Some((letter, pen.draw(letter)?)))
        .collect::<Option<_>>()?;
    letters.sort_by_key(|(_, letter)| Reverse(letter.height));

    let (number, page, free) = font
        .pages
        .iter()
        .enumerate()
        .map(|(number, page)| (number, page, page.free_from(bytes)))
        .max_by_key(|(_, page, free)| page.height - free)?;
    let mut height = page.height;
    let spots = loop {
        if let Some(spots) = arrange(&letters, page.width, height - free) {
            break spots;
        }
        height *= 2;
        if height > TALLEST {
            return None;
        }
    };
    let mut light = vec![0_u8; page.width * (height - free)];
    let mut places = Vec::with_capacity(letters.len());
    let mut codes = Vec::with_capacity(letters.len() * 4);
    for (index, ((code, letter), (x, y))) in letters.iter().zip(spots).enumerate() {
        for (row, line) in letter.pixels.chunks(letter.width).enumerate() {
            light[(y + row) * page.width + x..][..letter.width].copy_from_slice(line);
        }
        let mut place = Vec::with_capacity(LETTER);
        for value in [x, free + y, letter.width, letter.height] {
            place.extend(self::number(value)?);
        }
        place.push(u8::try_from(number).ok()?);
        place.extend((font.baseline - letter.above).to_le_bytes());
        places.push((*code, place));
        if !font.is_direct {
            codes.extend(u16::try_from(u32::from(*code)).ok()?.to_le_bytes());
            codes.extend(u16::try_from(font.count + index).ok()?.to_le_bytes());
        }
    }

    let places = if font.is_direct {
        by_code(font.count, places)
    } else {
        places.into_iter().flat_map(|(_, place)| place).collect()
    };
    let old = &package.bytes;
    let mut new = old[font.export.start..font.letters.start].to_vec();
    // Размер свойства записан за 8 байтов до него самого.
    let size = new.len() - 8;
    new[size..size + 4].copy_from_slice(&self::number(font.letters.len() + places.len())?);
    new.extend(self::number(font.count + places.len() / LETTER)?);
    new.extend(&old[font.letters.start + 4..font.letters.end]);
    new.extend(places);
    new.extend(&old[font.letters.end..font.codes]);
    let known = Reader {
        bytes: old,
        at: font.codes,
    }
    .size()?;
    new.extend(self::number(known + codes.len() / 4)?);
    let end = font.codes + 4 + known * 4;
    new.extend(&old[font.codes + 4..end]);
    new.extend(codes);
    new.extend(&old[end..font.export.start + font.export.size]);

    append(bytes, font.export.record, new)?;

    let mut pixels = bytes[page.pixels()].to_vec();
    pixels.resize(page.width * height, 0);
    for (row, lines) in light.chunks(page.width * SIDE).enumerate() {
        let squares = pixels[page.row(free / SIDE + row)]
            .as_chunks_mut::<SQUARE>()
            .0;
        for (column, square) in squares.iter_mut().enumerate() {
            let point =
                |index: usize| lines[index / SIDE * page.width + column * SIDE + index % SIDE];
            *square = pack(std::array::from_fn(point));
        }
    }
    if height == page.height {
        bytes[page.pixels()].copy_from_slice(&pixels);
    } else {
        let grown = page.grown(bytes, &pixels, bytes.len())?;
        append(bytes, page.record, grown)?;
    }
    Some(())
}

/// Раскладывает буквы рядами. `None`: в эту высоту они не помещаются.
fn arrange(letters: &[(char, Letter)], width: usize, height: usize) -> Option<Vec<(usize, usize)>> {
    let (mut x, mut y, mut tall) = (GAP, GAP, 0);
    let mut spots = Vec::with_capacity(letters.len());
    for (_, letter) in letters {
        if x + letter.width + GAP > width {
            (x, y, tall) = (GAP, y + tall + GAP, 0);
        }
        tall = tall.max(letter.height);
        if x + letter.width + GAP > width || y + letter.height + GAP > height {
            return None;
        }
        spots.push((x, y));
        x += letter.width + GAP;
    }
    Some(spots)
}

/// Яркость 16 точек квадрата.
fn unpack(square: &[u8; SQUARE]) -> [u8; SIDE * SIDE] {
    let [most, least, codes @ ..] = square;
    let mut bits = [0; 8];
    bits[..6].copy_from_slice(&codes[..6]);
    let bits = u64::from_le_bytes(bits);
    let (first, second) = (u32::from(*most), u32::from(*least));
    std::array::from_fn(|index| {
        let code = (bits >> (3 * index) & 7) as u32;
        match code {
            0 => *most,
            1 => *least,
            _ if most > least => (((8 - code) * first + (code - 1) * second) / 7) as u8,
            6 => 0,
            7 => 255,
            _ => (((6 - code) * first + (code - 1) * second) / 5) as u8,
        }
    })
}

/// Прозрачны ли все точки. Разные программы записывают пустоту по-разному.
fn is_empty(square: &[u8; SQUARE]) -> bool {
    unpack(square) == [0; SIDE * SIDE]
}

/// Место каждой буквы по её коду. Коды между прежними буквами и русскими пусты.
fn by_code(count: usize, places: Vec<(char, Vec<u8>)>) -> Vec<u8> {
    let last = places.iter().map(|(code, _)| *code as usize).max();
    let mut bytes = vec![0; (last.map_or(count, |last| last + 1) - count) * LETTER];
    for (code, place) in places {
        bytes[(code as usize - count) * LETTER..][..LETTER].copy_from_slice(&place);
    }
    bytes
}

/// Сжимает 16 точек: самая светлая, самая тёмная и шесть ступеней между ними.
fn pack(points: [u8; 16]) -> [u8; SQUARE] {
    let mut square = [0; SQUARE];
    square[8..].copy_from_slice(&WHITE);
    let most = points.iter().copied().max().unwrap_or_default();
    let least = points.iter().copied().min().unwrap_or_default();
    square[0] = most;
    square[1] = least;
    if most == least {
        return square;
    }
    let range = u32::from(most - least);
    let mut codes = 0_u64;
    for (index, point) in points.into_iter().enumerate() {
        let step = (u32::from(most - point) * 7 + range / 2) / range;
        let code = match step {
            0 => 0,
            7 => 1,
            step => u64::from(step) + 1,
        };
        codes |= code << (3 * index);
    }
    square[2..8].copy_from_slice(&codes.to_le_bytes()[..6]);
    square
}

/// Изменились ли только шрифты и пустые места на их картинках.
pub fn is_same_except_letters(old: &Package, new: &[u8]) -> bool {
    let Some(kept) = new.get(..old.bytes.len()) else {
        return false;
    };
    let mut kept = kept.to_vec();
    let mut count = 0;
    for font in fonts(old) {
        let record = font.export.record..font.export.record + 8;
        count += usize::from(kept[record.clone()] != old.bytes[record.clone()]);
        kept[record.clone()].copy_from_slice(&old.bytes[record]);
        for page in &font.pages {
            let record = page.record..page.record + 8;
            kept[record.clone()].copy_from_slice(&old.bytes[record]);
            let free = page.start + page.row(page.free_from(&old.bytes) / SIDE).start;
            let free = free..page.pixels().end;
            kept[free.clone()].copy_from_slice(&old.bytes[free]);
        }
    }
    count > 0
        && kept == old.bytes
        && Package::parse(new.to_vec()).is_some_and(|new| {
            let left = fonts(&new).len();
            left + count == fonts(old).len()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_square_keeps_the_light() {
        let points: [u8; 16] = std::array::from_fn(|index| (index * 17) as u8);
        let square = pack(points);
        for (light, point) in unpack(&square).into_iter().zip(points) {
            assert!(light.abs_diff(point) <= 19, "{light} {point}");
        }
        assert_eq!(pack([0; 16])[..8], [0; 8]);
        assert_eq!(pack([255; 16])[..2], [255, 255]);
    }

    #[test]
    fn empty_squares_are_recognised() {
        assert!(is_empty(&[0; SQUARE]) && is_empty(&pack([0; 16])));
        let mut square = [0xFF; SQUARE];
        square[..8].copy_from_slice(&[255, 0, 73, 146, 36, 73, 146, 36]);
        assert!(is_empty(&square));
        let mut points = [0; 16];
        points[15] = 40;
        assert!(!is_empty(&pack(points)) && !is_empty(&pack([9; 16])));
    }

    #[test]
    fn letters_are_laid_out_only_where_they_fit() {
        let letter = || Letter {
            width: 10,
            height: 12,
            above: 12,
            pixels: vec![0; 120],
        };
        let letters = [('А', letter()), ('Б', letter()), ('В', letter())];
        let rows = vec![(2, 2), (14, 2), (2, 16)];
        assert_eq!(arrange(&letters, 26, 30), Some(rows));
        assert_eq!(arrange(&letters, 26, 29), None);
        assert_eq!(arrange(&letters, 12, 200), None);
    }

    #[test]
    fn a_grown_picture_keeps_everything_around_it() {
        // Высота, три числа перед точками, точки 4 на 4, ширина, высота, остаток.
        let mut bytes = vec![7; 4];
        bytes.extend(
            [4, 16, 16, 20]
                .map(|value| number(value).expect("число"))
                .concat(),
        );
        bytes.extend([5; 16]);
        bytes.extend(
            [4, 4, 9]
                .map(|value| number(value).expect("число"))
                .concat(),
        );
        let page = Page {
            width: 4,
            height: 4,
            start: 20,
            heights: vec![4],
            whole: 0..bytes.len(),
            record: 0,
        };
        let new = page.grown(&bytes, &[6; 32], 1000).expect("картинка");
        let at =
            |place: usize| i32::from_le_bytes(new[place..place + 4].try_into().expect("4 байта"));
        assert_eq!((at(4), at(8), at(12), at(16)), (8, 32, 32, 1020));
        assert_eq!((&new[..4], &new[20..52]), (&[7; 4][..], &[6; 32][..]));
        assert_eq!((at(52), at(56), at(60), new.len()), (4, 8, 9, 64));
    }

    #[test]
    fn letters_without_a_list_of_codes_stand_by_their_codes() {
        let places = vec![('б', vec![2; LETTER]), ('А', vec![1; LETTER])];
        let bytes = by_code(256, places);
        let at = |code: usize| bytes[(code - 256) * LETTER];
        assert_eq!(bytes.len(), (0x431 + 1 - 256) * LETTER);
        assert_eq!((at(0x410), at(0x431), at(0x411)), (1, 2, 0));
    }

    #[test]
    fn fonts_of_other_languages_are_left_alone() {
        assert!(is_foreign("Font_Body_18pt_JPN"));
        assert!(!is_foreign("Font_Body_18pt"));
        assert!(!is_foreign("SmallFont"));
    }
}
