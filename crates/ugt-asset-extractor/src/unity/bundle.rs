use super::reader::Reader;
use super::source::Source;
use crate::FormatError;

const SIGNATURE: &[u8] = b"UnityFS";
const COMPRESSION: u32 = 0x3F;
const INFO_AT_END: u32 = 0x80;
const PADDING_BEFORE_BLOCKS: u32 = 0x200;
/// Китайская сборка Unity умеет шифровать бандлы. Защиту UGT не обходит.
const ENCRYPTED: u32 = 0x1400;
/// Таблицы строк занимают мегабайты. Всё, что больше, скорее всего повреждено.
const MAX_SIZE: usize = 256 << 20;
/// Заголовок бандла вместе с версией движка намного короче.
const HEAD: u64 = 512;

/// Сжатый кусок бандла и его место среди распакованных данных.
pub struct Block {
    pub start: u64,
    pub size: usize,
    pub packed_start: u64,
    pub packed_size: usize,
    pub compression: u32,
}

/// Имя файла внутри бандла и его место среди распакованных данных.
pub struct Entry {
    pub name: String,
    pub start: u64,
    pub size: u64,
}

pub fn is_bundle(start: &[u8]) -> bool {
    start.starts_with(SIGNATURE)
}

/// Оглавление бандла любого размера.
pub fn contents(source: &mut dyn Source) -> Result<(Vec<Block>, Vec<Entry>), FormatError> {
    let head_size = source.size().min(HEAD);
    let head = source.read_at(0, usize::try_from(head_size).unwrap_or(0))?;
    let mut reader = Reader::new(&head, true);
    let header = Header::read(&mut reader)?;
    let (info_start, mut blocks_start) = if header.flags & INFO_AT_END == 0 {
        (reader.position(), reader.position() + header.packed)
    } else {
        let at_end = source.size().checked_sub(header.packed as u64);
        let start = at_end.ok_or_else(|| FormatError::new("файл обрывается"))?;
        (
            usize::try_from(start).unwrap_or(usize::MAX),
            reader.position(),
        )
    };
    if header.flags & PADDING_BEFORE_BLOCKS != 0 {
        blocks_start = blocks_start.next_multiple_of(16);
    }
    let info = source.read_at(info_start as u64, header.packed)?;
    let info = unpack(&info, header.unpacked, header.flags & COMPRESSION)?;
    let mut info = Reader::new(&info, true);
    info.take(16)?;
    let (mut start, mut packed_start) = (0, blocks_start as u64);
    let mut blocks = Vec::new();
    for _ in 0..info.size()? {
        let size = info.size()?;
        let packed_size = info.size()?;
        blocks.push(Block {
            start,
            size,
            packed_start,
            packed_size,
            compression: u32::from(info.u16()?) & COMPRESSION,
        });
        start += size as u64;
        packed_start += packed_size as u64;
    }
    let mut entries = Vec::new();
    for _ in 0..info.size()? {
        let start = info.long_size()? as u64;
        let size = info.long_size()? as u64;
        info.u32()?;
        let name = String::from_utf8_lossy(info.zero_ended()?).into_owned();
        entries.push(Entry { name, start, size });
    }
    Ok((blocks, entries))
}

struct Header {
    size: usize,
    packed: usize,
    unpacked: usize,
    flags: u32,
}

impl Header {
    fn read(reader: &mut Reader<'_>) -> Result<Self, FormatError> {
        if reader.zero_ended()? != SIGNATURE {
            return Err(FormatError::new("это не бандл UnityFS"));
        }
        let version = reader.u32()?;
        if !(6..=8).contains(&version) {
            return Err(FormatError::new(format!(
                "бандлы версии {version} не поддерживаются"
            )));
        }
        reader.zero_ended()?;
        reader.zero_ended()?;
        let size = reader.long_size()?;
        let packed = reader.size()?;
        let unpacked = reader.size()?;
        let flags = reader.u32()?;
        if flags & ENCRYPTED != 0 {
            return Err(FormatError::new("бандл зашифрован"));
        }
        if version >= 7 {
            reader.align(16)?;
        }
        Ok(Self {
            size,
            packed,
            unpacked,
            flags,
        })
    }
}

/// Файлы, упакованные в бандл `UnityFS`.
pub fn files(bytes: &[u8]) -> Result<Vec<Vec<u8>>, FormatError> {
    let mut reader = Reader::new(bytes, true);
    let Header {
        size,
        packed,
        unpacked,
        flags,
    } = Header::read(&mut reader)?;
    if size != bytes.len() {
        return Err(FormatError::new("размер бандла не совпадает с записанным"));
    }
    let info = if flags & INFO_AT_END == 0 {
        reader.take(packed)?
    } else {
        let start = bytes.len().checked_sub(packed);
        start
            .and_then(|start| bytes.get(start..))
            .ok_or_else(|| FormatError::new("файл обрывается"))?
    };
    if flags & PADDING_BEFORE_BLOCKS != 0 {
        reader.align(16)?;
    }
    let info = unpack(info, unpacked, flags & COMPRESSION)?;
    unpack_files(&info, &mut reader)
}

fn unpack_files(info: &[u8], blocks: &mut Reader<'_>) -> Result<Vec<Vec<u8>>, FormatError> {
    let mut info = Reader::new(info, true);
    info.take(16)?;
    let mut data = Vec::new();
    for _ in 0..info.size()? {
        let unpacked = info.size()?;
        let packed = info.size()?;
        let flags = u32::from(info.u16()?);
        if data.len().saturating_add(unpacked) > MAX_SIZE {
            return Err(FormatError::new("бандл слишком большой для таблицы строк"));
        }
        data.extend(unpack(blocks.take(packed)?, unpacked, flags & COMPRESSION)?);
    }
    let mut files = Vec::new();
    for _ in 0..info.size()? {
        let start = info.long_size()?;
        let size = info.long_size()?;
        info.u32()?;
        info.zero_ended()?;
        let file = start
            .checked_add(size)
            .and_then(|end| data.get(start..end))
            .ok_or_else(|| FormatError::new("файл обрывается"))?;
        files.push(file.to_vec());
    }
    Ok(files)
}

pub fn unpack(bytes: &[u8], size: usize, compression: u32) -> Result<Vec<u8>, FormatError> {
    if size > MAX_SIZE {
        return Err(FormatError::new("бандл слишком большой для таблицы строк"));
    }
    let unpacked = match compression {
        0 => bytes.to_vec(),
        2 | 3 => lz4_flex::block::decompress(bytes, size)
            .map_err(|error| FormatError::new(format!("сжатые данные повреждены: {error}")))?,
        1 => return Err(FormatError::new("сжатие LZMA не поддерживается")),
        _ => return Err(FormatError::new("неизвестный способ сжатия")),
    };
    if unpacked.len() != size {
        return Err(FormatError::new("сжатые данные повреждены"));
    }
    Ok(unpacked)
}
