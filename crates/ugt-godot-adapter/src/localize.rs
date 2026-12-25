//! Извлечение текста и сборка файлов, которые подключают перевод.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use ugt_core::{
    BuiltFile, GameFiles, LocalizeError, Script, SourceString, TextAdapter, TextFormat,
    TextResource, Translations,
};

use crate::game::{Game, Line};
use crate::table::Table;
use crate::{GodotAdapter, MARK, SETTINGS, TABLES, TEXT, po, text};

/// Язык, под которым подключается перевод. Если в игре есть таблицы, русский
/// текст встаёт на место английского: игра сама выбирает язык и о русском не
/// знает. Без таблиц выбирать не из чего, и включается русский.
fn language_of(game: &Game<'_>) -> &'static str {
    if game.tables.is_empty() { "ru" } else { "en" }
}

/// Настройки `test` и `fallback` включают язык сразу после запуска.
fn settings(game: &Game<'_>, has_words: bool) -> String {
    let list = if game.archive.engine[0] >= 4 {
        "PackedStringArray"
    } else {
        "PoolStringArray"
    };
    let mut paths = Vec::new();
    for path in &game.project.translations {
        let table = game.tables.iter().position(|(own, _)| own == path);
        paths.push(table.map_or_else(
            || path.clone(),
            |index| format!("res://{}", table_path(index)),
        ));
    }
    if has_words {
        paths.push(format!("res://{TEXT}"));
    }
    let paths: Vec<_> = paths.iter().map(|path| format!("\"{path}\"")).collect();
    let language = language_of(game);
    format!(
        "{MARK}\n\n[internationalization]\n\nlocale/translations={list}({})\n\
         locale/test=\"{language}\"\nlocale/fallback=\"{language}\"\n",
        paths.join(", ")
    )
}

fn table_path(index: usize) -> String {
    format!("{TABLES}{index}.en.translation")
}

/// Перевод в том виде, в каком его ждёт игра. `None`: он испорчен.
fn finished(original: &str, translation: &str) -> Option<String> {
    let translation = text::from_common(original, translation);
    (translation != original && text::has_same_tags(original, &translation)).then_some(translation)
}

impl TextAdapter for GodotAdapter {
    fn extract(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
    ) -> Result<Vec<SourceString>, LocalizeError> {
        let mut strings = Vec::new();
        for path in archives(resources) {
            let lines = lines(&open(files, path)?, path)?;
            strings.extend(lines.into_iter().map(|line| line.string));
        }
        strings.retain(|string| Script::of(&string.text) == Some(Script::Latin));
        Ok(strings)
    }

    fn build(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        translations: &Translations,
    ) -> Result<Vec<BuiltFile>, LocalizeError> {
        // Архив у игры один.
        let Some(path) = archives(resources).next() else {
            return Ok(Vec::new());
        };
        let game = open(files, path)?;
        let mut words = BTreeMap::new();
        let mut in_tables = HashMap::new();
        for Line { string, original } in lines(&game, path)? {
            let Some(translation) = translations
                .get(&string.id)
                .and_then(|translation| finished(&original, translation))
            else {
                continue;
            };
            // У строк из таблиц нет сцены.
            if string.context.is_none() {
                in_tables.insert(string.id, translation);
            } else {
                words.insert(original, translation);
            }
        }
        if words.is_empty() && in_tables.is_empty() {
            return Ok(Vec::new());
        }
        let file = |path: &str, bytes: Vec<u8>| BuiltFile {
            relative_path: path.to_owned(),
            bytes,
        };
        let mut built = Vec::new();
        for (index, (own, table)) in game.tables.iter().enumerate() {
            let bytes = table
                .with(|place| in_tables.get(&game.table_id(own, place)).cloned())
                .ok_or_else(|| problem(path, "таблица с переводом вышла слишком большой"))?;
            built.push(file(&table_path(index), bytes));
        }
        if !words.is_empty() {
            built.push(file(
                TEXT,
                po::write(&words, language_of(&game)).into_bytes(),
            ));
        }
        built.push(file(
            SETTINGS,
            settings(&game, !words.is_empty()).into_bytes(),
        ));
        Ok(built)
    }

    fn validate(
        &self,
        _files: &dyn GameFiles,
        _resources: &[TextResource],
        built: &[BuiltFile],
    ) -> Result<(), LocalizeError> {
        for file in built {
            let is_right = match file.relative_path.as_str() {
                TEXT => std::str::from_utf8(&file.bytes)
                    .ok()
                    .and_then(po::read)
                    .is_some_and(|words| {
                        words
                            .iter()
                            .all(|(original, text)| text::has_same_tags(original, text))
                    }),
                path if path.starts_with(TABLES) => Table::parse(&file.bytes).is_some(),
                SETTINGS => file.bytes.starts_with(MARK.as_bytes()),
                _ => false,
            };
            if !is_right {
                return Err(problem(&file.relative_path, "файл перевода собран неверно"));
            }
        }
        Ok(())
    }
}

fn archives(resources: &[TextResource]) -> impl Iterator<Item = &str> {
    resources
        .iter()
        .filter(|resource| resource.format == TextFormat::GodotArchive)
        .map(|resource| resource.relative_path.as_str())
}

fn open<'a>(files: &'a dyn GameFiles, path: &str) -> Result<Game<'a>, LocalizeError> {
    Game::open(files, path)?.map_err(|found| problem(path, found.reason()))
}

fn lines(game: &Game<'_>, path: &str) -> Result<Vec<Line>, LocalizeError> {
    game.strings()?
        .map_err(|found| problem(path, found.reason()))
}

fn problem(path: &str, reason: &str) -> LocalizeError {
    LocalizeError::Format {
        path: PathBuf::from(path),
        reason: reason.to_owned(),
    }
}
