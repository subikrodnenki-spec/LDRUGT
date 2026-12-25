//! Извлечение текста и сборка папки с переводом.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use serde_json::{Value, json};
use ugt_core::{
    BuiltFile, GameFiles, InspectError, LocalizeError, Script as Writing, SourceString, StringId,
    TextAdapter, TextFormat, TextResource, Translations,
};
use ugt_font_engine::{BUNDLED, LICENSE, check, similar};

use crate::archive::Archive;
use crate::script::{Script, parse};
use crate::{FOLDER, RenpyAdapter, markup};

const LOADER: &[u8] = include_bytes!("../../../mod/renpy/ugt.rpy");
const TEXT: &str = "game/ugt/ru.json";
/// Имена персонажей и надписи: у них нет говорящего.
const INTERFACE: &str = ":text:";

/// Файл, который не удалось прочитать.
pub struct Problem {
    pub path: String,
}

/// Все сценарии игры.
pub struct Scripts {
    /// Файл игры, место внутри него и сам сценарий.
    parts: Vec<(String, String, Script)>,
    names: HashMap<String, String>,
    pub title: Option<String>,
    pub languages: Vec<String>,
}

impl Scripts {
    /// Обходит строки, которые нужно перевести.
    pub fn for_each(&self, visit: &mut dyn FnMut(SourceString)) {
        for (resource, name, script) in &self.parts {
            for phrase in &script.phrases {
                let Some(text) = markup::to_common(&phrase.text) else {
                    continue;
                };
                let speaker = phrase.speaker.as_ref().and_then(|speaker| {
                    let literal = speaker.trim_matches('"');
                    let named = self.names.get(speaker).map(String::as_str);
                    named.or_else(|| (literal != speaker).then_some(literal))
                });
                visit(SourceString {
                    id: StringId {
                        resource: resource.clone(),
                        key: format!("{name}:{}", phrase.key),
                    },
                    text,
                    context: speaker.map(str::to_owned),
                });
            }
        }
    }
}

