//! Распаковка bzip2: так сжаты страницы с картинками в новых играх. Обратно UGT
//! их не сжимает, движок понимает и обычный QOI.

/// Одна таблица кодов покрывает столько знаков.
const RUN: usize = 50;
const LONGEST: usize = 20;
const BLOCK: u64 = 0x3141_5926_5359;
const END: u64 = 0x1772_4538_5090;

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
    kept: u64,
    count: u32,
}

impl Bits<'_> {
    fn take(&mut self, count: u32) -> Option<u32> {
        while self.count < count {
            self.kept = self.kept << 8 | u64::from(*self.bytes.get(self.at)?);
            self.at += 1;
            self.count += 8;
        }
        self.count -= count;
        u32::try_from(self.kept >> self.count & ((1 << count) - 1)).ok()
    }

    fn flag(&mut self) -> Option<bool> {
        Some(self.take(1)? == 1)
    }

    fn number(&mut self, count: u32) -> Option<usize> {
        usize::try_from(self.take(count)?).ok()
    }
}

/// Коды знаков: короткие у частых, длинные у редких.
struct Codes {
    /// Наибольший код каждой длины и место, с которого идут его знаки.
    limits: [i32; LONGEST + 2],
    starts: [i32; LONGEST + 2],
    symbols: Vec<u16>,
}

impl Codes {
    fn new(lengths: &[usize]) -> Option<Self> {
        let mut symbols = Vec::with_capacity(lengths.len());
        let (mut limits, mut starts) = ([-1; LONGEST + 2], [0; LONGEST + 2]);
        let mut code = 0_i32;
        for length in 1..=LONGEST {
            starts[length] = i32::try_from(symbols.len()).ok()? - code;
            for (symbol, own) in lengths.iter().enumerate() {
                if *own == length {
                    symbols.push(u16::try_from(symbol).ok()?);
                    code += 1;
                }
            }
            limits[length] = code - 1;
            code <<= 1;
        }
        Some(Self {
            limits,
            starts,
            symbols,
        })
    }

    fn read(&self, bits: &mut Bits<'_>) -> Option<usize> {
        let mut code = 0;
        for length in 1..=LONGEST {
            code = code << 1 | i32::from(bits.flag()?);
            if code <= self.limits[length] {
                let at = usize::try_from(code + self.starts[length]).ok()?;
                return self.symbols.get(at).copied().map(usize::from);
            }
        }
        None
    }
}

/// `limit`: больше этого распаковывать нет смысла, файл повреждён.
pub fn unpack(bytes: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut bits = Bits {
        bytes,
        at: 0,
        kept: 0,
        count: 0,
    };
    if bits.take(24)? != 0x0042_5A68 {
        return None;
    }
    let level = bits.number(8)?.checked_sub(usize::from(b'0'))?;
    if !(1..=9).contains(&level) {
        return None;
    }
    let mut result = Vec::new();
    loop {
        let mark = u64::from(bits.take(24)?) << 24 | u64::from(bits.take(24)?);
        bits.take(32)?;
        match mark {
            BLOCK => block(&mut bits, level * 100_000, &mut result)?,
            END => return Some(result),
            _ => return None,
        }
        if result.len() > limit {
            return None;
        }
    }
}

fn block(bits: &mut Bits<'_>, size: usize, result: &mut Vec<u8>) -> Option<()> {
    // Перемешанных блоков не делают уже много лет.
    if bits.flag()? {
        return None;
    }
    let first = bits.number(24)?;
    let mut order = used_bytes(bits)?;
    let count = order.len() + 2;
    let (tables, choices) = codes(bits, count)?;

    // Повторы одного байта записаны числом, остальные байты местом в очереди:
    // недавние стоят в ней первыми.
    let mut data: Vec<u8> = Vec::new();
    let (mut repeat, mut weight) = (0_usize, 1_usize);
    'groups: for choice in choices {
        let table = tables.get(choice)?;
        for _ in 0..RUN {
            let symbol = table.read(bits)?;
            if symbol < 2 {
                repeat += weight << symbol;
                weight <<= 1;
                if repeat > size {
                    return None;
                }
                continue;
            }
            data.extend(std::iter::repeat_n(*order.first()?, repeat));
            (repeat, weight) = (0, 1);
            if symbol + 1 == count {
                break 'groups;
            }
            order.get_mut(..symbol)?.rotate_right(1);
            data.push(order[0]);
            if data.len() > size {
                return None;
            }
        }
    }
    restore(&data, first, result)
}

