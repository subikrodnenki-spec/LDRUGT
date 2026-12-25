//! Маленькая игра на Godot: сцена, сценарий, настройки и архив.

use std::fs;
use std::path::Path;

use ugt_core::{
    DiskFiles, Engine, EngineAdapter, EngineFindings, SourceString, TextAdapter, TextFormat,
    TextResource, Translations,
};

use crate::pck::tests::pack;
use crate::project::tests::{binary, text};
use crate::table::tests::table;
use crate::text::tests::{code, scene};
use crate::{GodotAdapter, MARK, SETTINGS, TEXT, po};

fn game(version: u32, settings: &[(&str, Vec<u8>)], extra: &[(&str, &[u8])]) -> Vec<u8> {
    let mut all = vec![("application/config/name", text("Little"))];
    all.extend(settings.iter().cloned());
    let settings = binary(&all);
    let menu = scene(
        &["[b]New game[/b]", "Exit", "MeshInstance3D"],
        &["Easy mode"],
    );
    let script = code(&["The door is locked.", "Exit", "walk"]);
    let mut files: Vec<(&str, &[u8])> = vec![
        ("Menu.scn", &menu),
        ("door.gdc", &script),
        ("project.binary", &settings),
    ];
    files.extend(extra);
    pack(version, &files, 0)
}

fn install(root: &Path, bytes: &[u8]) {
    fs::write(root.join("Little.exe"), "").expect("файл пишется");
    fs::write(root.join("Little.pck"), bytes).expect("файл пишется");
}

fn inspect(root: &Path) -> EngineFindings {
    GodotAdapter
        .inspect(root)
        .expect("папка читается")
        .expect("это Godot")
}

fn resources() -> Vec<TextResource> {
    vec![TextResource {
        relative_path: "Little.pck".to_owned(),
        format: TextFormat::GodotArchive,
        sha256: String::new(),
        size_bytes: 0,
    }]
}

fn texts(strings: &[SourceString]) -> Vec<&str> {
    strings.iter().map(|string| string.text.as_str()).collect()
}

#[test]
fn text_is_found_and_the_translation_is_connected() {
    for (version, list) in [(1, "PoolStringArray"), (3, "PackedStringArray")] {
        let dir = tempfile::tempdir().expect("временная папка");
        install(dir.path(), &game(version, &[], &[]));
        let found = inspect(dir.path());
        assert_eq!(found.engine, Engine::Godot);
        assert_eq!(found.title.as_deref(), Some("Little"));
        assert_eq!(found.exe_name.as_deref(), Some("Little.exe"));
        assert_eq!((found.blocker, found.text_lines), (None, Some(4)));

        let files = DiskFiles { root: dir.path() };
        let strings = GodotAdapter
            .extract(&files, &resources())
            .expect("текст читается");
        assert_eq!(
            texts(&strings),
            [
                "<b>New game</b>",
                "Exit",
                "Easy mode",
                "The door is locked."
            ]
        );
        let translations: Translations = strings
            .iter()
            .map(|string| {
                // У последней строки потерян тег, которого и не было: он лишний.
                let text = string.text.replace("New game", "Новая игра");
                (string.id.clone(), text.replace("Exit", "Выход"))
            })
            .collect();
        let built = GodotAdapter
            .build(&files, &resources(), &translations)
            .expect("файлы собираются");
        GodotAdapter
            .validate(&files, &resources(), &built)
            .expect("файлы верные");
        assert_eq!(built.len(), 2);
        assert_eq!(built[0].relative_path, TEXT);
        let words = po::read(std::str::from_utf8(&built[0].bytes).expect("это текст"))
            .expect("перевод читается");
        assert_eq!(words.len(), 2);
        assert_eq!(words["[b]New game[/b]"], "[b]Новая игра[/b]");
        let settings = String::from_utf8(built[1].bytes.clone()).expect("это текст");
        assert!(settings.contains(&format!("={list}(\"res://ugt/ru.po\")\n")));

        // Со своим файлом настроек игра по-прежнему подходит, с чужим нет.
        fs::write(dir.path().join(SETTINGS), &settings).expect("файл пишется");
        assert_eq!(inspect(dir.path()).blocker, None);
        fs::write(dir.path().join(SETTINGS), "[autoload]").expect("файл пишется");
        let blocker = inspect(dir.path()).blocker.expect("файл чужой");
        assert!(blocker.contains("override.cfg"));
        assert!(!MARK.contains('\n'));
    }
}

