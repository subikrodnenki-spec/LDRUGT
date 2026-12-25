//! Старые программы RPG Maker 2003 берут шрифт из Windows, и это японский
//! `MS Gothic`: русские буквы в нём вдвое шире английских и налезают друг на
//! друга. UGT меняет в программе только название шрифта, размер и язык букв.

use super::program::{pointed, u32_at};

/// Есть в каждой Windows, и русские буквы в нём не шире английских.
const FONT: &[u8] = b"Lucida Console";
/// Рост букв, при котором они занимают ровно шесть точек в ширину.
const SIZE: i32 = -10;
const RUSSIAN: u8 = 204;

/// Как программа настраивает шрифт: рост 12, любой язык, белый цвет, название.
/// Пропуски стоят там, где в разных выпусках разные числа.
const SETUP: &str = "BA0C000000 E8........ 8B470C E8........ 8B400C B201 E8........ \
                     8B470C E8........ 8B400C BAFFFFFF00 E8........ \
                     8B470C E8........ 8B400C BA........ E8";
const SIZE_AT: usize = 1;
const LANGUAGE_AT: usize = 22;
const NAME_AT: usize = 61;

/// Как программа просит у Windows шрифт: сглаживание, точность, обрезка. Игра
/// рисует буквы без полутонов, и сглаженные в ней слипаются.
const SMOOTHING: [u8; 12] = [
    0xC6, 0x45, 0xDA, 0, 0xC6, 0x45, 0xD8, 0, 0xC6, 0x45, 0xD9, 0,
];
const SMOOTHING_AT: usize = 3;
const NOT_SMOOTHED: u8 = 3;

/// Названия, под которыми программы просят японские шрифты.
const JAPANESE: [&[u8]; 4] = [
    b"MS Gothic",
    b"MS Mincho",
    // ＭＳ ゴシック и ＭＳ 明朝
    b"\x82\x6C\x82\x72\x20\x83\x53\x83\x56\x83\x62\x83\x4E",
    b"\x82\x6C\x82\x72\x20\x96\xBE\x92\xA9",
];

pub fn with_russian(program: &[u8]) -> Option<Vec<u8>> {
    let setup = pattern();
    let mut found = program
        .windows(setup.len())
        .enumerate()
        .filter(|(_, bytes)| {
            setup
                .iter()
                .zip(*bytes)
                .all(|(a, b)| a.is_none_or(|a| a == *b))
        });
    let (at, _) = found.next()?;
    if found.next().is_some() {
        return None;
    }
    let pointer = program.get(at + NAME_AT..at + NAME_AT + 4)?;
    let name = font_name(program, u32_at(program, at + NAME_AT)?)?;
    // Перед названием записана его длина, а после должно хватить пустого места.
    let room = name..name + FONT.len() + 1;
    let old = u32_at(program, name - 4)?;
    if program
        .get(name + old..room.end)?
        .iter()
        .any(|byte| *byte != 0)
    {
        return None;
    }

    let mut result = program.to_vec();
    result[name - 4..name].copy_from_slice(&u32::try_from(FONT.len()).ok()?.to_le_bytes());
    result[room].fill(0);
    result[name..name + FONT.len()].copy_from_slice(FONT);
    result[at + SIZE_AT..at + SIZE_AT + 4].copy_from_slice(&SIZE.to_le_bytes());
    result[at + LANGUAGE_AT] = RUSSIAN;
    // Дальше в коде игра выбирает один из двух шрифтов: оба становятся одним.
    const NEAR: usize = 0x400;
    let end = (at + NEAR).min(program.len() - 5);
    for other in at + setup.len()..end {
        const PUT_NAME: u8 = 0xBA;
        if program[other] == PUT_NAME
            && u32_at(program, other + 1).is_some_and(|name| font_name(program, name).is_some())
        {
            result[other + 1..other + 5].copy_from_slice(pointer);
        }
    }
    without_smoothing(&mut result)?;
    Some(result)
}

/// `None`, если место, где задаётся сглаживание, не нашлось.
fn without_smoothing(program: &mut [u8]) -> Option<()> {
    let at = program
        .windows(SMOOTHING.len())
        .position(|bytes| bytes == SMOOTHING)?;
    program[at + SMOOTHING_AT] = NOT_SMOOTHED;
    Some(())
}

/// Запасной путь для незнакомых программ: вместо японского шрифта ставится
/// обычный, а его размер остаётся прежним. Буквы видны, но могут быть мельче.
pub fn renamed(program: &[u8]) -> Option<Vec<u8>> {
    const FONT: &[u8] = b"Courier New";
    /// Так в этих программах начинается любая строка, дальше идёт её длина.
    const START: [u8; 4] = [0xFF; 4];
    let mut result = program.to_vec();
    let starts = program.windows(4).enumerate();
    for (at, _) in starts.filter(|(_, bytes)| *bytes == START) {
        let name = at + 8;
        let old = u32_at(program, at + 4).and_then(|length| {
            let old = program.get(name..name.checked_add(length)?)?;
            JAPANESE
                .contains(&old.trim_ascii_end())
                .then_some(old.len())
        });
        let Some(old) = old else { continue };
        let room = program.get(name + old..name + FONT.len() + 1);
        if room.is_none_or(|room| room.iter().any(|byte| *byte != 0)) {
            continue;
        }
        result[at + 4..name].copy_from_slice(&u32::try_from(FONT.len()).ok()?.to_le_bytes());
        result[name..name + old.max(FONT.len())].fill(0);
        result[name..name + FONT.len()].copy_from_slice(FONT);
    }
    if result == program {
        return None;
    }
    // Если место не нашлось, буквы будут жирнее, но читаются.
    let _ = without_smoothing(&mut result);
    Some(result)
}

