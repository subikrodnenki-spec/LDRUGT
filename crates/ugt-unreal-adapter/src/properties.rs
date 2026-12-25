//! Содержимое объектов Unreal Engine 4: свойства с названием, видом и
//! размером. По ним видно, где лежит текст, даже если объект незнакомый.

use crate::asset::{Asset, Object};
use crate::bytes::{Reader, put_string};

/// Найденная строка.
pub struct Found<'a> {
    /// Постоянный номер внутри ресурса: строка таблицы и название свойства.
    pub key: &'a str,
    pub text: &'a str,
    pub kind: Kind<'a>,
}

#[derive(Clone, Copy)]
pub enum Kind<'a> {
    /// Текст для игрока. Перевод к нему может лежать и в `.locres`.
    Text { section: &'a str, key: &'a str },
    /// Просто строка таблицы: это может быть и служебное название.
    Plain { column: &'a str },
}

pub type Edit<'a> = dyn FnMut(Found<'_>) -> Option<String> + 'a;

/// Обходит строки объекта и заменяет те, для которых `edit` вернула перевод.
/// `None`, если менять нечего или объект устроен незнакомо.
pub fn visit(asset: &Asset<'_>, object: &Object, edit: &mut Edit<'_>) -> Option<Vec<u8>> {
    let is_table = object.class == "DataTable";
    let mut walker = Walker {
        names: &asset.names,
        edit,
        is_table,
        is_changed: false,
    };
    let data = &asset.body[object.data.clone()];
    let mut reader = Reader::new(data);
    let mut result = Vec::with_capacity(data.len());
    let mut path = Path::default();
    walker.properties(&mut reader, &mut result, &mut path, 0)?;
    match object.class.as_str() {
        "DataTable" => walker.rows(&mut reader, &mut result)?,
        "StringTable" => walker.words(&mut reader, &mut result)?,
        _ => {}
    }
    result.extend(&data[reader.at..]);
    walker.is_changed.then_some(result)
}

/// Где мы сейчас: полный путь и он же без номеров строк.
#[derive(Default)]
struct Path {
    key: String,
    column: String,
}

impl Path {
    fn enter<T>(&mut self, name: &str, in_column: bool, walk: impl FnOnce(&mut Self) -> T) -> T {
        let (key, column) = (self.key.len(), self.column.len());
        if key > 0 {
            self.key.push('/');
        }
        self.key.push_str(name);
        if in_column {
            self.column.push('/');
            self.column.push_str(name);
        }
        let result = walk(self);
        self.key.truncate(key);
        self.column.truncate(column);
        result
    }
}

/// Сколько байт на самом деле занимает текст. В чужих переводах размер рядом с
/// ним бывает неверным: движок читает сам текст и этого не замечает.
fn text_size(kind: &str, inner: &str, value: &[u8]) -> Option<usize> {
    let mut reader = Reader::new(value);
    let (kind, count) = match kind {
        "ArrayProperty" => (inner, reader.count()?),
        kind => (kind, 1),
    };
    for _ in 0..count {
        match kind {
            "StrProperty" => {
                reader.string()?;
            }
            "TextProperty" => {
                reader.u32()?;
                if reader.byte()? != 0 {
                    return None;
                }
                for _ in 0..3 {
                    reader.string()?;
                }
            }
            _ => return None,
        }
    }
    Some(reader.at)
}

struct Walker<'a, 'b> {
    names: &'a [String],
    edit: &'a mut Edit<'b>,
    is_table: bool,
    is_changed: bool,
}

/// Вложенность, которой в данных игры не бывает.
const DEEPEST: usize = 32;

impl Walker<'_, '_> {
    /// Имя: номер в списке и число, которое дописывается через черту.
    fn name(&self, reader: &mut Reader<'_>) -> Option<String> {
        let name = self.names.get(reader.count()?)?;
        Some(match reader.count()? {
            0 => name.clone(),
            number => format!("{name}_{}", number - 1),
        })
    }

    /// Свойства объекта до пустого имени.
    fn properties(
        &mut self,
        reader: &mut Reader<'_>,
        to: &mut Vec<u8>,
        path: &mut Path,
        depth: usize,
    ) -> Option<()> {
        if depth > DEEPEST {
            return None;
        }
        loop {
            let start = reader.at;
            let name = self.name(reader)?;
            if name == "None" {
                to.extend(&reader.all[start..reader.at]);
                return Some(());
            }
            let kind = self.name(reader)?;
            let size_at = reader.at;
            let size = reader.count()?;
            let index = reader.u32()?;
            let mut inner = String::new();
            match kind.as_str() {
                "StructProperty" => {
                    reader.take(8 + 16)?;
                }
                "BoolProperty" => {
                    reader.take(1)?;
                }
                "ByteProperty" | "EnumProperty" | "SetProperty" => {
                    reader.take(8)?;
                }
                "ArrayProperty" => inner = self.name(reader)?,
                "MapProperty" => {
                    reader.take(16)?;
                }
                _ => {}
            }
            if reader.byte()? != 0 {
                reader.take(16)?;
            }
            let after_tag = reader.at;
            let real_size = text_size(&kind, &inner, &reader.all[after_tag..]);
            let value = reader.take(real_size.unwrap_or(size))?;
            let name = if index == 0 {
                name
            } else {
                format!("{name}[{index}]")
            };
            let new = path.enter(&name, true, |path| {
                self.value(&kind, &inner, value, path, depth)
            });
            let new = new.as_deref().unwrap_or(value);
            to.extend(&reader.all[start..size_at]);
            to.extend(i32::try_from(new.len()).ok()?.to_le_bytes());
            to.extend(&reader.all[size_at + 4..after_tag]);
            to.extend(new);
        }
    }

