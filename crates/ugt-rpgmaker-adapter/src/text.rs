//! Текст в файлах данных MV и MZ. Один и тот же обход находит строки и
//! вставляет перевод, поэтому номера строк всегда совпадают.

use std::mem;

use serde_json::value::Index;
use serde_json::{Value, json};

use ugt_core::NameTag;
use ugt_core::layout::{join, visible_length, wrap};

/// Файлы базы данных движка: массивы объектов с одинаковыми полями.
const DATABASE_FILES: [&str; 8] = [
    "Actors.json",
    "Armors.json",
    "Classes.json",
    "Enemies.json",
    "Items.json",
    "Skills.json",
    "States.json",
    "Weapons.json",
];
const DATABASE_FIELDS: [&str; 7] = [
    "name", "nickname", "profile", "message1", "message2", "message3", "message4",
];

/// Сколько строк помещается в окно сообщения.
const MESSAGE_LINES: usize = 4;

/// Команды событий, в которых есть текст.
mod code {
    pub const SHOW_MESSAGE: u64 = 101;
    pub const CHOICES: u64 = 102;
    pub const MESSAGE_LINE: u64 = 401;
    pub const SCROLL_LINE: u64 = 405;
    pub const CHANGE_NAME: u64 = 320;
    pub const CHANGE_NICKNAME: u64 = 324;
    pub const CHANGE_PROFILE: u64 = 325;
}

/// Ширина окон в знаках.
#[derive(Debug, Clone, Copy)]
pub struct Widths {
    /// К сообщениям боя, которые игра приклеивает к имени, добавляется пробел.
    pub is_japanese: bool,
    pub message: usize,
    /// Окно с портретом говорящего уже обычного.
    pub message_with_face: usize,
    pub description: usize,
}

/// Без ограничений: для подсчёта строк ширина не важна.
pub const UNLIMITED: Widths = Widths {
    is_japanese: false,
    message: usize::MAX / 100,
    message_with_face: usize::MAX / 100,
    description: usize::MAX / 100,
};

const NAME: &str = "имя";
const CHOICE: &str = "выбор";
/// Пометки, которые стоят на месте имени говорящего.
pub const KINDS: [&str; 2] = [NAME, CHOICE];

/// Найденная строка.
pub struct Entry<'a> {
    pub key: &'a str,
    pub text: &'a str,
    pub context: Option<&'a str>,
}

/// Бывает ли в файле данных текст, который видит игрок.
pub fn has_text(file_name: &str) -> bool {
    DATABASE_FILES.contains(&file_name)
        || matches!(
            file_name,
            "CommonEvents.json" | "Troops.json" | "System.json"
        )
        || is_map(file_name)
}

fn is_map(file_name: &str) -> bool {
    file_name
        .strip_prefix("Map")
        .and_then(|rest| rest.strip_suffix(".json"))
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Обходит все непустые строки, которые видит игрок, и заменяет те, для
/// которых `edit` вернула перевод. Служебные имена, заметки и команды плагинов
/// не затрагиваются: их изменение ломает игру.
pub fn visit(
    file_name: &str,
    json: &mut Value,
    widths: Widths,
    edit: &mut dyn FnMut(Entry<'_>) -> Option<String>,
) {
    let mut walker = Walker { widths, edit };
    match file_name {
        "CommonEvents.json" => {
            for (id, event) in items(json) {
                walker.commands(event, &id.to_string());
            }
        }
        "Troops.json" => {
            for (id, troop) in items(json) {
                walker.pages(troop, &id.to_string());
            }
        }
        "System.json" => walker.system(json),
        name if is_map(name) => {
            walker.short(json, "displayName", "displayName", None);
            for (id, event) in list(json, "events") {
                walker.pages(event, &id.to_string());
            }
        }
        _ => {
            for (id, record) in items(json) {
                for field in DATABASE_FIELDS {
                    let old = record[field].clone();
                    walker.short(record, field, &format!("{id}/{field}"), None);
                    if widths.is_japanese && field.starts_with("message") && record[field] != old {
                        continue_name(&mut record[field]);
                    }
                }
                walker.description(record, &format!("{id}/description"));
            }
        }
    }
}

/// «は倒れた！» игра ставит вплотную к имени, а по-русски между ними пробел.
fn continue_name(message: &mut Value) {
    let Some(text) = message.as_str() else {
        return;
    };
    let mut letters = text.trim_start().chars();
    if let Some(first) = letters.next() {
        *message = Value::String(format!(" {}{}", first.to_lowercase(), letters.as_str()));
    }
}

/// Длины строк в сообщениях, по которым определяется ширина окон.
#[derive(Debug, Default)]
pub struct LineLengths {
    pub message: Vec<usize>,
    pub message_with_face: Vec<usize>,
    pub description: Vec<usize>,
}

impl LineLengths {
    pub fn measure(&mut self, json: &Value) {
        match json {
            Value::Array(list) => {
                let mut with_face = false;
                for item in list {
                    match item["code"].as_u64() {
                        Some(code::SHOW_MESSAGE) => with_face = has_face(item),
                        Some(code::MESSAGE_LINE) => {
                            if let Some(line) = item["parameters"][0].as_str() {
                                let lengths = if with_face {
                                    &mut self.message_with_face
                                } else {
                                    &mut self.message
                                };
                                lengths.push(visible_length(line));
                            }
                        }
                        _ => self.measure(item),
                    }
                }
            }
            Value::Object(fields) => {
                if let Some(description) = fields.get("description").and_then(Value::as_str) {
                    self.description
                        .extend(description.split('\n').map(visible_length));
                }
                fields.values().for_each(|value| self.measure(value));
            }
            _ => {}
        }
    }
}

fn has_face(show_message: &Value) -> bool {
    show_message["parameters"][0]
        .as_str()
        .is_some_and(|face| !face.is_empty())
}

struct Walker<'a> {
    widths: Widths,
    edit: &'a mut dyn FnMut(Entry<'_>) -> Option<String>,
}

