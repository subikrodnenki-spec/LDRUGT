//! Данные в формате Ruby Marshal: чтение и запись.
//!
//! Настоящий Marshal при чтении создаёт объекты и может запустить код. Здесь
//! классы остаются просто именами.

use std::collections::HashMap;

/// Место значения в [`Marshal::values`].
pub type Id = usize;
/// Место имени в [`Marshal::symbols`].
pub type Symbol = usize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i32),
    Symbol(Symbol),
    Text(Vec<u8>),
    Array(Vec<Id>),
    Hash(Vec<(Id, Id)>, Option<Id>),
    Object(Symbol, Vec<(Symbol, Id)>),
    /// Объект, который класс сохраняет сам: цвет, таблица тайлов.
    Custom(Symbol, Vec<u8>),
    /// Число с точкой или слишком длинное: вид и запись.
    Number(u8, Vec<u8>),
}

pub struct Marshal {
    pub values: Vec<Value>,
    pub symbols: Vec<Vec<u8>>,
    /// Пометки у значения, например кодировка строки.
    pub notes: HashMap<Id, Vec<(Symbol, Id)>>,
    pub root: Id,
}

/// Вложенность, которой в данных игры не бывает.
const DEEPEST: usize = 200;

impl Marshal {
    /// `None`, если данные повреждены или в них есть незнакомое.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let rest = bytes.strip_prefix(&[4, 8])?;
        let mut parser = Parser {
            rest,
            result: Self {
                values: Vec::new(),
                symbols: Vec::new(),
                notes: HashMap::new(),
                root: 0,
            },
            objects: Vec::new(),
            names: Vec::new(),
        };
        parser.result.root = parser.value(0)?;
        parser.rest.is_empty().then_some(parser.result)
    }

    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer {
            source: self,
            bytes: vec![4, 8],
            objects: HashMap::new(),
            symbols: HashMap::new(),
        };
        writer.value(self.root);
        writer.bytes
    }

    pub fn add(&mut self, value: Value) -> Id {
        self.values.push(value);
        self.values.len() - 1
    }

    pub fn name(&self, symbol: Symbol) -> &str {
        std::str::from_utf8(&self.symbols[symbol]).unwrap_or_default()
    }
}

struct Parser<'a> {
    rest: &'a [u8],
    result: Marshal,
    /// Значения, на которые данные могут сослаться, по порядку появления.
    objects: Vec<Id>,
    names: Vec<Symbol>,
}

