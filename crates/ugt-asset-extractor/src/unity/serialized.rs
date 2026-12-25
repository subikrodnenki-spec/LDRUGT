//! Файл с объектами Unity. Устройство каждого объекта описано в самом файле
//! (type tree), поэтому поля читаются по именам и не зависят от версии
//! движка. Если описания нет, UGT не гадает и считает файл непонятным.

use super::reader::Reader;
use crate::FormatError;

/// Версии формата от Unity 2017 до Unity 6.
const VERSIONS: std::ops::RangeInclusive<u32> = 17..=22;
const MONO_BEHAVIOUR: i32 = 114;
/// Имена из общего словаря Unity записаны как номер места в нём.
const COMMON: u32 = 0x8000_0000;
const COMMON_NAMES: [(u32, &str); 2] = [(427, "m_Name"), (840, "string")];
const ALIGN: i32 = 0x4000;
const IS_ARRAY: u8 = 1;
/// Глубже этого устроены только повреждённые файлы.
const MAX_LEVEL: u8 = 32;

/// Значение поля. Числа с точкой и слишком длинные поля пропускаются.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Number(i64),
    Text(String),
    List(Vec<Value>),
    Fields(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, name: &str) -> Option<&Self> {
        match self {
            Self::Fields(fields) => fields.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<i64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub fn list(&self) -> Option<&[Self]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }
}

struct Node {
    level: u8,
    is_array: bool,
    is_text: bool,
    name: String,
    size: i32,
    align: bool,
}

pub struct SerializedFile<'a> {
    types: Vec<Vec<Node>>,
    /// Номер типа и содержимое.
    objects: Vec<(usize, &'a [u8])>,
}

impl<'a> SerializedFile<'a> {
    /// `None`: это не файл с объектами.
    pub fn parse(bytes: &'a [u8]) -> Result<Option<Self>, FormatError> {
        let mut reader = Reader::new(bytes, true);
        let header = (|| {
            reader.u32()?;
            let size = reader.u32()? as usize;
            let version = reader.u32()?;
            let data = reader.u32()? as usize;
            let big_endian = reader.u8()? != 0;
            reader.take(3)?;
            if version < 22 {
                return Ok::<_, FormatError>((size, version, data, big_endian));
            }
            reader.u32()?;
            let size = reader.long_size()?;
            let data = reader.long_size()?;
            reader.i64()?;
            Ok((size, version, data, big_endian))
        })();
        let Ok((size, version, data, big_endian)) = header else {
            return Ok(None);
        };
        if size != bytes.len() {
            return Ok(None);
        }
        if !VERSIONS.contains(&version) {
            return Err(FormatError::new(format!(
                "файлы Unity версии {version} не поддерживаются"
            )));
        }
        if big_endian {
            return Err(FormatError::new("это файл не для Windows"));
        }
        reader.set_big_endian(false);
        reader.zero_ended()?;
        reader.i32()?;
        if reader.u8()? == 0 {
            return Err(FormatError::new("в бандле нет описания полей"));
        }
        let mut types = Vec::new();
        for _ in 0..reader.size()? {
            types.push(read_type(&mut reader, version)?);
        }
        let mut objects = Vec::new();
        for _ in 0..reader.size()? {
            reader.align(4)?;
            reader.i64()?;
            let start = if version >= 22 {
                reader.long_size()?
            } else {
                reader.u32()? as usize
            };
            let size = reader.u32()? as usize;
            let kind = reader.size()?;
            let content = data
                .checked_add(start)
                .and_then(|start| Some(start..start.checked_add(size)?))
                .and_then(|range| bytes.get(range))
                .ok_or_else(|| FormatError::new("файл обрывается"))?;
            objects.push((kind, content));
        }
        Ok(Some(Self { types, objects }))
    }

    /// Объекты, у которых есть поле с таким именем. Читаются поля до него
    /// включительно: дальше лежат служебные ссылки.
    pub fn objects_with(&self, field: &str) -> Result<Vec<Value>, FormatError> {
        let mut found = Vec::new();
        for (kind, content) in &self.objects {
            let nodes = self
                .types
                .get(*kind)
                .ok_or_else(|| FormatError::new("у объекта неизвестный тип"))?;
            let Some(last) = nodes
                .iter()
                .position(|node| node.level == 1 && node.name == field)
            else {
                continue;
            };
            let mut reader = Reader::new(content, false);
            let mut fields = Vec::new();
            let mut place = 1;
            while place <= last {
                let (value, next) = read_value(nodes, place, &mut reader)?;
                fields.push((nodes[place].name.clone(), value));
                place = next;
            }
            found.push(Value::Fields(fields));
        }
        Ok(found)
    }
}