impl Walker<'_> {
    fn edit(&mut self, text: &str, key: &str, context: Option<&str>) -> Option<String> {
        if text.trim().is_empty() {
            return None;
        }
        (self.edit)(Entry { key, text, context })
    }

    /// Строка без переносов: имя, пункт меню, вариант ответа.
    fn short(&mut self, parent: &mut Value, index: impl Index, key: &str, context: Option<&str>) {
        if let Some(value) = parent.get_mut(index)
            && let Some(text) = value.as_str()
            && let Some(translation) = self.edit(text, key, context)
        {
            *value = Value::String(translation);
        }
    }

    fn description(&mut self, record: &mut Value, key: &str) {
        if let Some(value) = record.get_mut("description")
            && let Some(text) = value.as_str()
        {
            // Старые версии пишут перенос двумя знаками: `\r\n`.
            let text = text.replace('\r', "");
            let text = join(text.split('\n'), self.widths.description);
            if let Some(translation) = self.edit(&text, key, None) {
                let lines = wrap(&translation, self.widths.description).concat();
                *value = Value::String(lines.join("\n"));
            }
        }
    }

    /// Название игры не переводится: по нему движок отличает свои сохранения.
    fn system(&mut self, json: &mut Value) {
        self.short(json, "currencyUnit", "currencyUnit", None);
        for name in [
            "armorTypes",
            "elements",
            "equipTypes",
            "skillTypes",
            "weaponTypes",
        ] {
            self.all(json, name, name, None);
        }
        // В XP и VX каждое слово это отдельное поле, а не часть списка.
        for name in ["words", "terms"] {
            if let Some(words) = json.get_mut(name) {
                self.fields(words, name);
            }
        }
        let Some(terms) = json.get_mut("terms") else {
            return;
        };
        for name in ["basic", "commands", "params", "etypes"] {
            self.all(terms, name, &format!("terms/{name}"), None);
        }
        if let Some(messages) = terms.get_mut("messages") {
            self.fields(messages, "terms/messages");
        }
    }

    /// Все строки, записанные прямо в полях объекта.
    fn fields(&mut self, parent: &mut Value, path: &str) {
        let names: Vec<_> = parent
            .as_object()
            .into_iter()
            .flat_map(|fields| fields.keys().cloned())
            .collect();
        for name in names {
            self.short(parent, &name, &format!("{path}/{name}"), None);
        }
    }

    /// Все строки списка.
    fn all(&mut self, parent: &mut Value, name: impl Index, path: &str, context: Option<&str>) {
        if let Some(list) = parent.get_mut(name) {
            for id in 0..list.as_array().map_or(0, Vec::len) {
                self.short(list, id, &format!("{path}/{id}"), context);
            }
        }
    }

    fn pages(&mut self, parent: &mut Value, path: &str) {
        for (page, value) in list(parent, "pages") {
            self.commands(value, &format!("{path}/{page}"));
        }
    }

    /// Команды события. Реплика занимает несколько команд подряд и после
    /// перевода может занять другое их число, поэтому список собирается заново.
    fn commands(&mut self, parent: &mut Value, path: &str) {
        let Some(list) = parent.get_mut("list").and_then(Value::as_array_mut) else {
            return;
        };
        let mut show_message: Option<Value> = None;
        let mut old = mem::take(list).into_iter().enumerate().peekable();
        while let Some((index, mut command)) = old.next() {
            let key = format!("{path}/{index}");
            match command["code"].as_u64() {
                Some(kind @ (code::MESSAGE_LINE | code::SCROLL_LINE)) => {
                    let mut lines = vec![command];
                    while let Some((_, next)) = old.next_if(|(_, next)| next["code"] == kind) {
                        lines.push(next);
                    }
                    let header = show_message.as_ref().filter(|_| kind == code::MESSAGE_LINE);
                    list.extend(self.message(lines, header, &key));
                    continue;
                }
                Some(code::SHOW_MESSAGE) => {
                    // В MZ имя говорящего хранится в самой команде показа реплики.
                    if let Some(parameters) = command.get_mut("parameters") {
                        self.short(parameters, 4, &format!("{key}/speaker"), Some(NAME));
                    }
                    show_message = Some(command.clone());
                }
                Some(code::CHOICES) => {
                    if let Some(parameters) = command.get_mut("parameters") {
                        self.all(parameters, 0, &key, Some(CHOICE));
                    }
                }
                Some(code::CHANGE_NAME | code::CHANGE_NICKNAME | code::CHANGE_PROFILE) => {
                    if let Some(parameters) = command.get_mut("parameters") {
                        self.short(parameters, 1, &key, Some(NAME));
                    }
                }
                _ => {}
            }
            list.push(command);
        }
    }

    /// `header`: команда, открывшая окно сообщения. Если перевод не помещается
    /// в одно окно, она повторяется, и текст продолжается в следующем.
    fn message(&mut self, lines: Vec<Value>, header: Option<&Value>, key: &str) -> Vec<Value> {
        let width = match header {
            Some(header) if has_face(header) => self.widths.message_with_face,
            _ => self.widths.message,
        };
        let text = join(
            lines
                .iter()
                .map(|line| line["parameters"][0].as_str().unwrap_or_default()),
            width,
        );
        let speaker = header
            .and_then(|header| header["parameters"][4].as_str())
            .filter(|name| !name.is_empty())
            .or_else(|| NameTag::find(&text)?.speaker());
        let Some(translation) = self.edit(&text, key, speaker) else {
            return lines;
        };

        let template = &lines[0];
        let command = |text: String| {
            json!({
                "code": template["code"],
                "indent": template["indent"],
                "parameters": [text],
            })
        };
        // Имя повторяется в каждом окне. В своей строке оно занимает в окне место,
        // а плагин рисует его в отдельной рамке, и ширины реплики оно не меняет.
        let tag = NameTag::find(&translation);
        let start = tag.map_or_else(String::new, |tag| tag.with(tag.name, ""));
        let own_line = tag.filter(NameTag::is_apart).map(|_| start.trim_end());
        let new_lines = wrap(tag.map_or(&*translation, |tag| tag.body), width).concat();
        let mut result = Vec::new();
        for (window, chunk) in new_lines
            .chunks(MESSAGE_LINES - usize::from(own_line.is_some()))
            .enumerate()
        {
            if window > 0
                && let Some(header) = header
            {
                result.push(header.clone());
            }
            let mut chunk = chunk.to_vec();
            if let Some(name) = own_line {
                chunk.insert(0, name.to_owned());
            } else if window == 0 || header.is_some() {
                chunk[0].insert_str(0, &start);
            }
            result.extend(chunk.into_iter().map(command));
        }
        result
    }
}

