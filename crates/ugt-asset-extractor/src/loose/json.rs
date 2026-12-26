use std::fmt;

use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;

use super::language::{Language, of_label};
use super::{Candidate, Entry, Style, is_id_name, is_identifier, is_service_name, is_value_name};
use crate::FormatError;

/// Поля объекта в том порядке, в котором они записаны, вместе с местом в файле.
struct Fields<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Fields<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Reader;
        impl<'de> Visitor<'de> for Reader {
            type Value = Fields<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("объект")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Fields(fields))
            }
        }
        deserializer.deserialize_map(Reader)
    }
}

pub fn read(body: &str) -> Result<Vec<Candidate>, FormatError> {
    let root: &RawValue = parse(body)?;
    let mut found = Vec::new();
    Walk {
        start: body.as_ptr() as usize,
        found: &mut found,
    }
    .visit(root, &Place::default())?;
    Ok(found)
}

fn parse<'a, T: Deserialize<'a>>(text: &'a str) -> Result<T, FormatError> {
    serde_json::from_str(text).map_err(|error| FormatError::new(format!("ошибка в JSON: {error}")))
}

#[derive(Clone, Default)]
struct Place {
    path: String,
    /// То же место без номеров элементов: у всех элементов списка оно общее.
    column: String,
    /// Имя ближайшего поля.
    name: String,
    language: Option<Language>,
    /// Рядом есть поле с самим текстом, значит `name` здесь только номер.
    has_value: bool,
}

impl Place {
    fn child(&self, part: &str, column: &str) -> Self {
        Self {
            column: format!("{}.{column}", self.column),
            path: if self.path.is_empty() {
                part.to_owned()
            } else {
                format!("{}.{part}", self.path)
            },
            ..self.clone()
        }
    }
}

const LIST: &str = "[]";

/// Поле объектов, которые лежат в списке.
fn is_column(place: &str) -> bool {
    !place.ends_with(LIST) && place.contains(LIST)
}

struct Walk<'a> {
    start: usize,
    found: &'a mut Vec<Candidate>,
}

impl Walk<'_> {
    fn visit(&mut self, value: &RawValue, place: &Place) -> Result<(), FormatError> {
        let raw = value.get();
        match raw.as_bytes().first() {
            Some(b'{') => {
                let Fields(fields) = parse(raw)?;
                let has_value = fields.iter().any(|(name, _)| {
                    is_value_name(name) || of_label(name) == Some(Language::English)
                });
                for (name, value) in &fields {
                    let next = Place {
                        name: name.clone(),
                        language: of_label(name).or(place.language),
                        has_value,
                        ..place.child(name, name)
                    };
                    self.visit(value, &next)?;
                }
            }
            Some(b'[') => {
                let items: Vec<&RawValue> = parse(raw)?;
                for (number, item) in items.into_iter().enumerate() {
                    let part = id(item).unwrap_or_else(|| number.to_string());
                    self.visit(item, &place.child(&part, LIST))?;
                }
            }
            Some(b'"') => {
                let start = raw.as_ptr() as usize - self.start;
                let text: String = parse(raw)?;
                let is_id = is_id_name(&place.name) && place.has_value;
                self.found.push(Candidate {
                    column: is_column(&place.column).then(|| place.column.clone()),
                    is_text: !is_id && !is_service_name(&place.name) && !is_identifier(&text),
                    language: place.language,
                    entry: Entry {
                        key: place.path.clone(),
                        section: place
                            .path
                            .rsplit_once('.')
                            .map(|(section, _)| section.to_owned()),
                        text,
                        range: start..start + raw.len(),
                        style: Style::Json,
                    },
                });
            }
            _ => {}
        }
        Ok(())
    }
}

/// Номер элемента списка, если разработчик его задал.
fn id(item: &RawValue) -> Option<String> {
    let Fields(fields) = serde_json::from_str(item.get()).ok()?;
    let (_, value) = fields.iter().find(|(name, _)| is_id_name(name))?;
    let value: serde_json::Value = serde_json::from_str(value.get()).ok()?;
    match value {
        serde_json::Value::String(text) if !text.is_empty() => Some(format!("#{text}")),
        serde_json::Value::Number(number) => Some(format!("#{number}")),
        _ => None,
    }
}
