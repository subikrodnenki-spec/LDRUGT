//! Текст в объектах игры, у которых нет описания полей. Обычная сборка Unity
//! его выбрасывает, поэтому строки узнаются по записи: длина, затем UTF-8.

use std::path::Path;
use std::sync::Arc;

use super::bundle;
use super::reader::Reader;
use super::source::{InBundle, OnDisk, Source};
use super::speech;
use crate::FormatError;

/// Версии формата от Unity 2017 до Unity 6.
const VERSIONS: std::ops::RangeInclusive<u32> = 17..=22;
const MONO_BEHAVIOUR: i32 = 114;
const MONO_SCRIPT: i32 = 115;
const TEXT_ASSET: i32 = 49;
/// Описание объектов одного файла занимает мегабайты.
const MAX_METADATA: u64 = 128 << 20;
/// Больше весят только данные, а не текст.
const MAX_OBJECT: usize = 64 << 20;
const LONGEST_TEXT: usize = 20_000;

/// Где лежит скрипт: имя файла и номер объекта в нём.
pub type ScriptId = (String, i64);

/// Что нашлось в одном файле игры.
#[derive(Debug, Default)]
pub struct Found {
    /// Классы скриптов, на которые ссылаются объекты любых файлов.
    pub scripts: Vec<(ScriptId, String)>,
    pub objects: Vec<Object>,
    /// Приложенные к игре текстовые файлы: имя и содержимое.
    pub documents: Vec<(String, String)>,
}

#[derive(Debug)]
pub struct Object {
    pub script: ScriptId,
    pub id: i64,
    pub texts: Vec<String>,
    /// Таблица языков `I2 Localization`, если это она.
    pub table: Option<LanguageTable>,
    /// Реплики `Adventure Creator` на всех языках, если это они.
    pub speech: Option<Vec<speech::Line>>,
}

/// Таблица языков, которую игре дал плагин `I2 Localization`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageTable {
    pub languages: Vec<String>,
    /// Имя строки и её текст на каждом языке.
    pub terms: Vec<(String, Vec<String>)>,
}

/// Читает файл с объектами или бандл с такими файлами.
pub fn read(path: &Path) -> Result<Found, FormatError> {
    let mut disk = OnDisk::open(path)?;
    let mut found = Found::default();
    let start = usize::try_from(disk.size().min(8)).unwrap_or(0);
    if bundle::is_bundle(&disk.read_at(0, start)?) {
        let (blocks, entries) = bundle::contents(&mut disk)?;
        let blocks = Arc::new(blocks);
        for entry in entries {
            let mut file = InBundle::new(&mut disk, Arc::clone(&blocks), entry.start, entry.size);
            read_file(&mut file, &entry.name, &mut found)?;
        }
    } else {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        read_file(&mut disk, &name, &mut found)?;
    }
    Ok(found)
}

/// Объекты файла и имена файлов, на которые они ссылаются.
type Contents = (Vec<Placed>, Vec<String>);

struct Placed {
    id: i64,
    class: i32,
    start: u64,
    size: usize,
}

fn read_file(source: &mut dyn Source, name: &str, found: &mut Found) -> Result<(), FormatError> {
    // Рядом с объектами в бандле лежат картинки и звуки (`.resS`).
    let Some((objects, links)) = objects(source)? else {
        return Ok(());
    };
    let name = file_name(name);
    for object in objects {
        if object.size > MAX_OBJECT {
            continue;
        }
        let bytes = source.read_at(object.start, object.size)?;
        match object.class {
            MONO_SCRIPT => {
                if let Ok(class) = class_name(&bytes) {
                    found.scripts.push(((name.clone(), object.id), class));
                }
            }
            TEXT_ASSET => {
                let mut reader = Reader::new(&bytes, false);
                if let (Some(title), Some(text)) = (string(&mut reader), string(&mut reader)) {
                    found.documents.push((title, text));
                }
            }
            _ => found
                .objects
                .extend(behaviour(&bytes, &name, &links, object.id)),
        }
    }
    Ok(())
}

