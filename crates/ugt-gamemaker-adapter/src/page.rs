//! Страницы с картинками. Движок хранит их в PNG или в своём виде QOI, иногда
//! ещё и сжатом bzip2. Новая страница пишется в PNG или в несжатом QOI: движок
//! узнаёт вид каждой страницы по её первым байтам.

use std::io::Cursor;

use crate::bzip;

/// Картинка: по четыре байта на точку, последний это прозрачность.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Png,
    Qoi,
}

const HEADER: usize = 12;
const LARGEST: usize = 16384;

impl Page {
    pub fn new(width: usize, height: usize, empty: [u8; 4]) -> Self {
        Self {
            width,
            height,
            pixels: empty.repeat(width * height),
        }
    }

    pub fn at(&self, x: usize, y: usize) -> [u8; 4] {
        let at = (y * self.width + x) * 4;
        self.pixels
            .get(at..at + 4)
            .map_or([0; 4], |pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
    }

    pub fn set(&mut self, x: usize, y: usize, pixel: [u8; 4]) {
        let at = (y * self.width + x) * 4;
        if let Some(place) = self.pixels.get_mut(at..at + 4) {
            place.copy_from_slice(&pixel);
        }
    }
}

/// Распаковывает страницу. После неё в `bytes` может идти что угодно.
pub fn decode(bytes: &[u8]) -> Option<(Page, Kind)> {
    match bytes.get(..4)? {
        b"\x89PNG" => {
            let image =
                image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png)
                    .decode()
                    .ok()?
                    .into_rgba8();
            let page = Page {
                width: image.width() as usize,
                height: image.height() as usize,
                pixels: image.into_raw(),
            };
            Some((page, Kind::Png))
        }
        b"fioq" => Some((unpack(bytes)?, Kind::Qoi)),
        b"2zoq" => {
            // В новых играх перед сжатыми данными записан их полный размер.
            let packed = bytes.get(8..)?;
            let packed = if packed.starts_with(b"BZh") {
                packed
            } else {
                packed.get(4..)?
            };
            Some((
                unpack(&bzip::unpack(packed, LARGEST * LARGEST)?)?,
                Kind::Qoi,
            ))
        }
        _ => None,
    }
}

pub fn encode(page: &Page, kind: Kind) -> Option<Vec<u8>> {
    match kind {
        Kind::Png => {
            let mut bytes = Cursor::new(Vec::new());
            image::write_buffer_with_format(
                &mut bytes,
                &page.pixels,
                u32::try_from(page.width).ok()?,
                u32::try_from(page.height).ok()?,
                image::ExtendedColorType::Rgba8,
                image::ImageFormat::Png,
            )
            .ok()?;
            Some(bytes.into_inner())
        }
        Kind::Qoi => pack(page),
    }
}

const fn slot(pixel: [u8; 4]) -> usize {
    ((pixel[0] ^ pixel[1] ^ pixel[2] ^ pixel[3]) & 63) as usize
}

/// Прибавка к цвету: число со знаком из нескольких младших битов.
const fn shift(value: u32, bits: u32) -> u8 {
    let value = value & ((1 << bits) - 1);
    if value >> (bits - 1) == 1 {
        (value as u8).wrapping_sub(1 << bits)
    } else {
        value as u8
    }
}

fn unpack(bytes: &[u8]) -> Option<Page> {
    let size = |at: usize| {
        Some(usize::from(u16::from_le_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
        ])))
    };
    if !bytes.starts_with(b"fioq") {
        return None;
    }
    let (width, height) = (size(4)?, size(6)?);
    let length = u32::from_le_bytes(bytes.get(8..HEADER)?.try_into().ok()?) as usize;
    let data = bytes.get(HEADER..HEADER.checked_add(length)?)?;
    if width == 0 || height == 0 || width > LARGEST || height > LARGEST {
        return None;
    }
    let mut pixels = Vec::with_capacity(width * height * 4);
    let mut known = [[0_u8; 4]; 64];
    let mut pixel = [0, 0, 0, 255];
    let mut at = 0;
    let mut next = || {
        let byte = data.get(at).copied();
        at += 1;
        byte
    };
    let mut repeat = 0_usize;
    while pixels.len() < width * height * 4 {
        if repeat > 0 {
            repeat -= 1;
            pixels.extend(pixel);
            continue;
        }
        // Конец данных: дальше тот же цвет.
        let Some(first) = next() else {
            pixels.extend(pixel);
            continue;
        };
        match first {
            0x00..=0x3F => pixel = known[usize::from(first)],
            0x40..=0x5F => repeat = usize::from(first & 31),
            0x60..=0x7F => repeat = (usize::from(first & 31) << 8 | usize::from(next()?)) + 32,
            0x80..=0xBF => {
                for (index, value) in pixel.iter_mut().take(3).enumerate() {
                    *value = value.wrapping_add(shift(u32::from(first) >> (4 - index * 2), 2));
                }
            }
            0xC0..=0xDF => {
                let packed = u32::from(first) << 8 | u32::from(next()?);
                pixel[0] = pixel[0].wrapping_add(shift(packed >> 8, 5));
                pixel[1] = pixel[1].wrapping_add(shift(packed >> 4, 4));
                pixel[2] = pixel[2].wrapping_add(shift(packed, 4));
            }
            0xE0..=0xEF => {
                let packed = u32::from(first) << 16 | u32::from(next()?) << 8 | u32::from(next()?);
                for (index, value) in pixel.iter_mut().enumerate() {
                    *value = value.wrapping_add(shift(packed >> (15 - index * 5), 5));
                }
            }
            0xF0..=0xFF => {
                for (index, value) in pixel.iter_mut().enumerate() {
                    if first & (8 >> index) != 0 {
                        *value = next()?;
                    }
                }
            }
        }
        known[slot(pixel)] = pixel;
        pixels.extend(pixel);
    }
    Some(Page {
        width,
        height,
        pixels,
    })
}