/// Читает сценарии. Готовые переводы самой игры дают только список языков.
pub fn load(
    files: &dyn GameFiles,
    resources: &[TextResource],
) -> Result<Result<Scripts, Problem>, InspectError> {
    let mut scripts = Scripts {
        parts: Vec::new(),
        names: HashMap::new(),
        title: None,
        languages: Vec::new(),
    };
    let mut seen = HashSet::new();
    for resource in resources {
        let path = &resource.relative_path;
        let problem = |inner: &str| Problem {
            path: format!("{path}{inner}"),
        };
        match resource.format {
            TextFormat::RenpyScript => {
                let name = path.strip_prefix("game/").unwrap_or(path).to_owned();
                if seen.insert(name.clone()) && !scripts.add(path, name, &files.read(path)?) {
                    return Ok(Err(problem("")));
                }
            }
            TextFormat::RenpyArchive => {
                let Some(archive) = Archive::open(files, path)? else {
                    return Ok(Err(problem("")));
                };
                for entry in &archive.entries {
                    if entry.name.ends_with(".rpyc")
                        && seen.insert(entry.name.clone())
                        && !scripts.add(path, entry.name.clone(), &archive.read(entry)?)
                    {
                        return Ok(Err(problem(&format!(" ({})", entry.name))));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(Ok(scripts))
}

impl Scripts {
    /// Возвращает false, если сценарий не читается.
    fn add(&mut self, resource: &str, name: String, bytes: &[u8]) -> bool {
        // `tl/french/script.rpyc`: перевод на французский.
        let language = name
            .strip_prefix("tl/")
            .and_then(|rest| rest.split('/').next())
            .filter(|language| *language != "None")
            .map(str::to_owned);
        let mut found = Vec::new();
        if let Some(language) = language {
            found.push(language);
        } else {
            let Some(mut script) = parse(bytes) else {
                return false;
            };
            self.names.extend(script.names.drain());
            self.title = self.title.take().or(script.title.take());
            found.append(&mut script.languages);
            self.parts.push((resource.to_owned(), name, script));
        }
        for language in found {
            if !self.languages.contains(&language) {
                self.languages.push(language);
            }
        }
        true
    }
}

impl TextAdapter for RenpyAdapter {
    fn traces(&self) -> &'static [&'static str] {
        // Движок компилирует наш файл рядом с ним.
        &["game/ugt/ugt.rpyc", "game/ugt/ugt.rpyc.bak"]
    }

    fn speaker<'a>(&self, string: &'a SourceString) -> Option<&'a str> {
        string.context.as_deref()
    }

    /// Разговор идёт подряд в одном файле, кто бы его ни вёл.
    fn scene<'a>(&self, string: &'a SourceString) -> &'a str {
        string.id.key.split(':').next().unwrap_or_default()
    }

    fn extract(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
    ) -> Result<Vec<SourceString>, LocalizeError> {
        let mut strings = Vec::new();
        read(files, resources)?.for_each(&mut |string| {
            if Writing::of(&string.text) == Some(Writing::Latin) {
                strings.push(string);
            }
        });
        Ok(strings)
    }

    fn build(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        translations: &Translations,
    ) -> Result<Vec<BuiltFile>, LocalizeError> {
        // Движок ищет перевод по тексту, поэтому для одинаковых строк он один.
        // Реплики важнее надписей: они точнее переведены.
        let mut words = BTreeMap::new();
        let mut interface = BTreeMap::new();
        read(files, resources)?.for_each(&mut |string| {
            let Some(translation) = translations.get(&string.id) else {
                return;
            };
            let original = markup::from_common(&string.text);
            let translation = markup::from_common(translation);
            // Строка с испорченным тегом остановила бы игру: лучше оригинал.
            if translation != original && markup::is_safe(&original, &translation) {
                let place = if string.id.key.contains(INTERFACE) {
                    &mut interface
                } else {
                    &mut words
                };
                place.entry(original).or_insert(translation);
            }
        });
        for (original, translation) in interface {
            words.entry(original).or_insert(translation);
        }
        if words.is_empty() {
            return Ok(Vec::new());
        }

        let fonts = replaced_fonts(files, resources)?;
        let text = json!({
            "text": words,
            "fonts": fonts
                .iter()
                .map(|(font, file)| (font.clone(), json!(format!("ugt/{file}"))))
                .collect::<serde_json::Map<_, _>>(),
        });
        let file = |name: &str, bytes: &[u8]| BuiltFile {
            relative_path: format!("{FOLDER}{name}"),
            bytes: bytes.to_vec(),
        };
        let mut built = vec![
            file("ugt.rpy", LOADER),
            file("ru.json", text.to_string().as_bytes()),
        ];
        built.extend(
            BUNDLED
                .iter()
                .filter(|(name, _)| fonts.values().any(|file| file == name))
                .map(|(name, bytes)| file(name, bytes)),
        );
        if !fonts.is_empty() {
            built.push(file(LICENSE.0, LICENSE.1));
        }
        Ok(built)
    }

    fn validate(
        &self,
        _files: &dyn GameFiles,
        _resources: &[TextResource],
        built: &[BuiltFile],
    ) -> Result<(), LocalizeError> {
        for file in built {
            let problem = |reason: &str| LocalizeError::Format {
                path: PathBuf::from(&file.relative_path),
                reason: reason.to_owned(),
            };
            if !file.relative_path.starts_with(FOLDER) {
                return Err(problem("файлы игры Ren'Py менять нельзя"));
            }
            if file.relative_path != TEXT {
                continue;
            }
            let data: Value =
                serde_json::from_slice(&file.bytes).map_err(|error| problem(&error.to_string()))?;
            let is_whole = data["text"].as_object().is_some_and(|words| {
                words.iter().all(|(original, translation)| {
                    translation
                        .as_str()
                        .is_some_and(|text| markup::is_safe(original, text))
                })
            });
            if !is_whole {
                return Err(problem("в переводе потерялись теги"));
            }
        }
        Ok(())
    }
}

fn read(files: &dyn GameFiles, resources: &[TextResource]) -> Result<Scripts, LocalizeError> {
    load(files, resources)?.map_err(|problem| LocalizeError::Format {
        path: PathBuf::from(problem.path),
        reason: "файл защищён или повреждён".to_owned(),
    })
}

/// Шрифты игры без русских букв и чем каждый из них заменить.
fn replaced_fonts(
    files: &dyn GameFiles,
    resources: &[TextResource],
) -> Result<BTreeMap<String, &'static str>, LocalizeError> {
    let mut fonts = BTreeMap::new();
    let mut add = |name: &str, bytes: &[u8]| {
        if let Some((family, false)) = check(bytes) {
            let described = format!("{name} {}", family.unwrap_or_default());
            fonts
                .entry(name.to_owned())
                .or_insert_with(|| similar(&described));
        }
    };
    for path in files.list("game")? {
        if is_font(&path) && !path.starts_with(FOLDER) {
            let name = path.strip_prefix("game/").unwrap_or(&path);
            add(name, &files.read(&path)?);
        }
    }
    for resource in resources {
        if resource.format != TextFormat::RenpyArchive {
            continue;
        }
        if let Some(archive) = Archive::open(files, &resource.relative_path)? {
            for entry in archive.entries.iter().filter(|entry| is_font(&entry.name)) {
                add(&entry.name, &archive.read(entry)?);
            }
        }
    }
    Ok(fonts)
}

fn is_font(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [".ttf", ".otf", ".ttc"]
        .iter()
        .any(|extension| name.ends_with(extension))
}
