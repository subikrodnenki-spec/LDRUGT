//! Архив `.pck`: список файлов игры и их содержимое. Иногда он приклеен к
//! концу самой программы.

use ugt_core::{GameFiles, InspectError};

const MAGIC: &[u8] = b"GDPC";
/// Список файлов бывает большим, но не бесконечным.
const MAX_LIST: usize = 1 << 28;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    offset: u64,
    pub size: u64,
    is_encrypted: bool,
}

pub struct Archive<'a> {
    files: &'a dyn GameFiles,
    path: String,
    /// Версия движка: `[4, 6, 3]`.
    pub engine: [u32; 3],
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Damaged,
    Encrypted,
    /// Архив сделан более новым движком.
    Unknown,
}

impl Problem {
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Damaged => "архив игры повреждён или защищён, прочитать из него текст нельзя",
            Self::Encrypted => "файлы игры зашифрованы разработчиком, а защиту LDRUGT не обходит",
            Self::Unknown => "архив игры сделан новой версией Godot, LDRUGT её пока не знает",
        }
    }
}

/// Где начинается архив внутри файла.
pub fn start(files: &dyn GameFiles, path: &str) -> Result<Option<u64>, InspectError> {
    if files.read_part(path, 0, 4)? == MAGIC {
        return Ok(Some(0));
    }
    let size = files.size(path)?;
    let Some(tail_at) = size.checked_sub(12) else {
        return Ok(None);
    };
    let tail = files.read_part(path, tail_at, 12)?;
    if tail.get(8..) != Some(MAGIC) {
        return Ok(None);
    }
    let length = number(&tail, 0, 8).unwrap_or(u64::MAX);
    let Some(start) = tail_at.checked_sub(length) else {
        return Ok(None);
    };
    Ok((files.read_part(path, start, 4)? == MAGIC).then_some(start))
}

fn number(bytes: &[u8], at: usize, length: usize) -> Option<u64> {
    let bytes = bytes.get(at..at.checked_add(length)?)?;
    Some(
        bytes
            .iter()
            .rev()
            .fold(0, |value, byte| value << 8 | u64::from(*byte)),
    )
}

struct Header {
    version: u64,
    engine: [u32; 3],
    base: u64,
    /// Где начинается список файлов.
    list: u64,
}

fn header(bytes: &[u8], start: u64) -> Option<Result<Header, Problem>> {
    let field = |index: usize| number(bytes, index * 4, 4);
    let version = field(1)?;
    let mut engine = [0; 3];
    for (index, part) in engine.iter_mut().enumerate() {
        *part = u32::try_from(field(index + 2)?).ok()?;
    }
    let (base, list) = match version {
        1 => (0, 84),
        2 | 3 => {
            let flags = field(5)?;
            if flags & 1 != 0 {
                return Some(Err(Problem::Encrypted));
            }
            let base = number(bytes, 24, 8)?;
            let is_relative = version == 3 || flags & 2 != 0;
            let list = if version == 3 {
                number(bytes, 32, 8)?
            } else {
                96
            };
            (
                if is_relative {
                    base.checked_add(start)?
                } else {
                    base
                },
                list,
            )
        }
        _ => return Some(Err(Problem::Unknown)),
    };
    Some(Ok(Header {
        version,
        engine,
        base,
        list: list.checked_add(start)?,
    }))
}

impl<'a> Archive<'a> {
    pub fn open(
        files: &'a dyn GameFiles,
        path: &str,
    ) -> Result<Result<Self, Problem>, InspectError> {
        let Some(start) = start(files, path)? else {
            return Ok(Err(Problem::Damaged));
        };
        let header = match header(&files.read_part(path, start, 112)?, start) {
            Some(Ok(header)) => header,
            Some(Err(problem)) => return Ok(Err(problem)),
            None => return Ok(Err(Problem::Damaged)),
        };
        // Длина списка нигде не записана: читаем всё больше, пока не хватит.
        let size = files.size(path)?;
        let mut length = 1 << 20;
        let entries = loop {
            let list = files.read_part(path, header.list, length)?;
            if let Some(entries) = entries(&list, &header, size) {
                break entries;
            }
            if list.len() < length || length >= MAX_LIST {
                return Ok(Err(Problem::Damaged));
            }
            length *= 4;
        };
        Ok(Ok(Self {
            files,
            path: path.to_owned(),
            engine: header.engine,
            entries,
        }))
    }

    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.name == name)
    }

    pub fn read(&self, entry: &Entry) -> Result<Result<Vec<u8>, Problem>, InspectError> {
        if entry.is_encrypted {
            return Ok(Err(Problem::Encrypted));
        }
        let Ok(size) = usize::try_from(entry.size) else {
            return Ok(Err(Problem::Damaged));
        };
        let bytes = self.files.read_part(&self.path, entry.offset, size)?;
        Ok(if bytes.len() == size {
            Ok(bytes)
        } else {
            Err(Problem::Damaged)
        })
    }
}