fn pack(page: &Page) -> Option<Vec<u8>> {
    let mut bytes = b"fioq".to_vec();
    bytes.extend(u16::try_from(page.width).ok()?.to_le_bytes());
    bytes.extend(u16::try_from(page.height).ok()?.to_le_bytes());
    bytes.extend([0; 4]);
    let mut known = [[0_u8; 4]; 64];
    let mut last = [0, 0, 0, 255];
    let (pixels, _) = page.pixels.as_chunks::<4>();
    let mut index = 0;
    while index < pixels.len() {
        let pixel = pixels[index];
        index += 1;
        if pixel == last {
            // Первая точка уже учтена командой, остальные считаются.
            let more = pixels[index..]
                .iter()
                .take(31)
                .take_while(|next| **next == pixel)
                .count();
            bytes.push(0x40 | u8::try_from(more).ok()?);
            index += more;
        } else if known[slot(pixel)] == pixel {
            bytes.push(u8::try_from(slot(pixel)).ok()?);
        } else {
            let mut command = 0xF0;
            let mut values = Vec::new();
            for part in 0..4 {
                if pixel[part] != last[part] {
                    command |= 8 >> part;
                    values.push(pixel[part]);
                }
            }
            bytes.push(command);
            bytes.extend(values);
        }
        known[slot(pixel)] = pixel;
        last = pixel;
    }
    let length = u32::try_from(bytes.len() - HEADER).ok()?;
    bytes[8..HEADER].copy_from_slice(&length.to_le_bytes());
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Page {
        let mut page = Page::new(64, 48, [255, 255, 255, 0]);
        for index in 0..700 {
            let light = (index * 37 % 256) as u8;
            page.set(index % 61, index % 47, [light, 255 - light, 7, light]);
        }
        page
    }

    #[test]
    fn page_returns_the_same_from_every_kind() {
        let page = sample();
        for kind in [Kind::Png, Kind::Qoi] {
            let mut bytes = encode(&page, kind).expect("страница пишется");
            bytes.extend(b"next page");
            assert_eq!(decode(&bytes), Some((page.clone(), kind)));
        }
    }

    #[test]
    fn differences_of_colors_are_read() {
        // Прибавки -1, 1, -2, потом -16, 7, -8 и -1, 1, 0, -1.
        let data = [0xBE_u8 & 0xB6, 0xD0, 0x78, 0xEF, 0x84, 0x1F];
        let mut bytes = b"fioq\x03\0\x01\0\x06\0\0\0".to_vec();
        bytes.extend(data);
        let page = unpack(&bytes).expect("страница читается");
        assert_eq!(page.at(0, 0), [255, 1, 254, 255]);
        assert_eq!(page.at(1, 0), [239, 8, 246, 255]);
        assert_eq!(page.at(2, 0), [238, 9, 246, 254]);
    }

    #[test]
    fn zipped_pages_are_read() {
        // Четыре точки одного цвета.
        let packed = [
            66, 90, 104, 57, 49, 65, 89, 38, 83, 89, 165, 43, 166, 135, 0, 0, 4, 193, 128, 244,
            128, 1, 32, 160, 0, 0, 64, 32, 0, 49, 0, 48, 32, 200, 50, 10, 36, 74, 123, 201, 239,
            139, 185, 34, 156, 40, 72, 82, 149, 211, 67, 128,
        ];
        let old = [b"2zoq\x04\0\x01\0", packed.as_slice()].concat();
        let new = [b"2zoq\x04\0\x01\0\x0e\0\0\0", packed.as_slice()].concat();
        for bytes in [old, new] {
            let (page, _) = decode(&bytes).expect("страница читается");
            assert_eq!(page.pixels, [7, 0, 0, 255].repeat(4));
        }
    }

    #[test]
    fn broken_pages_are_not_read() {
        assert_eq!(decode(b"fioq\x01"), None);
        assert_eq!(decode(b"JPEG...."), None);
        assert_eq!(decode(b"2zoq\x01\0\x01\0BZhbroken"), None);
    }
}
