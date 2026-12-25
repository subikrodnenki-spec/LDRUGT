//! Буквы в RPG Maker 2000 занимают один байт. Русские пишутся так, как в
//! русской Windows, и под эти же номера в шрифт игры добавляются рисунки.

use ugt_core::Script;

/// Знаки, у которых номер в западной и русской Windows одинаковый.
const SHARED: [(char, u8); 16] = [
    ('…', 0x85),
    ('‘', 0x91),
    ('’', 0x92),
    ('“', 0x93),
    ('”', 0x94),
    ('•', 0x95),
    ('–', 0x96),
    ('—', 0x97),
    ('§', 0xA7),
    ('©', 0xA9),
    ('«', 0xAB),
    ('®', 0xAE),
    ('°', 0xB0),
    ('±', 0xB1),
    ('·', 0xB7),
    ('»', 0xBB),
];

/// Номер буквы в шрифте.
pub fn letter(c: char) -> Option<u8> {
    match c {
        'Ё' => Some(0xA8),
        'ё' => Some(0xB8),
        'А'..='я' => u8::try_from(u32::from(c) - u32::from('А') + 0xC0).ok(),
        _ => None,
    }
}

pub fn encode(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());
    for c in text.chars() {
        let shared = SHARED.iter().find(|(known, _)| *known == c);
        let byte = letter(c).or(shared.map(|(_, byte)| *byte));
        bytes.push(byte.unwrap_or(match c {
            '„' => b'"',
            '\u{a0}' => b' ',
            '−' | '‑' => b'-',
            '№' => b'N',
            c if c.is_ascii() => c as u8,
            'à'..='å' => b'a',
            'ç' => b'c',
            'è'..='ë' => b'e',
            'ì'..='ï' => b'i',
            'ñ' => b'n',
            'ò'..='ö' => b'o',
            'ù'..='ü' => b'u',
            _ => b'?',
        }));
    }
    bytes
}

/// `None`, если это не английский текст: японские названия, которые остались
/// от разработчика, или уже русские буквы.
pub fn decode(bytes: &[u8]) -> Option<String> {
    let letters = bytes.iter().filter(|b| b.is_ascii_alphabetic()).count();
    let mut accents = 0;
    let mut after_accent = false;
    let text: Option<String> = bytes
        .iter()
        .map(|byte| {
            let shared = SHARED.iter().find(|(_, known)| known == byte);
            let is_accent = !byte.is_ascii() && shared.is_none();
            // Буква с чёрточкой (`café`) бывает и в английском тексте, но не
            // подряд: подряд идут японские и русские.
            if is_accent && (after_accent || *byte < 0xC0) {
                return None;
            }
            after_accent = is_accent;
            accents += usize::from(is_accent);
            // У этих букв номер в западной Windows такой же, как в Юникоде.
            Some(shared.map_or(char::from(*byte), |(c, _)| *c))
        })
        .collect();
    text.filter(|_| accents * 4 <= letters)
}

/// На каком языке строка, которую `decode` не прочитал.
pub fn foreign(bytes: &[u8]) -> Option<Script> {
    if bytes.is_ascii() || decode(bytes).is_some() {
        return None;
    }
    // У японских букв первый байт почти всегда меньше русских номеров.
    let is_russian = bytes.iter().all(|byte| {
        byte.is_ascii()
            || matches!(byte, 0xA8 | 0xB8 | 0xC0..)
            || SHARED.iter().any(|(_, known)| known == byte)
    });
    Some(if is_russian {
        Script::Cyrillic
    } else {
        Script::Asian
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_and_typographic_signs_take_one_byte() {
        assert_eq!(
            encode("Ёж — «я»"),
            [0xA8, 0xE6, 32, 0x97, 32, 0xAB, 0xFF, 0xBB]
        );
        assert_eq!(encode("№1 日"), b"N1 ?");
    }

    #[test]
    fn only_english_text_is_read() {
        assert_eq!(decode(b"It\x92s\x85").as_deref(), Some("It’s…"));
        assert_eq!(decode(b"\x83\x65\x83\x58"), None);
        assert_eq!(decode(&encode("Привет")), None);
        assert_eq!(
            decode(b"The caf\xE9 is open").as_deref(),
            Some("The café is open")
        );
        assert_eq!(encode("café"), b"cafe");
        assert_eq!(foreign(b"\x83\x65\x83\x58"), Some(Script::Asian));
        assert_eq!(foreign(&encode("Ёж, привет…")), Some(Script::Cyrillic));
        assert_eq!(foreign(b"Hello"), None);
    }
}
