//! Извлечение текста Unity-игры и сборка файлов JSON, XML и CSV с переводом.

use std::path::{Path, PathBuf};

use ugt_asset_extractor::loose::{self, Format};
use ugt_asset_extractor::{FormatError, has_english_words, unity};
use ugt_core::{
    BuiltFile, GameFiles, LocalizeError, SourceString, StringId, TextAdapter, TextFormat,
    TextResource, Translations,
};

use crate::{UnityAdapter, ahead};

impl TextAdapter for UnityAdapter {
    fn hidden(&self, root: &Path) -> Result<Vec<SourceString>, LocalizeError> {
        Ok(match crate::data_folder(root)? {
            Some((_, data)) => ahead::strings(root, &data)?,
            None => Vec::new(),
        })
    }

    fn extract(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
    ) -> Result<Vec<SourceString>, LocalizeError> {
        let mut found = Vec::new();
        for resource in resources {
            let path = &resource.relative_path;
            let bytes = files.read(path)?;
            found.extend(strings(path, resource.format, &bytes).map_err(at(path))?);
        }
        Ok(found)
    }

    fn build(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        translations: &Translations,
    ) -> Result<Vec<BuiltFile>, LocalizeError> {
        let mut built = Vec::new();
        for resource in resources {
            let path = &resource.relative_path;
            let Some(format) = loose_format(resource.format) else {
                return Err(at(path)(FormatError(NOT_WRITABLE.to_owned())));
            };
            let bytes = files.read(path)?;
            let entries = loose::read(format, path, &bytes).map_err(at(path))?;
            let translated = loose::replace(&bytes, &entries, &mut |entry| {
                let id = StringId {
                    resource: path.clone(),
                    key: entry.key.clone(),
                };
                translations.get(&id).cloned()
            });
            built.extend(translated.map(|bytes| BuiltFile {
                relative_path: path.clone(),
                bytes,
            }));
        }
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
            let format = resources
                .iter()
                .find(|resource| resource.relative_path == *path)
                .and_then(|resource| loose_format(resource.format))
                .ok_or_else(|| at(path)(FormatError(NOT_WRITABLE.to_owned())))?;
            if !loose::differs_only_in_text(format, &files.read(path)?, &file.bytes)
                .map_err(at(path))?
            {
                return Err(at(path)(FormatError(
                    "после сборки изменился не только текст, файл не установлен".to_owned(),
                )));
            }
        }
        Ok(())
    }
}

const NOT_WRITABLE: &str = "такие файлы LDRUGT не изменяет";

/// Английские строки одного файла.
pub fn strings(
    path: &str,
    format: TextFormat,
    bytes: &[u8],
) -> Result<Vec<SourceString>, FormatError> {
    let string = |key: String, text: String, context: Option<String>| SourceString {
        id: StringId {
            resource: path.to_owned(),
            key,
        },
        text,
        context,
    };
    if let Some(format) = loose_format(format) {
        let entries = loose::read(format, path, bytes)?;
        return Ok(entries
            .into_iter()
            .map(|entry| string(entry.key, entry.text, entry.section))
            .collect());
    }
    if format != TextFormat::UnityStringTable {
        return Err(FormatError(NOT_WRITABLE.to_owned()));
    }
    let mut found = Vec::new();
    for table in unity::string_tables(bytes)? {
        let language = table.locale.split(['-', '_']).next().unwrap_or_default();
        if !language.eq_ignore_ascii_case("en") {
            continue;
        }
        for row in table.rows {
            if has_english_words(&row.text) {
                let key = format!("{}/{}/{}", table.name, table.locale, row.id);
                found.push(string(key, row.text, Some(table.name.clone())));
            }
        }
    }
    Ok(found)
}

const fn loose_format(format: TextFormat) -> Option<Format> {
    match format {
        TextFormat::Json => Some(Format::Json),
        TextFormat::Xml => Some(Format::Xml),
        TextFormat::Csv => Some(Format::Csv),
        _ => None,
    }
}

fn at(path: &str) -> impl Fn(FormatError) -> LocalizeError + '_ {
    move |FormatError(reason)| LocalizeError::Format {
        path: PathBuf::from(path),
        reason,
    }
}
