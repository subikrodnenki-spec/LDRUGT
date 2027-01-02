//! Извлечение текста и сборка файлов старых версий RPG Maker.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;
use ugt_core::{
    BuiltFile, GameFiles, LocalizeError, ScriptCounter, SourceString, StringId, TextFormat,
    TextResource, Translations,
};
use ugt_font_engine::{BUNDLED, check, renamed, similar};

use super::archive::Archive;
use super::bridge::Bridge;
use super::marshal::Marshal;
use super::vocab;
use crate::language::{Source, without_codes};
use crate::localize::{Edit, widths};
use crate::text::{self, LineLengths, UNLIMITED, skeleton, visit};

const EXTENSIONS: [&str; 3] = ["rvdata2", "rvdata", "rxdata"];

pub struct Text {
    pub strings: Vec<SourceString>,
    pub title: Option<String>,
}

pub fn extract(files: &dyn GameFiles, resources: &[TextResource]) -> Result<Text, LocalizeError> {
    let mut strings = Vec::new();
    let mut title = None;
    for resource in resources {
        if let Some(game) = Game::open(files, resource)? {
            title = title.or(game.title.clone());
        }
    }
    process(files, resources, &mut |string| {
        strings.push(string);
        None
    })?;
    Ok(Text { strings, title })
}

pub fn build(
    files: &dyn GameFiles,
    resources: &[TextResource],
    translations: &Translations,
) -> Result<Vec<BuiltFile>, LocalizeError> {
    let mut built = process(files, resources, &mut |string| {
        translations.get(&string.id).cloned()
    })?;
    if built.is_empty() {
        return Ok(built);
    }
    for resource in resources {
        if resource.format != TextFormat::RpgMakerFont {
            continue;
        }
        let path = &resource.relative_path;
        let original = files.read(path)?;
        // Игра ищет шрифт по названию, поэтому замена называется так же.
        let family = check(&original).and_then(|(family, _)| family);
        let name = similar(&format!("{path} {}", family.unwrap_or_default()));
        let font = BUNDLED.iter().find(|(file, _)| *file == name);
        if let Some(bytes) = font.and_then(|(_, font)| renamed(font, &original)) {
            built.push(BuiltFile {
                relative_path: path.clone(),
                bytes,
            });
        }
    }
    Ok(built)
}

/// Изменился ли в собранном файле только текст.
pub fn is_same(format: TextFormat, path: &str, original: Vec<u8>, built: Vec<u8>) -> Option<bool> {
    if format == TextFormat::RpgMakerFont {
        let (old, new) = (check(&original)?, check(&built)?);
        return Some(new.1 && old.0 == new.0);
    }
    let old = Game::parse(format, path, original)?;
    let new = Game::parse(format, path, built)?;
    if old.files.len() != new.files.len() || old.others() != new.others() {
        return Some(false);
    }
    Some(old.files.iter().zip(&new.files).all(|(old, new)| {
        old.name == new.name
            && match (&old.content, &new.content) {
                (Content::Data(left), Content::Data(right)) => {
                    let name = old.web_name();
                    skeleton(&name, left.to_comparable()) == skeleton(&name, right.to_comparable())
                }
                (Content::Scripts(left), Content::Scripts(right)) => {
                    left.values.len() == right.values.len()
                }
                _ => false,
            }
    }))
}

enum Content {
    Data(Bridge),
    Scripts(Marshal),
}

struct File {
    /// `Data/Map001.rvdata2`.
    name: String,
    content: Content,
}

impl File {
    fn parse(name: &str, bytes: &[u8]) -> Option<Self> {
        let data = Marshal::parse(bytes)?;
        let content = if name.starts_with("Data/Scripts.") {
            Content::Scripts(data)
        } else {
            Content::Data(Bridge::new(data, name.ends_with(".rxdata")))
        };
        Some(Self {
            name: name.to_owned(),
            content,
        })
    }

    /// Как этот файл называется в RPG Maker MV: `Map001.json`.
    fn web_name(&self) -> String {
        web_name(&self.name)
    }
}

fn web_name(name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or_default();
    let stem = name.split('.').next().unwrap_or_default();
    format!("{stem}.json")
}

pub fn has_text(name: &str, extension: &str) -> bool {
    name.strip_prefix("Data/")
        .and_then(|name| name.strip_suffix(extension))
        .and_then(|name| name.strip_suffix('.'))
        .is_some_and(|name| name == "Scripts" || text::has_text(&format!("{name}.json")))
}

/// Один файл данных или архив с ними.
struct Game {
    archive: Option<Archive>,
    files: Vec<File>,
    title: Option<String>,
}