impl<'a> Parser<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.rest.split_first()?;
        self.rest = rest;
        Some(*first)
    }

    fn int(&mut self) -> Option<i32> {
        let first = i32::from(self.byte()?.cast_signed());
        match first {
            0 => Some(0),
            5.. => Some(first - 5),
            ..=-5 => Some(first + 5),
            _ => {
                let mut bytes = if first > 0 { [0; 4] } else { [0xFF; 4] };
                for byte in bytes.iter_mut().take(first.unsigned_abs() as usize) {
                    *byte = self.byte()?;
                }
                Some(i32::from_le_bytes(bytes))
            }
        }
    }

    fn length(&mut self) -> Option<usize> {
        usize::try_from(self.int()?).ok()
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let length = self.length()?;
        let (taken, rest) = self.rest.split_at_checked(length)?;
        self.rest = rest;
        Some(taken)
    }

    fn symbol(&mut self) -> Option<Symbol> {
        match self.byte()? {
            b':' => {
                let name = self.bytes()?;
                let symbols = &mut self.result.symbols;
                symbols.push(name.to_vec());
                let symbol = symbols.len() - 1;
                self.names.push(symbol);
                Some(symbol)
            }
            b';' => {
                let index = self.length()?;
                self.names.get(index).copied()
            }
            _ => None,
        }
    }

    /// Место для значения, на которое потом можно сослаться.
    fn reserve(&mut self) -> Id {
        let id = self.result.add(Value::Nil);
        self.objects.push(id);
        id
    }

    fn fields(&mut self, depth: usize) -> Option<Vec<(Symbol, Id)>> {
        let count = self.length()?;
        (0..count)
            .map(|_| Some((self.symbol()?, self.value(depth)?)))
            .collect()
    }

    fn value(&mut self, depth: usize) -> Option<Id> {
        if depth > DEEPEST {
            return None;
        }
        let depth = depth + 1;
        let simple = match *self.rest.first()? {
            b':' | b';' => Value::Symbol(self.symbol()?),
            kind => {
                self.byte()?;
                match kind {
                    b'0' => Value::Nil,
                    b'T' => Value::Bool(true),
                    b'F' => Value::Bool(false),
                    b'i' => Value::Int(self.int()?),
                    b'@' => {
                        let index = self.length()?;
                        return self.objects.get(index).copied();
                    }
                    b'I' => {
                        let id = self.value(depth)?;
                        let notes = self.fields(depth)?;
                        self.result.notes.insert(id, notes);
                        return Some(id);
                    }
                    _ => return self.object(kind, depth),
                }
            }
        };
        Some(self.result.add(simple))
    }

    fn object(&mut self, kind: u8, depth: usize) -> Option<Id> {
        let id = self.reserve();
        let value = match kind {
            b'"' => Value::Text(self.bytes()?.to_vec()),
            b'f' => Value::Number(kind, self.bytes()?.to_vec()),
            b'l' => {
                let mut raw = vec![self.byte()?];
                for _ in 0..self.length()?.checked_mul(2)? {
                    raw.push(self.byte()?);
                }
                Value::Number(kind, raw)
            }
            b'[' => {
                let count = self.length()?;
                let items: Option<_> = (0..count).map(|_| self.value(depth)).collect();
                Value::Array(items?)
            }
            b'{' | b'}' => {
                let count = self.length()?;
                let items: Option<_> = (0..count)
                    .map(|_| Some((self.value(depth)?, self.value(depth)?)))
                    .collect();
                let default = if kind == b'}' {
                    Some(self.value(depth)?)
                } else {
                    None
                };
                Value::Hash(items?, default)
            }
            b'o' => {
                let class = self.symbol()?;
                Value::Object(class, self.fields(depth)?)
            }
            b'u' => {
                let class = self.symbol()?;
                Value::Custom(class, self.bytes()?.to_vec())
            }
            _ => return None,
        };
        self.result.values[id] = value;
        Some(id)
    }
}

struct Writer<'a> {
    source: &'a Marshal,
    bytes: Vec<u8>,
    objects: HashMap<Id, usize>,
    symbols: HashMap<&'a [u8], usize>,
}

