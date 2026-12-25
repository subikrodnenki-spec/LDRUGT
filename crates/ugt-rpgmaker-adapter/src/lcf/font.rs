//! Шрифт RPG Maker 2000 лежит внутри программы игры или рядом, в её библиотеке,
//! и русских букв в нём нет. UGT рисует их на месте букв с чёрточками (`À`,
//! `é`), которыми английская игра не пользуется. Код и размер файла не меняются.

use std::sync::LazyLock;

use super::encoding::letter;
use super::program::{Name, resource, u16_at, u32_at};
use super::system_font;

const HEIGHT: usize = 12;
const WIDTH: u16 = 6;
/// Нижний ряд букв, на котором стоит строка.
const BASELINE: usize = 9;

/// Шрифты всегда идут парой: в английских программах они названы, а в
/// библиотеке официального издания пронумерованы.
const FONTS: [[Name; 2]; 2] = [
    [Name::Text("FONT1"), Name::Text("FONT2")],
    [Name::Number(100), Name::Number(101)],
];

/// Русские буквы, которые выглядят как английские.
const TWINS: [(char, u8); 18] = [
    ('А', b'A'),
    ('В', b'B'),
    ('Е', b'E'),
    ('К', b'K'),
    ('М', b'M'),
    ('Н', b'H'),
    ('О', b'O'),
    ('Р', b'P'),
    ('С', b'C'),
    ('Т', b'T'),
    ('Х', b'X'),
    ('а', b'a'),
    ('е', b'e'),
    ('о', b'o'),
    ('р', b'p'),
    ('с', b'c'),
    ('у', b'y'),
    ('х', b'x'),
];

/// Рисунки букв: по байту на каждый ряд точек.
static LETTERS: LazyLock<Vec<(char, [u8; HEIGHT])>> = LazyLock::new(|| {
    let lines: Vec<_> = include_str!("letters.txt").lines().collect();
    let mut letters = Vec::new();
    for block in lines.chunks(HEIGHT + 1) {
        for (index, c) in block[0].chars().enumerate() {
            let mut rows = [0; HEIGHT];
            for (row, line) in rows.iter_mut().zip(&block[1..]) {
                let dots = line.split(' ').nth(index).unwrap_or_default();
                for (x, dot) in dots.chars().enumerate() {
                    if dot == '#' {
                        *row |= 0x80 >> x;
                    }
                }
            }
            letters.push((c, rows));
        }
    }
    letters
});

/// Программа или библиотека игры с русскими буквами. `None`, если шрифта в ней
/// нет или он устроен иначе.
pub fn with_russian(program: &[u8]) -> Option<Vec<u8>> {
    with_known_font(program).or_else(|| system_font::renamed(program))
}

/// Знаком ли UGT шрифт игры: тогда русские буквы точно будут выглядеть как надо.
pub fn is_known(program: &[u8]) -> bool {
    with_known_font(program).is_some()
}

fn with_known_font(program: &[u8]) -> Option<Vec<u8>> {
    FONTS
        .iter()
        .find_map(|names| with_own_font(program, names))
        .or_else(|| system_font::with_russian(program))
}

fn with_own_font(program: &[u8], names: &[Name]) -> Option<Vec<u8>> {
    let mut result = program.to_vec();
    for name in names {
        let font = result.get_mut(resource(program, *name)?)?;
        let start = font_start(font)?;
        draw(font.get_mut(start..)?)?;
    }
    Some(result)
}

/// Отличается ли программа от исходной только шрифтом.
pub fn is_same(original: &[u8], changed: &[u8]) -> bool {
    with_russian(original).is_some_and(|expected| expected == changed)
}

