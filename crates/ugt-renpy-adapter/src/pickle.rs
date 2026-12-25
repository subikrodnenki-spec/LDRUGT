//! Чтение данных в формате Python pickle.
//!
//! Настоящий pickle при чтении запускает код, который в нём назван. Здесь имена
//! классов остаются просто текстом, поэтому чужой файл ничего не запустит.

use std::collections::HashMap;

/// Место значения в [`Pickle::values`].
pub type Id = usize;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    None,
    Int(i64),
    /// Число, bool или другое значение, которое здесь не нужно.
    Other,
    Text(String),
    Bytes(Vec<u8>),
    /// Список, кортеж или множество.
    List(Vec<Id>),
    Dict(Vec<(Id, Id)>),
    Class(String),
    Object {
        class: Id,
        arguments: Id,
        state: Option<Id>,
    },
}

/// Все значения в том порядке, в котором они записаны.
pub struct Pickle {
    pub values: Vec<Value>,
    pub root: Id,
}

impl Pickle {
    /// `None`, если данные повреждены или формат незнакомый.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        Parser::new(bytes).run()
    }

    pub fn text(&self, id: Id) -> Option<&str> {
        match &self.values[id] {
            Value::Text(text) => Some(text),
            // Строка с пометкой, например `PyExpr`: сам текст идёт первым.
            Value::Object { arguments, .. } => match self.list(*arguments).first() {
                Some(first) => match &self.values[*first] {
                    Value::Text(text) => Some(text),
                    _ => None,
                },
                None => None,
            },
            _ => None,
        }
    }

    pub fn int(&self, id: Id) -> Option<i64> {
        match self.values[id] {
            Value::Int(number) => Some(number),
            _ => None,
        }
    }

    pub fn list(&self, id: Id) -> &[Id] {
        match &self.values[id] {
            Value::List(items) => items,
            _ => &[],
        }
    }

    /// Имя класса объекта, например `renpy.ast.Say`.
    pub fn class(&self, id: Id) -> Option<&str> {
        let class = match &self.values[id] {
            Value::Object { class, .. } => *class,
            Value::Class(_) => id,
            _ => return None,
        };
        match &self.values[class] {
            Value::Class(name) => Some(name),
            _ => None,
        }
    }

    /// Значение поля. Поля лежат словарём, а у классов со `__slots__`
    /// вторым элементом пары.
    pub fn field(&self, id: Id, name: &str) -> Option<Id> {
        let Value::Object {
            state: Some(state), ..
        } = &self.values[id]
        else {
            return None;
        };
        let find = |id: Id| match &self.values[id] {
            Value::Dict(items) => items
                .iter()
                .find(|(key, _)| self.text(*key) == Some(name))
                .map(|(_, value)| *value),
            _ => None,
        };
        find(*state).or_else(|| self.list(*state).iter().find_map(|part| find(*part)))
    }

    /// Состояние объекта, если оно записано списком.
    pub fn state(&self, id: Id) -> &[Id] {
        match &self.values[id] {
            Value::Object {
                state: Some(state), ..
            } => self.list(*state),
            _ => &[],
        }
    }
}

struct Parser<'a> {
    rest: &'a [u8],
    values: Vec<Value>,
    stack: Vec<Id>,
    marks: Vec<usize>,
    memo: HashMap<u64, Id>,
}