impl Writer<'_> {
    fn int(&mut self, number: i32) {
        match number {
            0 => self.bytes.push(0),
            1..=122 => self.bytes.extend((number + 5).to_le_bytes().first()),
            -123..=-1 => self.bytes.extend((number - 5).to_le_bytes().first()),
            _ => {
                let bytes = number.to_le_bytes();
                let filler = if number < 0 { 0xFF } else { 0 };
                let length = 4 - bytes.iter().rev().take_while(|b| **b == filler).count();
                let length = length.max(1);
                let sign = if number < 0 { -1 } else { 1 };
                let mark = i8::try_from(length).unwrap_or(4) * sign;
                self.bytes.push(mark.cast_unsigned());
                self.bytes.extend(&bytes[..length]);
            }
        }
    }

    fn length(&mut self, length: usize) {
        self.int(i32::try_from(length).unwrap_or(i32::MAX));
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.length(bytes.len());
        self.bytes.extend(bytes);
    }

    fn symbol(&mut self, symbol: Symbol) {
        let name = self.source.symbols[symbol].as_slice();
        if let Some(index) = self.symbols.get(name).copied() {
            self.bytes.push(b';');
            self.length(index);
        } else {
            self.symbols.insert(name, self.symbols.len());
            self.bytes.push(b':');
            self.raw(name);
        }
    }

    fn fields(&mut self, fields: &[(Symbol, Id)]) {
        self.length(fields.len());
        for (name, value) in fields {
            self.symbol(*name);
            self.value(*value);
        }
    }

    fn value(&mut self, id: Id) {
        let source = self.source;
        match &source.values[id] {
            Value::Nil => return self.bytes.push(b'0'),
            Value::Bool(value) => return self.bytes.push(if *value { b'T' } else { b'F' }),
            Value::Int(number) => {
                self.bytes.push(b'i');
                return self.int(*number);
            }
            Value::Symbol(symbol) => return self.symbol(*symbol),
            _ => {}
        }
        if let Some(index) = self.objects.get(&id).copied() {
            self.bytes.push(b'@');
            return self.length(index);
        }
        self.objects.insert(id, self.objects.len());
        let notes = source.notes.get(&id);
        if notes.is_some() {
            self.bytes.push(b'I');
        }
        self.object(&source.values[id]);
        if let Some(notes) = notes {
            self.fields(notes);
        }
    }

    fn object(&mut self, value: &Value) {
        match value {
            Value::Text(text) => {
                self.bytes.push(b'"');
                self.raw(text);
            }
            Value::Number(kind, raw) => {
                self.bytes.push(*kind);
                if *kind == b'f' {
                    self.raw(raw);
                } else {
                    self.bytes.push(raw[0]);
                    self.length((raw.len() - 1) / 2);
                    self.bytes.extend(&raw[1..]);
                }
            }
            Value::Array(items) => {
                self.bytes.push(b'[');
                self.length(items.len());
                items.iter().for_each(|item| self.value(*item));
            }
            Value::Hash(items, default) => {
                self.bytes.push(if default.is_some() { b'}' } else { b'{' });
                self.length(items.len());
                for (key, value) in items {
                    self.value(*key);
                    self.value(*value);
                }
                default.iter().for_each(|default| self.value(*default));
            }
            Value::Object(class, fields) => {
                self.bytes.push(b'o');
                self.symbol(*class);
                self.fields(fields);
            }
            Value::Custom(class, raw) => {
                self.bytes.push(b'u');
                self.symbol(*class);
                self.raw(raw);
            }
            Value::Nil | Value::Bool(_) | Value::Int(_) | Value::Symbol(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_is_written_back_byte_for_byte() {
        // [1, -300, 70000, :a, :a, "ы" с кодировкой, ссылка на неё, {1 => 1.5}, объект]
        let mut bytes = b"\x04\x08[\x0ei\x06i\xfe\xd4\xfei\x03\x70\x11\x01:\x06a;\0".to_vec();
        bytes.extend(b"I\"\x07\xd1\x8b\x06:\x06ET@\x06{\x06i\x06f\x081.5o:\x06C\x06:\x07@xi\0");
        let data = Marshal::parse(&bytes).expect("данные читаются");
        let Value::Array(items) = &data.values[data.root] else {
            panic!("это список");
        };
        assert_eq!(data.values[items[1]], Value::Int(-300));
        assert_eq!(data.values[items[2]], Value::Int(70000));
        assert_eq!(items[5], items[6], "ссылка ведёт на то же значение");
        assert_eq!(data.write(), bytes);
    }

    #[test]
    fn numbers_of_every_size_survive() {
        for number in [
            0,
            1,
            122,
            123,
            255,
            256,
            65535,
            65536,
            1 << 29,
            -1,
            -123,
            -124,
            -256,
            -257,
            -65536,
            -65537,
            -(1 << 30),
        ] {
            let mut data = Marshal {
                values: vec![Value::Int(number)],
                symbols: Vec::new(),
                notes: HashMap::new(),
                root: 0,
            };
            data = Marshal::parse(&data.write()).expect("данные читаются");
            assert_eq!(data.values[data.root], Value::Int(number));
        }
    }

    #[test]
    fn damaged_data_is_refused() {
        for bytes in [
            &b""[..],
            b"\x04\x08",
            b"\x04\x08[\x06",
            b"\x04\x08@\x06",
            b"\x04\x080x",
            b"\x04\x08c\x06A",
        ] {
            assert!(Marshal::parse(bytes).is_none(), "{bytes:?}");
        }
        let deep = [b"\x04\x08".to_vec(), b"[\x06".repeat(5000)].concat();
        assert!(Marshal::parse(&deep).is_none());
    }
}
