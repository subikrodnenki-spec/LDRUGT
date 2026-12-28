use std::path::PathBuf;

use rusqlite::Connection;
use ugt_core::{
    Architecture, Engine, GameId, GameRepository, JobState, ScanReport, ScriptingBackend,
    StorageError, Support, TextFormat, TextResource,
};
use ugt_database::{Database, DatabaseError};

fn game(title: &str, folder: &str) -> ScanReport {
    ScanReport {
        title: title.to_owned(),
        install_path: PathBuf::from(folder),
        exe_path: PathBuf::from(folder).join("game.exe"),
        engine: Engine::RpgMakerMv,
        engine_version: Some("1.6.1".to_owned()),
        engine_name: None,
        scripting_backend: None,
        architecture: Some(Architecture::X64),
        anticheat: vec![],
        protection: Some(vec![]),
        caution: None,
        online: vec![],
        languages: vec!["English".to_owned()],
        has_russian: false,
        text_resources: vec![TextResource {
            relative_path: "www/data/Items.json".to_owned(),
            format: TextFormat::RpgMakerData,
            sha256: "0".repeat(64),
            size_bytes: 10,
        }],
        text_lines: Some(2),
        fingerprint: "отпечаток".to_owned(),
        support: Support::Files,
    }
}

/// Готовая база на диске и отдельное соединение для проверки её структуры.
fn raw_connection(dir: &tempfile::TempDir) -> Connection {
    let path = dir.path().join("ugt.db");
    drop(Database::open(&path).expect("база создаётся"));
    let connection = Connection::open(path).expect("база открывается");
    connection
        .pragma_update(None, "foreign_keys", true)
        .expect("внешние ключи включаются");
    connection
}

/// Игра и её сборка с номерами `g1` и `v1`.
fn add_game_version(connection: &Connection) {
    connection
        .execute_batch(
            "INSERT INTO games (id, title, install_path, exe_path, engine)
                 VALUES ('g1', 'Игра', 'C:\\Game', 'C:\\Game\\game.exe', 'unity');
             INSERT INTO game_versions
                 (id, game_id, fingerprint, support_mode, has_anticheat, is_online, has_russian)
                 VALUES ('v1', 'g1', 'отпечаток', 'files', 0, 0, 0);",
        )
        .expect("игра и сборка добавляются");
}

#[test]
fn games_survive_reopening_in_missing_folder_with_cyrillic_name() {
    let dir = tempfile::tempdir().expect("временная папка");
    let path = dir.path().join("Новая папка").join("ugt.db");

    let added = Database::open(&path)
        .expect("база создаётся")
        .add_game(&game("Подземелье", "D:\\Игры\\Подземелье"))
        .expect("игра добавляется");

    let reopened = Database::open(&path).expect("база открывается снова");
    assert_eq!(reopened.schema_version(), 7);
    assert_eq!(reopened.list_games().expect("список читается"), [added]);
}

#[test]
fn games_are_sorted_ignoring_case_including_cyrillic() {
    let database = Database::open_in_memory().expect("база создаётся");
    for (title, folder) in [
        ("яблоко", "C:\\3"),
        ("Zoo", "C:\\2"),
        ("Арбуз", "C:\\4"),
        ("ant", "C:\\1"),
    ] {
        database
            .add_game(&game(title, folder))
            .expect("игра добавляется");
    }
    let titles: Vec<_> = database
        .list_games()
        .expect("список читается")
        .into_iter()
        .map(|game| game.title)
        .collect();
    assert_eq!(titles, ["ant", "Zoo", "Арбуз", "яблоко"]);
}

#[test]
fn same_folder_cannot_be_added_twice() {
    let database = Database::open_in_memory().expect("база создаётся");
    database
        .add_game(&game("Игра", "C:\\Games\\One"))
        .expect("игра добавляется");

    let error = database
        .add_game(&game("Та же игра", "c:\\games\\one"))
        .expect_err("повтор запрещён");
    assert!(
        matches!(error, StorageError::GameAlreadyAdded(_)),
        "{error:?}"
    );
}

#[test]
fn empty_title_is_rejected_but_not_reported_as_duplicate() {
    let database = Database::open_in_memory().expect("база создаётся");
    let error = database
        .add_game(&game("  ", "C:\\Games\\One"))
        .expect_err("пустое название запрещено");
    assert!(matches!(error, StorageError::Backend(_)), "{error:?}");
}

#[test]
fn damaged_file_is_reported_and_left_untouched() {
    let dir = tempfile::tempdir().expect("временная папка");
    let path = dir.path().join("ugt.db");
    let garbage = "это не база данных ".repeat(200);
    std::fs::write(&path, &garbage).expect("файл пишется");

    let error = Database::open(&path).expect_err("повреждённый файл не открывается");
    assert!(matches!(error, DatabaseError::Corrupted(_)), "{error:?}");
    assert_eq!(
        std::fs::read_to_string(&path).expect("файл читается"),
        garbage
    );
}

