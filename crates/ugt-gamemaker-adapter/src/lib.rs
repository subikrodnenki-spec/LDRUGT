//! GameMaker. Переводятся игры, у которых текст лежит отдельно от программы, в
//! папке английского языка. Текст внутри `data.win` UGT пока не меняет: буквы
//! шрифтов там уже нарисованы, и русских среди них обычно нет.

mod table;

use std::path::{Path, PathBuf};

use ugt_core::{
    BuiltFile, DiskFiles, Engine, EngineAdapter, EngineFindings, GameFiles, InspectError,
    LocalizeError, Script, ScriptCounter, SourceString, StringId, TextAdapter, TextFormat,
    TextResource, Translations, is_english, is_russian,
};
use ugt_font_engine::game_maker_fonts;

use crate::table::Table;

pub struct GameMakerAdapter;

const DATA: &str = "data.win";

impl EngineAdapter for GameMakerAdapter {
    fn inspect(&self, root: &Path) -> Result<Option<EngineFindings>, InspectError> {
        if !root.join(DATA).is_file() {
            return Ok(None);
        }
        let mut findings = EngineFindings::new(Engine::GameMaker);
        findings.code_files = vec![PathBuf::from(DATA)];
        let files = DiskFiles { root };
        let languages = languages(root)?;
        findings.languages = languages.iter().map(|(name, _)| name.clone()).collect();
        if languages.iter().any(|(name, _)| is_russian(name)) {
            findings.has_russian = true;
            findings.blocker =
                Some("в игре уже есть русский язык, его можно выбрать в её настройках".to_owned());
            return Ok(Some(findings));
        }

        let mut scripts = ScriptCounter::default();
        let english = languages.iter().find(|(name, _)| is_english(name));
        if let Some((_, folder)) = english {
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
        }
        if findings.text_files.is_empty() {
            findings.blocker = Some(
                "текст этой игры лежит внутри файла data.win, менять его LDRUGT пока не умеет"
                    .to_owned(),
            );
            return Ok(Some(findings));
        }
        let has_russian_letters = game_maker_fonts(&files)?
            .is_none_or(|fonts| fonts.iter().any(|font| font.has_russian == Some(true)));
        if !has_russian_letters {
            findings.blocker = Some(
                "в шрифтах игры нет русских букв, а заменить их в GameMaker LDRUGT не умеет"
                    .to_owned(),
            );
            return Ok(Some(findings));
        }
        findings.languages.retain(|name| !is_english(name));
        findings.judge(&scripts);
        Ok(Some(findings))
    }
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
    fn extract(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
    ) -> Result<Vec<SourceString>, LocalizeError> {
        let mut strings = Vec::new();
        for path in tables(resources) {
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
        Ok(strings)
    }

    fn build(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        translations: &Translations,
    ) -> Result<Vec<BuiltFile>, LocalizeError> {
        let mut built = Vec::new();
        for path in tables(resources) {
            let bytes = files.read(path)?;
            let new = parse(path, &bytes)?
                .with(|index| translations.get(&id(path, index)).cloned())
                .into_bytes();
            if new != bytes {
                built.push(BuiltFile {
                    relative_path: path.to_owned(),
                    bytes: new,
                });
            }
        }
        Ok(built)
    }

    fn validate(
        &self,
        files: &dyn GameFiles,
        _resources: &[TextResource],
        built: &[BuiltFile],
    ) -> Result<(), LocalizeError> {
        for file in built {
            let path = &file.relative_path;
            let original = files.read(path)?;
            if !parse(path, &original)?.is_same_except_text(&parse(path, &file.bytes)?) {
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

fn tables(resources: &[TextResource]) -> impl Iterator<Item = &str> {
    resources
        .iter()
        .filter(|resource| resource.format == TextFormat::GameMakerTable)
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
        for (path, text) in [&[(DATA, "FORM")], files].concat() {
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