    /// Новое значение свойства. `None`: оставить старое.
    fn value(
        &mut self,
        kind: &str,
        inner: &str,
        value: &[u8],
        path: &mut Path,
        depth: usize,
    ) -> Option<Vec<u8>> {
        let mut reader = Reader::new(value);
        let mut result = Vec::with_capacity(value.len());
        match (kind, inner) {
            ("ArrayProperty", "StructProperty") => {
                let count = reader.count()?;
                // Перед записями один раз описано, какие они.
                reader.take(8 + 8)?;
                let size_at = reader.at;
                let size = reader.count()?;
                reader.take(4 + 8 + 16)?;
                if reader.byte()? != 0 {
                    reader.take(16)?;
                }
                let start = reader.at;
                if value.len() - start != size {
                    return None;
                }
                result.extend(&value[..start]);
                for index in 0..count {
                    path.enter(&index.to_string(), false, |path| {
                        self.properties(&mut reader, &mut result, path, depth + 1)
                    })?;
                }
                let size = i32::try_from(result.len() - start).ok()?;
                result[size_at..size_at + 4].copy_from_slice(&size.to_le_bytes());
            }
            ("ArrayProperty", "StrProperty" | "TextProperty") => {
                let count = reader.count()?;
                result.extend(&value[..reader.at]);
                for index in 0..count {
                    path.enter(&index.to_string(), false, |path| {
                        self.line(inner, &mut reader, &mut result, path)
                    })?;
                }
            }
            ("StructProperty", _) => {
                self.properties(&mut reader, &mut result, path, depth + 1)?;
            }
            ("StrProperty" | "TextProperty", _) => {
                self.line(kind, &mut reader, &mut result, path)?;
            }
            _ => return None,
        }
        // Незнакомое устройство: лучше ничего не трогать.
        reader.is_done().then_some(result)
    }

    fn line(
        &mut self,
        kind: &str,
        reader: &mut Reader<'_>,
        to: &mut Vec<u8>,
        path: &Path,
    ) -> Option<()> {
        let start = reader.at;
        if kind == "StrProperty" {
            let text = reader.string()?;
            let found = Found {
                key: &path.key,
                text: &text,
                kind: Kind::Plain {
                    column: &path.column,
                },
            };
            let new = if self.is_table {
                (self.edit)(found)
            } else {
                None
            };
            return self.put(new, &reader.all[start..reader.at], to);
        }
        const SAME_FOR_ALL: u32 = 1 << 1;
        let flags = reader.u32()?;
        if reader.byte()? != 0 {
            // Составной или пустой текст: сам по себе он не переводится.
            reader.at = reader.all.len();
            to.extend(&reader.all[start..]);
            return Some(());
        }
        let (section, key) = (reader.string()?, reader.string()?);
        let text_at = reader.at;
        let text = reader.string()?;
        to.extend(&reader.all[start..text_at]);
        let found = Found {
            key: &path.key,
            text: &text,
            kind: Kind::Text {
                section: &section,
                key: &key,
            },
        };
        let new = if flags & SAME_FOR_ALL == 0 {
            (self.edit)(found)
        } else {
            None
        };
        self.put(new, &reader.all[text_at..reader.at], to)
    }

    fn put(&mut self, new: Option<String>, old: &[u8], to: &mut Vec<u8>) -> Option<()> {
        match new {
            Some(text) => {
                self.is_changed = true;
                put_string(to, &text)
            }
            None => {
                to.extend(old);
                Some(())
            }
        }
    }

    /// Строки таблицы данных: имя и свойства.
    fn rows(&mut self, reader: &mut Reader<'_>, to: &mut Vec<u8>) -> Option<()> {
        let start = reader.at;
        if reader.u32()? != 0 {
            reader.take(16)?;
        }
        let count = reader.count()?;
        to.extend(&reader.all[start..reader.at]);
        for _ in 0..count {
            let start = reader.at;
            let name = self.name(reader)?;
            to.extend(&reader.all[start..reader.at]);
            Path::default().enter(&name, false, |path| self.properties(reader, to, path, 0))?;
        }
        Some(())
    }

    /// Таблица строк: ключ и текст.
    fn words(&mut self, reader: &mut Reader<'_>, to: &mut Vec<u8>) -> Option<()> {
        let start = reader.at;
        if reader.u32()? != 0 {
            reader.take(16)?;
        }
        let section = reader.string()?;
        let count = reader.count()?;
        to.extend(&reader.all[start..reader.at]);
        for _ in 0..count {
            let start = reader.at;
            let key = reader.string()?;
            let text_at = reader.at;
            let text = reader.string()?;
            to.extend(&reader.all[start..text_at]);
            let new = (self.edit)(Found {
                key: &key,
                text: &text,
                kind: Kind::Text {
                    section: &section,
                    key: &key,
                },
            });
            self.put(new, &reader.all[text_at..reader.at], to)?;
        }
        Some(())
    }
}
