//! Распаковка LZO1X: так сжаты ресурсы игр на Unreal Engine 3.

/// Кусок файла в начале метки с суммой и размерами частей.
const TAG: u32 = 0x9E2A_83C1;
/// Больше одного куска игры не бывает: защита от испорченных файлов.
const LARGEST: usize = 512 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Packing {
    Zlib,
    Lzo,
}

/// Распаковывает кусок, который начинается с позиции `start`.
pub fn unpack(bytes: &[u8], start: usize, packing: Packing) -> Option<Vec<u8>> {
    if number(bytes, start)? != TAG {
        return None;
    }
    let block = size(bytes, start + 4)?;
    let total = size(bytes, start + 12)?;
    if block == 0 || total > LARGEST {
        return None;
    }
    let count = total.div_ceil(block);
    let mut at = start + 16 + 8 * count;
    let mut out = Vec::with_capacity(total);
    for index in 0..count {
        let packed = size(bytes, start + 16 + 8 * index)?;
        let full = size(bytes, start + 20 + 8 * index)?;
        let part = bytes.get(at..at.checked_add(packed)?)?;
        match packing {
            Packing::Lzo => lzo(part, full, &mut out)?,
            Packing::Zlib => {
                use std::io::Read;
                let before = out.len();
                flate2::read::ZlibDecoder::new(part)
                    .take(full as u64)
                    .read_to_end(&mut out)
                    .ok()?;
                (out.len() - before == full).then_some(())?;
            }
        }
        at += packed;
    }
    (out.len() == total).then_some(out)
}

/// Сжат ли весь файл целиком.
pub fn is_packed(bytes: &[u8]) -> bool {
    number(bytes, 0) == Some(TAG) && number(bytes, 4) == Some(0x2_0000)
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let part = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(part.try_into().ok()?))
}

fn size(bytes: &[u8], at: usize) -> Option<usize> {
    usize::try_from(number(bytes, at)?).ok()
}

struct Input<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Input<'a> {
    fn byte(&mut self) -> Option<usize> {
        let byte = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(usize::from(byte))
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let part = self.bytes.get(self.at..self.at.checked_add(length)?)?;
        self.at += length;
        Some(part)
    }

    /// Длина, которая не поместилась в сам код.
    fn long(&mut self, base: usize) -> Option<usize> {
        let mut length = base;
        loop {
            match self.byte()? {
                0 => length += 255,
                byte => return Some(length + byte),
            }
        }
    }
}

/// Распаковывает один блок и дописывает его к `out`.
fn lzo(packed: &[u8], full: usize, out: &mut Vec<u8>) -> Option<()> {
    let begin = out.len();
    let mut input = Input {
        bytes: packed,
        at: 0,
    };
    // Сколько байтов скопировано без изменений перед этим кодом, не больше 4.
    let mut literals = 0;
    if let Some(&first) = packed.first()
        && first > 17
    {
        input.at = 1;
        let length = usize::from(first) - 17;
        out.extend_from_slice(input.take(length)?);
        literals = length.min(4);
    }
    loop {
        let code = input.byte()?;
        let (length, distance, tail) = match code {
            0..16 if literals == 0 => {
                let length = if code == 0 { input.long(18)? } else { code + 3 };
                out.extend_from_slice(input.take(length)?);
                literals = 4;
                continue;
            }
            0..16 => {
                let (length, base) = if literals == 4 { (3, 2049) } else { (2, 1) };
                (length, (input.byte()? << 2) + (code >> 2) + base, code & 3)
            }
            16..32 => {
                let length = match code & 7 {
                    0 => input.long(7)?,
                    short => short,
                } + 2;
                let low = input.byte()? | input.byte()? << 8;
                let distance = 16384 + ((code & 8) << 11) + (low >> 2);
                if distance == 16384 {
                    break;
                }
                (length, distance, low & 3)
            }
            32..64 => {
                let length = match code & 31 {
                    0 => input.long(31)?,
                    short => short,
                } + 2;
                let low = input.byte()? | input.byte()? << 8;
                (length, (low >> 2) + 1, low & 3)
            }
            _ => {
                let length = if code < 128 {
                    3 + ((code >> 5) & 1)
                } else {
                    5 + ((code >> 5) & 3)
                };
                let distance = (input.byte()? << 3) + ((code >> 2) & 7) + 1;
                (length, distance, code & 3)
            }
        };
        let from = out.len().checked_sub(distance).filter(|at| *at >= begin)?;
        if out.len() - begin + length > full {
            return None;
        }
        for index in from..from + length {
            out.push(out[index]);
        }
        out.extend_from_slice(input.take(tail)?);
        literals = tail;
    }
    (out.len() - begin == full).then_some(())
}

/// Кусок в том же виде, но без настоящего сжатия: для проверок.
#[cfg(test)]
pub fn pack(bytes: &[u8]) -> Vec<u8> {
    let blocks: Vec<Vec<u8>> = bytes
        .chunks(0x2_0000)
        .map(|block| {
            let mut packed = vec![0];
            let mut rest = block.len() - 18;
            while rest > 255 {
                packed.push(0);
                rest -= 255;
            }
            packed.push(u8::try_from(rest).expect("остаток помещается"));
            packed.extend_from_slice(block);
            packed.extend_from_slice(&[17, 0, 0]);
            packed
        })
        .collect();
    let word = |value: usize| u32::try_from(value).expect("размер мал").to_le_bytes();
    let mut out = TAG.to_le_bytes().to_vec();
    out.extend(word(0x2_0000));
    out.extend(word(blocks.iter().map(Vec::len).sum()));
    out.extend(word(bytes.len()));
    for (packed, full) in blocks.iter().zip(bytes.chunks(0x2_0000)) {
        out.extend(word(packed.len()));
        out.extend(word(full.len()));
    }
    out.extend(blocks.concat());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_text_is_unpacked() {
        // Четыре буквы, затем повтор с расстояния 4 длиной 6 и конец.
        let packed = [21, b'a', b'b', b'c', b'd', 0b1010_1100, 0, 17, 0, 0];
        let mut out = Vec::new();
        assert_eq!(lzo(&packed, 10, &mut out), Some(()));
        assert_eq!(out, b"abcdabcdab");
        for broken in [&packed[..5], &[21, 1, 2, 3, 4, 0b1111_1100, 9, 17, 0, 0]] {
            assert_eq!(lzo(broken, 10, &mut Vec::new()), None);
        }
        assert_eq!(lzo(&packed, 9, &mut Vec::new()), None);
    }

    #[test]
    fn large_file_is_unpacked_block_by_block() {
        let source: Vec<u8> = (0..300_000_u32)
            .map(|index| u8::try_from(index % 251).expect("меньше 256"))
            .collect();
        let packed = pack(&source);
        assert!(is_packed(&packed));
        assert_eq!(unpack(&packed, 0, Packing::Lzo), Some(source));
        assert_eq!(unpack(&packed[..1000], 0, Packing::Lzo), None);
        assert_eq!(unpack(b"text", 0, Packing::Zlib), None);
    }
}