impl<'a> Parser<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            rest: bytes,
            values: Vec::new(),
            stack: Vec::new(),
            marks: Vec::new(),
            memo: HashMap::new(),
        }
    }

    fn run(mut self) -> Option<Pickle> {
        loop {
            let code = self.take(1)?[0];
            if code == b'.' {
                let root = self.stack.pop()?;
                return Some(Pickle {
                    values: self.values,
                    root,
                });
            }
            self.step(code)?;
        }
    }

    #[allow(clippy::too_many_lines)] // Одна команда формата, одна строка.
    fn step(&mut self, code: u8) -> Option<()> {
        match code {
            0x80 => drop(self.take(1)?),
            0x95 => drop(self.take(8)?),
            b'N' => self.push(Value::None),
            0x88 | 0x89 => self.push(Value::Other),
            b'K' => self.push_int(1)?,
            b'M' => self.push_int(2)?,
            b'J' => {
                let bytes = self.take(4)?.try_into().ok()?;
                self.push(Value::Int(i32::from_le_bytes(bytes).into()));
            }
            0x8A => {
                let length = self.number(1)?;
                self.long(length)?;
            }
            0x8B => {
                let length = self.number(4)?;
                self.long(length)?;
            }
            b'G' => {
                self.take(8)?;
                self.push(Value::Other);
            }
            b'I' | b'L' | b'F' => {
                let line = self.line()?;
                let number = line.trim_end_matches('L').parse();
                self.push(number.map_or(Value::Other, Value::Int));
            }
            b'X' => self.push_text(4)?,
            0x8C => self.push_text(1)?,
            0x8D => self.push_text(8)?,
            b'U' => self.push_old_text(1)?,
            b'T' => self.push_old_text(4)?,
            b'C' => self.push_bytes(1)?,
            b'B' => self.push_bytes(4)?,
            0x8E => self.push_bytes(8)?,
            b']' | b')' | 0x8F => self.push(Value::List(Vec::new())),
            b'}' => self.push(Value::Dict(Vec::new())),
            b'(' => self.marks.push(self.stack.len()),
            b't' | b'l' | 0x91 => {
                let items = self.marked()?;
                self.push(Value::List(items));
            }
            b'd' => {
                let items = self.marked()?;
                self.push(Value::Dict(pairs(&items)));
            }
            0x85..=0x87 => {
                let length = usize::from(code - 0x84);
                let start = self.stack.len().checked_sub(length)?;
                let items = self.stack.split_off(start);
                self.push(Value::List(items));
            }
            b'a' => {
                let item = self.stack.pop()?;
                self.extend(&[item])?;
            }
            b'e' | 0x90 => {
                let items = self.marked()?;
                self.extend(&items)?;
            }
            b's' => {
                let value = self.stack.pop()?;
                let key = self.stack.pop()?;
                self.insert(&[key, value])?;
            }
            b'u' => {
                let items = self.marked()?;
                self.insert(&items)?;
            }
            b'q' => self.remember(1)?,
            b'r' => self.remember(4)?,
            0x94 => {
                let next = self.memo.len() as u64;
                self.memo.insert(next, *self.stack.last()?);
            }
            b'h' => self.recall(1)?,
            b'j' => self.recall(4)?,
            b'c' => {
                let class = format!("{}.{}", self.line()?, self.line()?);
                self.push(Value::Class(class));
            }
            0x93 => {
                let name = self.stack.pop()?;
                let module = self.stack.pop()?;
                let class = match (&self.values[module], &self.values[name]) {
                    (Value::Text(module), Value::Text(name)) => format!("{module}.{name}"),
                    _ => return None,
                };
                self.push(Value::Class(class));
            }
            b'R' | 0x81 => {
                let arguments = self.stack.pop()?;
                self.create(arguments)?;
            }
            0x92 => {
                self.stack.pop()?;
                let arguments = self.stack.pop()?;
                self.create(arguments)?;
            }
            b'b' => {
                let new = self.stack.pop()?;
                if let Value::Object { state, .. } = &mut self.values[*self.stack.last()?] {
                    *state = Some(new);
                }
            }
            b'0' => drop(self.stack.pop()?),
            b'1' => drop(self.marked()?),
            b'2' => self.stack.push(*self.stack.last()?),
            _ => return None,
        }
        Some(())
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.rest.split_at_checked(length)?;
        self.rest = rest;
        Some(taken)
    }

    /// Число без знака, младшие байты первыми.
    fn number(&mut self, length: usize) -> Option<u64> {
        let bytes = self.take(length)?;
        Some(
            bytes
                .iter()
                .rev()
                .fold(0, |number, byte| number << 8 | u64::from(*byte)),
        )
    }

    fn line(&mut self) -> Option<String> {
        let end = self.rest.iter().position(|byte| *byte == b'\n')?;
        let line = String::from_utf8_lossy(self.take(end)?).into_owned();
        self.take(1)?;
        Some(line)
    }

    fn push(&mut self, value: Value) {
        self.stack.push(self.values.len());
        self.values.push(value);
    }

    fn push_int(&mut self, length: usize) -> Option<()> {
        let number = i64::try_from(self.number(length)?).ok()?;
        self.push(Value::Int(number));
        Some(())
    }

    /// Число любой длины со знаком.
    fn long(&mut self, length: u64) -> Option<()> {
        let bytes = self.take(usize::try_from(length).ok()?)?;
        let value = if bytes.len() > 8 {
            Value::Other
        } else {
            let negative = bytes.last().is_some_and(|byte| byte & 0x80 != 0);
            let mut full = [if negative { 0xFF } else { 0 }; 8];
            full[..bytes.len()].copy_from_slice(bytes);
            Value::Int(i64::from_le_bytes(full))
        };
        self.push(value);
        Some(())
    }

    fn sized(&mut self, length: usize) -> Option<&'a [u8]> {
        let length = usize::try_from(self.number(length)?).ok()?;
        self.take(length)
    }

    fn push_text(&mut self, length: usize) -> Option<()> {
        let bytes = self.sized(length)?;
        self.push(Value::Text(String::from_utf8_lossy(bytes).into_owned()));
        Some(())
    }

    /// Строка Python 2: и текст, и просто байты.
    fn push_old_text(&mut self, length: usize) -> Option<()> {
        let bytes = self.sized(length)?;
        let value = match std::str::from_utf8(bytes) {
            Ok(text) => Value::Text(text.to_owned()),
            Err(_) => Value::Bytes(bytes.to_vec()),
        };
        self.push(value);
        Some(())
    }

    fn push_bytes(&mut self, length: usize) -> Option<()> {
        let bytes = self.sized(length)?.to_vec();
        self.push(Value::Bytes(bytes));
        Some(())
    }

    fn marked(&mut self) -> Option<Vec<Id>> {
        let mark = self.marks.pop()?;
        (mark <= self.stack.len()).then(|| self.stack.split_off(mark))
    }

    /// Дополняет список на вершине. Объектам, похожим на список, содержимое не
    /// нужно.
    fn extend(&mut self, items: &[Id]) -> Option<()> {
        if let Value::List(list) = &mut self.values[*self.stack.last()?] {
            list.extend(items);
        }
        Some(())
    }

    fn insert(&mut self, items: &[Id]) -> Option<()> {
        if let Value::Dict(dict) = &mut self.values[*self.stack.last()?] {
            dict.extend(pairs(items));
        }
        Some(())
    }

    fn remember(&mut self, length: usize) -> Option<()> {
        let key = self.number(length)?;
        self.memo.insert(key, *self.stack.last()?);
        Some(())
    }

    fn recall(&mut self, length: usize) -> Option<()> {
        let key = self.number(length)?;
        self.stack.push(*self.memo.get(&key)?);
        Some(())
    }

    /// Класс лежит на вершине. Списки движка хранятся как обычные, чтобы их
    /// содержимое не потерялось.
    fn create(&mut self, arguments: Id) -> Option<()> {
        let class = self.stack.pop()?;
        let name = match &self.values[class] {
            Value::Class(name) => name.as_str(),
            _ => "",
        };
        let value = if name.ends_with(".RevertableList") || name.ends_with(".list") {
            Value::List(Vec::new())
        } else if name.ends_with(".RevertableDict")
            || name.ends_with(".dict")
            || name.ends_with(".OrderedDict")
        {
            Value::Dict(Vec::new())
        } else {
            Value::Object {
                class,
                arguments,
                state: None,
            }
        };
        self.push(value);
        Some(())
    }
}

