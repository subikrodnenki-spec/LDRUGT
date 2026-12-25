//! Где в данных RPG Maker 2000 лежит текст, который видит игрок.

use super::encoding::{decode, encode, foreign};
use super::format::{
    Command, Parts, Reader, commands, edit_list, part, write_bytes, write_commands, write_number,
    write_parts,
};
use ugt_core::Script;
use ugt_core::layout::{join, wrap};

/// Размеры окна у всех игр этого движка одинаковые.
const WIDTH: usize = 50;
const WIDTH_WITH_FACE: usize = 38;
const MESSAGE_LINES: usize = 4;

mod code {
    pub const MESSAGE: u32 = 10110;
    pub const MESSAGE_LINE: u32 = 20110;
    pub const FACE: u32 = 10130;
    pub const CHOICE: u32 = 20140;
    pub const HERO_NAME: u32 = 10610;
    pub const HERO_TITLE: u32 = 10620;
}

const NAME: &str = "имя";
const CHOICE: &str = "выбор";

/// Списки базы данных и поля с текстом в них.
const RECORDS: [(u32, &[u32]); 6] = [
    (0x0B, &[1, 2]),
    (0x0C, &[1, 2, 3, 4]),
    (0x0D, &[1, 2]),
    (0x0E, &[1]),
    (0x12, &[1, 0x33, 0x34, 0x35, 0x36, 0x37]),
    (0x1E, &[1]),
];
const TROOPS: u32 = 0x0F;
const WORDS: u32 = 0x15;
const COMMON_EVENTS: u32 = 0x19;

/// Получает номер строки, текст и пометку, возвращает перевод.
pub type Edit<'a> = dyn FnMut(&str, &str, Option<&str>) -> Option<String> + 'a;

/// Файл данных после замены строк. Без замен он совпадает с исходным байт в
/// байт. `None`, если файл устроен не так, как у RPG Maker 2000.
pub fn visit(bytes: &[u8], edit: &mut Edit<'_>) -> Option<Vec<u8>> {
    walk(bytes, &mut Walker::Edit(edit))
}