fn items(value: &mut Value) -> impl Iterator<Item = (usize, &mut Value)> {
    value
        .as_array_mut()
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, item)| !item.is_null())
}

fn list<'a>(parent: &'a mut Value, name: &str) -> impl Iterator<Item = (usize, &'a mut Value)> {
    parent.get_mut(name).into_iter().flat_map(items)
}

/// Данные без текста: по ним видно, что перевод не задел ничего лишнего.
///
/// Реплика вместе с окнами, на которые её разделил перевод, превращается в
/// одну пустую команду.
pub fn skeleton(file_name: &str, mut json: Value) -> Value {
    visit(
        file_name,
        &mut json,
        UNLIMITED,
        &mut |_| Some(String::new()),
    );
    collapse(&mut json);
    json
}

fn collapse(json: &mut Value) {
    match json {
        Value::Array(list) => {
            let mut header: Option<Value> = None;
            let mut after_text = false;
            for item in mem::take(list) {
                match item["code"].as_u64() {
                    Some(code::MESSAGE_LINE | code::SCROLL_LINE) => {
                        if !after_text {
                            list.push(item);
                        }
                        after_text = true;
                        continue;
                    }
                    // Окно, повторённое для продолжения той же реплики.
                    Some(code::SHOW_MESSAGE) if after_text && header.as_ref() == Some(&item) => {
                        continue;
                    }
                    Some(code::SHOW_MESSAGE) => header = Some(item.clone()),
                    _ => {}
                }
                after_text = false;
                list.push(item);
            }
            list.iter_mut().for_each(collapse);
        }
        Value::Object(fields) => fields.values_mut().for_each(collapse),
        _ => {}
    }
}
