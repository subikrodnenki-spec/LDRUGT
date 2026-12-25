//! RPG Maker 2000 и 2003. Текст лежит в двоичных файлах, а шрифт внутри самой
//! программы игры или в её библиотеке: чтобы перевод было видно, туда
//! добавляются русские буквы.

mod encoding;
mod font;
mod format;
mod program;
mod system_font;
mod text;

use std::fs;
use std::path::{Path, PathBuf};

use ugt_core::{
    BuiltFile, Engine, EngineFindings, GameFiles, InspectError, LocalizeError, Script,
    ScriptCounter, SourceString, StringId, TextFormat, TextResource, Translations,
};

use crate::language::{is_translatable, without_codes};
use crate::localize::Edit;

const DATABASE: &str = "RPG_RT.ldb";
const PROGRAM: &str = "RPG_RT.exe";
/// Библиотека официального английского издания. Если она есть, шрифт в ней.
const LIBRARY: &str = "ultimate_rt_eb.dll";

pub fn inspect(root: &Path) -> Result<Option<EngineFindings>, InspectError> {
    if !root.join(DATABASE).is_file() {
        return Ok(None);
    }
    let mut findings = EngineFindings::new(Engine::RpgMaker2000);
    findings.title = title(root);
    let mut names = Vec::new();
    for entry in fs::read_dir(root).map_err(InspectError::at(root))? {
        let entry = entry.map_err(InspectError::at(root))?;
        names.extend(entry.file_name().into_string());
    }
    names.sort_unstable();

    let is_data = |name: &&String| name.eq_ignore_ascii_case(DATABASE) || is_map(name);
    let mut scripts = ScriptCounter::default();
    let mut damaged = Vec::new();
    let mut lines = 0;
    for name in names.iter().filter(is_data) {
        let path = root.join(name);
        let bytes = fs::read(&path).map_err(InspectError::at(&path))?;
        let mut own = Vec::new();
        let same = text::visit(&bytes, &mut |_, text, _| {
            if is_text(text) {
                own.push(without_codes(text));
            }
            None
        });
        if same.as_ref() != Some(&bytes) {
            damaged.push(name.as_str());
            continue;
        }
        lines += own.len();
        own.iter().for_each(|text| scripts.add(text));
        for script in text::foreign_scripts(&bytes) {
            scripts.add(match script {
                Script::Latin => "a",
                Script::Cyrillic => "я",
                Script::Asian => "あ",
            });
        }
        findings
            .text_files
            .push((PathBuf::from(name), TextFormat::RpgMaker2000Data));
    }
    findings.judge(&scripts);
    findings.text_lines = Some(lines);
    if findings.text_files.is_empty() {
        findings.blocker = Some("файлы игры повреждены или защищены".to_owned());
    }

    let program = find_program(root, &names)?;
    if let Some(program) = &program {
        findings.exe_name = Some(program.name.clone());
        if let Some(path) = &program.with_font {
            findings
                .text_files
                .push((PathBuf::from(path), TextFormat::RpgMaker2000Program));
        }
    }
    findings.caution = caution(&damaged, program.is_some_and(|program| program.is_known));
    Ok(Some(findings))
}

struct Program {
    name: String,
    /// Файл, в который добавляются русские буквы: сама программа или библиотека.
    with_font: Option<String>,
    is_known: bool,
}

/// Программа игры. Если рядом лежит несколько, выбирается та, чей шрифт знаком.
fn find_program(root: &Path, names: &[String]) -> Result<Option<Program>, InspectError> {
    let library = names.iter().find(|name| name.eq_ignore_ascii_case(LIBRARY));
    let read = |name: &String| {
        let path = root.join(name);
        fs::read(&path).map_err(InspectError::at(&path))
    };
    let mut best: Option<Program> = None;
    for name in names.iter().filter(|name| is_program(name)) {
        let mut bytes = read(name)?;
        let library = library.filter(|_| uses_library(&bytes));
        if let Some(library) = library {
            bytes = read(library)?;
        }
        let is_known = font::is_known(&bytes);
        let has_font = is_known || font::with_russian(&bytes).is_some();
        if is_known
            || best
                .as_ref()
                .is_none_or(|b| has_font && b.with_font.is_none())
        {
            best = Some(Program {
                name: name.clone(),
                with_font: has_font.then(|| library.unwrap_or(name).clone()),
                is_known,
            });
        }
        if is_known {
            break;
        }
    }
    // Без знакомого шрифта главной считается программа с обычным именем.
    let usual = names.iter().find(|name| name.eq_ignore_ascii_case(PROGRAM));
    if let (Some(best), Some(usual)) = (&mut best, usual)
        && best.with_font.is_none()
    {
        best.name.clone_from(usual);
    }
    Ok(best)
}