/// Начало самого шрифта в файле `.fon`.
fn font_start(file: &[u8]) -> Option<usize> {
    const FONT: u16 = 0x8008;
    let header = u32_at(file, 0x3C)?;
    if file.get(header..header + 2)? != b"NE" {
        return None;
    }
    let mut at = header + usize::from(u16_at(file, header + 36)?);
    let shift = u32::from(u16_at(file, at)?);
    at += 2;
    loop {
        match u16_at(file, at)? {
            0 => return None,
            FONT => return usize::from(u16_at(file, at + 8)?).checked_shl(shift),
            _ => at += 8 + usize::from(u16_at(file, at + 2)?) * 12,
        }
    }
}

fn draw(font: &mut [u8]) -> Option<()> {
    const VERSION_2: u16 = 0x200;
    let (first, last) = (*font.get(95)?, *font.get(96)?);
    if u16_at(font, 0)? != VERSION_2 || first > b' ' || last != 255 {
        return None;
    }
    let height = usize::from(u16_at(font, 88)?);
    let glyphs = Glyphs { first, height };
    if height == HEIGHT {
        for (c, rows) in LETTERS.iter() {
            glyphs.put(font, letter(*c)?, rows)?;
        }
        return Some(());
    }
    // Шрифт нарисовал автор игры: буквы подгоняются под его рост, а похожие на
    // английские берутся прямо из него.
    let (capital, small) = (glyphs.body(font, b'H')?, glyphs.body(font, b'x')?);
    for (c, rows) in LETTERS.iter() {
        let twin = TWINS.iter().find(|(own, _)| own == c);
        let rows = match twin {
            Some((_, twin)) => glyphs.get(font, *twin)?,
            None if c.is_uppercase() => fit(rows, 1, &capital, height)?,
            None => fit(rows, 4, &small, height)?,
        };
        glyphs.put(font, letter(*c)?, &rows)?;
    }
    Some(())
}

/// Где в шрифте лежат рисунки знаков. Рисунок шире восьми точек разбит на
/// столбцы по восемь.
struct Glyphs {
    first: u8,
    height: usize,
}

impl Glyphs {
    fn place(&self, font: &[u8], byte: u8) -> Option<(usize, u16, usize)> {
        let at = 118 + usize::from(byte.checked_sub(self.first)?) * 4;
        Some((at, u16_at(font, at)?, usize::from(u16_at(font, at + 2)?)))
    }

    /// Левые восемь точек каждого ряда: шире букв у этого движка не бывает.
    fn get(&self, font: &[u8], byte: u8) -> Option<Vec<u8>> {
        let (_, _, place) = self.place(font, byte)?;
        Some(font.get(place..place + self.height)?.to_vec())
    }

    /// Ряды, которые занимает буква.
    fn body(&self, font: &[u8], byte: u8) -> Option<std::ops::RangeInclusive<usize>> {
        let rows = self.get(font, byte)?;
        let top = rows.iter().position(|row| *row != 0)?;
        Some(top..=rows.iter().rposition(|row| *row != 0)?)
    }

    fn put(&self, font: &mut [u8], byte: u8, rows: &[u8]) -> Option<()> {
        let (at, width, place) = self.place(font, byte)?;
        if width < WIDTH {
            return None;
        }
        // На местах `Ё` и `Ч` бывают знаки двойной ширины, места там хватает.
        // Если же все знаки шире нужного, так задумал автор шрифта.
        let (_, usual, _) = self.place(font, b'H')?;
        font.get_mut(at..at + 2)?
            .copy_from_slice(&usual.min(width).to_le_bytes());
        let columns = usize::from(width).div_ceil(8);
        let picture = font.get_mut(place..place + self.height * columns)?;
        picture.fill(0);
        picture[..self.height].copy_from_slice(rows);
        Some(())
    }
}