/// Объекты со скриптами и текстом, а также имена файлов, на которые они
/// ссылаются. `None`: это не файл с объектами.
fn objects(source: &mut dyn Source) -> Result<Option<Contents>, FormatError> {
    if source.size() < 48 {
        return Ok(None);
    }
    let head = source.read_at(0, 48)?;
    let mut reader = Reader::new(&head, true);
    let metadata = u64::from(reader.u32()?);
    let size = u64::from(reader.u32()?);
    let version = reader.u32()?;
    let data = u64::from(reader.u32()?);
    let big_endian = reader.u32()? >> 24 != 0;
    let (metadata, size, data, start) = if version >= 22 {
        let metadata = u64::from(reader.u32()?);
        // Картинки и звуки проверку размера не пройдут, и это не ошибка.
        let (Ok(size), Ok(data)) = (reader.long_size(), reader.long_size()) else {
            return Ok(None);
        };
        (metadata, size as u64, data as u64, 48)
    } else {
        (metadata, size, data, 20)
    };
    if size != source.size() || !VERSIONS.contains(&version) || big_endian {
        return Ok(None);
    }
    if metadata > MAX_METADATA {
        return Err(FormatError::new("описание объектов слишком большое"));
    }
    let bytes = source.read_at(start, usize::try_from(metadata).unwrap_or(usize::MAX))?;
    let mut reader = Reader::new(&bytes, false);
    reader.zero_ended()?;
    reader.i32()?;
    let has_fields = reader.u8()? != 0;
    let mut classes = Vec::new();
    for _ in 0..reader.size()? {
        classes.push(skip_type(&mut reader, version, has_fields)?);
    }
    let mut objects = Vec::new();
    for _ in 0..reader.size()? {
        reader.align(4)?;
        let id = reader.i64()?;
        let start = if version >= 22 {
            reader.long_size()? as u64
        } else {
            u64::from(reader.u32()?)
        };
        let size = reader.u32()? as usize;
        let class = *classes
            .get(reader.size()?)
            .ok_or_else(|| FormatError::new("у объекта неизвестный тип"))?;
        if [MONO_BEHAVIOUR, MONO_SCRIPT, TEXT_ASSET].contains(&class) {
            let start = data.saturating_add(start);
            objects.push(Placed {
                id,
                class,
                start,
                size,
            });
        }
    }
    for _ in 0..reader.size()? {
        reader.i32()?;
        reader.align(4)?;
        reader.i64()?;
    }
    let mut links = Vec::new();
    for _ in 0..reader.size()? {
        reader.zero_ended()?;
        reader.take(20)?;
        links.push(file_name(&String::from_utf8_lossy(reader.zero_ended()?)));
    }
    objects.sort_unstable_by_key(|object| object.start);
    Ok(Some((objects, links)))
}

fn skip_type(reader: &mut Reader<'_>, version: u32, has_fields: bool) -> Result<i32, FormatError> {
    let class = reader.i32()?;
    reader.take(3)?;
    if class == MONO_BEHAVIOUR {
        reader.take(16)?;
    }
    reader.take(16)?;
    if has_fields {
        let count = reader.size()?;
        let names = reader.size()?;
        let node = if version >= 19 { 32 } else { 24 };
        reader.take(count.saturating_mul(node))?;
        reader.take(names)?;
        if version >= 21 {
            let dependencies = reader.size()?;
            reader.take(dependencies.saturating_mul(4))?;
        }
    }
    Ok(class)
}

/// `archive:/CAB-1/CAB-1` и `Library/unity default resources` тоже имена файлов.
fn file_name(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.to_lowercase()
}

fn class_name(bytes: &[u8]) -> Result<String, FormatError> {
    let broken = || FormatError::new("описание скрипта устроено незнакомым образом");
    let mut reader = Reader::new(bytes, false);
    string(&mut reader).ok_or_else(broken)?;
    // Порядок выполнения и сумма полей.
    reader.take(20)?;
    string(&mut reader).ok_or_else(broken)
}

