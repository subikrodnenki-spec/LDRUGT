//! Извлечение текста и сборка файлов с переводом.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;
use ugt_core::{
    BuiltFile, GameFiles, LocalizeError, ScriptCounter, SourceString, StringId, TextAdapter,
    TextFormat, TextResource, Translations, is_english,
};

use crate::RpgMakerAdapter;
use crate::language::{Source, without_codes};
use crate::language_table::{Cell, LanguageTable, Substitutes};
use crate::lcf;
use crate::message_table::MessageTable;
use crate::ruby;
use crate::text::{KINDS, LineLengths, UNLIMITED, Widths, skeleton, visit};
use ugt_core::layout::{join, typical_width, visible_length, wrap};

/// Ширина окон стандартной игры, если по тексту её не определить.
const MESSAGE_WIDTH: usize = 50;
const FACE_MESSAGE_WIDTH: usize = 38;
const DESCRIPTION_WIDTH: usize = 50;

impl TextAdapter for RpgMakerAdapter {
    /// В MZ имя говорящего хранится рядом с репликой. У ячеек таблицы на этом
    /// месте заметка разработчика, а не имя.
    fn speaker<'a>(&self, string: &'a SourceString) -> Option<&'a str> {
        string
            .context
            .as_deref()
            .filter(|context| !string.id.resource.ends_with(".csv") && !KINDS.contains(context))
    }

    /// Разговор идёт подряд в одном файле, кто бы его ни вёл.
    fn scene<'a>(&self, string: &'a SourceString) -> &'a str {
        // В архиве лежат все файлы сразу, поэтому имя файла стоит в ключе.
        match string.id.key.split_once(':') {
            Some((file, _)) if file.starts_with("Data/") => file,
            _ => &string.id.resource,
        }
    }

    fn extract(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
    ) -> Result<Vec<SourceString>, LocalizeError> {
        let mut strings = ruby::extract(files, resources)?.strings;
        let mut collect = |string| {
            strings.push(string);
            None
        };
        lcf::process(files, resources, &mut collect)?;
        process(files, resources, &mut collect)?;
        Ok(strings)
    }

    fn build(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        translations: &Translations,
    ) -> Result<Vec<BuiltFile>, LocalizeError> {
        let mut built = ruby::build(files, resources, translations)?;
        built.extend(lcf::build(files, resources, translations)?);
        built.extend(process(files, resources, &mut |string| {
            translations.get(&string.id).cloned()
        })?);
        Ok(built)
    }

    fn validate(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        built: &[BuiltFile],
    ) -> Result<(), LocalizeError> {
        for file in built {
            let path = &file.relative_path;
            let resource = resources.iter().find(|r| r.relative_path == *path);
            let original = files.read(path)?;
            let same = match resource.map(|resource| resource.format) {
                Some(TextFormat::RpgMakerLanguageTable) => {
                    table_skeleton(&decode(path, original)?)
                        == table_skeleton(&decode(path, file.bytes.clone())?)
                }
                Some(TextFormat::RpgMakerMessageTable) => {
                    message_skeleton(&decode(path, original)?)
                        == message_skeleton(&decode(path, file.bytes.clone())?)
                }
                Some(TextFormat::RpgMakerData) => {
                    let name = path.rsplit('/').next().unwrap_or_default();
                    skeleton(name, parse(path, original)?)
                        == skeleton(name, parse(path, file.bytes.clone())?)
                }
                Some(
                    format @ (TextFormat::RpgMakerRuby
                    | TextFormat::RpgMakerArchive
                    | TextFormat::RpgMakerFont),
                ) => ruby::is_same(format, path, original, file.bytes.clone()).unwrap_or(false),
                Some(format @ (TextFormat::RpgMaker2000Data | TextFormat::RpgMaker2000Program)) => {
                    lcf::is_same(format, &original, &file.bytes)
                }
                _ => false,
            };
            if !same {
                return Err(LocalizeError::Format {
                    path: PathBuf::from(path),
                    reason: "после сборки изменился не только текст, файл не установлен".to_owned(),
                });
            }
        }
        Ok(())
    }
}

/// Таблица, в которой столбец с переводом пуст.
fn table_skeleton(source: &str) -> String {
    let table = LanguageTable::parse(source);
    match table.languages().find(|language| is_english(language)) {
        Some(language) => table.replace(language, |_| Some(String::new())),
        None => source.to_owned(),
    }
}

fn message_skeleton(source: &str) -> Option<Vec<Vec<String>>> {
    let table = MessageTable::parse(source);
    let language = english(table.languages())?;
    Some(table.skeleton(&language))
}

fn english(languages: impl IntoIterator<Item = String>) -> Option<String> {
    languages.into_iter().find(|language| is_english(language))
}

pub type Edit<'a> = dyn FnMut(SourceString) -> Option<String> + 'a;

/// Ширина окон, найденная по тексту игры.
pub fn widths(lengths: LineLengths, source: Source) -> Widths {
    Widths {
        is_japanese: source == Source::Japanese,
        message: typical_width(lengths.message, MESSAGE_WIDTH),
        message_with_face: typical_width(lengths.message_with_face, FACE_MESSAGE_WIDTH),
        description: typical_width(lengths.description, DESCRIPTION_WIDTH),
    }
}