fn pairs(items: &[Id]) -> Vec<(Id, Id)> {
    let (pairs, _) = items.as_chunks();
    pairs.iter().map(|[key, value]| (*key, *value)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_objects_are_read() {
        // {"a": [1, -2, None], "b": Имя("текст")} со словарём полей у объекта.
        let mut bytes = b"\x80\x02}(X\x01\x00\x00\x00a](K\x01J\xFE\xFF\xFF\xFFNe".to_vec();
        bytes.extend(b"X\x01\x00\x00\x00bcrenpy.ast\nPyExpr\nX\x02\x00\x00\x00hi\x85\x81");
        bytes.extend(b"N}X\x04\x00\x00\x00nameK\x07s\x86bu.");
        let pickle = Pickle::parse(&bytes).expect("данные читаются");
        let Value::Dict(items) = &pickle.values[pickle.root] else {
            panic!("это словарь");
        };
        let list = pickle.list(items[0].1);
        assert_eq!(pickle.int(list[1]), Some(-2));
        let object = items[1].1;
        assert_eq!(pickle.class(object), Some("renpy.ast.PyExpr"));
        assert_eq!(pickle.text(object), Some("hi"));
        let name = pickle.field(object, "name").expect("поле есть");
        assert_eq!(pickle.int(name), Some(7));
    }

    #[test]
    fn damaged_data_is_refused() {
        for bytes in [
            &b""[..],
            b"\x80\x02}",
            b"X\xFF\xFF\xFF\xFFa.",
            b"h\x05.",
            b"e.",
            b"\xFF.",
        ] {
            assert!(Pickle::parse(bytes).is_none(), "{bytes:?}");
        }
    }
}
