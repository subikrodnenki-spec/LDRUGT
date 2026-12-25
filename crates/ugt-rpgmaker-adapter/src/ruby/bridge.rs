//! Представляет данные Ruby так, как они записаны в RPG Maker MV. Команды и
//! поля у версий почти одинаковые, поэтому обход текста у них общий: `text.rs`.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::{Map, Value as Json, json};

use super::marshal::{Id, Marshal, Symbol, Value};

/// Номер объекта, из которого получилась запись JSON.
const OWN: &str = "$";
/// В XP реплика начинается самой командой 101. В MV это отдельная команда
/// перед текстом, и здесь она придумана: в игру её писать нельзя.
const INVENTED: &str = "$xp";

const SHOW_MESSAGE: i32 = 101;
const MESSAGE_LINE: i32 = 401;
/// Списков длиннее в играх не бывает: ключ хеша мог оказаться и случайным числом.
const LONGEST_LIST: i32 = 100_000;

pub struct Bridge {
    pub data: Marshal,
    /// RPG Maker XP: реплика записана по-другому.
    pub is_xp: bool,
    /// Пометка о кодировке, как у первой строки файла.
    text_notes: Option<Vec<(Symbol, Id)>>,
}

impl Bridge {
    pub fn new(data: Marshal, is_xp: bool) -> Self {
        let text_notes = data
            .notes
            .iter()
            .filter(|(id, _)| matches!(data.values[**id], Value::Text(_)))
            .min_by_key(|(id, _)| **id)
            .map(|(_, notes)| notes.clone());
        Self {
            data,
            is_xp,
            text_notes,
        }
    }

    pub fn to_json(&self) -> Json {
        self.json(self.data.root, false)
    }

    /// То же без номеров объектов, зато с отпечатком всего, что в JSON не
    /// помещается. Одинаковы только одинаковые данные.
    pub fn to_comparable(&self) -> Json {
        self.json(self.data.root, true)
    }

    fn json(&self, id: Id, comparable: bool) -> Json {
        match &self.data.values[id] {
            Value::Nil => Json::Null,
            Value::Bool(value) => json!(value),
            Value::Int(number) => json!(number),
            Value::Text(text) => std::str::from_utf8(text)
                .map_or_else(|_| self.opaque(id, comparable), |text| json!(text)),
            Value::Array(items) => {
                let mut list = Vec::with_capacity(items.len());
                for item in items {
                    let json = self.json(*item, comparable);
                    if self.is_xp && json["code"] == SHOW_MESSAGE {
                        let mut line = json;
                        line["code"] = json!(MESSAGE_LINE);
                        let indent = &line["indent"];
                        list.push(json!({
                            INVENTED: true, "code": SHOW_MESSAGE, "indent": indent, "parameters": [""],
                        }));
                        list.push(line);
                    } else {
                        list.push(json);
                    }
                }
                Json::Array(list)
            }
            Value::Hash(items, None) => match self.numbered(items) {
                Some(length) => {
                    let mut list = vec![Json::Null; length];
                    for (key, value) in items {
                        if let Some(place) = self.index(*key).and_then(|i| list.get_mut(i)) {
                            *place = self.json(*value, comparable);
                        }
                    }
                    Json::Array(list)
                }
                None => self.opaque(id, comparable),
            },
            Value::Object(class, fields) => {
                let mut object = Map::new();
                object.insert(
                    OWN.to_owned(),
                    if comparable {
                        json!(self.data.name(*class))
                    } else {
                        json!(id)
                    },
                );
                for (name, value) in fields {
                    object.insert(self.field(*name), self.json(*value, comparable));
                }
                Json::Object(object)
            }
            Value::Symbol(_) | Value::Hash(..) | Value::Custom(..) | Value::Number(..) => {
                self.opaque(id, comparable)
            }
        }
    }

    /// Значение, внутри которого текста нет.
    fn opaque(&self, id: Id, comparable: bool) -> Json {
        if !comparable {
            return json!({ "$raw": id });
        }
        let mut hasher = DefaultHasher::new();
        self.digest(id, &mut hasher);
        json!({ "$raw": hasher.finish() })
    }