/// Проходит все строки игры и возвращает файлы, в которых что-то заменено.
fn process(
    files: &dyn GameFiles,
    resources: &[TextResource],
    edit: &mut Edit<'_>,
) -> Result<Vec<BuiltFile>, LocalizeError> {
    let of = |format| resources.iter().filter(move |r| r.format == format);
    let mut data = Vec::new();
    for resource in of(TextFormat::RpgMakerData) {
        let path = &resource.relative_path;
        data.push((resource, parse(path, files.read(path)?)?));
    }

    let mut built = Vec::new();
    let mut has_table = false;
    for resource in of(TextFormat::RpgMakerLanguageTable) {
        has_table = true;
        let path = &resource.relative_path;
        let source = decode(path, files.read(path)?)?;
        let actors = data
            .iter()
            .find(|(data, _)| file_name(data) == "Actors.json")
            .map(|(_, json)| Substitutes::from_actors(json))
            .unwrap_or_default();
        let table = LanguageTable::parse(&source);
        let Some(language) = english(table.languages().map(str::to_owned)) else {
            continue;
        };
        let mut cells = table.cells(&language);
        for cell in &mut cells {
            cell.text = actors.decode(&cell.text);
        }
        let mut replaced = process_cells(path, &cells, edit);
        if !replaced.is_empty() {
            let text = table.replace(&language, |cell| {
                replaced.remove(&cell.key).map(|text| actors.encode(&text))
            });
            built.push(BuiltFile {
                relative_path: resource.relative_path.clone(),
                bytes: text.into_bytes(),
            });
        }
    }
    for resource in of(TextFormat::RpgMakerMessageTable) {
        has_table = true;
        let path = &resource.relative_path;
        let source = decode(path, files.read(path)?)?;
        let table = MessageTable::parse(&source);
        let Some(language) = english(table.languages()) else {
            continue;
        };
        let mut replaced = process_cells(path, &table.cells(&language), edit);
        if !replaced.is_empty() {
            let text = table.replace(&language, |cell| replaced.remove(&cell.key));
            built.push(BuiltFile {
                relative_path: resource.relative_path.clone(),
                bytes: text.into_bytes(),
            });
        }
    }

    let mut lengths = LineLengths::default();
    data.iter().for_each(|(_, json)| lengths.measure(json));
    let source = if has_table {
        Source::EnglishAmongOthers
    } else {
        let mut scripts = ScriptCounter::default();
        for (resource, json) in &mut data {
            visit(file_name(resource), json, UNLIMITED, &mut |entry| {
                scripts.add(&without_codes(entry.text));
                None
            });
        }
        Source::of(&scripts)
    };
    let widths = widths(lengths, source);
    for (resource, mut json) in data {
        let mut changed = false;
        visit(file_name(resource), &mut json, widths, &mut |entry| {
            if !source.is_in(entry.text) {
                return None;
            }
            let translation = edit(SourceString {
                id: StringId {
                    resource: resource.relative_path.clone(),
                    key: entry.key.to_owned(),
                },
                text: entry.text.to_owned(),
                context: entry.context.map(str::to_owned),
            });
            changed |= translation.is_some();
            translation
        });
        if changed {
            built.push(BuiltFile {
                relative_path: resource.relative_path.clone(),
                bytes: json.to_string().into_bytes(),
            });
        }
    }
    Ok(built)
}

/// Новый текст ячеек по их ключам.
fn process_cells(path: &str, cells: &[Cell], edit: &mut Edit<'_>) -> HashMap<String, String> {
    let width = typical_width(
        cells
            .iter()
            .flat_map(|cell| cell.text.split('\n'))
            .map(visible_length)
            .collect(),
        MESSAGE_WIDTH,
    );

    let mut replaced = HashMap::new();
    for Cell { key, text, note } in cells {
        // У ячейки с переносами видна ширина именно её окна.
        let longest = text.split('\n').map(visible_length).max().unwrap_or(0);
        let width = if text.contains('\n') {
            longest.clamp(MESSAGE_WIDTH.min(width), width.max(MESSAGE_WIDTH))
        } else {
            width
        };
        let text = join(text.split('\n'), width);
        if !Source::English.is_in(&text) {
            continue;
        }
        let translation = edit(SourceString {
            id: StringId {
                resource: path.to_owned(),
                key: key.clone(),
            },
            text,
            context: note.clone(),
        });
        if let Some(translation) = translation {
            let lines = wrap(&translation, width).concat();
            replaced.insert(key.clone(), lines.join("\n"));
        }
    }
    replaced
}

fn file_name(resource: &TextResource) -> &str {
    resource
        .relative_path
        .rsplit('/')
        .next()
        .unwrap_or_default()
}

fn decode(path: &str, bytes: Vec<u8>) -> Result<String, LocalizeError> {
    String::from_utf8(bytes).map_err(|_| LocalizeError::Format {
        path: PathBuf::from(path),
        reason: "текст не в кодировке UTF-8".to_owned(),
    })
}

fn parse(path: &str, bytes: Vec<u8>) -> Result<Value, LocalizeError> {
    let source = decode(path, bytes)?;
    // Метка порядка байтов разбору JSON мешает.
    serde_json::from_str(source.trim_start_matches('\u{feff}')).map_err(|error| {
        LocalizeError::Format {
            path: PathBuf::from(path),
            reason: error.to_string(),
        }
    })
}
