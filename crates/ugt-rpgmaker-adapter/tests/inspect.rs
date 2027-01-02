use std::fs;
use std::path::Path;

use ugt_core::{Engine, EngineAdapter, EngineFindings, TextFormat};
use ugt_rpgmaker_adapter::RpgMakerAdapter;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("у файла есть папка")).expect("папка создаётся");
    fs::write(path, text).expect("файл пишется");
}

/// Маленькая игра MV, где в карте и меню стоят переданные строки.
fn game(root: &Path, locale: &str, dialogue: &str, attack: &str) {
    write(
        root,
        "www/js/rpg_core.js",
        "Utils.RPGMAKER_VERSION = \"1.6.1\";",
    );
    write(root, "www/js/plugins.js", "var $plugins =\n[\n];\n");
    write(
        root,
        "www/data/System.json",
        &format!(
            r#"{{"gameTitle":"My Quest","locale":"{locale}","terms":{{"basic":[],"commands":["{attack}",null],"params":[],"messages":{{}}}}}}"#
        ),
    );
    write(
        root,
        "www/data/Map001.json",
        &format!(
            r#"{{"displayName":"","events":[null,{{"pages":[{{"list":[
                {{"code":101,"parameters":["face",0,0,2]}},
                {{"code":401,"parameters":["{dialogue}"]}},
                {{"code":102,"parameters":[["{dialogue}"],1]}},
                {{"code":356,"parameters":["PluginCommand do not translate"]}},
                {{"code":0,"parameters":[]}}]}}]}}]}}"#
        ),
    );
    write(
        root,
        "www/data/Animations.json",
        "это не разбирается, текста там нет",
    );
}

fn inspect(root: &Path) -> EngineFindings {
    RpgMakerAdapter
        .inspect(root)
        .expect("папка читается")
        .expect("движок распознан")
}

#[test]
fn english_mv_game_is_supported() {
    let dir = tempfile::tempdir().expect("временная папка");
    game(dir.path(), "en_US", "Hello, traveler!", "Attack");

    let findings = inspect(dir.path());
    assert_eq!(findings.engine, Engine::RpgMakerMv);
    assert_eq!(findings.engine_version.as_deref(), Some("1.6.1"));
    assert_eq!(findings.title.as_deref(), Some("My Quest"));
    // Реплика, вариант ответа и команда меню. Название игры не переводится.
    assert_eq!(findings.text_lines, Some(3));
    assert_eq!(findings.text_files.len(), 2);
    assert_eq!(findings.blocker, None);
    assert!(!findings.has_russian);
}

#[test]
fn mz_game_without_www_folder_is_recognized() {
    let dir = tempfile::tempdir().expect("временная папка");
    let root = dir.path();
    write(
        root,
        "js/rmmz_core.js",
        "Utils.RPGMAKER_VERSION = \"1.8.0\";",
    );
    write(
        root,
        "data/CommonEvents.json",
        r#"[null,{"list":[{"code":101,"parameters":["",0,0,2,"Guard"]},{"code":401,"parameters":["Halt!"]}]}]"#,
    );

    let findings = inspect(root);
    assert_eq!(findings.engine, Engine::RpgMakerMz);
    assert_eq!(findings.text_lines, Some(2));
    assert_eq!(findings.blocker, None);
}

#[test]
fn games_without_english_text_are_blocked_with_reason() {
    for (locale, dialogue, reason) in [
        ("zh_CN", "你好", "нет английского"),
        ("de_DE", "Guten Tag", "нет английского"),
        ("en_US", "Привет, путник", "уже на русском"),
    ] {
        let dir = tempfile::tempdir().expect("временная папка");
        game(dir.path(), locale, dialogue, dialogue);
        let blocker = inspect(dir.path()).blocker.expect("есть причина");
        assert!(blocker.contains(reason), "{locale}: {blocker}");
    }
}

#[test]
fn japanese_game_can_be_translated() {
    let dir = tempfile::tempdir().expect("временная папка");
    game(dir.path(), "ja_JP", "こんにちは、旅の方。", "攻撃する");
    let findings = inspect(dir.path());
    assert_eq!(findings.blocker, None);
    assert_eq!(findings.languages, ["ja"]);
    assert_eq!(findings.text_lines, Some(3));
}

#[test]
fn english_words_matter_more_than_the_locale_of_the_editor() {
    let line = "What is this? You have the key, and that is all.";
    for locale in ["es_ES", "ko_KR", "en_US"] {
        let dir = tempfile::tempdir().expect("временная папка");
        game(dir.path(), locale, line, "Attack");
        let findings = inspect(dir.path());
        assert_eq!(findings.blocker, None, "{locale}");
        assert_eq!(findings.languages, ["en"], "{locale}");
    }
}

/// Игра с плагином, который берёт переводы из `game_messages.csv`.
fn with_message_table(root: &Path, dialogue: &str, table: &str) {
    game(root, "ko_KR", dialogue, "공격");
    write(
        root,
        "www/js/plugins.js",
        r#"var $plugins = [{"name":"Hendrix_Localization","status":true,"parameters":{}}];"#,
    );
    write(
        root,
        table,
        "\u{feff}Change,Excluded,Original,ko,en\r\n,,안녕,,Hello\n,,공격,,\n",
    );
}

