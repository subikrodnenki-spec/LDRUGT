//! Числа и строки так, как их записывает Unreal Engine.

pub struct Reader<'a> {
    pub all: &'a [u8],
    pub at: usize,
}

impl<'a> Reader<'a> {
    pub const fn new(all: &'a [u8]) -> Self {
        Self { all, at: 0 }
    }

    pub fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(length)?;
        let taken = self.all.get(self.at..end)?;
        self.at = end;
        Some(taken)
    }

    pub fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    pub fn i32(&mut self) -> Option<i32> {
        Some(self.u32()?.cast_signed())
    }

    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    /// Количество или длина: отрицательными они не бывают.
    pub fn count(&mut self) -> Option<usize> {
        usize::try_from(self.i32()?).ok()
    }

    pub fn size(&mut self) -> Option<usize> {
        usize::try_from(self.u64()?).ok()
    }

    pub fn is_done(&self) -> bool {
        self.at == self.all.len()
    }

    /// Строка: латиница по байту на букву, остальное по два. Отрицательная
    /// длина означает второй вид.
    pub fn string(&mut self) -> Option<String> {
        let length = self.i32()?;
        let count = length.unsigned_abs() as usize;
        if length == 0 {
            return Some(String::new());
        }
        if length > 0 {
            let (last, text) = self.take(count)?.split_last()?;
            return (*last == 0).then(|| text.iter().map(|byte| char::from(*byte)).collect());
        }
        let (last, text) = self
            .take(count.checked_mul(2)?)?
            .as_chunks()
            .0
            .split_last()?;
        if *last != [0, 0] {
            return None;
        }
        let text: Vec<_> = text.iter().copied().map(u16::from_le_bytes).collect();
        String::from_utf16(&text).ok()
    }
}

pub fn put_string(to: &mut Vec<u8>, text: &str) -> Option<()> {
    if text.is_empty() {
        to.extend([0; 4]);
    } else if text.is_ascii() {
        to.extend(i32::try_from(text.len() + 1).ok()?.to_le_bytes());
        to.extend(text.as_bytes());
        to.push(0);
    } else {
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        to.extend((-i32::try_from(text.len()).ok()?).to_le_bytes());
        text.iter().for_each(|unit| to.extend(unit.to_le_bytes()));
    }
    Some(())
}

pub fn put_count(to: &mut Vec<u8>, count: usize) -> Option<()> {
    to.extend(i32::try_from(count).ok()?.to_le_bytes());
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_survive_in_both_forms() {
        for text in ["", "Start", "Начать", "日本 🎮"] {
            let mut bytes = Vec::new();
            put_string(&mut bytes, text).expect("строка пишется");
            let mut reader = Reader::new(&bytes);
            assert_eq!(reader.string().as_deref(), Some(text));
            assert!(reader.is_done());
        }
        assert!(Reader::new(&[5, 0, 0, 0, b'a']).string().is_none());
        assert!(Reader::new(&i32::MIN.to_le_bytes()).string().is_none());
    }
}
