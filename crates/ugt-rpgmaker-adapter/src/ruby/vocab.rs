//! Слова боя, магазина и сохранения в VX и VX Ace лежат не в базе данных, а в
//! скрипте `Vocab`: `ShopBuy = "Buy"`.

use std::io::{Read, Write};
use std::sync::LazyLock;

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use regex::{Captures, Regex};

use super::marshal::{Marshal, Value};

static WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)^([ \t]*([A-Z]\w*)[ \t]*=[ \t]*")((?:[^"\\\n]|\\.)+)("[ \t\r]*(?:#.*)?)$"#)
        .expect("проверено тестами")
});

/// Больше этого скрипты не бывают.
const LARGEST: u64 = 16 << 20;

/// Обходит слова и заменяет те, для которых `edit` вернула перевод.
/// `None`, если менять нечего.
pub fn visit(
    scripts: &mut Marshal,
    edit: &mut dyn FnMut(&str, &str) -> Option<String>,
) -> Option<()> {
    let Value::Array(list) = &scripts.values[scripts.root] else {
        return None;
    };
    // Каждый скрипт это `[номер, название, сжатый текст]`.
    let code = list.iter().find_map(|script| {
        let Value::Array(parts) = &scripts.values[*script] else {
            return None;
        };
        let name = &scripts.values[*parts.get(1)?];
        (*name == Value::Text(b"Vocab".to_vec())).then(|| parts.get(2).copied())?
    })?;
    let Value::Text(packed) = &scripts.values[code] else {
        return None;
    };
    let mut source = String::new();
    ZlibDecoder::new(packed.as_slice())
        .take(LARGEST)
        .read_to_string(&mut source)
        .ok()?;
    let changed = WORD.replace_all(&source, |found: &Captures<'_>| {
        let word = unescape(&found[3])
            .and_then(|word| edit(&found[2], &word))
            .map_or_else(|| found[3].to_owned(), |word| escape(&word));
        format!("{}{word}{}", &found[1], &found[4])
    });
    if changed == source {
        return None;
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(changed.as_bytes()).ok()?;
    scripts.values[code] = Value::Text(encoder.finish().ok()?);
    Some(())
}

/// Строка без оформления языка Ruby. `None`, если в ней есть что-то сложнее:
/// например, вычисление внутри строки.
fn unescape(source: &str) -> Option<String> {
    let mut text = String::with_capacity(source.len());
    let mut letters = source.chars();
    while let Some(letter) = letters.next() {
        text.push(match letter {
            '\\' => match letters.next()? {
                'n' => '\n',
                sign @ ('\\' | '"' | '\'' | '#') => sign,
                _ => return None,
            },
            '#' => return None,
            letter => letter,
        });
    }
    Some(text)
}

/// После этого строка остаётся просто строкой: код из перевода не запустится.
fn escape(text: &str) -> String {
    let mut source = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '\n' => source.push_str("\\n"),
            '\r' => {}
            '\\' | '"' | '#' => source.extend(['\\', letter]),
            letter => source.push(letter),
        }
    }
    source
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_words_are_found() {
        let source = "module Vocab\n  ShopBuy = \"Buy\"  # кнопка\r\n  Gold = \"%s\\\\G found!\"\n  \
                      A = \"a\" + b\n  def x\n    y = \"no\"\n";
        let found: Vec<_> = WORD
            .captures_iter(source)
            .map(|found| (found[2].to_owned(), found[3].to_owned()))
            .collect();
        assert_eq!(
            found,
            [
                ("ShopBuy".to_owned(), "Buy".to_owned()),
                ("Gold".to_owned(), "%s\\\\G found!".to_owned())
            ]
        );
    }

    #[test]
    fn translation_cannot_become_code() {
        assert_eq!(unescape(r"%s\\G found!").as_deref(), Some(r"%s\G found!"));
        for source in ["#{exit}", r"\u0041", "конец\\"] {
            assert_eq!(unescape(source), None, "{source}");
        }
        assert_eq!(escape("\"; exit; #{x}\n"), r#"\"; exit; \#{x}\n"#);
        for text in [r"\G", "a \"b\" #c\nd"] {
            assert_eq!(unescape(&escape(text)).as_deref(), Some(text));
        }
    }
}
