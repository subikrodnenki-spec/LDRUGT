//! Текст внутри файлов игры: сцен, ресурсов, сценариев и JSON.
//!
//! Движок ищет перевод по самому тексту. Поэтому лишняя найденная строка
//! безвредна: если её нет на экране, её перевод никто не спросит.

use std::io::Read;
use std::sync::LazyLock;

use regex::Regex;
use ruzstd::decoding::StreamingDecoder;
use serde_json::Value;
use ugt_core::Script;

/// Большие ресурсы это модели и текстуры, текста в них нет.
pub const MAX_FILE: u64 = 8 << 20;
const MAX_UNPACKED: u64 = 64 << 20;
const MAX_TEXT: usize = 20_000;

/// Есть ли смысл искать текст в этом файле.
pub fn is_text_file(name: &str) -> bool {
    let kind = name.rsplit_once('.').map_or("", |(_, kind)| kind);
    matches!(
        kind,
        "scn" | "res" | "tscn" | "tres" | "gd" | "gdc" | "json"
    )
}

/// Все строки файла, которые похожи на текст для игрока.
/// `None`: файл не читается.
pub fn strings(name: &str, bytes: &[u8]) -> Option<Vec<String>> {
    let kind = name.rsplit_once('.').map_or("", |(_, kind)| kind);
    let found = match kind {
        "scn" | "res" => resource(bytes)?,
        "gdc" => whole(script(bytes)?),
        "gd" => whole(literals(&String::from_utf8_lossy(bytes))),
        "json" => json(bytes),
        _ => literals(&String::from_utf8_lossy(bytes)),
    };
    Some(found.into_iter().filter(|text| is_shown(text)).collect())
}

/// Без кусков вроде `" Days"`: сценарий склеивает из них фразу, а движок ищет
/// перевод только для готовой.
fn whole(mut texts: Vec<String>) -> Vec<String> {
    texts.retain(|text| !text.starts_with(' ') && !text.ends_with(' '));
    texts
}

fn number(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    let bytes = <[u8; 4]>::try_from(bytes).ok()?;
    usize::try_from(u32::from_le_bytes(bytes)).ok()
}

fn unpack(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut result = Vec::new();
    StreamingDecoder::new(bytes)
        .ok()?
        .take(MAX_UNPACKED)
        .read_to_end(&mut result)
        .ok()?;
    Some(result)
}

/// Ресурс Godot без сжатия: иногда он сжат по частям.
pub fn unpacked_resource(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"RSCC") {
        return bytes.starts_with(b"RSRC").then(|| bytes.to_vec());
    }
    // 2: сжатие Zstandard. Другие способы движок сам не выбирает.
    if number(bytes, 4)? != 2 {
        return None;
    }
    let block = number(bytes, 8).filter(|size| *size > 0)?;
    let total = number(bytes, 12)?;
    let count = total / block + 1;
    let mut at = count.checked_mul(4)?.checked_add(16)?;
    let mut result = Vec::new();
    for index in 0..count {
        let size = number(bytes, 16 + index * 4)?;
        let part = bytes.get(at..at.checked_add(size)?)?;
        at += size;
        if result.len() < total {
            result.extend(unpack(part)?);
        }
        if result.len() as u64 > MAX_UNPACKED {
            return None;
        }
    }
    // Сжатое содержимое записано без подписи.
    Some(if result.starts_with(b"RSRC") {
        result
    } else {
        [b"RSRC", &result[..]].concat()
    })
}

fn resource(bytes: &[u8]) -> Option<Vec<String>> {
    const STRING: usize = 5;
    const LIST: usize = 34;
    Some(tagged(&unpacked_resource(bytes)?, STRING, Some(LIST)))
}

/// Скомпилированный сценарий. С Godot 4 он сжат.
fn script(bytes: &[u8]) -> Option<Vec<String>> {
    const STRING: usize = 4;
    if !bytes.starts_with(b"GDSC") {
        return None;
    }
    let is_packed = number(bytes, 4)? >= 100 && number(bytes, 8)? > 0;
    if is_packed {
        return Some(tagged(&unpack(bytes.get(12..)?)?, STRING, None));
    }
    Some(tagged(bytes, STRING, None))
}

/// Строки, перед которыми стоит номер типа и длина.
fn tagged(bytes: &[u8], string: usize, list: Option<usize>) -> Vec<String> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(tag) = number(bytes, at) {
        if tag == string
            && let Some((text, end)) = string_at(bytes, at + 4)
        {
            found.push(text);
            at = end;
            continue;
        }
        if Some(tag) == list
            && let Some((texts, end)) = list_at(bytes, at + 4)
        {
            found.extend(texts);
            at = end;
            continue;
        }
        at += 1;
    }
    found
}

