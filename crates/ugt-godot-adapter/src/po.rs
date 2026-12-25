//! Файл перевода `.po`: такие Godot читает сам, без лишних программ.

use std::collections::BTreeMap;

pub fn write(words: &BTreeMap<String, String>, language: &str) -> String {
    let mut text = format!("msgid \"\"\nmsgstr \"\"\n\"Language: {language}\\n\"\n");
    text.push_str("\"Content-Type: text/plain; charset=UTF-8\\n\"\n");
    for (original, translation) in words {
        text.push_str("\nmsgid \"");
        escape(original, &mut text);
        text.push_str("\"\nmsgstr \"");
        escape(translation, &mut text);
        text.push_str("\"\n");
    }
    text
}

fn escape(source: &str, text: &mut String) {
    for letter in source.chars() {
        match letter {
            '"' => text.push_str("\\\""),
            '\\' => text.push_str("\\\\"),
            '\n' => text.push_str("\\n"),
            '\r' => text.push_str("\\r"),
            '\t' => text.push_str("\\t"),
            letter => text.push(letter),
        }
    }
}

/// Читает то, что написал [`write`]. `None`: файл испорчен.
pub fn read(text: &str) -> Option<BTreeMap<String, String>> {
    let mut words = BTreeMap::new();
    let mut blocks = text.split("\n\n");
    if !blocks.next()?.contains("\"Language: ") {
        return None;
    }
    for block in blocks {
        let (original, translation) = block.trim_end().split_once('\n')?;
        let value = |line: &str, name: &str| {
            unescape(
                line.strip_prefix(name)?
                    .strip_prefix(" \"")?
                    .strip_suffix('"')?,
            )
        };
        words.insert(value(original, "msgid")?, value(translation, "msgstr")?);
    }
    Some(words)
}

fn unescape(source: &str) -> Option<String> {
    let mut text = String::new();
    let mut letters = source.chars();
    while let Some(letter) = letters.next() {
        text.push(match letter {
            '\\' => match letters.next()? {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                sign => sign,
            },
            '"' | '\n' => return None,
            letter => letter,
        });
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_written_is_read_back() {
        let words = BTreeMap::from([
            ("Start".to_owned(), "Начать".to_owned()),
            (
                "Say \"hi\"\n\nto\tme".to_owned(),
                "Скажи «привет»\n\nмне".to_owned(),
            ),
        ]);
        let text = write(&words, "ru");
        assert!(text.contains("msgid \"Say \\\"hi\\\"\\n\\nto\\tme\"\n"));
        assert_eq!(read(&text), Some(words));
        assert_eq!(read(text.trim_end().trim_end_matches('"')), None);
        assert_eq!(read(""), None);
    }
}
