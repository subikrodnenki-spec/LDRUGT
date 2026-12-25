//! Файл перевода: архив с описанием, переводами и словарём. Игры, её файлов и
//! английского текста внутри нет.
//!
//! Файл приходит от незнакомого человека, поэтому из него принимается только
//! ожидаемое: три известные записи, ограниченный размер, верные суммы. На диск
//! ничего не распаковывается, так что и пути из архива ни к чему не ведут.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ugt_core::{Character, Engine, Gender, StringId, Term};
use ugt_database::{HASH_LENGTH, SharedString};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::SharingError;

const FORMAT: &str = "ugt-translation";
const VERSION: u32 = 1;
const LANGUAGE: &str = "ru";

const MANIFEST: &str = "manifest.json";
const TRANSLATIONS: &str = "translations.json";
const GLOSSARY: &str = "glossary.json";

/// Больше файл перевода не бывает. Для сравнения: 10 тысяч строк LISA занимают 0,3 МБ.
pub const LARGEST_FILE: u64 = 32 * 1024 * 1024;
const LARGEST_MANIFEST: u64 = 64 * 1024;
const LARGEST_GLOSSARY: u64 = 4 * 1024 * 1024;
const LARGEST_TRANSLATIONS: u64 = 128 * 1024 * 1024;
const LONGEST_TEXT: usize = 20_000;
/// Самый длинный путь файла, номер строки, слово или имя.
const LONGEST_NAME: usize = 1_000;

/// Описание перевода. Его видно ещё до загрузки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    pub ugt_version: String,
    pub language: String,
    /// Название игры.
    pub title: String,
    /// Название, которое записано в файлах самой игры. По нему узнают игру, где
    /// текста в файлах не видно. Раньше его не записывали.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    /// Как подписался автор.
    pub author: Option<String>,
    pub note: Option<String>,
    /// Автор перевода, который взяли за основу.
    pub based_on: Option<String>,
    pub engine: Engine,
    pub steam_id: Option<u32>,
    /// Отпечаток сборки игры, для которой сделан перевод.
    pub fingerprint: String,
    pub lines: usize,
    /// Сколько строк проверил человек.
    pub reviewed: usize,
    pub hero: Option<Gender>,
    /// Суммы остальных записей архива.
    pub files: BTreeMap<String, String>,
}

/// Перевод игры целиком.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub manifest: Manifest,
    pub strings: Vec<SharedString>,
    pub terms: Vec<Term>,
    pub characters: Vec<Character>,
    /// Строки, которые в файле есть, но не годятся: пустые или слишком длинные.
    pub damaged: usize,
}

/// Строки одного файла игры.
#[derive(Serialize, Deserialize)]
struct Resource {
    path: String,
    lines: Vec<Line>,
}

