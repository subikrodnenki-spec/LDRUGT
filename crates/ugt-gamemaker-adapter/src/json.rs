//! Файл языка: `"ключ": "текст"`. Меняются только сами значения, всё остальное
//! в файле остаётся до последнего байта: игра бывает к этому придирчива.

use std::collections::HashMap;
use std::ops::Range;

/// Текст и его место в файле вместе с кавычками.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    pub key: String,
    pub text: String,
    pub place: Range<usize>,
}

/// Все строки файла, перед которыми стоит ключ. `None`: это не JSON.
pub fn values(source: &str) -> Option<Vec<Value>> {
    let json = source.strip_prefix('\u{feff}').unwrap_or(source);
    let skipped = source.len() - json.len();
    let parsed: serde_json::Value = serde_json::from_str(json).ok()?;
    if !parsed.is_object() {
        return None;
    }
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut key = String::new();
    let mut at = skipped;
    while let Some(start) = bytes[at..].iter().position(|byte| *byte == b'"') {
        let start = at + start;
        let mut end = start + 1;
        while *bytes.get(end)? != b'"' {
            end += if bytes[end] == b'\\' { 2 } else { 1 };
        }
        end += 1;
        let text: String = serde_json::from_str(source.get(start..end)?).ok()?;
        if source[end..].trim_start().starts_with(':') {
            key = text;
        } else {
            let count = seen.entry(key.clone()).or_default();
            let name = if *count == 0 {
                key.clone()
            } else {
                format!("{key}#{count}")
            };
            *count += 1;
            found.push(Value {
                key: name,
                text,
                place: start..end,
            });
        }
        at = end;
    }
    Some(found)
}

/// Файл с новыми значениями. Они идут в том же порядке, что и прежние.
pub fn replace(source: &str, changes: &[(Range<usize>, String)]) -> String {
    let mut built = String::with_capacity(source.len());
    let mut end = 0;
    for (place, text) in changes {
        built.push_str(&source[end..place.start]);
        built.push_str(&serde_json::Value::from(text.as_str()).to_string());
        end = place.end;
    }
    built.push_str(&source[end..]);
    built
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_values_change() {
        let source = "\u{feff}{\n  \"date\": \"15\",\n  \"date\": \"16\", \"n\": 5,\r\n  \"a\\\"b\": \"He said \\\"hi\\\"\\\\E1\"\n}";
        let found = values(source).expect("это JSON");
        let texts: Vec<_> = found
            .iter()
            .map(|value| (value.key.as_str(), value.text.as_str()))
            .collect();
        assert_eq!(
            texts,
            [
                ("date", "15"),
                ("date#1", "16"),
                ("a\"b", "He said \"hi\"\\E1")
            ]
        );
        assert_eq!(replace(source, &[]), source);
        let changed = replace(source, &[(found[2].place.clone(), "Он: \"да\"".to_owned())]);
        assert_eq!(
            changed,
            source.replace("He said \\\"hi\\\"\\\\E1", "Он: \\\"да\\\"")
        );
        assert_eq!(values("[1]"), None);
        assert_eq!(values("not json"), None);
    }
}
