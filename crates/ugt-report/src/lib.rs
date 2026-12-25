//! Картинки к жалобам.
//!
//! Любая картинка разбирается на точки и сохраняется заново. Поэтому скрытые
//! данные (место съёмки, имя программы, дата, прежняя версия картинки) никуда не
//! уходят, а файл, который только притворяется картинкой, не проходит.

use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use arboard::Clipboard;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbImage, RgbaImage};
use thiserror::Error;

/// Больше картинок к одной жалобе сервер не примет.
pub const MOST_PICTURES: usize = 3;
/// Больше весить картинка не может: столько же указано в `server/catalog.sql`.
pub const LARGEST: usize = 1_000_000;

/// Файл больше этого даже не открывается.
const LARGEST_FILE: u64 = 40 * 1024 * 1024;
/// Самая длинная сторона: текст на снимке 4K при этом ещё читается.
const LONGEST_SIDE: u32 = 1920;
/// Снимок с нескольких мониторов бывает очень широким.
const LONGEST_SOURCE: u32 = 20_000;
/// Столько памяти может занять разобранная картинка.
const MEMORY: u64 = 512 * 1024 * 1024;
const QUALITIES: [u8; 3] = [88, 75, 60];

#[derive(Debug, Error)]
pub enum PictureError {
    #[error("это не картинка PNG, JPG или WebP, или она повреждена")]
    NotAPicture,
    #[error("картинка слишком большая")]
    TooBig,
    #[error("картинка не читается: {0}")]
    Unreadable(#[from] std::io::Error),
    #[error(
        "в буфере обмена нет картинки. Сделайте снимок клавишами Win + Shift + S и попробуйте ещё раз"
    )]
    NothingCopied,
    #[error("буфер обмена занят другой программой. Попробуйте ещё раз")]
    ClipboardBusy,
}

/// Картинка из файла, готовая к отправке: JPEG без скрытых данных.
pub fn from_file(path: &Path) -> Result<Vec<u8>, PictureError> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(LARGEST_FILE + 1)
        .read_to_end(&mut bytes)?;
    from_bytes(&bytes)
}

/// То же для картинки, которая уже в памяти.
pub fn from_bytes(bytes: &[u8]) -> Result<Vec<u8>, PictureError> {
    if bytes.len() as u64 > LARGEST_FILE {
        return Err(PictureError::TooBig);
    }
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(LONGEST_SOURCE);
    limits.max_image_height = Some(LONGEST_SOURCE);
    limits.max_alloc = Some(MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(explain)?;
    // Телефон не поворачивает снимок, а только пишет об этом в скрытых данных.
    let orientation = decoder.orientation().map_err(explain)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(explain)?;
    picture.apply_orientation(orientation);
    pack(&picture)
}

/// Картинка из буфера обмена: снимок экрана или скопированный файл.
pub fn from_clipboard() -> Result<Vec<u8>, PictureError> {
    let mut clipboard = Clipboard::new().map_err(clipboard_error)?;
    match clipboard.get_image() {
        Ok(copied) => {
            let side = |value| u32::try_from(value).map_err(|_| PictureError::TooBig);
            let (width, height) = (side(copied.width)?, side(copied.height)?);
            let mut pixels = copied.bytes.into_owned();
            // Программы часто кладут в буфер снимок с пустой прозрачностью.
            for alpha in pixels.iter_mut().skip(3).step_by(4) {
                *alpha = u8::MAX;
            }
            let picture =
                RgbaImage::from_raw(width, height, pixels).ok_or(PictureError::NotAPicture)?;
            pack(&picture.into())
        }
        Err(arboard::Error::ContentNotAvailable) => {
            let files: Vec<PathBuf> = clipboard.get().file_list().map_err(clipboard_error)?;
            from_file(files.first().ok_or(PictureError::NothingCopied)?)
        }
        Err(error) => Err(clipboard_error(error)),
    }
}

#[expect(clippy::needless_pass_by_value, reason = "так удобнее в map_err")]
fn clipboard_error(error: arboard::Error) -> PictureError {
    match error {
        arboard::Error::ContentNotAvailable => PictureError::NothingCopied,
        arboard::Error::ClipboardOccupied => PictureError::ClipboardBusy,
        _ => PictureError::NotAPicture,
    }
}

#[expect(clippy::needless_pass_by_value, reason = "так удобнее в map_err")]
fn explain(error: image::ImageError) -> PictureError {
    match error {
        image::ImageError::Limits(_) => PictureError::TooBig,
        _ => PictureError::NotAPicture,
    }
}

/// Уменьшает до нужного размера и сохраняет как JPEG.
fn pack(picture: &DynamicImage) -> Result<Vec<u8>, PictureError> {
    let mut side = LONGEST_SIDE;
    loop {
        let small = if picture.width().max(picture.height()) > side {
            flat(&picture.resize(side, side, FilterType::Triangle))
        } else {
            flat(picture)
        };
        for quality in QUALITIES {
            let mut bytes = Vec::new();
            small
                .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, quality))
                .map_err(explain)?;
            if bytes.len() <= LARGEST {
                return Ok(bytes);
            }
        }
        side /= 2;
    }
}

