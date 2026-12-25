//! Сжатие коротких английских строк, которое Godot применяет в таблицах
//! переводов: частые сочетания букв заменены номерами. Другой словарь движок не
//! поймёт, поэтому он взят из библиотеки smaz:
//!
//! Copyright (c) 2006-2009, Salvatore Sanfilippo. All rights reserved.
//!
//! Redistribution and use in source and binary forms, with or without
//! modification, are permitted provided that the following conditions are met:
//! redistributions of source code must retain the above copyright notice, this
//! list of conditions and the following disclaimer; redistributions in binary
//! form must reproduce the above copyright notice, this list of conditions and
//! the following disclaimer in the documentation and/or other materials
//! provided with the distribution; neither the name of Smaz nor the names of its
//! contributors may be used to endorse or promote products derived from this
//! software without specific prior written permission.
//!
//! THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
//! AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
//! IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
//! DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE
//! FOR ANY DAMAGES ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE.

#[rustfmt::skip]
const WORDS: [&str; 254] = [
    " ", "the", "e", "t", "a", "of", "o", "and", "i", "n", "s", "e ", "r", " th", " t", "in",
    "he", "th", "h", "he ", "to", "\r\n", "l", "s ", "d", " a", "an", "er", "c", " o", "d ",
    "on", " of", "re", "of ", "t ", ", ", "is", "u", "at", "   ", "n ", "or", "which", "f", "m",
    "as", "it", "that", "\n", "was", "en", "  ", " w", "es", " an", " i", "\r", "f ", "g", "p",
    "nd", " s", "nd ", "ed ", "w", "ed", "http://", "for", "te", "ing", "y ", "The", " c", "ti",
    "r ", "his", "st", " in", "ar", "nt", ",", " to", "y", "ng", " h", "with", "le", "al",
    "to ", "b", "ou", "be", "were", " b", "se", "o ", "ent", "ha", "ng ", "their", "\"", "hi",
    "from", " f", "in ", "de", "ion", "me", "v", ".", "ve", "all", "re ", "ri", "ro", "is ",
    "co", "f t", "are", "ea", ". ", "her", " m", "er ", " p", "es ", "by", "they", "di", "ra",
    "ic", "not", "s, ", "d t", "at ", "ce", "la", "h ", "ne", "as ", "tio", "on ", "n t", "io",
    "we", " a ", "om", ", a", "s o", "ur", "li", "ll", "ch", "had", "this", "e t", "g ",
    "e\r\n", " wh", "ere", " co", "e o", "a ", "us", " d", "ss", "\n\r\n", "\r\n\r", "=\"",
    " be", " e", "s a", "ma", "one", "t t", "or ", "but", "el", "so", "l ", "e s", "s,", "no",
    "ter", " wa", "iv", "ho", "e a", " r", "hat", "s t", "ns", "ch ", "wh", "tr", "ut", "/",
    "have", "ly ", "ta", " ha", " on", "tha", "-", " l", "ati", "en ", "pe", " re", "there",
    "ass", "si", " fo", "wa", "ec", "our", "who", "its", "z", "fo", "rs", ">", "ot", "un", "<",
    "im", "th ", "nc", "ate", "><", "ver", "ad", " we", "ly", "ee", " n", "id", " cl", "ac",
    "il", "</", "rt", " wi", "div", "e, ", " it", "whi", " ma", "ge", "x", "e c", "men", ".com",
];

/// `None`: строка обрывается.
pub fn unpack(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut result = Vec::new();
    let mut rest = bytes.iter();
    while let Some(code) = rest.next() {
        match code {
            // Дальше один или несколько знаков как есть.
            254 => result.push(*rest.next()?),
            255 => {
                let length = usize::from(*rest.next()?) + 1;
                let (whole, tail) = rest.as_slice().split_at_checked(length)?;
                result.extend(whole);
                rest = tail.iter();
            }
            code => result.extend(WORDS[usize::from(*code)].as_bytes()),
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::unpack;

    #[test]
    fn words_and_plain_letters_are_unpacked() {
        assert_eq!(
            unpack(&[1, 0, 254, b'Q', 255, 1, b'1', b'2']),
            Some(b"the Q12".to_vec())
        );
        assert_eq!(unpack(&[255, 9, b'a']), None);
        assert_eq!(unpack(&[254]), None);
    }
}