/// О чём предупредить человека, прежде чем он начнёт перевод.
fn caution(damaged: &[&str], is_font_known: bool) -> Option<String> {
    let mut parts = Vec::new();
    if !is_font_known {
        parts.push(
            "Шрифт этой игры LDRUGT незнаком: русские буквы могут выглядеть неправильно. \
             Попробуйте, а если текст не читается, нажмите «Вернуть оригинал»."
                .to_owned(),
        );
    }
    match damaged {
        [] => {}
        [name] => parts.push(format!(
            "Файл {name} прочитать не удалось: его текст останется на английском."
        )),
        [name, ..] => parts.push(format!(
            "Не удалось прочитать файлов: {} ({name} и другие). Их текст останется на английском.",
            damaged.len()
        )),
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn is_program(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".exe")
}

fn uses_library(program: &[u8]) -> bool {
    program
        .windows(LIBRARY.len())
        .any(|bytes| bytes.eq_ignore_ascii_case(LIBRARY.as_bytes()))
}

/// `Map0001.lmu`
fn is_map(name: &str) -> bool {
    name.to_ascii_lowercase()
        .strip_prefix("map")
        .and_then(|rest| rest.strip_suffix(".lmu"))
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

fn title(root: &Path) -> Option<String> {
    let settings = fs::read(root.join("RPG_RT.ini")).ok()?;
    let line = settings
        .split(|byte| matches!(byte, b'\r' | b'\n'))
        .find_map(|line| line.strip_prefix(b"GameTitle="))?;
    let title = encoding::decode(line)?.trim().to_owned();
    (!title.is_empty()).then_some(title)
}

/// В окнах и меню этого движка стоят значки (`$A`) и подписи из одной буквы:
/// слова в них нет, и переводить нечего.
fn is_text(text: &str) -> bool {
    let words = without_codes(text);
    let mut letters = 0;
    let mut after_sign = false;
    for c in words.chars() {
        letters += usize::from(c.is_alphabetic() && !after_sign);
        after_sign = c == '$';
    }
    letters > 1 && is_translatable(text, false)
}

/// Проходит все строки игры и собирает файлы, в которых что-то изменилось.
pub fn process(
    files: &dyn GameFiles,
    resources: &[TextResource],
    edit: &mut Edit<'_>,
) -> Result<Vec<BuiltFile>, LocalizeError> {
    let mut built = Vec::new();
    for resource in resources {
        if resource.format != TextFormat::RpgMaker2000Data {
            continue;
        }
        let path = &resource.relative_path;
        let mut is_changed = false;
        let bytes = text::visit(&files.read(path)?, &mut |key, text, context| {
            if !is_text(text) {
                return None;
            }
            let translation = edit(SourceString {
                id: StringId {
                    resource: path.clone(),
                    key: key.to_owned(),
                },
                text: text.to_owned(),
                context: context.map(str::to_owned),
            });
            is_changed |= translation.is_some();
            translation
        })
        .ok_or_else(|| damaged(path))?;
        if is_changed {
            built.push(BuiltFile {
                relative_path: path.clone(),
                bytes,
            });
        }
    }
    Ok(built)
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
        if resource.format == TextFormat::RpgMaker2000Program {
            let path = &resource.relative_path;
            built.push(BuiltFile {
                relative_path: path.clone(),
                bytes: font::with_russian(&files.read(path)?).ok_or_else(|| damaged(path))?,
            });
        }
    }
    Ok(built)
}

/// Изменился ли в собранном файле только текст или только шрифт.
pub fn is_same(format: TextFormat, original: &[u8], built: &[u8]) -> bool {
    if format == TextFormat::RpgMaker2000Program {
        return font::is_same(original, built);
    }
    text::skeleton(original).is_some_and(|old| text::skeleton(built) == Some(old))
}

fn damaged(path: &str) -> LocalizeError {
    LocalizeError::Format {
        path: PathBuf::from(path),
        reason: "файл повреждён или записан необычным способом".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RpgMakerAdapter;
    use ugt_core::{DiskFiles, EngineAdapter, TextAdapter};

    fn game(program: &[u8]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("временная папка");
        let map = text::tests::map(&[text::tests::command(10110, "Hello there, my friend.")]);
        for (name, bytes) in [
            (DATABASE, text::tests::database()),
            ("Map0001.lmu", map),
            ("RPG_RT.ini", b"[RPG_RT]\r\nGameTitle=Tale\r\n".to_vec()),
            ("Game.exe", program.to_vec()),
        ] {
            fs::write(dir.path().join(name), bytes).expect("файл пишется");
        }
        dir
    }

    fn inspect(dir: &tempfile::TempDir) -> EngineFindings {
        let found = RpgMakerAdapter.inspect(dir.path());
        found.expect("папка читается").expect("это RPG Maker")
    }

    #[test]
    fn game_is_translated_together_with_its_font() {
        let dir = game(&font::tests::program());
        let found = inspect(&dir);
        assert_eq!(
            (&found.blocker, found.title.as_deref()),
            (&None, Some("Tale"))
        );
        assert_eq!(found.exe_name.as_deref(), Some("Game.exe"));
        let resources: Vec<_> = found
            .text_files
            .into_iter()
            .map(|(path, format)| TextResource {
                relative_path: path.to_string_lossy().into_owned(),
                format,
                sha256: String::new(),
                size_bytes: 0,
            })
            .collect();
        let files = DiskFiles { root: dir.path() };
        let strings = RpgMakerAdapter
            .extract(&files, &resources)
            .expect("текст читается");
        assert_eq!(strings.len(), 5);
        let translations = strings
            .into_iter()
            .map(|s| (s.id, "Перевод".to_owned()))
            .collect();
        let built = RpgMakerAdapter
            .build(&files, &resources, &translations)
            .expect("файлы собираются");
        let paths: Vec<_> = built
            .iter()
            .map(|file| file.relative_path.as_str())
            .collect();
        assert_eq!(paths, ["Map0001.lmu", DATABASE, "Game.exe"]);
        RpgMakerAdapter
            .validate(&files, &resources, &built)
            .expect("изменился только текст");

        let nothing = RpgMakerAdapter.build(&files, &resources, &Translations::new());
        assert!(nothing.expect("файлы собираются").is_empty());
    }

    #[test]
    fn icons_and_single_letters_are_left_alone() {
        for text in ["$k", "$A $B", "E", "&o", "\\c[3]$r \\c[0]", "100"] {
            assert!(!is_text(text), "{text}");
        }
        for text in ["HP", "No", "\\c[3]$r \\c[0] Nah", "$5 left"] {
            assert!(is_text(text), "{text}");
        }
    }

    #[test]
    fn game_with_an_unknown_font_can_still_be_tried() {
        let dir = game(b"MZ something else");
        let found = inspect(&dir);
        assert_eq!(found.blocker, None);
        assert_eq!(found.exe_name.as_deref(), Some("Game.exe"));
        assert!(found.caution.is_some_and(|text| text.contains("Шрифт")));
        assert_eq!(found.text_files.len(), 2);
    }

    #[test]
    fn library_with_the_font_is_changed_instead_of_the_program() {
        let dir = game(b"MZ loads Ultimate_RT_EB.dll");
        fs::write(dir.path().join(LIBRARY), font::tests::program()).expect("файл пишется");
        let found = inspect(&dir);
        assert_eq!((&found.blocker, &found.caution), (&None, &None));
        assert_eq!(found.exe_name.as_deref(), Some("Game.exe"));
        let (path, format) = found.text_files.last().expect("файлы найдены");
        assert_eq!(
            (path.to_str(), *format),
            (Some(LIBRARY), TextFormat::RpgMaker2000Program)
        );
    }

    #[test]
    fn one_damaged_map_does_not_stop_the_rest() {
        let dir = game(&font::tests::program());
        fs::write(dir.path().join("MAP0002.LMU"), b"\x0ALcfMapUnit\xFF").expect("файл пишется");
        let found = inspect(&dir);
        assert_eq!(found.blocker, None);
        assert!(
            found
                .caution
                .is_some_and(|text| text.contains("MAP0002.LMU"))
        );

        for name in [DATABASE, "Map0001.lmu"] {
            fs::write(dir.path().join(name), b"nothing useful").expect("файл пишется");
        }
        let found = inspect(&dir);
        assert!(
            found
                .blocker
                .is_some_and(|reason| reason.contains("повреждены"))
        );
    }

    #[test]
    fn games_in_other_languages_are_refused_with_the_true_reason() {
        let dir = game(&font::tests::program());
        fs::write(dir.path().join(DATABASE), b"\x0BLcfDataBase\0").expect("файл пишется");
        for (text, reason, has_russian) in [
            (b"\x82\xA0\x82\xA2".to_vec(), "нет английского", false),
            (encoding::encode("Привет, это я"), "уже на русском", true),
        ] {
            let line = format::Command {
                text,
                ..text::tests::command(10110, "")
            };
            let map = text::tests::map(&[line]);
            fs::write(dir.path().join("Map0001.lmu"), map).expect("файл пишется");
            let found = inspect(&dir);
            assert!(found.blocker.is_some_and(|text| text.contains(reason)));
            assert_eq!(found.has_russian, has_russian);
        }
    }

    /// Игра для проверки всего пути в `ugt-localization-builder`. Запускается
    /// вручную, когда пример меняется.
    #[test]
    #[ignore = "переписывает tests/data"]
    fn write_sample() {
        let dir = game(&font::tests::program());
        for name in [DATABASE, "Map0001.lmu", "Game.exe"] {
            fs::copy(dir.path().join(name), format!("tests/data/{name}")).expect("файл пишется");
        }
    }
}
