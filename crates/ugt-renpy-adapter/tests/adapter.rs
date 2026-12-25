//! Маленькая игра Ren'Py целиком: проверка, текст, сборка перевода.
//! Сами файлы игры создаёт `data/make.py`.

use std::fs;
use std::path::Path;

use ugt_core::{
    BuiltFile, DiskFiles, Engine, EngineAdapter, EngineFindings, SourceString, TextAdapter,
    TextResource, Translations,
};
use ugt_renpy_adapter::RenpyAdapter;

const SCRIPT: &[u8] = include_bytes!("data/script.rpyc");
const ARCHIVE: &[u8] = include_bytes!("data/archive.rpa");

fn game(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("временная папка");
    fs::create_dir_all(dir.path().join("renpy")).expect("папка создаётся");
    for (path, bytes) in [("Little.exe", &b""[..]), ("Little.py", b"")]
        .iter()
        .chain(files)
    {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().expect("папка есть")).expect("папка создаётся");
        fs::write(path, bytes).expect("файл пишется");
    }
    dir
}

fn inspect(root: &Path) -> EngineFindings {
    RenpyAdapter
        .inspect(root)
        .expect("папка читается")
        .expect("это Ren'Py")
}

fn extract(root: &Path) -> (Vec<TextResource>, Vec<SourceString>) {
    let resources: Vec<_> = inspect(root)
        .text_files
        .into_iter()
        .map(|(path, format)| TextResource {
            relative_path: path.to_string_lossy().replace('\\', "/"),
            format,
            sha256: String::new(),
            size_bytes: 0,
        })
        .collect();
    let strings = RenpyAdapter
        .extract(&DiskFiles { root }, &resources)
        .expect("текст читается");
    (resources, strings)
}

fn text(built: &[BuiltFile]) -> serde_json::Value {
    let file = built
        .iter()
        .find(|file| file.relative_path == "game/ugt/ru.json")
        .expect("перевод собран");
    serde_json::from_slice(&file.bytes).expect("это JSON")
}

#[test]
fn archive_is_recognized_and_read() {
    let game = game(&[
        ("game/archive.rpa", ARCHIVE),
        ("game/script_version.txt", b"(8, 0, 3)"),
    ]);
    let found = inspect(game.path());
    assert_eq!(found.engine, Engine::RenPy);
    assert_eq!(found.title.as_deref(), Some("Little Game"));
    assert_eq!(found.engine_version.as_deref(), Some("8.0.3"));
    assert_eq!(found.exe_name.as_deref(), Some("Little.exe"));
    assert_eq!(found.blocker, None);
    assert!(!found.has_russian);
    let mut languages = found.languages;
    languages.sort();
    assert_eq!(languages, ["en", "french", "german"]);

    let (_, strings) = extract(game.path());
    let mut found: Vec<_> = strings
        .iter()
        .map(|string| (string.context.as_deref(), string.text.as_str()))
        .collect();
    found.sort_unstable();
    assert_eq!(
        found,
        [
            (None, "Back"),
            (None, "Eileen"),
            (None, "Go left"),
            (None, "Little Game"),
            (None, "Quit"),
            (None, "Rain."),
            (Some("Eileen"), "Hello, <i>{player}</i>! Take [this]."),
            (Some("Eileen"), "Left it is."),
            (Some("Guard"), "Stop!"),
        ]
    );
}

#[test]
fn loose_script_replaces_the_one_in_the_archive() {
    let game = game(&[
        ("game/archive.rpa", ARCHIVE),
        ("game/script.rpyc", SCRIPT),
        ("game/ugt/ugt.rpyc", b"ours"),
    ]);
    let (_, strings) = extract(game.path());
    assert_eq!(strings.len(), 9);
    assert!(
        strings
            .iter()
            .all(|string| string.id.resource == "game/script.rpyc")
    );
}

#[test]
fn translation_goes_to_its_own_folder_and_broken_lines_are_left_out() {
    let game = game(&[("game/archive.rpa", ARCHIVE)]);
    let (resources, strings) = extract(game.path());
    let translations: Translations = strings
        .iter()
        .filter_map(|string| {
            let translation = match string.text.as_str() {
                "Hello, <i>{player}</i>! Take [this]." => "Привет, <i>{player}</i>! Возьми [это].",
                "Rain." => "Дождь {oops}.",
                "Stop!" => "Стой!",
                _ => return None,
            };
            Some((string.id.clone(), translation.to_owned()))
        })
        .collect();
    let files = DiskFiles { root: game.path() };
    let built = RenpyAdapter
        .build(&files, &resources, &translations)
        .expect("перевод собирается");
    RenpyAdapter
        .validate(&files, &resources, &built)
        .expect("перевод цел");
    assert!(
        built
            .iter()
            .all(|file| file.relative_path.starts_with("game/ugt/"))
    );
    assert_eq!(
        text(&built)["text"],
        serde_json::json!({
            "Hello, {i}[player]{/i}! Take [[this].": "Привет, {i}[player]{/i}! Возьми [[это].",
            "Stop!": "Стой!",
        })
    );
    assert!(
        RenpyAdapter
            .build(&files, &resources, &Translations::new())
            .expect("нечего собирать")
            .is_empty()
    );
}

#[test]
fn protected_files_are_refused_with_a_reason() {
    for (path, bytes) in [
        ("game/archive.rpa", &b"ZiX-12B 0000 0000\nsecret"[..]),
        ("game/script.rpyc", b"scrambled"),
    ] {
        let game = game(&[(path, bytes)]);
        let blocker = inspect(game.path()).blocker.expect("игра не подходит");
        assert!(blocker.contains(path), "{blocker}");
    }
}

#[test]
fn other_games_are_not_mistaken_for_renpy() {
    let dir = tempfile::tempdir().expect("временная папка");
    fs::create_dir(dir.path().join("game")).expect("папка создаётся");
    let found = RenpyAdapter.inspect(dir.path()).expect("папка читается");
    assert!(found.is_none());
}