/// Прозрачные места становятся белыми: в JPEG прозрачности нет.
fn flat(picture: &DynamicImage) -> RgbImage {
    if !picture.color().has_alpha() {
        return picture.to_rgb8();
    }
    let source = picture.to_rgba8();
    RgbImage::from_fn(source.width(), source.height(), |x, y| {
        let [red, green, blue, alpha] = source.get_pixel(x, y).0;
        let mix = |value: u8| {
            let (value, alpha) = (u32::from(value), u32::from(alpha));
            u8::try_from((value * alpha + 255 * (255 - alpha)) / 255).unwrap_or(u8::MAX)
        };
        image::Rgb([mix(red), mix(green), mix(blue)])
    })
}

#[cfg(test)]
mod tests {
    use image::ImageFormat;

    use super::*;

    fn png(picture: &DynamicImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        picture
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .expect("картинка сохраняется");
        bytes
    }

    /// Вставляет в PNG запись с текстом сразу после заголовка.
    fn with_secret(png: &[u8]) -> Vec<u8> {
        let text = b"Comment\0C:\\Users\\secret";
        let mut chunk = u32::try_from(text.len())
            .expect("мало")
            .to_be_bytes()
            .to_vec();
        chunk.extend(b"tEXt");
        chunk.extend(text);
        // Сумма необязательной записи не проверяется.
        chunk.extend([0; 4]);
        [&png[..33], &chunk, &png[33..]].concat()
    }

    fn contains(bytes: &[u8], text: &[u8]) -> bool {
        bytes.windows(text.len()).any(|part| part == text)
    }

    #[test]
    fn hidden_data_is_removed_and_transparency_becomes_white() {
        let source = RgbaImage::from_pixel(64, 40, image::Rgba([200, 0, 0, 0]));
        let secret = with_secret(&png(&source.into()));
        assert!(contains(&secret, b"secret"));
        let dir = tempfile::tempdir().expect("временная папка");
        let path = dir.path().join("a.png");
        std::fs::write(&path, &secret).expect("файл записан");
        let ready = from_file(&path).expect("картинка подходит");
        assert!(ready.starts_with(&[0xff, 0xd8, 0xff]));
        assert!(!contains(&ready, b"secret"));
        let result = image::load_from_memory(&ready).expect("открывается");
        assert_eq!((result.width(), result.height()), (64, 40));
        assert!(result.to_rgb8().pixels().all(|pixel| pixel.0[1] > 250));
    }

    #[test]
    fn big_noisy_picture_is_made_small_enough() {
        // Шум сжимается хуже всего.
        let mut seed = 1_u32;
        let noise = RgbImage::from_fn(2400, 1350, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [_, red, green, blue] = seed.to_le_bytes();
            image::Rgb([red, green, blue])
        });
        let ready = pack(&noise.into()).expect("картинка подходит");
        assert!(ready.len() <= LARGEST);
        let result = image::load_from_memory(&ready).expect("открывается");
        assert!(result.width() <= LONGEST_SIDE);
        assert_eq!(result.width() * 9 / 16, result.height());
    }

    #[test]
    fn other_files_are_refused() {
        let good = png(&RgbImage::new(8, 8).into());
        for bad in [
            &b"<svg onload=alert(1)>"[..],
            b"",
            b"MZ\x90\0",
            &good[..good.len() / 2],
        ] {
            assert!(matches!(from_bytes(bad), Err(PictureError::NotAPicture)));
        }
        // Заголовок обещает огромную картинку, хотя сам файл маленький.
        let mut bomb = good;
        bomb[16..24].copy_from_slice(&[0, 1, 0x86, 0xa0, 0, 1, 0x86, 0xa0]);
        assert!(from_bytes(&bomb).is_err());
    }
}