/// `None` вместо числа означает «любое».
fn pattern() -> Vec<Option<u8>> {
    let digits: Vec<_> = SETUP.bytes().filter(|byte| *byte != b' ').collect();
    let byte = |pair: &[u8]| u8::from_str_radix(str::from_utf8(pair).ok()?, 16).ok();
    digits.chunks(2).map(byte).collect()
}

/// Где в файле лежит название японского шрифта, на которое указывает код.
fn font_name(program: &[u8], pointer: usize) -> Option<usize> {
    let at = pointed(program, pointer)?;
    let length = u32_at(program, at.checked_sub(4)?)?;
    let name = program.get(at..at.checked_add(length)?)?;
    let is_known = JAPANESE.contains(&name.trim_ascii_end());
    is_known.then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u32 = 0x40_0000;
    const CODE: u32 = 0x1000;
    const TEXT: usize = 0x400;

    fn put(program: &mut [u8], at: usize, bytes: &[u8]) {
        program[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn address(at: usize) -> [u8; 4] {
        (BASE + CODE + u32::try_from(at).expect("файл небольшой") - 0x200).to_le_bytes()
    }

    /// Программа, которая просит у Windows японские шрифты.
    fn program() -> Vec<u8> {
        let mut program = vec![0x90; 0x800];
        put(&mut program, 0, b"MZ");
        put(&mut program, 0x3C, &0x40_u32.to_le_bytes());
        put(&mut program, 0x40, b"PE\0\0");
        put(&mut program, 0x46, &[1, 0]);
        put(&mut program, 0x54, &[0xE0, 0]);
        put(&mut program, 0x40 + 52, &BASE.to_le_bytes());
        let section = 0x40 + 24 + 0xE0;
        for (index, number) in [CODE, 0x600, 0x200].iter().enumerate() {
            put(
                &mut program,
                section + 12 + index * 4,
                &number.to_le_bytes(),
            );
        }
        let setup: Vec<u8> = pattern().iter().map(|byte| byte.unwrap_or(7)).collect();
        put(&mut program, 0x200, &setup);
        put(&mut program, 0x200 + NAME_AT, &address(TEXT + 8));
        put(&mut program, 0x340, &SMOOTHING);
        for (at, name) in [(0x300, 0x428), (0x320, 0x448)] {
            put(&mut program, at, &[0xBA]);
            put(&mut program, at + 1, &address(name));
        }
        for (at, name) in [
            (TEXT, b"MS Gothic    \0\0\0"),
            (TEXT + 32, b"MS Gothic\0\0\0\0\0\0\0"),
            (TEXT + 64, b"MS Mincho\0\0\0\x90\x90\x90\x90"),
        ] {
            put(&mut program, at, &[0xFF; 4]);
            let length = if at == TEXT { 13 } else { 9_u32 };
            put(&mut program, at + 4, &length.to_le_bytes());
            put(&mut program, at + 8, name);
        }
        program
    }

    #[test]
    fn both_fonts_become_one_with_russian_letters() {
        let original = program();
        let changed = with_russian(&original).expect("программа знакома");
        assert_eq!(changed.len(), original.len());
        assert_eq!(&changed[TEXT + 4..TEXT + 8], [14, 0, 0, 0]);
        assert_eq!(&changed[TEXT + 8..TEXT + 24], b"Lucida Console\0\0");
        for at in [0x301, 0x321] {
            assert_eq!(changed[at..at + 4], address(TEXT + 8));
        }
        assert_eq!(changed[0x200 + SIZE_AT..][..4], SIZE.to_le_bytes());
        assert_eq!(changed[0x200 + LANGUAGE_AT], RUSSIAN);
        assert_eq!(changed[0x340 + SMOOTHING_AT], NOT_SMOOTHED);
        // Код игры вокруг не тронут.
        assert_eq!(changed[TEXT + 24..], original[TEXT + 24..]);
    }

    #[test]
    fn unfamiliar_program_only_gets_another_font() {
        let mut original = program();
        original[0x200] = 0x90;
        assert!(with_russian(&original).is_none());
        let changed = renamed(&original).expect("названия найдены");
        assert_eq!(
            &changed[TEXT + 72..TEXT + 88],
            b"Courier New\0\x90\x90\x90\x90"
        );
        assert_eq!(&changed[TEXT + 68..TEXT + 72], [11, 0, 0, 0]);
        assert!(renamed(b"MZ").is_none());
    }
}