fn behaviour(bytes: &[u8], file: &str, links: &[String], id: i64) -> Option<Object> {
    let mut reader = Reader::new(bytes, false);
    // Ссылка на предмет сцены и включён ли скрипт.
    reader.take(16).ok()?;
    let link = reader.size().ok()?;
    let script = reader.i64().ok()?;
    let script_file = match link.checked_sub(1) {
        None => file.to_owned(),
        Some(link) => links.get(link)?.clone(),
    };
    string(&mut reader)?;
    let table = language_table(&reader);
    let speech = if table.is_none() {
        speech::lines(&reader)
    } else {
        None
    };
    let is_known = table.is_some() || speech.is_some();
    let texts = if is_known {
        Vec::new()
    } else {
        strings(&mut reader)
    };
    (is_known || !texts.is_empty()).then_some(Object {
        script: (script_file, script),
        id,
        texts,
        table,
        speech,
    })
}

/// Строка с длиной впереди. Если это не она, место чтения не сдвигается.
pub(super) fn string(reader: &mut Reader<'_>) -> Option<String> {
    let mut ahead = reader.clone();
    let length = ahead.size().ok()?;
    let text = std::str::from_utf8(ahead.take(length).ok()?).ok()?;
    let text = text.to_owned();
    // В конце объекта выравнивания может и не быть.
    let _ = ahead.align(4);
    *reader = ahead;
    Some(text)
}

fn strings(reader: &mut Reader<'_>) -> Vec<String> {
    let mut found = Vec::new();
    while reader.left() > 4 {
        let mut ahead = reader.clone();
        match string(&mut ahead) {
            Some(text) if is_text(&text) => {
                found.push(text);
                *reader = ahead;
            }
            _ => {
                if reader.take(4).is_err() {
                    break;
                }
            }
        }
    }
    found
}

fn is_text(text: &str) -> bool {
    (2..=LONGEST_TEXT).contains(&text.len())
        && text
            .chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t' | '\u{b}'))
        && crate::has_english_words(text)
}

/// Перед таблицей стоят несколько настроек, и в каждой версии плагина свои,
/// поэтому её начало ищется.
fn language_table(start: &Reader<'_>) -> Option<LanguageTable> {
    const SETTINGS: usize = 64;
    let mut reader = start.clone();
    for _ in 0..SETTINGS {
        if reader.left() < 32 {
            return None;
        }
        let mut ahead = reader.clone();
        if let Some(terms) = terms(&mut ahead)
            && let Some(languages) = languages(&mut ahead)
        {
            return Some(LanguageTable { languages, terms });
        }
        reader.take(4).ok()?;
    }
    None
}

fn terms(reader: &mut Reader<'_>) -> Option<Vec<(String, Vec<String>)>> {
    const FEWEST: usize = 2;
    let count = reader.size().ok()?;
    if count < FEWEST || count > reader.left() / 16 {
        return None;
    }
    let mut terms = Vec::new();
    for _ in 0..count {
        let name = string(reader)?;
        // Вид строки: текст, шрифт, картинка и так далее.
        let kind = reader.size().ok()?;
        if name.is_empty() || kind > 32 {
            return None;
        }
        let texts = string_list(reader)?;
        if texts.is_empty() {
            return None;
        }
        // Отметки и отдельный текст для сенсорных экранов. Раньше их порядок
        // был другим.
        let mut ahead = reader.clone();
        let is_new = flags(&mut ahead, texts.len()).and_then(|()| string_list(&mut ahead));
        if is_new.is_some() {
            *reader = ahead;
        } else {
            string_list(reader)?;
            flags(reader, texts.len())?;
        }
        if kind == 0 {
            terms.push((name, texts));
        }
    }
    Some(terms)
}