impl Game {
    /// `None`: это не данные, а, например, шрифт.
    fn open(files: &dyn GameFiles, resource: &TextResource) -> Result<Option<Self>, LocalizeError> {
        if !is_data(resource.format) {
            return Ok(None);
        }
        let path = &resource.relative_path;
        Self::parse(resource.format, path, files.read(path)?)
            .map(Some)
            .ok_or_else(|| LocalizeError::Format {
                path: PathBuf::from(path),
                reason: "файл повреждён или защищён необычным способом".to_owned(),
            })
    }

    fn parse(format: TextFormat, path: &str, bytes: Vec<u8>) -> Option<Self> {
        let (archive, files) = if format == TextFormat::RpgMakerArchive {
            let archive = Archive::parse(bytes)?;
            let mut names: Vec<_> = archive
                .names()
                .filter(|name| EXTENSIONS.iter().any(|end| has_text(name, end)))
                .collect();
            names.sort_unstable();
            let files = names
                .into_iter()
                .map(|name| File::parse(name, &archive.read(name)?))
                .collect::<Option<Vec<_>>>()?;
            (Some(archive), files)
        } else {
            (None, vec![File::parse(path, &bytes)?])
        };
        let title = files.iter().find_map(|file| match &file.content {
            Content::Data(data) if file.web_name() == "System.json" => {
                let title = data.to_json()["gameTitle"].as_str()?.trim().to_owned();
                (!title.is_empty()).then_some(title)
            }
            _ => None,
        });
        Some(Self {
            archive,
            files,
            title,
        })
    }

    /// Файлы архива, в которых UGT ничего не меняет.
    fn others(&self) -> Vec<(&str, Option<Vec<u8>>)> {
        self.archive
            .iter()
            .flat_map(|archive| archive.names().map(|name| (name, archive.read(name))))
            .filter(|(name, _)| !self.files.iter().any(|file| file.name == *name))
            .collect()
    }
}

fn is_data(format: TextFormat) -> bool {
    matches!(
        format,
        TextFormat::RpgMakerRuby | TextFormat::RpgMakerArchive
    )
}

fn process(
    files: &dyn GameFiles,
    resources: &[TextResource],
    edit: &mut Edit<'_>,
) -> Result<Vec<BuiltFile>, LocalizeError> {
    let mut games = Vec::new();
    for resource in resources {
        if let Some(game) = Game::open(files, resource)? {
            games.push((resource, game));
        }
    }
    let mut lengths = LineLengths::default();
    let mut scripts = ScriptCounter::default();
    for (_, game) in &games {
        for file in &game.files {
            if let Content::Data(data) = &file.content {
                let mut json = data.to_json();
                lengths.measure(&json);
                visit(&file.web_name(), &mut json, UNLIMITED, &mut |entry| {
                    scripts.add(&without_codes(entry.text));
                    None
                });
            }
        }
    }
    let source = Source::of(&scripts);
    let widths = widths(lengths, source);

    let mut built = Vec::new();
    for (resource, game) in games {
        let path = &resource.relative_path;
        let mut changed = HashMap::new();
        for file in game.files {
            let web_name = file.web_name();
            let name = file.name;
            let mut translate = |key: &str, text: &str, context: Option<&str>| {
                if !source.is_in(text) {
                    return None;
                }
                edit(SourceString {
                    id: StringId {
                        resource: path.clone(),
                        key: format!("{name}:{key}"),
                    },
                    text: text.to_owned(),
                    context: context.map(str::to_owned),
                })
            };
            let bytes = match file.content {
                Content::Data(mut data) => {
                    let mut json: Value = data.to_json();
                    let mut is_changed = false;
                    visit(&web_name, &mut json, widths, &mut |entry| {
                        let translation = translate(entry.key, entry.text, entry.context);
                        is_changed |= translation.is_some();
                        translation
                    });
                    is_changed.then(|| {
                        data.apply(&json);
                        data.data.write()
                    })
                }
                Content::Scripts(mut data) => {
                    vocab::visit(&mut data, &mut |key, text| translate(key, text, None))
                        .map(|()| data.write())
                }
            };
            if let Some(bytes) = bytes {
                changed.insert(name, bytes);
            }
        }
        if changed.is_empty() {
            continue;
        }
        let bytes = match &game.archive {
            Some(archive) => archive.replace(&changed),
            None => changed.into_values().next(),
        };
        built.push(BuiltFile {
            relative_path: path.clone(),
            bytes: bytes.ok_or_else(|| LocalizeError::Format {
                path: PathBuf::from(path),
                reason: "архив с переводом получился слишком большим".to_owned(),
            })?,
        });
    }
    Ok(built)
}