fn string_at(bytes: &[u8], at: usize) -> Option<(String, usize)> {
    let length = number(bytes, at).filter(|length| (2..=MAX_TEXT).contains(length))?;
    let start = at + 4;
    let end = start.checked_add(length)?;
    let text = std::str::from_utf8(bytes.get(start..end)?).ok()?;
    // В ресурсах длина считается вместе с нулём на конце, в сценариях без него.
    let text = text.strip_suffix('\0').unwrap_or(text);
    let is_text = !text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'));
    is_text.then(|| (text.to_owned(), end))
}

fn list_at(bytes: &[u8], at: usize) -> Option<(Vec<String>, usize)> {
    let count = number(bytes, at).filter(|count| (1..=10_000).contains(count))?;
    let mut at = at + 4;
    let mut texts = Vec::new();
    for _ in 0..count {
        let (text, end) = string_at(bytes, at)?;
        texts.push(text);
        at = end;
    }
    Some((texts, at))
}

fn json(bytes: &[u8]) -> Vec<String> {
    fn visit(value: Value, found: &mut Vec<String>) {
        match value {
            Value::String(text) => found.push(text),
            Value::Array(items) => items.into_iter().for_each(|item| visit(item, found)),
            Value::Object(fields) => fields.into_iter().for_each(|(_, item)| visit(item, found)),
            _ => {}
        }
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut found = Vec::new();
    if let Ok(value) = serde_json::from_slice(bytes) {
        visit(value, &mut found);
    }
    found
}

/// Строки в кавычках из обычных текстовых сценариев и сцен.
fn literals(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut letters = source.chars();
    while let Some(letter) = letters.next() {
        if letter == '#' {
            // Комментарий. В сценах так не пишут, а в цвете `#fff` кавычка
            // уже открыта, и сюда он не попадёт.
            letters.by_ref().take_while(|c| *c != '\n').for_each(drop);
        }
        if letter != '"' {
            continue;
        }
        let mut text = String::new();
        while let Some(letter) = letters.next() {
            match letter {
                '"' => break,
                '\\' => match letters.next() {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    Some(sign) => text.push(sign),
                    None => {}
                },
                letter => text.push(letter),
            }
        }
        found.push(text);
    }
    found
}

/// Место для числа: готовой фразы с ним в файлах нет, и движок её не найдёт.
static FORMAT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"%[-+0-9.*]*[sdfcxXov]|\{\w*\}").expect("выражение проверено тестами")
});
static CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\w+://|;\s*\n|shader_type|\bfunc \w+\(").expect("выражение проверено тестами")
});
/// Обычное слово: `Start`, `EXIT`, `Quit!`, но не `StandardMaterial3D`.
static WORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\W*\p{Lu}(?:\p{Ll}*|\p{Lu}*)(?:['’.-]\p{L}+)*\W*$")
        .expect("выражение проверено тестами")
});

fn is_shown(text: &str) -> bool {
    if text.chars().filter(|c| c.is_alphabetic()).count() < 2
        || CODE.is_match(text)
        || FORMAT.is_match(text)
        // Такую строку движок не прочитает из файла перевода.
        || text.contains('\\')
    {
        return false;
    }
    if text.trim().contains([' ', '\n']) {
        return true;
    }
    // У других языков нет пробелов и больших букв.
    Script::of(text) != Some(Script::Latin) || (WORD.is_match(text) && !text.contains(['_', '/']))
}

/// Оформление `[b]…[/b]` в привычном переводчику виде: `<b>…</b>`.
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[(/?[a-z_]+(?:[ =][^\]\n]*)?)\]").expect("выражение проверено тестами")
});
static COMMON_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<(/?[a-z_]+(?:[ =][^>\n]*)?)>").expect("выражение проверено тестами")
});

pub fn to_common(text: &str) -> String {
    TAG.replace_all(text, "<$1>").into_owned()
}

/// `original` это строка игры: если скобок в ней не было, их и не нужно.
pub fn from_common(original: &str, translation: &str) -> String {
    if TAG.is_match(original) {
        COMMON_TAG.replace_all(translation, "[$1]").into_owned()
    } else {
        translation.to_owned()
    }
}