enum Walker<'a, 'b> {
    Edit(&'a mut Edit<'b>),
    /// Вместо любого текста ставится пометка.
    Blank,
    /// Собирает языки строк, которые написаны не по-английски.
    Foreign(&'a mut Vec<Script>),
}

const BLANK: &[u8] = b"-";

fn walk(bytes: &[u8], edit: &mut Walker<'_, '_>) -> Option<Vec<u8>> {
    let mut reader = Reader { rest: bytes };
    let header = reader.bytes()?;
    // В конце базы данных завершающего нуля может не быть.
    let mut parts = Vec::new();
    let mut is_closed = false;
    while !reader.rest.is_empty() {
        let id = reader.number()?;
        if id == 0 {
            is_closed = true;
            break;
        }
        parts.push((id, reader.bytes()?.to_vec()));
    }
    let tail = reader.rest;

    match header {
        b"LcfDataBase" => database(&mut parts, edit)?,
        b"LcfMapUnit" => {
            if let Some(events) = part(&mut parts, 0x51) {
                edit_list(events, &mut |id, event| match part(event, 0x05) {
                    Some(pages) => edit_pages(pages, (0x33, 0x34), &id.to_string(), edit),
                    None => Some(()),
                })?;
            }
        }
        _ => return None,
    }

    let mut result = Vec::with_capacity(bytes.len());
    write_bytes(&mut result, header)?;
    write_parts(&mut result, &parts)?;
    if !is_closed {
        result.pop();
    }
    result.extend(tail);
    Some(result)
}

fn database(parts: &mut Parts, edit: &mut Walker<'_, '_>) -> Option<()> {
    for (section, data) in parts {
        if let Some((_, fields)) = RECORDS.iter().find(|(id, _)| id == section) {
            edit_list(data, &mut |id, record| {
                for (field, text) in record {
                    if fields.contains(field) {
                        short(text, &format!("{section}/{id}/{field}"), None, edit);
                    }
                }
                Some(())
            })?;
        } else if *section == TROOPS {
            edit_list(data, &mut |id, troop| match part(troop, 0x0B) {
                Some(pages) => edit_pages(pages, (0x0B, 0x0C), &format!("{section}/{id}"), edit),
                None => Some(()),
            })?;
        } else if *section == COMMON_EVENTS {
            edit_list(data, &mut |id, event| {
                edit_commands(event, (0x15, 0x16), &format!("{section}/{id}"), edit)
            })?;
        } else if *section == WORDS {
            let mut words = Reader { rest: data }.parts()?;
            for (id, text) in &mut words {
                short(text, &format!("{section}/{id}"), None, edit);
            }
            let mut result = Vec::with_capacity(data.len());
            write_parts(&mut result, &words)?;
            *data = result;
        }
    }
    Some(())
}

/// Строка без переносов.
fn short(text: &mut Vec<u8>, key: &str, context: Option<&str>, walker: &mut Walker<'_, '_>) {
    let edit = match walker {
        Walker::Edit(edit) => edit,
        Walker::Foreign(found) => return found.extend(foreign(text)),
        Walker::Blank if text.is_empty() => return,
        Walker::Blank => return *text = BLANK.to_vec(),
    };
    if let Some(original) = decode(text)
        && !original.trim().is_empty()
        && let Some(translation) = edit(key, &original, context)
    {
        *text = encode(&translation);
    }
}

fn edit_pages(
    pages: &mut Vec<u8>,
    ids: (u32, u32),
    path: &str,
    edit: &mut Walker<'_, '_>,
) -> Option<()> {
    edit_list(pages, &mut |page, parts| {
        edit_commands(parts, ids, &format!("{path}/{page}"), edit)
    })
}

/// `ids`: части, в которых лежат длина списка команд и сам список.
fn edit_commands(
    parts: &mut Parts,
    (length, list): (u32, u32),
    path: &str,
    edit: &mut Walker<'_, '_>,
) -> Option<()> {
    let Some(data) = part(parts, list) else {
        return Some(());
    };
    let translated = translate(commands(data)?, path, edit);
    *data = write_commands(&translated)?;
    let size = u32::try_from(data.len()).ok()?;
    if let Some(length) = part(parts, length) {
        length.clear();
        write_number(length, size);
    }
    Some(())
}

fn translate(old: Vec<Command>, path: &str, edit: &mut Walker<'_, '_>) -> Vec<Command> {
    let mut result = Vec::with_capacity(old.len());
    let mut with_face = false;
    let mut old = old.into_iter().enumerate().peekable();
    while let Some((index, mut command)) = old.next() {
        let key = format!("{path}/{index}");
        match command.code {
            code::MESSAGE => {
                let mut lines = vec![command];
                while let Some((_, line)) = old.next_if(|(_, c)| c.code == code::MESSAGE_LINE) {
                    lines.push(line);
                }
                let width = if with_face { WIDTH_WITH_FACE } else { WIDTH };
                let after_message = result
                    .last()
                    .is_some_and(|c: &Command| c.code == code::MESSAGE);
                if !(after_message && matches!(edit, Walker::Blank)) {
                    result.extend(message(lines, width, &key, edit));
                }
                continue;
            }
            code::FACE => with_face = !command.text.is_empty(),
            code::CHOICE => short(&mut command.text, &key, Some(CHOICE), edit),
            code::HERO_NAME | code::HERO_TITLE => {
                short(&mut command.text, &key, Some(NAME), edit);
            }
            _ => {}
        }
        result.push(command);
    }
    result
}

/// Реплика. Если перевод не помещается в одно окно, он продолжается в новом.
fn message(
    lines: Vec<Command>,
    width: usize,
    key: &str,
    walker: &mut Walker<'_, '_>,
) -> Vec<Command> {
    if let Walker::Foreign(found) = walker {
        found.extend(lines.iter().find_map(|line| foreign(&line.text)));
        return lines;
    }
    let Walker::Edit(edit) = walker else {
        return vec![Command {
            text: BLANK.to_vec(),
            ..lines[0].clone()
        }];
    };
    let texts: Option<Vec<_>> = lines.iter().map(|line| decode(&line.text)).collect();
    let Some(texts) = texts else {
        return lines;
    };
    let text = join(texts.iter().map(String::as_str), width);
    if text.trim().is_empty() {
        return lines;
    }
    let Some(translation) = edit(key, &text, None) else {
        return lines;
    };
    wrap(&translation, width)
        .concat()
        .iter()
        .enumerate()
        .map(|(index, line)| Command {
            code: if index % MESSAGE_LINES == 0 {
                code::MESSAGE
            } else {
                code::MESSAGE_LINE
            },
            text: encode(line),
            ..lines[0].clone()
        })
        .collect()
}

/// Файл, в котором вместо каждой строки одна и та же пометка: по нему видно,
/// что перевод не задел ничего лишнего. Окна сообщений, идущие подряд,
/// считаются одним: перевод мог занять их несколько.
pub fn skeleton(bytes: &[u8]) -> Option<Vec<u8>> {
    walk(bytes, &mut Walker::Blank)
}

/// Языки строк файла, которые написаны не по-английски.
pub fn foreign_scripts(bytes: &[u8]) -> Vec<Script> {
    let mut found = Vec::new();
    walk(bytes, &mut Walker::Foreign(&mut found));
    found
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn command(code: u32, text: &str) -> Command {
        Command {
            code,
            indent: 0,
            text: text.as_bytes().to_vec(),
            parameters: vec![1],
        }
    }

    /// Карта с одним событием.
    pub fn map(commands: &[Command]) -> Vec<u8> {
        let list = write_commands(commands).expect("команды пишутся");
        let mut size = Vec::new();
        write_number(
            &mut size,
            u32::try_from(list.len()).expect("список небольшой"),
        );
        let mut result = Vec::new();
        write_bytes(&mut result, b"LcfMapUnit").expect("пишется");
        let pages = one_record(&vec![(0x33, size), (0x34, list)]);
        let events = one_record(&vec![(1, b"EV0001".to_vec()), (0x05, pages)]);
        write_parts(&mut result, &vec![(1, vec![7]), (0x51, events)]).expect("пишется");
        result
    }

    /// База данных с одним героем, предметом и словами меню.
    pub fn database() -> Vec<u8> {
        let mut result = Vec::new();
        write_bytes(&mut result, b"LcfDataBase").expect("пишется");
        let hero = one_record(&vec![(1, b"Helen".to_vec()), (3, b"face".to_vec())]);
        let item = one_record(&vec![
            (1, b"Potion".to_vec()),
            (2, b"Heals wounds.".to_vec()),
        ]);
        let mut words = Vec::new();
        write_parts(&mut words, &vec![(0x65, b"Attack".to_vec())]).expect("пишется");
        write_parts(
            &mut result,
            &vec![(0x0B, hero), (0x0D, item), (0x15, words)],
        )
        .expect("пишется");
        result.pop();
        result
    }

    fn one_record(parts: &Parts) -> Vec<u8> {
        let mut list = vec![1, 1];
        write_parts(&mut list, parts).expect("пишется");
        list
    }

    fn found(bytes: &[u8]) -> Vec<(String, String)> {
        let mut found = Vec::new();
        let same = visit(bytes, &mut |key, text, _| {
            found.push((key.to_owned(), text.to_owned()));
            None
        });
        assert_eq!(
            same.as_deref(),
            Some(bytes),
            "без перевода файл не меняется"
        );
        found
    }

    #[test]
    fn database_words_are_found_and_service_names_are_not() {
        let texts: Vec<_> = found(&database())
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(texts, ["Helen", "Potion", "Heals wounds.", "Attack"]);
    }

    #[test]
    fn long_message_continues_in_the_next_window() {
        let original = map(&[
            command(code::MESSAGE, "The first line is long enough to go"),
            command(code::MESSAGE_LINE, "on."),
            command(code::CHOICE, "Yes"),
            command(12410, "a note for the developer"),
        ]);
        let texts = found(&original);
        assert_eq!(texts[0].1, "The first line is long enough to go on.");
        assert_eq!(texts.len(), 2);

        let long = "слово ".repeat(60);
        let bytes = visit(&original, &mut |_, _, context| {
            Some(
                if context.is_some() {
                    "Да"
                } else {
                    long.trim()
                }
                .to_owned(),
            )
        })
        .expect("файл собирается");
        assert_ne!(bytes, original);
        let place = |code: u32| {
            let mut mark = Vec::new();
            write_number(&mut mark, code);
            bytes
                .windows(mark.len())
                .filter(|part| *part == mark)
                .count()
        };
        // 60 слов по 8 в строке: восемь строк, то есть два окна.
        assert_eq!((place(code::MESSAGE), place(code::MESSAGE_LINE)), (2, 6));
        assert_eq!(skeleton(&bytes), skeleton(&original));
        assert_ne!(skeleton(&map(&[command(12410, "a")])), skeleton(&original));
        assert!(visit(&bytes, &mut |_, _, _| None).is_some_and(|same| same == bytes));
    }
}
