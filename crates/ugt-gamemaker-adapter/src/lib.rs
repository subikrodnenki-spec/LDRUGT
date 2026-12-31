//! GameMaker. Текст лежит внутри `data.win`, в файле языка рядом с ним или в
//! папке английского языка. Русские буквы дорисовываются в шрифты игры, если их
//! там нет.

mod bzip;
mod code;
mod data;
mod fonts;
mod game;
mod json;
mod language;
mod letters;
mod page;
mod room;
mod table;
mod text;
mod write;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ugt_core::layout::Room;
use ugt_core::{
    BuiltFile, DiskFiles, Engine, EngineAdapter, EngineFindings, GameFiles, InspectError,
    LocalizeError, Script, ScriptCounter, SourceString, StringId, TextAdapter, TextFormat,
    TextResource, Translations, is_english, is_russian,
};

use crate::data::FILE;
use crate::fonts::State;
use crate::game::{Game, Text};
use crate::table::Table;

pub struct GameMakerAdapter;

const COMPILED: &str = "текст этой игры собран внутри её программы, а не лежит в файле data.win. \
     Такую программу LDRUGT не меняет";
const NO_LETTERS: &str =
    "в шрифтах игры нет русских букв, а устроены они так, что дорисовать их LDRUGT не может";
const PICTURES: &str = "надписи, которые в игре нарисованы картинками, останутся на английском";

impl EngineAdapter for GameMakerAdapter {
    fn inspect(&self, root: &Path) -> Result<Option<EngineFindings>, InspectError> {
        if !root.join(FILE).is_file() {
            return Ok(None);
        }
        let mut findings = EngineFindings::new(Engine::GameMaker);
        findings.code_files = vec![PathBuf::from(FILE)];
        let files = DiskFiles { root };
        let languages = languages(root)?;
        findings.languages = languages.iter().map(|(name, _)| name.clone()).collect();
        let single = language::files(&files)?;
        if languages.iter().any(|(name, _)| is_russian(name))
            || single.iter().any(|file| file.is_russian)
        {
            findings.has_russian = true;
            findings.blocker =
                Some("в игре уже есть русский язык, его можно выбрать в её настройках".to_owned());
            return Ok(Some(findings));
        }

        let mut scripts = ScriptCounter::default();
        let english = languages.iter().find(|(name, _)| is_english(name));
        if let Some((_, folder)) = english {
            find_tables(&files, folder, &mut scripts, &mut findings)?;
        }
        for file in single.iter().filter(|file| file.is_english) {
            let texts = language::texts(&files.read(&file.path)?);
            if texts.is_empty() {
                continue;
            }
            for (_, text) in &texts {
                scripts.add(text);
            }
            findings
                .text_files
                .push((PathBuf::from(&file.path), TextFormat::GameMakerLanguage));
        }

        let game = Game::read(&files)?;
        let mut reason = "файл data.win устроен незнакомо, текст в нём LDRUGT не нашёл";
        let mut letters = State::Unknown;
        if let Some(game) = &game {
            letters = game.letters(&files)?;
            if let Text::Known(literals) = &game.text {
                for literal in literals {
                    scripts.add(&literal.text);
                }
                if literals.is_empty() {
                    reason = "в файлах игры не нашлось текста";
                } else {
                    findings.caution = Some(PICTURES.to_owned());
                }
            } else if matches!(game.text, Text::Compiled) {
                reason = COMPILED;
            }
            let has_text = matches!(&game.text, Text::Known(literals) if !literals.is_empty());
            if has_text || letters == State::Extendable {
                findings
                    .text_files
                    .push((PathBuf::from(FILE), TextFormat::GameMakerData));
            }
        }
        if scripts.total() == 0 {
            findings.text_files.clear();
            findings.blocker = Some(reason.to_owned());
            return Ok(Some(findings));
        }
        findings.languages.retain(|name| !is_english(name));
        findings.judge(&scripts);
        // Что это за шрифты, неизвестно только у файла, который не читается.
        if findings.blocker.is_none() && game.is_some() && letters == State::Unknown {
            findings.blocker = Some(NO_LETTERS.to_owned());
        }
        Ok(Some(findings))
    }
}

/// Таблицы с текстом в папке английского языка.
fn find_tables(
    files: &dyn GameFiles,
    folder: &str,
    scripts: &mut ScriptCounter,
    findings: &mut EngineFindings,
) -> Result<(), InspectError> {
    let mut found = Vec::new();
    for path in files.list(folder)? {
        found.push((files.read(&path)?, path));
    }
    // Хотя бы одна таблица в два столбца: иначе это может быть что угодно.
    let is_language = found
        .iter()
        .any(|(bytes, _)| Table::parse(bytes).is_some_and(|table| table.has_columns()));
    for (bytes, path) in found.iter().filter(|_| is_language) {
        let Some(table) = Table::parse(bytes) else {
            continue;
        };
        for (_, text) in table.texts() {
            scripts.add(&text);
        }
        findings
            .text_files
            .push((PathBuf::from(path), TextFormat::GameMakerTable));
    }
    Ok(())
}