    fn digest(&self, id: Id, hasher: &mut DefaultHasher) {
        match &self.data.values[id] {
            Value::Symbol(name) => self.data.name(*name).hash(hasher),
            Value::Text(bytes) | Value::Number(_, bytes) => bytes.hash(hasher),
            Value::Custom(class, bytes) => (self.data.name(*class), bytes).hash(hasher),
            Value::Hash(items, default) => {
                for (key, value) in items {
                    self.digest(*key, hasher);
                    self.digest(*value, hasher);
                }
                default.iter().for_each(|id| self.digest(*id, hasher));
            }
            _ => self.json(id, true).to_string().hash(hasher),
        }
    }

    /// Хеш `{1 => событие, 5 => событие}`: длина такого же списка.
    fn numbered(&self, items: &[(Id, Id)]) -> Option<usize> {
        let mut length = 0;
        for (key, _) in items {
            length = length.max(self.index(*key)? + 1);
        }
        Some(length)
    }

    fn index(&self, key: Id) -> Option<usize> {
        match self.data.values[key] {
            Value::Int(number) if number < LONGEST_LIST => usize::try_from(number).ok(),
            _ => None,
        }
    }

    /// `@display_name` в данных MV называется `displayName`.
    fn field(&self, name: Symbol) -> String {
        let name = self.data.name(name).trim_start_matches('@');
        let mut words = name.split('_');
        let mut result = words.next().unwrap_or_default().to_owned();
        for word in words {
            let mut letters = word.chars();
            result.extend(letters.next().map(|first| first.to_ascii_uppercase()));
            result.push_str(letters.as_str());
        }
        result
    }

    /// Переносит в данные строки и команды, которые изменились в JSON.
    pub fn apply(&mut self, json: &Json) {
        self.update(self.data.root, json);
    }

    fn update(&mut self, id: Id, json: &Json) {
        match (self.data.values[id].clone(), json) {
            (Value::Text(old), Json::String(new)) if old != new.as_bytes() => {
                self.data.values[id] = Value::Text(new.clone().into_bytes());
            }
            (Value::Array(items), Json::Array(new)) => {
                if new.iter().any(|item| item.get("code").is_some()) {
                    let commands = self.commands(&items, new);
                    self.data.values[id] = Value::Array(commands);
                } else {
                    for (item, json) in items.into_iter().zip(new) {
                        self.update(item, json);
                    }
                }
            }
            (Value::Hash(items, None), Json::Array(new)) => {
                for (key, value) in items {
                    if let Some(json) = self.index(key).and_then(|index| new.get(index)) {
                        self.update(value, json);
                    }
                }
            }
            (Value::Object(_, fields), Json::Object(new)) => {
                for (name, value) in fields {
                    if let Some(json) = new.get(&self.field(name)) {
                        self.update(value, json);
                    }
                }
            }
            _ => {}
        }
    }

    /// Список команд события: часть реплик в нём заменена новыми командами.
    fn commands(&mut self, old: &[Id], new: &[Json]) -> Vec<Id> {
        let mut commands = Vec::with_capacity(new.len());
        let mut after_invented = false;
        for json in new {
            if json.get(INVENTED).is_some() {
                after_invented = true;
                continue;
            }
            let known = json[OWN].as_u64().and_then(|id| usize::try_from(id).ok());
            let id = match known {
                Some(id) => {
                    self.update(id, json);
                    Some(id)
                }
                None => self.new_line(old, json, after_invented),
            };
            commands.extend(id);
            after_invented = false;
        }
        commands
    }

    /// Новая команда с текстом, устроенная как соседние.
    fn new_line(&mut self, old: &[Id], json: &Json, starts_message: bool) -> Option<Id> {
        let sample = old.iter().find_map(|id| match &self.data.values[*id] {
            Value::Object(class, fields) => Some((*class, fields.clone())),
            _ => None,
        })?;
        let code = if starts_message {
            SHOW_MESSAGE
        } else {
            i32::try_from(json["code"].as_i64()?).ok()?
        };
        let text = self.text(json["parameters"][0].as_str()?);
        let (class, mut fields) = sample;
        for (name, value) in &mut fields {
            *value = match self.data.name(*name) {
                "@code" => self.data.add(Value::Int(code)),
                "@indent" => {
                    let indent = i32::try_from(json["indent"].as_i64()?).ok()?;
                    self.data.add(Value::Int(indent))
                }
                "@parameters" => self.data.add(Value::Array(vec![text])),
                _ => *value,
            };
        }
        Some(self.data.add(Value::Object(class, fields)))
    }

