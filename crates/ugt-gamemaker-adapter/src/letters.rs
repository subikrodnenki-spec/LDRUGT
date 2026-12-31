//! Русские буквы для шрифтов из крупных точек. Рисунки свои, а рост и ширина
//! подгоняются под буквы игры: одни ряды повторяются, другие убираются.

use std::sync::LazyLock;

/// Русские буквы, которые выглядят как английские: их рисунок берётся прямо из
/// шрифта игры.
pub const TWINS: [(char, char); 18] = [
    ('А', 'A'),
    ('В', 'B'),
    ('Е', 'E'),
    ('К', 'K'),
    ('М', 'M'),
    ('Н', 'H'),
    ('О', 'O'),
    ('Р', 'P'),
    ('С', 'C'),
    ('Т', 'T'),
    ('Х', 'X'),
    ('а', 'a'),
    ('е', 'e'),
    ('о', 'o'),
    ('р', 'p'),
    ('с', 'c'),
    ('у', 'y'),
    ('х', 'x'),
];

pub type Dots = Vec<Vec<bool>>;

/// Рисунок буквы по рядам.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    pub rows: Dots,
    /// Сколько рядов стоит выше строки, остальные висят под ней.
    pub above: usize,
}

/// Размеры букв игры в её точках.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizes {
    /// Рост заглавных и строчных.
    pub capital: usize,
    pub small: usize,
    /// Место от верха строки до низа букв.
    pub room: usize,
    pub width: usize,
    /// Ширина самой широкой буквы.
    pub widest: usize,
    /// Толщина стойки.
    pub stem: usize,
}

struct Template {
    letter: char,
    rows: Dots,
}

/// Набор рисунков с одной толщиной стоек.
struct Set {
    stem: usize,
    /// Ряды над заглавными буквами.
    top: usize,
    capital: usize,
    small: usize,
    width: usize,
    letters: Vec<Template>,
}

static SETS: LazyLock<Vec<Set>> = LazyLock::new(|| {
    let mut sets: Vec<Set> = Vec::new();
    for line in include_str!("letters.txt").lines() {
        let mut parts = line.split(' ');
        let first = parts.next().unwrap_or_default();
        if let Ok(stem) = first.parse() {
            let mut next = || parts.next().and_then(|size| size.parse().ok()).unwrap_or(0);
            sets.push(Set {
                stem,
                top: next(),
                capital: next(),
                small: next(),
                width: stem + 4,
                letters: Vec::new(),
            });
        } else if let (Some(set), Some(letter)) = (sets.last_mut(), first.chars().next()) {
            let rows = parts
                .map(|row| row.chars().map(|dot| dot == '#').collect())
                .collect();
            set.letters.push(Template { letter, rows });
        }
    }
    sets
});

/// Самая толстая стойка, для которой есть рисунки.
pub const THICKEST: usize = 2;

/// Рисунок буквы в размерах игры. `None`: для неё нет своего рисунка.
pub fn shape(letter: char, sizes: &Sizes) -> Option<Shape> {
    let set = SETS.iter().find(|set| set.stem == sizes.stem)?;
    let template = set.letters.iter().find(|own| own.letter == letter)?;
    let is_capital = letter.is_uppercase() || letter == 'б';
    let (own, wanted) = if is_capital {
        (set.capital, sizes.capital)
    } else {
        (set.small, sizes.small)
    };
    let line = set.top + set.capital;
    let mut over = template.rows[..line - own].to_vec();
    let mut body = template.rows[line - own..line].to_vec();
    let mut under = template.rows[line..].to_vec();
    let is_empty = |row: &Vec<bool>| !row.contains(&true);
    while over.first().is_some_and(is_empty) {
        over.remove(0);
    }
    while under.last().is_some_and(is_empty) {
        under.pop();
    }
    resize(&mut body, wanted, Along::Rows);
    // Чёрточка над буквой не должна вылезти за верх строки.
    while over.len() + body.len() > sizes.room && !over.is_empty() {
        let extra = over.iter().position(is_empty).unwrap_or(0);
        over.remove(extra);
    }

    let above = over.len() + body.len();
    let rows = [over, body, under].concat();
    let mut columns = turned(&rows);
    let width = columns.len();
    let wanted = if sizes.width >= set.width {
        (width + sizes.width - set.width).min(sizes.widest.max(width))
    } else {
        width + sizes.width - set.width
    };
    resize(&mut columns, wanted, Along::Columns);
    Some(Shape {
        rows: turned(&columns),
        above,
    })
}

/// Две точки над буквой `Е`: её рисунок берётся из шрифта игры.
pub fn with_dots(mut shape: Shape, sizes: &Sizes) -> Shape {
    let width = shape.rows.first().map_or(0, Vec::len);
    // Одного пустого ряда хватает, чтобы точки не слились с буквой.
    if shape.above + 2 > sizes.room || width < sizes.stem * 2 + 1 {
        return shape;
    }
    let dot = sizes.stem.min((width - 1) / 2);
    let side = (width - dot * 2) / 4;
    let is_dot = |x: usize| (side..side + dot).contains(&x);
    let dots = (0..width)
        .map(|x| is_dot(x) || is_dot(width - 1 - x))
        .collect();
    shape.rows.splice(0..0, [dots, vec![false; width]]);
    shape.above += 2;
    shape
}