fn read_type(reader: &mut Reader<'_>, version: u32) -> Result<Vec<Node>, FormatError> {
    let class = reader.i32()?;
    reader.u8()?;
    reader.u16()?;
    if class == MONO_BEHAVIOUR {
        reader.take(16)?;
    }
    reader.take(16)?;
    let count = reader.size()?;
    let names_size = reader.size()?;
    let node_size = if version >= 19 { 32 } else { 24 };
    let size = count
        .checked_mul(node_size)
        .ok_or_else(|| FormatError::new("в файле неверный размер"))?;
    let mut raw = reader.clone();
    reader.take(size)?;
    let names = reader.take(names_size)?;
    let mut nodes = Vec::with_capacity(count);
    for _ in 0..count {
        raw.u16()?;
        let level = raw.u8()?;
        let flags = raw.u8()?;
        let kind = name(names, raw.u32()?)?;
        let field = name(names, raw.u32()?)?;
        let size = raw.i32()?;
        raw.i32()?;
        let meta = raw.i32()?;
        if version >= 19 {
            raw.i64()?;
        }
        nodes.push(Node {
            level,
            is_array: flags & IS_ARRAY != 0,
            is_text: kind == "string",
            name: field,
            size,
            align: meta & ALIGN != 0,
        });
    }
    if version >= 21 {
        let dependencies = reader.size()?;
        for _ in 0..dependencies {
            reader.i32()?;
        }
    }
    Ok(nodes)
}

fn name(names: &[u8], offset: u32) -> Result<String, FormatError> {
    if offset & COMMON != 0 {
        let known = COMMON_NAMES
            .iter()
            .find(|(place, _)| *place == offset & !COMMON);
        // Остальные общие имена для чтения таблиц не нужны.
        return Ok(known.map_or_else(String::new, |(_, name)| (*name).to_owned()));
    }
    let rest = names
        .get(offset as usize..)
        .ok_or_else(|| FormatError::new("в описании полей нет имени"))?;
    let mut reader = Reader::new(rest, true);
    Ok(String::from_utf8_lossy(reader.zero_ended()?).into_owned())
}

/// Читает поле и возвращает номер следующего поля того же уровня.
fn read_value(
    nodes: &[Node],
    place: usize,
    reader: &mut Reader<'_>,
) -> Result<(Value, usize), FormatError> {
    let node = &nodes[place];
    if node.level > MAX_LEVEL {
        return Err(FormatError::new("описание полей повреждено"));
    }
    let end = nodes[place + 1..]
        .iter()
        .position(|next| next.level <= node.level)
        .map_or(nodes.len(), |length| place + 1 + length);
    let value = if node.is_text {
        let length = reader.size()?;
        let text = String::from_utf8(reader.take(length)?.to_vec())
            .map_err(|_| FormatError::new("в таблице текст в неизвестной кодировке"))?;
        reader.align(4)?;
        Value::Text(text)
    } else if node.is_array {
        // Внутри массива два поля: количество и вид одного элемента.
        let item = place + 2;
        if item >= end {
            return Err(FormatError::new("описание полей повреждено"));
        }
        let count = reader.size()?;
        if count > reader.left() {
            return Err(FormatError::new("файл обрывается"));
        }
        let mut items = Vec::new();
        for _ in 0..count {
            items.push(read_value(nodes, item, reader)?.0);
        }
        Value::List(items)
    } else if place + 1 == end {
        let size = usize::try_from(node.size)
            .map_err(|_| FormatError::new("описание полей повреждено"))?;
        let bytes = reader.take(size)?;
        Value::Number(match *bytes {
            [a, b, c, d] => i32::from_le_bytes([a, b, c, d]).into(),
            [a, b, c, d, e, f, g, h] => i64::from_le_bytes([a, b, c, d, e, f, g, h]),
            [a] => a.into(),
            _ => 0,
        })
    } else {
        let mut fields = Vec::new();
        let mut child = place + 1;
        while child < end {
            let (value, next) = read_value(nodes, child, reader)?;
            fields.push((nodes[child].name.clone(), value));
            child = next;
        }
        // `vector` хранит один массив: лишний уровень не нужен.
        match fields.as_mut_slice() {
            [(_, Value::List(items))] => Value::List(std::mem::take(items)),
            _ => Value::Fields(fields),
        }
    };
    if node.align {
        reader.align(4)?;
    }
    Ok((value, end))
}