#[derive(Serialize, Deserialize)]
struct Line {
    key: String,
    /// Отпечаток английской строки.
    hash: String,
    text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    reviewed: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Glossary {
    terms: Vec<TermEntry>,
    characters: Vec<CharacterEntry>,
}

#[derive(Serialize, Deserialize)]
struct TermEntry {
    source: String,
    translation: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct CharacterEntry {
    name: String,
    translation: Option<String>,
    gender: Option<Gender>,
}

impl Manifest {
    /// Описание без сумм: их добавит сборка файла.
    pub fn new(title: String, engine: Engine, fingerprint: String) -> Self {
        Self {
            format: FORMAT.to_owned(),
            version: VERSION,
            ugt_version: env!("CARGO_PKG_VERSION").to_owned(),
            language: LANGUAGE.to_owned(),
            title,
            product: None,
            author: None,
            note: None,
            based_on: None,
            engine,
            steam_id: None,
            fingerprint,
            lines: 0,
            reviewed: 0,
            hero: None,
            files: BTreeMap::new(),
        }
    }
}

/// Сумма файла: по ней узнают, что перевод в каталоге тот же самый.
#[must_use]
pub fn checksum(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Package {
    /// Собирает файл. Из одинаковых переводов получаются одинаковые файлы.
    pub fn to_bytes(&self) -> Result<Vec<u8>, SharingError> {
        let mut resources: Vec<Resource> = Vec::new();
        for string in &self.strings {
            let line = Line {
                key: string.id.key.clone(),
                hash: string.hash.clone(),
                text: string.translation.clone(),
                reviewed: string.is_reviewed,
            };
            match resources.last_mut() {
                Some(last) if last.path == string.id.resource => last.lines.push(line),
                _ => resources.push(Resource {
                    path: string.id.resource.clone(),
                    lines: vec![line],
                }),
            }
        }
        let glossary = Glossary {
            terms: self
                .terms
                .iter()
                .map(|term| TermEntry {
                    source: term.source.clone(),
                    translation: term.translation.clone(),
                })
                .collect(),
            characters: self
                .characters
                .iter()
                .map(|character| CharacterEntry {
                    name: character.name.clone(),
                    translation: character.translation.clone(),
                    gender: character.gender,
                })
                .collect(),
        };
        let parts = [
            (TRANSLATIONS, to_json(&resources)?),
            (GLOSSARY, to_json(&glossary)?),
        ];
        let mut manifest = self.manifest.clone();
        manifest.files = parts
            .iter()
            .map(|(name, bytes)| ((*name).to_owned(), checksum(bytes)))
            .collect();

        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(9));
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        let manifest = (MANIFEST, to_json(&manifest)?);
        for (name, bytes) in std::iter::once(&manifest).chain(&parts) {
            archive.start_file(*name, options).map_err(failed)?;
            archive.write_all(bytes).map_err(failed)?;
        }
        Ok(archive.finish().map_err(failed)?.into_inner())
    }

    /// Разбирает чужой файл и проверяет всё, что можно проверить без игры.
    pub fn read(bytes: &[u8]) -> Result<Self, SharingError> {
        if bytes.len() as u64 > LARGEST_FILE {
            return Err(bad("он слишком большой"));
        }
        let mut archive =
            ZipArchive::new(Cursor::new(bytes)).map_err(|_| bad("это не файл перевода"))?;
        let expected = [MANIFEST, TRANSLATIONS, GLOSSARY];
        if archive.len() != expected.len()
            || expected
                .iter()
                .any(|name| archive.index_for_name(name).is_none())
        {
            return Err(bad("внутри не то, что бывает в файле перевода"));
        }
        let manifest: Manifest =
            parse(&unpack(&mut archive, MANIFEST, LARGEST_MANIFEST)?, MANIFEST)?;
        if manifest.format != FORMAT || manifest.language != LANGUAGE {
            return Err(bad("в нём другие данные"));
        }
        if manifest.version != VERSION {
            return Err(bad(
                "он сделан более новой версией LDRUGT, обновите программу",
            ));
        }
        let mut part = |name, limit| {
            let bytes = unpack(&mut archive, name, limit)?;
            if manifest.files.get(name) != Some(&checksum(&bytes)) {
                return Err(bad("контрольные суммы не сходятся"));
            }
            Ok(bytes)
        };
        let resources: Vec<Resource> =
            parse(&part(TRANSLATIONS, LARGEST_TRANSLATIONS)?, TRANSLATIONS)?;
        let glossary: Glossary = parse(&part(GLOSSARY, LARGEST_GLOSSARY)?, GLOSSARY)?;

        let mut strings = Vec::new();
        let mut damaged = 0;
        for resource in resources {
            for line in resource.lines {
                if is_name(&resource.path) && line.is_good() {
                    strings.push(SharedString {
                        id: StringId {
                            resource: resource.path.clone(),
                            key: line.key,
                        },
                        hash: line.hash,
                        translation: line.text,
                        is_reviewed: line.reviewed,
                    });
                } else {
                    damaged += 1;
                }
            }
        }
        if strings.is_empty() {
            return Err(bad("в нём нет ни одной переведённой строки"));
        }
        let manifest = Manifest {
            // Числам из описания не верим: их видно по самим строкам.
            lines: strings.len(),
            reviewed: strings.iter().filter(|string| string.is_reviewed).count(),
            title: line_of(&manifest.title).ok_or_else(|| bad("в нём нет названия игры"))?,
            product: manifest.product.as_deref().and_then(line_of),
            author: manifest.author.as_deref().and_then(line_of),
            based_on: manifest.based_on.as_deref().and_then(line_of),
            note: manifest
                .note
                .as_deref()
                .and_then(|note| text_of(note, LONGEST_NOTE)),
            ..manifest
        };
        let is_word = |text: &str| is_name(text) && !text.trim().is_empty();
        let is_translation = |text: &Option<String>| text.as_deref().is_none_or(is_word);
        Ok(Self {
            manifest,
            strings,
            terms: glossary
                .terms
                .into_iter()
                .filter(|term| is_word(&term.source) && is_translation(&term.translation))
                .map(|term| Term {
                    source: term.source,
                    translation: term.translation,
                })
                .collect(),
            characters: glossary
                .characters
                .into_iter()
                .filter(|entry| is_word(&entry.name) && is_translation(&entry.translation))
                .map(|entry| Character {
                    name: entry.name,
                    translation: entry.translation,
                    gender: entry.gender,
                    by_user: true,
                })
                .collect(),
            damaged,
        })
    }
}

impl Line {
    fn is_good(&self) -> bool {
        is_name(&self.key)
            && self.hash.len() == HASH_LENGTH
            && self
                .hash
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && !self.text.trim().is_empty()
            && self.text.len() <= LONGEST_TEXT
            && !self.text.contains('\0')
    }
}

/// Читает запись архива, не веря размеру, который в нём указан.
fn unpack(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    limit: u64,
) -> Result<Vec<u8>, SharingError> {
    let entry = archive
        .by_name(name)
        .map_err(|_| bad("архив не читается"))?;
    let mut bytes = Vec::new();
    entry
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| bad("архив не читается"))?;
    if bytes.len() as u64 > limit {
        return Err(bad("он слишком большой"));
    }
    Ok(bytes)
}

fn parse<T: DeserializeOwned>(bytes: &[u8], name: &str) -> Result<T, SharingError> {
    serde_json::from_slice(bytes).map_err(|error| {
        tracing::warn!(%error, name, "запись файла перевода не разобрана");
        bad("содержимое не удалось разобрать")
    })
}

fn to_json(value: &impl Serialize) -> Result<Vec<u8>, SharingError> {
    serde_json::to_vec(value).map_err(failed)
}

fn failed(error: impl std::fmt::Display) -> SharingError {
    SharingError::Pack(error.to_string())
}

fn bad(reason: &'static str) -> SharingError {
    SharingError::BadFile(reason)
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.len() <= LONGEST_NAME && !text.contains('\0')
}

/// Самая длинная подпись или название игры, в знаках.
pub const LONGEST_LINE: usize = 100;
/// Самое длинное пояснение автора, в знаках.
pub const LONGEST_NOTE: usize = 500;

/// Подпись в одну строку: без лишних пробелов и невидимых знаков, которые
/// могут испортить чужой экран. `None`, если ничего не осталось.
#[must_use]
pub fn line_of(text: &str) -> Option<String> {
    let visible: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !is_invisible(*c))
        .collect();
    let words: Vec<_> = visible.split_whitespace().collect();
    let line: String = words.join(" ").chars().take(LONGEST_LINE).collect();
    let line = line.trim_end().to_owned();
    (!line.is_empty()).then_some(line)
}

/// То же самое, но переносы строк остаются, а длину выбирает тот, кто просит.
#[must_use]
pub fn text_of(text: &str, longest: usize) -> Option<String> {
    let visible: String = text
        .chars()
        .filter(|c| *c == '\n' || !is_invisible(*c))
        .collect();
    let text: String = visible.trim().chars().take(longest).collect();
    let text = text.trim_end().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Управляющие знаки, в том числе те, что меняют направление письма.
fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}')
}