/// Папки языков: `language/engLanguage` это `eng`. Возвращает и сами папки.
fn languages(root: &Path) -> Result<Vec<(String, String)>, InspectError> {
    let mut found = Vec::new();
    for folder in folders(root, "")? {
        let lower = folder.to_lowercase();
        if !["lang", "local", "translation"]
            .iter()
            .any(|word| lower.starts_with(word))
        {
            continue;
        }
        for path in folders(root, &folder)? {
            let name = path.rsplit('/').next().unwrap_or(&path);
            let short = name
                .to_lowercase()
                .trim_end_matches("language")
                .trim_end_matches(['_', '-', ' '])
                .to_owned();
            found.push((
                if short.is_empty() {
                    name.to_owned()
                } else {
                    short
                },
                path,
            ));
        }
    }
    found.sort_unstable();
    Ok(found)
}

fn folders(root: &Path, folder: &str) -> Result<Vec<String>, InspectError> {
    let path = root.join(folder);
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&path).map_err(InspectError::at(&path))? {
        let entry = entry.map_err(InspectError::at(&path))?;
        let is_folder = entry.file_type().map_err(InspectError::at(&path))?.is_dir();
        if let (true, Ok(name)) = (is_folder, entry.file_name().into_string()) {
            found.push(if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            });
        }
    }
    Ok(found)
}

impl TextAdapter for GameMakerAdapter {
    fn speaker<'a>(&self, string: &'a SourceString) -> Option<&'a str> {
        string.context.as_deref()
    }

    fn scene<'a>(&self, string: &'a SourceString) -> &'a str {
        // Номер строки это имя куска кода и место в нём.
        let key = &string.id.key;
        match key.rsplit_once('#') {
            Some((place, _)) if string.id.resource == FILE => place,
            _ => &string.id.resource,
        }
    }

    fn extract(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
    ) -> Result<Vec<SourceString>, LocalizeError> {
        let mut strings = Vec::new();
        for path in of(resources, TextFormat::GameMakerTable) {
            let bytes = files.read(path)?;
            for (index, text) in parse(path, &bytes)?.texts() {
                // В первой строке бывает название столбца, по нему игра
                // может узнавать язык.
                if Script::of(&text) != Some(Script::Latin) || (index == 0 && is_english(&text)) {
                    continue;
                }
                strings.push(SourceString {
                    id: id(path, index),
                    text,
                    context: None,
                });
            }
        }
        for path in of(resources, TextFormat::GameMakerLanguage) {
            for (key, text) in language::texts(&files.read(path)?) {
                strings.push(SourceString {
                    id: StringId {
                        resource: path.to_owned(),
                        key,
                    },
                    text,
                    context: None,
                });
            }
        }
        if of(resources, TextFormat::GameMakerData).next().is_some()
            && let Some(game) = Game::read(files)?
        {
            strings.extend(game.strings());
        }
        Ok(strings)
    }

    fn rooms(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
    ) -> Result<HashMap<StringId, Room>, LocalizeError> {
        let mut rooms = HashMap::new();
        for path in of(resources, TextFormat::GameMakerLanguage) {
            for (key, room) in language::rooms(&files.read(path)?) {
                let resource = path.to_owned();
                rooms.insert(StringId { resource, key }, room);
            }
        }
        if of(resources, TextFormat::GameMakerData).next().is_some()
            && let Some(game) = Game::read(files)?
        {
            rooms.extend(game.rooms());
        }
        Ok(rooms)
    }

    fn build(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        translations: &Translations,
    ) -> Result<Vec<BuiltFile>, LocalizeError> {
        let mut built = Vec::new();
        let mut add = |path: &str, bytes: Vec<u8>| {
            built.push(BuiltFile {
                relative_path: path.to_owned(),
                bytes,
            });
        };
        for path in of(resources, TextFormat::GameMakerTable) {
            let bytes = files.read(path)?;
            let new = parse(path, &bytes)?
                .with(|index| translations.get(&id(path, index)).cloned())
                .into_bytes();
            if new != bytes {
                add(path, new);
            }
        }
        for path in of(resources, TextFormat::GameMakerLanguage) {
            let bytes = files.read(path)?;
            let new = language::build(path, &bytes, translations)
                .ok_or_else(|| problem(path, "это не файл языка"))?;
            if new != bytes {
                add(path, new);
            }
        }
        if of(resources, TextFormat::GameMakerData).next().is_some() && !translations.is_empty() {
            let bytes = files.read(FILE)?;
            let new = Game::build(&bytes, translations)?
                .ok_or_else(|| problem(FILE, "дописать в него перевод и буквы не получилось"))?;
            if new != bytes {
                add(FILE, new);
            }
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
            let original = files.read(path)?;
            let format = resources
                .iter()
                .find(|resource| resource.relative_path == *path)
                .map(|resource| resource.format);
            let is_same = match format {
                Some(TextFormat::GameMakerData) => Game::is_same(&original, &file.bytes)?,
                Some(TextFormat::GameMakerLanguage) => language::is_same(&original, &file.bytes),
                _ => parse(path, &original)?.is_same_except_text(&parse(path, &file.bytes)?),
            };
            if !is_same {
                return Err(problem(path, "кроме текста изменилось что-то ещё"));
            }
        }
        Ok(())
    }
}

