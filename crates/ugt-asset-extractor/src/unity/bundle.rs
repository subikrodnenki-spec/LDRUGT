use super::reader::Reader;
use crate::FormatError;

const SIGNATURE: &[u8] = b"UnityFS";
const COMPRESSION: u32 = 0x3F;
const INFO_AT_END: u32 = 0x80;
const PADDING_BEFORE_BLOCKS: u32 = 0x200;
/// Китайская сборка Unity умеет шифровать бандлы. Защиту UGT не обходит.
const ENCRYPTED: u32 = 0x1400;
/// Таблицы строк занимают мегабайты. Всё, что больше, скорее всего повреждено.
const MAX_SIZE: usize = 256 << 20;

/// Файлы, упакованные в бандл `UnityFS`.
pub fn files(bytes: &[u8]) -> Result<Vec<Vec<u8>>, FormatError> {
    let mut reader = Reader::new(bytes, true);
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
    if reader.long_size()? != bytes.len() {
        return Err(FormatError::new("размер бандла не совпадает с записанным"));
    }
    let packed = reader.size()?;
    let unpacked = reader.size()?;
    let flags = reader.u32()?;
    if flags & ENCRYPTED != 0 {
        return Err(FormatError::new("бандл зашифрован"));
    }
    if version >= 7 {
        reader.align(16)?;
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

fn unpack(bytes: &[u8], size: usize, compression: u32) -> Result<Vec<u8>, FormatError> {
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