/// Какие байты вообще встречаются в блоке.
fn used_bytes(bits: &mut Bits<'_>) -> Option<Vec<u8>> {
    let groups = bits.take(16)?;
    let mut used = Vec::new();
    for group in 0..16_u8 {
        if groups >> (15 - group) & 1 == 1 {
            let own = bits.take(16)?;
            used.extend(
                (0..16_u8)
                    .filter(|low| own >> (15 - low) & 1 == 1)
                    .map(|low| group << 4 | low),
            );
        }
    }
    (!used.is_empty()).then_some(used)
}

/// Таблицы кодов и номера таблиц для каждых пятидесяти знаков.
fn codes(bits: &mut Bits<'_>, count: usize) -> Option<(Vec<Codes>, Vec<usize>)> {
    let tables = bits.number(3)?;
    let choices = bits.number(15)?;
    let mut queue: Vec<_> = (0..tables).collect();
    let mut chosen = Vec::with_capacity(choices);
    for _ in 0..choices {
        let mut place = 0;
        while bits.flag()? {
            place += 1;
        }
        queue.get_mut(..=place)?.rotate_right(1);
        chosen.push(queue[0]);
    }
    let tables = (0..tables)
        .map(|_| {
            let mut length = bits.number(5)?;
            let mut lengths = Vec::with_capacity(count);
            for _ in 0..count {
                while bits.flag()? {
                    length = if bits.flag()? {
                        length.checked_sub(1)?
                    } else {
                        length + 1
                    };
                }
                if !(1..=LONGEST).contains(&length) {
                    return None;
                }
                lengths.push(length);
            }
            Codes::new(&lengths)
        })
        .collect::<Option<Vec<_>>>()?;
    Some((tables, chosen))
}

/// Возвращает байтам прежний порядок и разворачивает длинные повторы.
fn restore(data: &[u8], first: usize, result: &mut Vec<u8>) -> Option<()> {
    let mut starts = [0_usize; 256];
    for byte in data {
        starts[usize::from(*byte)] += 1;
    }
    let mut sum = 0;
    for start in &mut starts {
        sum += std::mem::replace(start, sum);
    }
    let mut next = vec![0_u32; data.len()];
    for (index, byte) in data.iter().enumerate() {
        let start = &mut starts[usize::from(*byte)];
        next[*start] = u32::try_from(index).ok()?;
        *start += 1;
    }
    let mut at = usize::try_from(*next.get(first)?).ok()?;
    let (mut last, mut same) = (None, 0);
    for _ in 0..data.len() {
        let byte = data[at];
        at = usize::try_from(next[at]).ok()?;
        // После четырёх одинаковых байтов записано, сколько ещё таких же.
        if same == 4 {
            result.extend(std::iter::repeat_n(last?, usize::from(byte)));
            (last, same) = (None, 0);
            continue;
        }
        same = if last == Some(byte) { same + 1 } else { 1 };
        last = Some(byte);
        result.push(byte);
    }
    Some(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// `"Hello, hello!\n"` и ещё 300 букв `a`, сжатые обычной программой.
    pub const SAMPLE: &[u8] = &[
        66, 90, 104, 57, 49, 65, 89, 38, 83, 89, 35, 170, 208, 219, 0, 0, 2, 213, 0, 128, 16, 96,
        36, 0, 64, 34, 68, 128, 8, 32, 0, 33, 148, 245, 49, 51, 72, 64, 208, 52, 20, 63, 114, 145,
        218, 69, 230, 49, 160, 79, 197, 220, 145, 78, 20, 36, 8, 234, 180, 54, 192,
    ];

    #[test]
    fn packed_bytes_are_restored() {
        let mut expected = b"Hello, hello!\n".to_vec();
        expected.extend([b'a'; 300]);
        assert_eq!(unpack(SAMPLE, 1000), Some(expected));
    }

    #[test]
    fn broken_data_is_not_restored() {
        assert_eq!(unpack(SAMPLE, 100), None);
        assert_eq!(unpack(&SAMPLE[..30], 1000), None);
        assert_eq!(unpack(b"BZh9something else", 1000), None);
        assert_eq!(unpack(b"PK", 1000), None);
    }
}