fn id(path: &str, index: usize) -> StringId {
    StringId {
        resource: path.to_owned(),
        key: index.to_string(),
    }
}

fn of(resources: &[TextResource], format: TextFormat) -> impl Iterator<Item = &str> {
    resources
        .iter()
        .filter(move |resource| resource.format == format)
        .map(|resource| resource.relative_path.as_str())
}

fn parse<'a>(path: &str, bytes: &'a [u8]) -> Result<Table<'a>, LocalizeError> {
    Table::parse(bytes).ok_or_else(|| problem(path, "это не таблица с текстом"))
}

fn problem(path: &str, reason: &str) -> LocalizeError {
    LocalizeError::Format {
        path: PathBuf::from(path),
        reason: reason.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn game(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("временная папка");
        for (path, text) in [&[(FILE, "FORM")], files].concat() {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().expect("папка есть")).expect("папка создаётся");
            fs::write(path, text).expect("файл пишется");
        }
        dir
    }

    fn inspect(root: &Path) -> EngineFindings {
        GameMakerAdapter
            .inspect(root)
            .expect("папка читается")
            .expect("это GameMaker")
    }

    #[test]
    fn language_tables_are_translated() {
        let dir = game(&[
            (
                "language/engLanguage/ui.jn",
                "English|Japanese\r\nNew story|始\r\nHe left.#Alone.|彼",
            ),
            ("language/engLanguage/ver.jn", "1.0 is here"),
            ("language/fraLanguage/ui.jn", "French|Japanese"),
        ]);
        let found = inspect(dir.path());
        assert_eq!((found.engine, found.blocker), (Engine::GameMaker, None));
        assert_eq!(found.languages, ["en", "fra"]);
        let resources: Vec<_> = found
            .text_files
            .iter()
            .map(|(path, format)| TextResource {
                relative_path: path.to_string_lossy().into_owned(),
                format: *format,
                sha256: String::new(),
                size_bytes: 0,
            })
            .collect();
        let files = DiskFiles { root: dir.path() };
        let strings = GameMakerAdapter
            .extract(&files, &resources)
            .expect("текст читается");
        let texts: Vec<_> = strings.iter().map(|string| string.text.as_str()).collect();
        assert_eq!(texts, ["New story", "He left.\nAlone.", "1.0 is here"]);

        let translations =
            Translations::from([(strings[1].id.clone(), "Он ушёл.\nОдин.".to_owned())]);
        let built = GameMakerAdapter
            .build(&files, &resources, &translations)
            .expect("файлы собираются");
        GameMakerAdapter
            .validate(&files, &resources, &built)
            .expect("изменился только текст");
        assert_eq!(built.len(), 1);
        assert_eq!(
            built[0].bytes,
            "English|Japanese\r\nNew story|始\r\nОн ушёл.#Один.|彼".as_bytes()
        );
    }

    #[test]
    fn unsuitable_games_are_refused_with_a_reason() {
        let blocker = |files: &[(&str, &str)]| {
            let dir = game(files);
            inspect(dir.path()).blocker.expect("игра не подходит")
        };
        assert!(blocker(&[]).contains("data.win"));
        assert!(blocker(&[("lang/english/readme.txt", "Hello there")]).contains("data.win"));
        let russian = [("lang/en/a.txt", "Hello|x"), ("lang/ru/a.txt", "Привет|x")];
        assert!(blocker(&russian).contains("уже есть русский"));
        let dir = tempfile::tempdir().expect("временная папка");
        assert_eq!(
            GameMakerAdapter
                .inspect(dir.path())
                .expect("папка читается"),
            None
        );
    }
}