pub(super) fn string_list(reader: &mut Reader<'_>) -> Option<Vec<String>> {
    const MOST: usize = 128;
    let count = reader.size().ok().filter(|count| *count <= MOST)?;
    (0..count).map(|_| string(reader)).collect()
}

fn flags(reader: &mut Reader<'_>, languages: usize) -> Option<()> {
    let count = reader.size().ok()?;
    if count != languages {
        return None;
    }
    reader.take(count).ok()?;
    reader.align(4).ok()
}

/// Названия языков идут после строк и ещё нескольких настроек.
fn languages(reader: &mut Reader<'_>) -> Option<Vec<String>> {
    const SETTINGS: usize = 32;
    for _ in 0..SETTINGS {
        let mut ahead = reader.clone();
        if let Some(names) = language_names(&mut ahead) {
            return Some(names);
        }
        reader.take(4).ok()?;
    }
    None
}

fn language_names(reader: &mut Reader<'_>) -> Option<Vec<String>> {
    const MOST: usize = 128;
    const LONGEST_CODE: usize = 12;
    let count = reader
        .size()
        .ok()
        .filter(|count| (1..=MOST).contains(count))?;
    let mut names = Vec::new();
    for _ in 0..count {
        let name = string(reader).filter(|name| name.chars().any(char::is_alphabetic))?;
        string(reader).filter(|code| code.len() <= LONGEST_CODE)?;
        // Отметки языка.
        reader.take(4).ok()?;
        names.push(name);
    }
    Some(names)
}

#[cfg(all(test, feature = "samples"))]
mod tests {
    use super::*;
    use crate::unity::samples;

    fn read_bytes(bytes: &[u8]) -> Result<Found, FormatError> {
        let dir = tempfile::tempdir().expect("временная папка");
        let path = dir.path().join("level0");
        std::fs::write(&path, bytes).expect("файл пишется");
        read(&path)
    }

    #[test]
    fn texts_are_found_without_a_description_of_fields() {
        let bytes = samples::scene(&[
            ("TextMeshProUGUI", &["New game"]),
            ("Dialogue", &["Привет, stranger", "id_7", "42"]),
        ]);
        let found = read_bytes(&bytes).expect("файл читается");
        let class = |object: &Object| {
            let script = found.scripts.iter().find(|(id, _)| *id == object.script);
            script.expect("скрипт есть").1.clone()
        };
        let objects: Vec<_> = found
            .objects
            .iter()
            .map(|object| (class(object), object.texts.clone()))
            .collect();
        let texts = |list: &[&str]| {
            list.iter()
                .map(|text| (*text).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            objects,
            [
                ("TextMeshProUGUI".to_owned(), texts(&["New game"])),
                ("Dialogue".to_owned(), texts(&["Привет, stranger", "id_7"])),
            ]
        );
    }

    #[test]
    fn language_table_is_read_with_its_languages() {
        let bytes = samples::language_table(
            &[("English", "en"), ("French", "fr")],
            &[
                ("menu/play", &["Play", "Jouer"]),
                ("menu/quit", &["Quit", "Quitter"]),
            ],
        );
        let found = read_bytes(&bytes).expect("файл читается");
        let table = found.objects[0].table.as_ref().expect("таблица узнана");
        assert_eq!(table.languages, ["English", "French"]);
        assert_eq!(table.terms[1].1, ["Quit", "Quitter"]);
    }

    #[test]
    fn damaged_file_never_causes_a_panic() {
        let bytes = samples::scene(&[("Text", &["New game", "Continue the story"])]);
        for place in (0..bytes.len()).step_by(3) {
            let mut broken = bytes.clone();
            broken[place] ^= 0xFF;
            let _ = read_bytes(&broken);
        }
        let bundle = samples::bundle(&[], true);
        for place in (0..bundle.len()).step_by(3) {
            let mut broken = bundle.clone();
            broken[place] ^= 0xFF;
            let _ = read_bytes(&broken);
        }
    }
}