fn turned(rows: &Dots) -> Dots {
    let width = rows.first().map_or(0, Vec::len);
    (0..width)
        .map(|x| rows.iter().map(|row| row[x]).collect())
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Along {
    Rows,
    Columns,
}

fn difference(left: &[bool], right: &[bool]) -> usize {
    left.iter().zip(right).filter(|(a, b)| a != b).count()
}

/// Насколько линия отличается от самой похожей соседней.
fn novelty(lines: &Dots, index: usize) -> usize {
    let near = [index.checked_sub(1), Some(index + 1)];
    near.into_iter()
        .flatten()
        .filter_map(|other| lines.get(other))
        .map(|other| difference(&lines[index], other))
        .min()
        .unwrap_or(0)
}

/// Повторяет или убирает линии, пока их не станет сколько нужно. Столбец,
/// без которого буква потеряет форму, остаётся: пусть она лучше будет шире.
fn resize(lines: &mut Dots, size: usize, along: Along) {
    let mut repeats = vec![0_usize; lines.len()];
    while lines.len() < size && !lines.is_empty() {
        let middle = lines.len() - 1;
        let best = (0..lines.len()).min_by_key(|index| {
            let cost = match along {
                Along::Rows => novelty(lines, *index),
                // Стойки не толстеют, растут промежутки между ними.
                Along::Columns => lines[*index].iter().filter(|dot| **dot).count(),
            };
            (repeats[*index], cost, (index * 2).abs_diff(middle))
        });
        let best = best.unwrap_or_default();
        // Сначала все подходящие линии по разу, потом по второму.
        repeats[best] += 1;
        lines.insert(best, lines[best].clone());
        repeats.insert(best, repeats[best]);
    }
    while lines.len() > size {
        let Some(best) = (0..lines.len()).min_by_key(|index| novelty(lines, *index)) else {
            return;
        };
        if along == Along::Columns && novelty(lines, best) * 3 > lines[best].len() {
            return;
        }
        lines.remove(best);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(shape: &Shape) -> Vec<String> {
        shape
            .rows
            .iter()
            .map(|row| row.iter().map(|dot| if *dot { '#' } else { '.' }).collect())
            .collect()
    }

    const USUAL: Sizes = Sizes {
        capital: 9,
        small: 7,
        room: 13,
        width: 6,
        widest: 7,
        stem: 2,
    };

    #[test]
    fn every_letter_has_a_picture() {
        for set in SETS.iter() {
            let sizes = Sizes {
                stem: set.stem,
                ..USUAL
            };
            for letter in ugt_font_engine::RUSSIAN.chars() {
                let is_twin = TWINS.iter().any(|(own, _)| *own == letter);
                let is_known = shape(letter, &sizes).is_some();
                assert_eq!(is_known, !is_twin && !"Ёё".contains(letter), "{letter}");
            }
        }
        assert_eq!(SETS.len(), THICKEST);
    }

    #[test]
    fn letters_take_the_size_of_the_font() {
        let shape = |letter, sizes| super::shape(letter, sizes).expect("буква есть");
        assert_eq!(
            picture(&shape('п', &USUAL)),
            [
                "######", "##..##", "##..##", "##..##", "##..##", "##..##", "##..##"
            ]
        );
        let tall = Sizes {
            capital: 12,
            small: 8,
            width: 8,
            widest: 8,
            ..USUAL
        };
        let big = shape('Б', &tall);
        assert_eq!((big.rows.len(), big.rows[0].len(), big.above), (12, 8, 12));
        assert_eq!(shape('Ш', &tall).rows[0].len(), 8);

        let tiny = Sizes {
            capital: 5,
            small: 5,
            room: 5,
            width: 4,
            widest: 5,
            stem: 1,
        };
        // `И` в четыре точки не помещается, а `П` помещается.
        assert_eq!(
            picture(&shape('И', &tiny)),
            ["#...#", "#..##", "#.#.#", "##..#", "#...#"]
        );
        assert_eq!(
            picture(&shape('П', &tiny)),
            ["####", "#..#", "#..#", "#..#", "#..#"]
        );
    }

    #[test]
    fn marks_do_not_leave_the_line() {
        let shape =
            |letter, room| super::shape(letter, &Sizes { room, ..USUAL }).expect("буква есть");
        assert_eq!(shape('Й', 13).above, 12);
        assert_eq!(shape('Й', 11).above, 11);
        assert_eq!(shape('Й', 9).rows, shape('И', 9).rows);
        let plain = Shape {
            rows: vec![vec![true; 6]; 9],
            above: 9,
        };
        let dotted = with_dots(plain.clone(), &USUAL);
        assert_eq!(picture(&dotted)[..3], ["##..##", "......", "######"]);
        assert_eq!(with_dots(plain.clone(), &Sizes { room: 9, ..USUAL }), plain);
    }
}