/// `None`: список обрывается или в нём ерунда.
fn entries(list: &[u8], header: &Header, archive_size: u64) -> Option<Vec<Entry>> {
    let count = number(list, 0, 4)?;
    let mut at = 4;
    let mut entries = Vec::new();
    for _ in 0..count {
        let length = usize::try_from(number(list, at, 4)?).ok()?;
        at += 4;
        let name = list.get(at..at.checked_add(length)?)?;
        at += length;
        let name = String::from_utf8_lossy(name);
        let name = name.trim_end_matches('\0');
        let offset = number(list, at, 8)?.checked_add(header.base)?;
        let size = number(list, at + 8, 8)?;
        // После размера идёт сумма MD5, а с Godot 4 ещё и пометки.
        at += 32;
        let mut flags = 0;
        if header.version > 1 {
            flags = number(list, at, 4)?;
            at += 4;
        }
        // Удалённые файлы и заплатки к прежней версии здесь не нужны.
        if flags & !1 != 0 || offset.checked_add(size)? > archive_size {
            continue;
        }
        entries.push(Entry {
            name: name.strip_prefix("res://").unwrap_or(name).to_owned(),
            offset,
            size,
            is_encrypted: flags & 1 != 0,
        });
    }
    Some(entries)
}

#[cfg(test)]
pub mod tests {
    use std::fs;

    use super::*;
    use ugt_core::DiskFiles;

    /// Архив нужной версии. `flags` относятся к каждому файлу.
    pub fn pack(version: u32, files: &[(&str, &[u8])], flags: u32) -> Vec<u8> {
        let mut head = MAGIC.to_vec();
        let major = if version == 1 { 3 } else { 4 };
        for part in [version, major, 2, 1] {
            head.extend(part.to_le_bytes());
        }
        let list_size: usize = files
            .iter()
            .map(|(name, _)| 4 + name.len() + 3 + 32 + if version > 1 { 4 } else { 0 })
            .sum::<usize>()
            + 4;
        let head_size = match version {
            1 => 84,
            2 => 96,
            _ => 112,
        };
        let base = head_size + list_size;
        let own_base = if version == 1 { base } else { 0 };
        let mut list = u32::try_from(files.len())
            .expect("мало")
            .to_le_bytes()
            .to_vec();
        let mut body = Vec::new();
        for (name, bytes) in files {
            let length = u32::try_from(name.len() + 3).expect("мало");
            list.extend(length.to_le_bytes());
            list.extend(name.as_bytes());
            list.extend([0; 3]);
            list.extend(((own_base + body.len()) as u64).to_le_bytes());
            list.extend((bytes.len() as u64).to_le_bytes());
            list.extend([0; 16]);
            if version > 1 {
                list.extend(flags.to_le_bytes());
            }
            body.extend(*bytes);
        }
        if version > 1 {
            head.extend(2_u32.to_le_bytes());
            head.extend((base as u64).to_le_bytes());
        }
        if version > 2 {
            head.extend((head_size as u64).to_le_bytes());
        }
        head.resize(head_size, 0);
        [head, list, body].concat()
    }

    fn open(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, Problem> {
        let dir = tempfile::tempdir().expect("временная папка");
        fs::write(dir.path().join("Game.pck"), bytes).expect("файл пишется");
        let files = DiskFiles { root: dir.path() };
        let archive = Archive::open(&files, "Game.pck").expect("файл читается")?;
        archive
            .entries
            .iter()
            .map(|entry| {
                let bytes = archive.read(entry).expect("файл читается")?;
                Ok((entry.name.clone(), bytes))
            })
            .collect()
    }

    #[test]
    fn every_version_is_read() {
        let expected = vec![
            ("a.scn".to_owned(), b"first".to_vec()),
            ("b/c.res".to_owned(), b"second".to_vec()),
        ];
        for version in [1, 2, 3] {
            let bytes = pack(
                version,
                &[("res://a.scn", b"first"), ("b/c.res", b"second")],
                0,
            );
            assert_eq!(open(&bytes).as_ref(), Ok(&expected), "{version}");
        }
        // Архив внутри программы.
        for version in [2, 3] {
            let bytes = pack(version, &[("a.scn", b"first"), ("b/c.res", b"second")], 0);
            let length = (bytes.len() as u64).to_le_bytes();
            let program = [b"MZ program", &bytes[..], &length, MAGIC].concat();
            assert_eq!(open(&program).as_ref(), Ok(&expected), "{version}");
        }
    }

    #[test]
    fn damaged_and_protected_archives_are_refused() {
        let bytes = pack(3, &[("a.scn", b"first")], 0);
        assert_eq!(open(b"nothing"), Err(Problem::Damaged));
        assert_eq!(open(&bytes[..120]), Err(Problem::Damaged));
        assert_eq!(open(&pack(3, &[("a", b"b")], 1)), Err(Problem::Encrypted));
        let mut hidden = bytes.clone();
        hidden[20] |= 1;
        assert_eq!(open(&hidden), Err(Problem::Encrypted));
        let mut newer = bytes;
        newer[4] = 9;
        assert_eq!(open(&newer), Err(Problem::Unknown));
    }
}