    /// Строка с той же пометкой о кодировке, что и у остальных строк файла.
    fn text(&mut self, text: &str) -> Id {
        let id = self.data.add(Value::Text(text.as_bytes().to_vec()));
        if let Some(notes) = &self.text_notes {
            self.data.notes.insert(id, notes.clone());
        }
        id
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Данные Ruby из JSON: `{"class": "RPG::Map", …}` становится объектом,
    /// `{"numbered": [...]}` хешем с номерами вместо ключей.
    pub fn ruby(json: &Json, marked: bool) -> Marshal {
        let mut data = Marshal {
            values: Vec::new(),
            symbols: Vec::new(),
            notes: HashMap::new(),
            root: 0,
        };
        data.root = build(&mut data, json, marked);
        data
    }

    fn symbol(data: &mut Marshal, name: &str) -> Symbol {
        let known = data.symbols.iter().position(|s| s == name.as_bytes());
        known.unwrap_or_else(|| {
            data.symbols.push(name.as_bytes().to_vec());
            data.symbols.len() - 1
        })
    }

    fn build(data: &mut Marshal, json: &Json, marked: bool) -> Id {
        let value = match json {
            Json::Null => Value::Nil,
            Json::Bool(value) => Value::Bool(*value),
            Json::Number(number) => {
                let number = number.as_i64().expect("число целое");
                Value::Int(i32::try_from(number).expect("число небольшое"))
            }
            Json::String(text) => {
                let id = data.add(Value::Text(text.clone().into_bytes()));
                if marked {
                    let name = symbol(data, "E");
                    let yes = data.add(Value::Bool(true));
                    data.notes.insert(id, vec![(name, yes)]);
                }
                return id;
            }
            Json::Array(items) => {
                Value::Array(items.iter().map(|item| build(data, item, marked)).collect())
            }
            Json::Object(fields) => {
                if let Some(items) = fields.get("numbered") {
                    let items = items.as_array().expect("это список");
                    let items = items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| {
                            let key = i32::try_from(index + 1).expect("номер небольшой");
                            (data.add(Value::Int(key)), build(data, item, marked))
                        })
                        .collect();
                    Value::Hash(items, None)
                } else {
                    let class = fields["class"].as_str().expect("у объекта есть класс");
                    let class = symbol(data, class);
                    let fields = fields
                        .iter()
                        .filter(|(name, _)| *name != "class")
                        .map(|(name, value)| {
                            (
                                symbol(data, &format!("@{name}")),
                                build(data, value, marked),
                            )
                        })
                        .collect();
                    Value::Object(class, fields)
                }
            }
        };
        data.add(value)
    }

    pub fn command(code: i32, parameters: &Json) -> Json {
        json!({"class": "RPG::EventCommand", "code": code, "indent": 0, "parameters": parameters})
    }

    #[test]
    fn unchanged_json_changes_nothing() {
        for is_xp in [true, false] {
            let json = json!({"class": "RPG::Map", "display_name": "Town", "events": {"numbered": [
                {"class": "RPG::Event", "list": [command(101, &json!(["Hi"])), command(401, &json!(["all"])),
                    command(0, &json!([]))]},
            ]}});
            let data = Marshal::parse(&ruby(&json, true).write()).expect("данные читаются");
            let mut bridge = Bridge::new(data, is_xp);
            let before = bridge.data.write();
            let json = bridge.to_json();
            assert_eq!(json["displayName"], "Town");
            assert_eq!(json["events"][0], Json::Null);
            bridge.apply(&json);
            assert_eq!(bridge.data.write(), before);
        }
    }
}