#[test]
fn a_lost_tag_leaves_the_original() {
    let dir = tempfile::tempdir().expect("временная папка");
    install(dir.path(), &game(3, &[], &[]));
    let files = DiskFiles { root: dir.path() };
    let strings = GodotAdapter
        .extract(&files, &resources())
        .expect("текст читается");
    let translations = Translations::from([(strings[0].id.clone(), "Новая игра".to_owned())]);
    let built = GodotAdapter.build(&files, &resources(), &translations);
    assert!(built.expect("файлы собираются").is_empty());
}

#[test]
fn unsuitable_games_are_refused_with_a_reason() {
    let list = |path: &str| {
        let mut value = 34_u32.to_le_bytes().to_vec();
        value.extend(1_u32.to_le_bytes());
        value.extend(&text(path)[4..]);
        value
    };
    let translations = "internationalization/locale/translations";
    let locked = "application/config/disable_project_settings_override";
    let own_settings = [
        (
            translations,
            list("res://text.ru.translation"),
            "уже есть русский",
        ),
        (
            translations,
            list("res://text.de.translation"),
            "нет английской",
        ),
        (locked, vec![1, 0, 0, 0, 1, 0, 0, 0], "запретил"),
    ];
    for (name, value, reason) in own_settings {
        let dir = tempfile::tempdir().expect("временная папка");
        install(dir.path(), &game(3, &[(name, value)], &[]));
        let blocker = inspect(dir.path()).blocker.expect("игра не подходит");
        assert!(blocker.contains(reason), "{blocker}");
    }

    let dir = tempfile::tempdir().expect("временная папка");
    install(dir.path(), &pack(3, &[("Menu.scn", b"RSRC")], 1));
    let blocker = inspect(dir.path()).blocker.expect("игра не подходит");
    assert!(blocker.contains("архив") || blocker.contains("зашифрованы"));

    let empty = tempfile::tempdir().expect("временная папка");
    fs::write(empty.path().join("Game.pck"), "other").expect("файл пишется");
    assert_eq!(
        GodotAdapter.inspect(empty.path()).expect("папка читается"),
        None
    );
}

#[test]
fn english_table_of_the_game_becomes_russian() {
    let mut list = 34_u32.to_le_bytes().to_vec();
    list.extend(2_u32.to_le_bytes());
    for path in ["res://text.en.translation", "res://text.de.translation"] {
        list.extend(&text(path)[4..]);
    }
    let name = "internationalization/locale/translations";
    let table = table();
    let dir = tempfile::tempdir().expect("временная папка");
    let bytes = game(3, &[(name, list)], &[("text.en.translation", &table)]);
    install(dir.path(), &bytes);
    assert_eq!(inspect(dir.path()).blocker, None);

    let files = DiskFiles { root: dir.path() };
    let strings = GodotAdapter
        .extract(&files, &resources())
        .expect("текст читается");
    assert_eq!(texts(&strings)[0], "the End ");
    let translations = Translations::from([(strings[0].id.clone(), "Конец".to_owned())]);
    let built = GodotAdapter
        .build(&files, &resources(), &translations)
        .expect("файлы собираются");
    GodotAdapter
        .validate(&files, &resources(), &built)
        .expect("файлы верные");
    let paths: Vec<_> = built
        .iter()
        .map(|file| file.relative_path.as_str())
        .collect();
    assert_eq!(paths, ["ugt/table0.en.translation", SETTINGS]);
    let settings = String::from_utf8(built[1].bytes.clone()).expect("это текст");
    assert!(settings.contains(concat!(
        "(\"res://ugt/table0.en.translation\", \"res://text.de.translation\")\n",
        "locale/test=\"en\""
    )));
}

/// Архив для проверки всего пути в `ugt-localization-builder`. Запускается
/// вручную, когда пример меняется.
#[test]
#[ignore = "переписывает tests/data"]
fn write_sample() {
    fs::write("tests/data/game.pck", game(3, &[], &[])).expect("файл пишется");
}