/// Рисунок буквы, подогнанный под рост букв игры. `top`: ряд, с которого
/// начинается сама буква, выше только чёрточки и хвостики.
fn fit(
    rows: &[u8; HEIGHT],
    top: usize,
    body: &std::ops::RangeInclusive<usize>,
    height: usize,
) -> Option<Vec<u8>> {
    const SMALLEST: usize = 5;
    let size = body.end() + 1 - body.start();
    if size < SMALLEST {
        return None;
    }
    let mut middle = rows[top..=BASELINE].to_vec();
    shorten(&mut middle, size);
    let mut below: Vec<_> = rows[BASELINE + 1..].to_vec();
    shorten(&mut below, height - (body.end() + 1));

    let mut result = vec![0; height];
    let start = body.end() + 1 - middle.len();
    for (row, dots) in (start..).zip(middle.iter().chain(&below)) {
        *result.get_mut(row)? = *dots;
    }
    for (row, dots) in (0..start).rev().zip(rows[..top].iter().rev()) {
        result[row] = *dots;
    }
    Some(result)
}

/// Убирает лишние ряды: каждый раз тот, что почти повторяет соседний.
fn shorten(rows: &mut Vec<u8>, size: usize) {
    while rows.len() > size {
        let repeated = (1..rows.len()).min_by_key(|row| (rows[*row] ^ rows[row - 1]).count_ones());
        rows.remove(repeated.unwrap_or_default());
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn put(bytes: &mut Vec<u8>, at: usize, data: &[u8]) {
        if bytes.len() < at + data.len() {
            bytes.resize(at + data.len(), 0);
        }
        bytes[at..at + data.len()].copy_from_slice(data);
    }

    fn put_numbers(bytes: &mut Vec<u8>, at: usize, numbers: &[u32]) {
        for (index, number) in numbers.iter().enumerate() {
            put(bytes, at + index * 4, &number.to_le_bytes());
        }
    }

    pub fn font() -> Vec<u8> {
        let mut file = Vec::new();
        put_numbers(&mut file, 0x3C, &[64]);
        put(&mut file, 64, b"NE");
        put(&mut file, 64 + 36, &[64, 0]);
        // Один шрифт, который начинается с 160-го байта.
        put(&mut file, 128, &[4, 0, 8, 0x80, 1, 0, 0, 0, 0, 0, 10, 0]);
        put(&mut file, 160, &[0, 2]);
        put(&mut file, 160 + 88, &[12, 0]);
        put(&mut file, 160 + 95, &[32, 255]);
        for index in 0..224_u16 {
            let at = 160 + 118 + usize::from(index) * 4;
            let is_wide = index == 0xD7 - 32;
            let width = if is_wide { WIDTH * 2 } else { WIDTH };
            put(&mut file, at, &width.to_le_bytes());
            put(&mut file, at + 2, &(1024 + index * 12).to_le_bytes());
        }
        put(&mut file, 160 + 1024 + 224 * 12, &[7]);
        file
    }

    /// Пустая программа, в которой есть только шрифты.
    pub fn program() -> Vec<u8> {
        const BASE: usize = 512;
        const ADDRESS: u32 = 0x1000;
        let font = font();
        let size = u32::try_from(font.len()).expect("шрифт небольшой");
        let mut file = b"MZ".to_vec();
        put_numbers(&mut file, 0x3C, &[64]);
        put(&mut file, 64, b"PE\0\0");
        put(&mut file, 64 + 6, &[1, 0]);
        put(&mut file, 64 + 20, &[224, 0]);
        put_numbers(&mut file, 64 + 24 + 112, &[ADDRESS]);
        put_numbers(
            &mut file,
            64 + 24 + 224 + 8,
            &[0x8000, ADDRESS, 0x8000, 512],
        );
        let folder = 1 << 31;
        put(&mut file, BASE + 14, &[1, 0]);
        put_numbers(&mut file, BASE + 16, &[10, folder | 24]);
        put(&mut file, BASE + 24 + 12, &[2, 0]);
        put_numbers(
            &mut file,
            BASE + 24 + 16,
            &[folder | 200, folder | 60, folder | 220, folder | 84],
        );
        for (index, name) in ["FONT1", "FONT2"].iter().enumerate() {
            let number = u32::try_from(index).expect("шрифтов два");
            let folder = BASE + 60 + index * 24;
            put(&mut file, folder + 14, &[1, 0]);
            put_numbers(&mut file, folder + 16, &[1041, 120 + number * 16]);
            let start = 256 + number * size;
            put_numbers(&mut file, BASE + 120 + index * 16, &[ADDRESS + start, size]);
            let text: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            put(&mut file, BASE + 200 + index * 20, &[5, 0]);
            put(&mut file, BASE + 202 + index * 20, &text);
            put(&mut file, BASE + 256 + index * font.len(), &font);
        }
        file
    }

    #[test]
    fn letters_are_complete() {
        assert_eq!(LETTERS.len(), 66);
        assert!(
            LETTERS
                .iter()
                .all(|(_, rows)| rows.iter().any(|row| *row != 0))
        );
    }

    #[test]
    fn only_letters_of_the_font_change() {
        let original = program();
        let changed = with_russian(&original).expect("шрифт найден");
        assert_eq!(changed.len(), original.len());
        let places = original
            .iter()
            .zip(&changed)
            .filter(|(a, b)| a != b)
            .count();
        assert!((66 * 2..=66 * 2 * HEIGHT).contains(&places), "{places}");
        assert!(is_same(&original, &changed));
        let mut spoiled = changed;
        spoiled[70] ^= 1;
        assert!(!is_same(&original, &spoiled));
    }

    #[test]
    fn program_without_a_font_is_refused() {
        assert!(with_russian(b"MZ").is_none());
        let mut other = program();
        other[512 + 202] = b'X';
        assert!(with_russian(&other).is_none());
    }

    /// Шрифт, который нарисовал автор игры: буквы ниже обычных, а знаки шире.
    fn custom() -> Vec<u8> {
        const ROWS: usize = 10;
        let mut font = vec![0; 1200];
        put(&mut font, 0, &[0, 2]);
        put(&mut font, 88, &[10, 0]);
        put(&mut font, 95, &[31, 255]);
        for index in 0..225_u16 {
            let at = 118 + usize::from(index) * 4;
            let place = 1200 + index * 20;
            put(&mut font, at, &15_u16.to_le_bytes());
            put(&mut font, at + 2, &place.to_le_bytes());
            put(&mut font, usize::from(place), &[0; ROWS * 2]);
        }
        let place = |byte: u8| 1200 + usize::from(byte - 31) * 20;
        put(&mut font, place(b'H'), &[0, 1, 1, 1, 1, 1, 1, 1, 1, 0]);
        put(&mut font, place(b'x'), &[0, 0, 0, 0, 2, 2, 2, 2, 2, 0]);
        font
    }

    #[test]
    fn letters_take_the_height_of_the_font_of_the_author() {
        let mut font = custom();
        draw(&mut font).expect("шрифт подходит");
        let rows = |c| {
            let place = 1200 + usize::from(letter(c).expect("буква русская") - 31) * 20;
            font[place..place + 10].to_vec()
        };
        // Похожая буква взята из самого шрифта, остальные того же роста.
        assert_eq!(rows('Н'), [0, 1, 1, 1, 1, 1, 1, 1, 1, 0]);
        let height = |c| {
            let rows = rows(c);
            let top = rows.iter().position(|row| *row != 0);
            (top, rows.iter().rposition(|row| *row != 0))
        };
        assert_eq!(height('Б'), (Some(1), Some(8)));
        assert_eq!(height('и'), (Some(4), Some(8)));
        assert_eq!(height('щ').1, Some(9));
        for (c, _) in LETTERS
            .iter()
            .filter(|(c, _)| !"АВЕКМНОРСТХаеорсух".contains(*c))
        {
            assert!(rows(*c).iter().any(|row| *row != 0), "{c}");
        }

        let mut unreadable = custom();
        unreadable[1200 + usize::from(b'H' - 31) * 20..][..10].fill(0);
        assert!(draw(&mut unreadable).is_none());
    }
}
