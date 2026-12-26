use std::ops::Range;

use super::language::{Language, of_label};
use super::{Candidate, Entry, Style, is_id_name, is_identifier, is_value_name};
use crate::FormatError;

struct Cell {
    range: Range<usize>,
    text: String,
    quoted: bool,
}

pub fn read(body: &str) -> Result<Vec<Candidate>, FormatError> {
    let delimiter = delimiter(body);
    let rows = rows(body, delimiter)?;
    let Some(header) = rows.first() else {
        return Ok(Vec::new());
    };
    let names: Vec<&str> = header.iter().map(|cell| cell.text.trim()).collect();
    let mut columns: Vec<(usize, Option<Language>)> = names
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(column, name)| Some((column, Some(of_label(name)?))))
        .collect();
    let mut has_header = true;
    if columns.is_empty() {
        if let Some(column) = names.iter().skip(1).position(|name| is_value_name(name)) {
            columns.push((column + 1, None));
        } else if names.len() == 2 {
            // Просто «номер, текст».
            has_header = is_id_name(names[0]);
            columns.push((1, None));
        }
    }
    let id = names.iter().position(|name| is_id_name(name)).unwrap_or(0);

    let mut found = Vec::new();
    for row in rows.iter().skip(usize::from(has_header)) {
        let key = row.get(id).map_or("", |cell| cell.text.trim());
        for (column, language) in &columns {
            let Some(cell) = row.get(*column) else {
                continue;
            };
            let suffix = if columns.len() > 1 {
                format!("@{}", names[*column])
            } else {
                String::new()
            };
            found.push(Candidate {
                language: *language,
                is_text: !is_identifier(&cell.text),
                column: None,
                entry: Entry {
                    key: format!("{key}{suffix}"),
                    text: cell.text.clone(),
                    section: None,
                    range: cell.range.clone(),
                    style: Style::Csv {
                        delimiter,
                        quoted: cell.quoted,
                    },
                },
            });
        }
    }
    Ok(found)
}

/// Знак, которым разделены столбцы: тот, которого больше в первой строке.
fn delimiter(body: &str) -> char {
    let mut quoted = false;
    let mut counts = [(',', 0), (';', 0), ('\t', 0)];
    for c in body.chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' if !quoted => break,
            _ if !quoted => {
                for (sign, count) in &mut counts {
                    *count += usize::from(*sign == c);
                }
            }
            _ => {}
        }
    }
    let mut best = counts[0];
    for candidate in counts {
        if candidate.1 > best.1 {
            best = candidate;
        }
    }
    best.0
}

/// Обычный CSV (RFC 4180): ячейка в кавычках может содержать что угодно.
fn rows(body: &str, delimiter: char) -> Result<Vec<Vec<Cell>>, FormatError> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut place = 0;
    while place < body.len() {
        let rest = &body[place..];
        let cell = if rest.starts_with('"') {
            let length =
                quoted_length(rest).ok_or_else(|| FormatError::new("в CSV не закрыта кавычка"))?;
            Cell {
                text: rest[1..length - 1].replace("\"\"", "\""),
                range: place..place + length,
                quoted: true,
            }
        } else {
            let length = rest.find([delimiter, '\n', '\r']).unwrap_or(rest.len());
            Cell {
                text: rest[..length].to_owned(),
                range: place..place + length,
                quoted: false,
            }
        };
        place = cell.range.end;
        row.push(cell);
        let rest = &body[place..];
        if rest.starts_with(delimiter) {
            place += delimiter.len_utf8();
            if place == body.len() {
                // Последняя ячейка файла пуста.
                row.push(Cell {
                    range: place..place,
                    text: String::new(),
                    quoted: false,
                });
            }
            continue;
        }
        if rest.starts_with("\r\n") {
            place += 2;
        } else if rest.starts_with(['\n', '\r']) {
            place += 1;
        } else if !rest.is_empty() {
            return Err(FormatError::new("в CSV после кавычки идёт лишний текст"));
        }
        rows.push(std::mem::take(&mut row));
    }
    if !row.is_empty() {
        rows.push(row);
    }
    Ok(rows)
}

/// Длина ячейки вместе с кавычками.
fn quoted_length(text: &str) -> Option<usize> {
    let mut place = 1;
    loop {
        place += text[place..].find('"')? + 1;
        if !text[place..].starts_with('"') {
            return Some(place);
        }
        place += 1;
    }
}
