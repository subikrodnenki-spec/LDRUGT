//! Файл `data.win`: разделы с четырёхбуквенными именами, один за другим. Места
//! внутри записаны от начала файла, а не раздела.

use ugt_core::{GameFiles, InspectError};

pub const FILE: &str = "data.win";
const MAX_SECTIONS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Section {
    pub name: [u8; 4],
    /// Где начинается содержимое.
    pub start: usize,
    pub size: usize,
}

impl Section {
    pub const fn end(&self) -> usize {
        self.start + self.size
    }
}

pub fn number(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
}

pub fn short(bytes: &[u8], at: usize) -> Option<u16> {
    let bytes = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

/// Записывает число на место прежнего.
pub fn put(bytes: &mut [u8], at: usize, value: usize) -> Option<()> {
    let value = u32::try_from(value).ok()?.to_le_bytes();
    bytes
        .get_mut(at..at.checked_add(4)?)?
        .copy_from_slice(&value);
    Some(())
}

/// Оглавление файла. `None`: это не файл GameMaker или он повреждён.
pub fn sections(files: &dyn GameFiles) -> Result<Option<Vec<Section>>, InspectError> {
    let size = files.size(FILE)?;
    if !files.read_part(FILE, 0, 4)?.starts_with(b"FORM") {
        return Ok(None);
    }
    let mut found = Vec::new();
    let mut at = 8_u64;
    while at < size {
        let header = files.read_part(FILE, at, 8)?;
        let Some(length) = number(&header, 4) else {
            return Ok(None);
        };
        let start = at + 8;
        at = start + length as u64;
        let Ok(start) = usize::try_from(start) else {
            return Ok(None);
        };
        if at > size || found.len() == MAX_SECTIONS {
            return Ok(None);
        }
        found.push(Section {
            name: [header[0], header[1], header[2], header[3]],
            start,
            size: length,
        });
    }
    Ok(Some(found))
}

pub fn find(sections: &[Section], name: [u8; 4]) -> Option<Section> {
    sections
        .iter()
        .find(|section| section.name == name)
        .copied()
}

/// Раздел, прочитанный отдельно от остального файла.
pub struct Part {
    pub start: usize,
    pub bytes: Vec<u8>,
}

impl Part {
    pub fn read(files: &dyn GameFiles, section: Section) -> Result<Self, InspectError> {
        Ok(Self {
            start: section.start,
            bytes: files.read_part(FILE, section.start as u64, section.size)?,
        })
    }

    /// Число по месту от начала файла.
    pub fn number(&self, at: usize) -> Option<usize> {
        number(&self.bytes, at.checked_sub(self.start)?)
    }

    /// Места записей из списка в начале раздела.
    pub fn list(&self) -> Option<Vec<usize>> {
        let count = number(&self.bytes, 0)?;
        if count > self.bytes.len() / 4 {
            return None;
        }
        (0..count)
            .map(|index| number(&self.bytes, 4 + index * 4))
            .collect()
    }

    /// Строка, перед которой записана её длина.
    pub fn text(&self, at: usize) -> Option<&str> {
        let at = at.checked_sub(self.start)?;
        let length = number(&self.bytes, at.checked_sub(4)?)?;
        std::str::from_utf8(self.bytes.get(at..at.checked_add(length)?)?).ok()
    }
}
