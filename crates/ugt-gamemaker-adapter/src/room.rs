//! Сколько места у строки на экране. Размеров окна в файлах игры нет, но авторы
//! уже уместили в него свой текст, и по их репликам видна ширина окна.

use ugt_core::layout::{Room, rows};

use crate::text::{Place, Style};

/// Меньше реплик одного вида о размере окна ещё не говорят.
const ENOUGH: usize = 50;
/// Доля реплик, которые точно помещаются. Самые длинные бывают и не из окна.
const USUAL_PERCENT: usize = 98;
/// Столько строк помещается в окно с репликой почти во всех таких играх.
const ROWS: usize = 3;
const WIDEST: usize = 80;
/// Надписи длиннее похожи на предложения, для них хватает обычной проверки.
const LONGEST_LABEL: usize = 24;

/// Место каждой строки. `None`: о нём ничего не известно.
pub fn rooms<'a>(style: &Style, sources: impl Iterator<Item = &'a str>) -> Vec<Option<Room>> {
    let places: Vec<_> = sources.map(|source| style.place(source)).collect();
    // Рядом с портретом окно уже, а портрет задают коды в начале реплики.
    let widths = [false, true].map(|with_codes| {
        let spoken: Vec<_> = places
            .iter()
            .flatten()
            .filter_map(|place| match place {
                Place::Spoken { has_codes, words } if *has_codes == with_codes => Some(words),
                _ => None,
            })
            .collect();
        width(&spoken)
    });
    places
        .into_iter()
        .map(|place| match place? {
            Place::Spoken { has_codes, words } => {
                let width = widths[usize::from(has_codes)]?;
                Some(Room {
                    width,
                    rows: rows(&words, width).max(ROWS),
                })
            }
            // Переносы стоят вручную: строк на экране будет столько же или
            // немного больше.
            Place::Broken { width, rows } => Some(Room {
                width,
                rows: rows.max(ROWS),
            }),
            Place::Label { length } => (length <= LONGEST_LABEL).then(|| Room {
                width: (length * 3 / 2).max(length + 2),
                rows: 1,
            }),
        })
        .collect()
}

/// Самое узкое окно, в которое помещаются почти все реплики.
fn width(spoken: &[&String]) -> Option<usize> {
    if spoken.len() < ENOUGH {
        return None;
    }
    let fits = |width: &usize| {
        let fitting = spoken.iter().filter(|words| rows(words, *width) <= ROWS);
        fitting.count() * 100 >= spoken.len() * USUAL_PERCENT
    };
    let width = (10..=WIDEST).find(fits)?;
    // Все реплики короткие: до края окна они не доходят.
    let is_full = |words: &&&String| rows(words, width) == ROWS;
    (spoken.iter().filter(is_full).count() * 20 >= spoken.len()).then_some(width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_the_game_show_the_room() {
        let mut sources: Vec<String> = (0..100)
            .map(|index| format!("* {}/", "word ".repeat(1 + index % 15).trim_end()))
            .collect();
        sources.extend(["End Program", "HP", "First line&and second one."].map(str::to_owned));
        sources.extend((0..10).map(|index| format!("Line {index}&next line")));
        let style = Style::of(sources.iter().map(String::as_str));
        let rooms = rooms(&style, sources.iter().map(String::as_str));
        let room = |width, rows| Some(Room { width, rows });
        // В строке пять слов по четыре буквы и пробелы между ними.
        assert_eq!((rooms[0], rooms[99]), (room(24, 3), room(24, 3)));
        assert_eq!(rooms[100..103], [room(16, 1), room(4, 1), room(15, 3)]);
    }
}