#[test]
fn message_table_is_found_next_to_the_program_and_in_www() {
    for table in ["game_messages.csv", "www/game_messages.csv"] {
        let dir = tempfile::tempdir().expect("временная папка");
        with_message_table(dir.path(), "안녕", table);
        let findings = inspect(dir.path());
        assert_eq!(findings.blocker, None);
        assert_eq!(findings.languages, ["ko", "en"]);
        assert_eq!(findings.text_lines, Some(1));
        let (path, format) = &findings.text_files[0];
        assert_eq!(*format, TextFormat::RpgMakerMessageTable);
        assert_eq!(path, Path::new(table));
    }
}

#[test]
fn message_table_is_not_needed_when_the_author_wrote_in_english() {
    let dir = tempfile::tempdir().expect("временная папка");
    let line = "What is this? You have the key, and that is all.";
    with_message_table(dir.path(), line, "game_messages.csv");
    let findings = inspect(dir.path());
    assert_eq!(findings.blocker, None);
    let is_data = |(_, format): &(_, TextFormat)| *format == TextFormat::RpgMakerData;
    assert!(findings.text_files.iter().all(is_data));
}

#[test]
fn unknown_language_plugin_is_named() {
    for (dialogue, can_translate) in [("你好", false), ("こんにちは", true)] {
        let dir = tempfile::tempdir().expect("временная папка");
        game(dir.path(), "ja_JP", dialogue, "攻撃");
        write(
            dir.path(),
            "www/js/plugins.js",
            r#"var $plugins = [{"name":"Old_Language","status":false},{"name":"My_Localization","status":true}];"#,
        );
        let found = inspect(dir.path());
        assert_eq!(found.blocker.is_none(), can_translate, "{dialogue}");
        let text = found.blocker.or(found.caution).expect("есть пояснение");
        assert!(text.contains("«My_Localization»"), "{text}");
    }
}

#[test]
fn encrypted_data_is_blocked_with_file_name() {
    let dir = tempfile::tempdir().expect("временная папка");
    game(dir.path(), "en_US", "Hello", "Attack");
    write(dir.path(), "www/data/Items.json", "U2FsdGVkX1+abc");
    let blocker = inspect(dir.path()).blocker.expect("есть причина");
    assert!(blocker.contains("Items.json"), "{blocker}");
}

fn add_language_plugin(root: &Path, status: bool, path: &str) {
    let plugins = r#"var $plugins =
[
{"name":"Other","status":true,"parameters":{}},
{"name":"NekoGakuen_MulitLanguage","status":STATUS,"parameters":{"Lancsv List":"[\"{\\\"Lancsv Name\\\":\\\"Text01\\\",\\\"Lancsv Path\\\":\\\"PATH\\\"}\"]","Custom Langlist":"[\"{\\\"Lang Key\\\":\\\"JP\\\"}\",\"{\\\"Lang Key\\\":\\\"English\\\"}\"]"}}
];
"#;
    write(
        root,
        "www/js/plugins.js",
        &plugins
            .replace("STATUS", &status.to_string())
            .replace("PATH", path),
    );
}

#[test]
fn language_table_is_read_the_way_the_plugin_reads_it() {
    let dir = tempfile::tempdir().expect("временная папка");
    game(dir.path(), "ja_JP", "\\\\say[a1]", "攻撃");
    add_language_plugin(dir.path(), true, "data/text.csv");
    write(
        dir.path(),
        "www/data/text.csv",
        "\u{feff}key,JP,English,note\r\na1,一,\"First\nline\",x\r\na2,二,,x\r\na3,三,Third,x\r\n",
    );

    let findings = inspect(dir.path());
    assert_eq!(findings.blocker, None);
    assert_eq!(findings.languages, ["JP", "English"]);
    assert_eq!(findings.text_lines, Some(2));
    assert_eq!(findings.text_files[0].1, TextFormat::RpgMakerLanguageTable);
}

#[test]
fn disabled_or_dangerous_language_plugin_is_ignored() {
    for (status, path) in [(false, "data/text.csv"), (true, "../../text.csv")] {
        let dir = tempfile::tempdir().expect("временная папка");
        let root = dir.path().join("games/one");
        game(&root, "en_US", "Hello", "Attack");
        add_language_plugin(&root, status, path);
        write(&root, "www/data/text.csv", "key,JP,English\r\na,b,c\r\n");
        write(dir.path(), "games/text.csv", "key,JP,English\r\na,b,c\r\n");

        let findings = inspect(&root);
        assert!(
            findings
                .text_files
                .iter()
                .all(|(_, format)| *format == TextFormat::RpgMakerData),
            "{status} {path}"
        );
    }
}

#[test]
fn damaged_old_versions_are_named_and_refused() {
    for (marker, engine) in [
        ("Game.rgss3a", Engine::RpgMakerVxAce),
        ("Data/System.rvdata2", Engine::RpgMakerVxAce),
        ("Game.rgss2a", Engine::RpgMakerVx),
        ("Game.rgssad", Engine::RpgMakerXp),
    ] {
        let dir = tempfile::tempdir().expect("временная папка");
        write(dir.path(), marker, "");
        let findings = inspect(dir.path());
        assert_eq!(findings.engine, engine, "{marker}");
        assert!(findings.blocker.is_some());
    }
}

#[test]
fn other_folder_is_not_recognized() {
    let dir = tempfile::tempdir().expect("временная папка");
    assert_eq!(
        RpgMakerAdapter.inspect(dir.path()).expect("папка читается"),
        None
    );
}
