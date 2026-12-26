use crate::FormatError;

/// Последовательное чтение с проверкой границ.
#[derive(Clone)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
    big_endian: bool,
}

macro_rules! number {
    ($name:ident, $kind:ty) => {
        pub fn $name(&mut self) -> Result<$kind, FormatError> {
            let bytes = self
                .take(size_of::<$kind>())?
                .try_into()
                .map_err(|_| FormatError::new("файл обрывается"))?;
            Ok(if self.big_endian {
                <$kind>::from_be_bytes(bytes)
            } else {
                <$kind>::from_le_bytes(bytes)
            })
        }
    };
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8], big_endian: bool) -> Self {
        Self {
            bytes,
            position: 0,
            big_endian,
        }
    }

    pub fn set_big_endian(&mut self, big_endian: bool) {
        self.big_endian = big_endian;
    }

    pub fn take(&mut self, count: usize) -> Result<&'a [u8], FormatError> {
        let part = self
            .position
            .checked_add(count)
            .and_then(|end| self.bytes.get(self.position..end))
            .ok_or_else(|| FormatError::new("файл обрывается"))?;
        self.position += count;
        Ok(part)
    }

    number!(u8, u8);
    number!(u16, u16);
    number!(u32, u32);
    number!(i32, i32);
    number!(i64, i64);

    /// Число, которое не бывает отрицательным: размер или количество.
    pub fn size(&mut self) -> Result<usize, FormatError> {
        usize::try_from(self.i32()?).map_err(|_| FormatError::new("в файле неверный размер"))
    }

    pub fn long_size(&mut self) -> Result<usize, FormatError> {
        usize::try_from(self.i64()?).map_err(|_| FormatError::new("в файле неверный размер"))
    }

    /// Строка, которая заканчивается нулём.
    pub fn zero_ended(&mut self) -> Result<&'a [u8], FormatError> {
        let rest = &self.bytes[self.position..];
        let length = rest
            .iter()
            .position(|byte| *byte == 0)
            .ok_or_else(|| FormatError::new("файл обрывается"))?;
        self.position += length + 1;
        Ok(&rest[..length])
    }

    pub fn align(&mut self, step: usize) -> Result<(), FormatError> {
        let gap = self.position.next_multiple_of(step) - self.position;
        self.take(gap).map(|_| ())
    }

    pub const fn position(&self) -> usize {
        self.position
    }

    pub fn left(&self) -> usize {
        self.bytes.len() - self.position
    }
}