/// Все ли теги на месте.
pub fn has_same_tags(original: &str, translation: &str) -> bool {
    let tags = |text: &str| {
        let mut tags: Vec<_> = TAG
            .find_iter(text)
            .map(|found| found.as_str().to_owned())
            .collect();
        tags.sort_unstable();
        tags
    };
    tags(original) == tags(translation)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn put(bytes: &mut Vec<u8>, number: usize) {
        bytes.extend(u32::try_from(number).expect("мало").to_le_bytes());
    }

    /// Ресурс с отдельными строками и одним списком.
    pub fn scene(texts: &[&str], list: &[&str]) -> Vec<u8> {
        let mut bytes = b"RSRC\0\0\0\0\0\0\0\0".to_vec();
        let string = |bytes: &mut Vec<u8>, text: &str| {
            put(bytes, text.len() + 1);
            bytes.extend(text.as_bytes());
            bytes.push(0);
        };
        for text in texts {
            put(&mut bytes, 5);
            string(&mut bytes, text);
            put(&mut bytes, 7);
        }
        put(&mut bytes, 34);
        put(&mut bytes, list.len());
        for text in list {
            string(&mut bytes, text);
        }
        bytes.extend(b"RSRC");
        bytes
    }

    pub fn code(texts: &[&str]) -> Vec<u8> {
        let mut bytes = b"GDSC".to_vec();
        put(&mut bytes, 13);
        for text in texts {
            put(&mut bytes, 4);
            put(&mut bytes, text.len());
            bytes.extend(text.as_bytes());
            bytes.resize(bytes.len().next_multiple_of(4), 0);
        }
        bytes
    }

    #[test]
    fn scenes_and_scripts_are_read() {
        let bytes = scene(
            &["Start game", "Label3D", "Exit"],
            &["Easy mode", "Hard mode"],
        );
        let expected = ["Start game", "Exit", "Easy mode", "Hard mode"];
        assert_eq!(strings("a.scn", &bytes).expect("сцена читается"), expected);

        // Та же сцена, сжатая по частям.
        let block = 40;
        let parts: Vec<_> = bytes
            .chunks(block)
            .map(|part| {
                ruzstd::encoding::compress_to_vec(
                    part,
                    ruzstd::encoding::CompressionLevel::Uncompressed,
                )
            })
            .collect();
        assert_ne!(bytes.len() % block, 0);
        let mut packed = b"RSCC".to_vec();
        for number in [2, block, bytes.len()] {
            put(&mut packed, number);
        }
        for part in &parts {
            put(&mut packed, part.len());
        }
        packed.extend(parts.concat());
        assert_eq!(strings("a.scn", &packed).expect("сцена читается"), expected);

        let bytes = code(&[
            "idle",
            "You found a key!",
            "res://a b.png",
            "Day %d of 7",
            " Days left",
        ]);
        assert_eq!(
            strings("a.gdc", &bytes).expect("сценарий читается"),
            ["You found a key!"]
        );
        let body = ruzstd::encoding::compress_to_vec(
            &bytes[8..],
            ruzstd::encoding::CompressionLevel::Uncompressed,
        );
        let mut packed = b"GDSC".to_vec();
        put(&mut packed, 101);
        put(&mut packed, bytes.len() - 8);
        packed.extend(body);
        assert_eq!(
            strings("a.gdc", &packed).expect("сценарий читается"),
            ["You found a key!"]
        );
    }

    #[test]
    fn plain_files_are_read() {
        let source = "# \"не текст\"\nlabel.text = \"Say \\\"hi\\\"\\nto me\"\nplay(\"walk\")";
        assert_eq!(
            strings("a.gd", source.as_bytes()).expect("сценарий читается"),
            ["Say \"hi\"\nto me"]
        );
        let json = br#"{"id": "npc_1", "lines": ["Hello there.", {"text": "Go away!"}]}"#;
        assert_eq!(
            strings("a.json", json).expect("файл читается"),
            ["Hello there.", "Go away!"]
        );
    }

    #[test]
    fn damaged_files_are_refused() {
        assert_eq!(strings("a.scn", b"RSC"), None);
        assert_eq!(
            strings("a.scn", b"RSCC\x02\0\0\0\x01\0\0\0\xff\xff\xff\xff"),
            None
        );
        assert_eq!(strings("a.gdc", b"GDSC\x65\0\0\0\x05\0\0\0abc"), None);
        assert_eq!(
            strings("a.scn", b"RSRC\x05\0\0\0\xff\xff\xff\xff"),
            Some(vec![])
        );
    }

    #[test]
    fn only_words_for_the_player_are_taken() {
        for text in [
            "Start",
            "EXIT",
            "Quit!",
            "Don't",
            "new game",
            "はじめる",
            "Начать",
        ] {
            assert!(is_shown(text), "{text}");
        }
        for text in [
            "walk",
            "Glock_17",
            "MeshInstance3D",
            "PackedScene",
            "a/b",
            "res://a b",
            "42",
            "{0} hp",
            "shader_type spatial",
        ] {
            assert!(!is_shown(text), "{text}");
        }
    }

    #[test]
    fn tags_survive_the_translation() {
        let original = "[color=red]Danger[/color] near [E]";
        let common = to_common(original);
        assert_eq!(common, "<color=red>Danger</color> near [E]");
        let back = from_common(original, "<color=red>Опасность</color> рядом с [E]");
        assert_eq!(back, "[color=red]Опасность[/color] рядом с [E]");
        assert!(has_same_tags(original, &back));
        assert!(!has_same_tags(original, "[color=red]Опасность рядом"));
        assert_eq!(from_common("a <b> c", "а <b> в"), "а <b> в");
    }
}