/// Перед перестройкой таблиц проверяется весь файл, а не только его начало.
#[test]
fn damaged_file_is_not_migrated() {
    let dir = tempfile::tempdir().expect("временная папка");
    let path = dir.path().join("ugt.db");
    raw_connection(&dir)
        .execute_batch("PRAGMA journal_mode = DELETE; PRAGMA user_version = 6;")
        .expect("версия меняется");
    let mut bytes = std::fs::read(&path).expect("файл читается");
    let from = bytes.len() - 4096;
    bytes[from..].fill(0xAB);
    std::fs::write(&path, &bytes).expect("файл пишется");

    let checked = Database::check(&path).expect_err("проверка находит мусор");
    assert!(
        matches!(checked, DatabaseError::Corrupted(_)),
        "{checked:?}"
    );
    let error = Database::open(&path).expect_err("повреждённый файл не открывается");
    assert!(matches!(error, DatabaseError::Corrupted(_)), "{error:?}");
    assert_eq!(std::fs::read(&path).expect("файл читается"), bytes);
}

#[test]
fn database_from_newer_version_is_not_opened() {
    let dir = tempfile::tempdir().expect("временная папка");
    raw_connection(&dir)
        .pragma_update(None, "user_version", 999)
        .expect("версия меняется");

    let error = Database::open(&dir.path().join("ugt.db")).expect_err("новая база не открывается");
    assert!(
        matches!(error, DatabaseError::CreatedByNewerVersion),
        "{error:?}"
    );
}

#[test]
fn report_is_returned_exactly_as_saved() {
    let database = Database::open_in_memory().expect("база создаётся");
    let plugin = ScanReport {
        engine: Engine::Unity,
        engine_name: None,
        scripting_backend: Some(ScriptingBackend::Il2cpp),
        support: Support::Plugin,
        text_resources: vec![],
        ..game("Мод", "C:\\2")
    };
    let blocked = ScanReport {
        anticheat: vec!["BattlEye".to_owned()],
        protection: Some(vec![]),
        caution: None,
        online: vec!["Mirror".to_owned()],
        support: Support::None {
            reason: "есть античит".to_owned(),
        },
        ..game("Сетевая", "C:\\3")
    };
    for report in [game("Файлы", "C:\\1"), plugin, blocked] {
        let added = database.add_game(&report).expect("игра добавляется");
        assert_eq!(
            database.game_report(added.id).expect("отчёт читается"),
            report
        );
    }
    assert!(matches!(
        database.game_report(GameId::random()),
        Err(StorageError::GameNotFound)
    ));
}

#[test]
fn nothing_is_saved_if_part_of_the_report_is_invalid() {
    let database = Database::open_in_memory().expect("база создаётся");
    let mut report = game("Игра", "C:\\1");
    report.text_resources.push(report.text_resources[0].clone());
    assert!(
        database.add_game(&report).is_err(),
        "один файл указан дважды"
    );
    assert_eq!(database.list_games().expect("список читается"), []);
}

#[test]
fn schema_accepts_every_job_state_from_core() {
    let dir = tempfile::tempdir().expect("временная папка");
    let connection = raw_connection(&dir);
    add_game_version(&connection);

    for state in JobState::ALL {
        connection
            .execute(
                "INSERT INTO localization_jobs (id, game_version_id, mode, state, error_message)
                 VALUES (?1, 'v1', 'files', ?1, 'причина')",
                [state.as_str()],
            )
            .unwrap_or_else(|error| panic!("{state:?}: {error}"));
    }
}

#[test]
fn schema_forbids_plugin_mode_for_online_and_protected_games() {
    let dir = tempfile::tempdir().expect("временная папка");
    let connection = raw_connection(&dir);
    add_game_version(&connection);

    for (anticheat, online, allowed) in [(0, 0, true), (1, 0, false), (0, 1, false), (1, 1, false)]
    {
        let result = connection.execute(
            "UPDATE game_versions
             SET support_mode = 'plugin', has_anticheat = ?1, is_online = ?2",
            [anticheat, online],
        );
        assert_eq!(
            result.is_ok(),
            allowed,
            "античит {anticheat}, сеть {online}"
        );
    }
}

#[test]
fn deleting_game_keeps_translation_memory_and_is_blocked_by_backup() {
    let dir = tempfile::tempdir().expect("временная папка");
    let connection = raw_connection(&dir);
    add_game_version(&connection);
    connection
        .execute_batch(
            "INSERT INTO translation_memory (id, source_text, normalized_source, translated_text,
                 source_lang, target_lang, game_id, string_key, origin, status)
                 VALUES ('m1', 'Play', 'play', 'Играть', 'en', 'ru', 'g1', 'menu.play', 'user', 'reviewed');
             INSERT INTO backups (id, game_version_id, directory) VALUES ('b1', 'v1', 'C:\\Backup');",
        )
        .expect("записи добавляются");

    assert!(connection.execute("DELETE FROM games", []).is_err());

    connection
        .execute("DELETE FROM backups", [])
        .expect("копия удаляется");
    connection
        .execute("DELETE FROM games", [])
        .expect("игра удаляется");
    let (memories, owner): (i64, Option<String>) = connection
        .query_row(
            "SELECT count(*), max(game_id) FROM translation_memory",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("память читается");
    assert_eq!((memories, owner), (1, None));
}
