use std::path::PathBuf;

use rusqlite::Connection;
use ugt_core::{
    Backup, BackupFile, Cast, Character, Engine, GameId, GameRepository, Gender, JobState,
    LocalizationStore, Origin, ReviewStatus, ScanReport, SourceString, StorageError,
    StoredTranslation, StringId, Support, TextFormat, TextResource, VersionId,
};
use ugt_database::Database;

const FILE: &str = "data/Items.json";

struct World {
    dir: tempfile::TempDir,
    database: Database,
    game: GameId,
    version: VersionId,
}

fn report(folder: &str, fingerprint: &str) -> ScanReport {
    ScanReport {
        title: folder.to_owned(),
        install_path: PathBuf::from(folder),
        exe_path: PathBuf::from(folder).join("game.exe"),
        engine: Engine::RpgMakerMv,
        engine_version: None,
        engine_name: None,
        scripting_backend: None,
        architecture: None,
        anticheat: vec![],
        protection: Some(vec![]),
        caution: None,
        online: vec![],
        languages: vec![],
        has_russian: false,
        text_resources: vec![TextResource {
            relative_path: FILE.to_owned(),
            format: TextFormat::RpgMakerData,
            sha256: "0".repeat(64),
            size_bytes: 10,
        }],
        text_lines: None,
        fingerprint: fingerprint.to_owned(),
        support: Support::Files,
    }
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("временная папка");
        let database = Database::open(&dir.path().join("ugt.db")).expect("база создаётся");
        let game = database
            .add_game(&report("C:\\Игра", "1"))
            .expect("игра добавляется")
            .id;
        let (version, _) = database.current_version(game).expect("сборка есть");
        Self {
            dir,
            database,
            game,
            version,
        }
    }

    fn sql(&self, sql: &str) {
        Connection::open(self.dir.path().join("ugt.db"))
            .and_then(|connection| connection.execute_batch(sql))
            .expect("запрос выполняется");
    }

    fn save(&self, string: &SourceString, text: &str) {
        let translation = StoredTranslation {
            text: text.to_owned(),
            issue: None,
            model: Some("модель 1".to_owned()),
            origin: Origin::Model,
            status: ReviewStatus::Draft,
        };
        self.database
            .save_strings(&self.version, std::slice::from_ref(string))
            .expect("строки сохраняются");
        self.database
            .save_translations(self.game, &self.version, &[(string, translation)])
            .expect("переводы сохраняются");
    }

    fn recall(&self, game: GameId, string: &SourceString) -> Option<String> {
        self.database
            .recall(game, std::slice::from_ref(string), None)
            .expect("память читается")
            .remove(0)
            .map(|found| found.text)
    }
}

fn string(key: &str, text: &str, context: Option<&str>) -> SourceString {
    SourceString {
        id: StringId {
            resource: FILE.to_owned(),
            key: key.to_owned(),
        },
        text: text.to_owned(),
        context: context.map(str::to_owned),
    }
}

#[test]
fn draft_is_recalled_only_for_the_same_unchanged_string() {
    let world = World::new();
    let potion = string("1/name", "Potion", None);
    world.save(&potion, "Зелье");
    assert_eq!(world.recall(world.game, &potion).as_deref(), Some("Зелье"));
    for other in [
        string("2/name", "Potion", None),
        string("1/name", "Big potion", None),
        string("1/name", "POTION", None),
    ] {
        assert_eq!(world.recall(world.game, &other), None, "{other:?}");
    }
}

#[test]
fn old_drafts_of_button_letters_are_removed() {
    let world = World::new();
    let button = string("1/name", "X", None);
    let word = string("2/name", "Up", None);
    world.save(&button, "И");
    world.save(&word, "Вверх");
    world
        .database
        .save_strings(&world.version, &[button, word])
        .expect("строки сохраняются");
    let connection = Connection::open(world.dir.path().join("ugt.db")).expect("база есть");
    let left: Vec<String> = connection
        .prepare("SELECT translated_text FROM translations")
        .and_then(|mut found| found.query_map([], |row| row.get(0))?.collect())
        .expect("переводы читаются");
    assert_eq!(left, ["Вверх"]);
}

#[test]
fn draft_made_without_the_speaker_is_done_again() {
    let world = World::new();
    let unknown = string("1/name", "I'm ready", None);
    world.save(&unknown, "Я готов");
    let rita = string("1/name", "I'm ready", Some("Rita"));
    assert_eq!(world.recall(world.game, &rita), None);
    world.save(&rita, "Я готова");
    assert_eq!(world.recall(world.game, &rita).as_deref(), Some("Я готова"));

    // Перевод мог и не измениться.
    let gus = string("2/name", "Hi", None);
    world.save(&gus, "Привет");
    let gus = string("2/name", "Hi", Some("Gus"));
    world.save(&gus, "Привет");
    assert_eq!(world.recall(world.game, &gus).as_deref(), Some("Привет"));
}

#[test]
fn reviewed_translation_is_shared_between_games_with_the_same_context() {
    let world = World::new();
    world.save(&string("1", "Hi", Some("Боб")), "Привет");
    let other = world
        .database
        .add_game(&report("C:\\Другая", "2"))
        .expect("игра добавляется")
        .id;
    let same = string("9", "Hi", Some("Боб"));
    assert_eq!(world.recall(other, &same), None, "черновик не подходит");

    world.sql("UPDATE translation_memory SET status = 'reviewed'");
    assert_eq!(world.recall(other, &same).as_deref(), Some("Привет"));
    assert_eq!(world.recall(other, &string("9", "Hi", None)), None);
}

#[test]
fn manual_translation_wins_and_is_never_overwritten() {
    let world = World::new();
    let hi = string("1", "Hi", None);
    world.save(&hi, "Привет");
    world.sql(
        "UPDATE translations SET translated_text = 'Здорово', origin = 'user';
         INSERT INTO translation_memory
             (id, source_text, normalized_source, translated_text, source_lang, target_lang,
              game_id, string_key, origin, status, updated_at)
             SELECT 'u', source_text, normalized_source, 'Здорово', source_lang, target_lang,
                 game_id, string_key, 'user', 'reviewed', '2000-01-01' FROM translation_memory;",
    );
    world.save(&hi, "Хай");
    assert_eq!(world.recall(world.game, &hi).as_deref(), Some("Здорово"));
    let connection = Connection::open(world.dir.path().join("ugt.db")).expect("база открывается");
    let text: String = connection
        .query_row("SELECT translated_text FROM translations", [], |row| {
            row.get(0)
        })
        .expect("перевод есть");
    assert_eq!(text, "Здорово");

    world.sql("UPDATE translation_memory SET status = 'rejected'");
    assert_eq!(world.recall(world.game, &hi), None);
}

#[test]
fn installation_is_remembered_until_original_is_returned() {
    let world = World::new();
    let backup = Backup {
        directory: PathBuf::from("C:\\Копии\\1"),
        files: vec![BackupFile {
            relative_path: FILE.to_owned(),
            original_sha256: Some("a".repeat(64)),
            installed_sha256: "b".repeat(64),
        }],
    };
    let job = world
        .database
        .start_job(&world.version)
        .expect("задача создаётся");
    let saved = world
        .database
        .save_installation(&world.version, &job, &backup)
        .expect("установка записывается");
    assert_eq!(saved.backup, backup);
    // Новая сборка игры не прячет прежнюю установку.
    world
        .database
        .save_version(world.game, &report("C:\\Игра", "3"))
        .expect("сборка сохраняется");
    let found = world
        .database
        .installation(world.game)
        .expect("база читается");
    assert_eq!(found.as_ref(), Some(&saved));
    let game = world.database.game(world.game).expect("игра есть");
    assert!(game.translated_at.is_some());

    world
        .database
        .finish_installation(&saved)
        .expect("запись меняется");
    assert_eq!(
        world
            .database
            .installation(world.game)
            .expect("база читается"),
        None
    );
}

#[test]
fn known_version_is_not_saved_twice_and_becomes_current() {
    let world = World::new();
    let second = world
        .database
        .save_version(world.game, &report("C:\\Игра", "2"))
        .expect("сборка сохраняется");
    assert_ne!(second, world.version);
    std::thread::sleep(std::time::Duration::from_millis(5));
    let first = world
        .database
        .save_version(world.game, &report("C:\\Игра", "1"))
        .expect("сборка находится");
    assert_eq!(first, world.version);
    let (current, _) = world
        .database
        .current_version(world.game)
        .expect("сборка есть");
    assert_eq!(current, first);
}

#[test]
fn failed_job_needs_a_reason_and_unknown_file_is_refused() {
    let world = World::new();
    let job = world
        .database
        .start_job(&world.version)
        .expect("задача создаётся");
    assert!(
        world
            .database
            .update_job(&job, JobState::Failed, None)
            .is_err()
    );
    world
        .database
        .update_job(&job, JobState::Failed, Some("причина"))
        .expect("итог сохраняется");

    let mut foreign = string("1", "Hi", None);
    foreign.id.resource = "нет такого.json".to_owned();
    assert!(matches!(
        world.database.save_strings(&world.version, &[foreign]),
        Err(StorageError::CorruptedRecord(_))
    ));
}

#[test]
fn ready_translations_do_not_include_lines_sent_by_the_mod() {
    let world = World::new();
    world.save(&string("1", "Play", None), "Играть");
    let mut live = string("2", "Score", None);
    live.id.resource = ugt_core::LIVE_RESOURCE.to_owned();
    world
        .database
        .save_live_translation(
            world.game,
            &world.version,
            &live,
            ugt_core::StoredTranslation {
                text: "Счёт".to_owned(),
                issue: None,
                model: Some("проверка 1".to_owned()),
                origin: Origin::Model,
                status: ReviewStatus::Draft,
            },
        )
        .expect("строка сохраняется");
    assert_eq!(
        world
            .database
            .ready_translations(&world.version)
            .expect("переводы читаются"),
        [("Play".to_owned(), "Играть".to_owned())]
    );
    assert_eq!(
        world
            .database
            .live_strings(&world.version)
            .expect("строки читаются"),
        [live]
    );
}

#[test]
fn repeated_scan_replaces_the_verdict_of_the_same_build() {
    let world = World::new();
    let mut fresh = report("C:\\Игра", "1");
    // Прежняя версия UGT внутрь таблиц не заглядывала.
    fresh.text_resources[0].format = TextFormat::UnityStringTable;
    fresh.text_lines = None;
    assert!(fresh.is_outdated());
    fresh.support = Support::Plugin;
    fresh.text_lines = Some(5);
    fresh.engine = Engine::RenPy;
    let version = world
        .database
        .save_version(world.game, &fresh)
        .expect("сборка сохраняется");
    assert_eq!(version, world.version);
    let (_, saved) = world
        .database
        .current_version(world.game)
        .expect("сборка есть");
    assert_eq!(saved.support, Support::Plugin);
    assert!(!saved.is_outdated());
    let game = world.database.game(world.game).expect("игра есть");
    assert_eq!(game.engine, Engine::RenPy);
}

#[test]
fn drafts_of_a_weaker_model_are_forgotten_but_manual_edits_stay() {
    let world = World::new();
    let (swipe, strike) = (string("1", "Swipe", None), string("2", "Strike", None));
    world.save(&swipe, "Плавание");
    world.save(&strike, "Забастовка");
    let recall = |string: &SourceString, best| {
        world
            .database
            .recall(world.game, std::slice::from_ref(string), best)
            .expect("память читается")
            .remove(0)
            .map(|found| found.text)
    };
    let known = |best| {
        world
            .database
            .known_translations(world.game, best, 10)
            .expect("память читается")
    };
    assert_eq!(recall(&swipe, None).as_deref(), Some("Плавание"));
    assert_eq!(
        recall(&swipe, Some("модель 1")).as_deref(),
        Some("Плавание")
    );
    assert_eq!(recall(&swipe, Some("модель 2")), None);
    assert_eq!(known(None).len(), 2);
    assert!(known(Some("модель 2")).is_empty());

    world.sql(
        "UPDATE translation_memory SET translated_text = 'Удар', origin = 'user', status = 'reviewed'
         WHERE source_text = 'Strike'",
    );
    assert_eq!(recall(&strike, Some("модель 2")).as_deref(), Some("Удар"));
    assert_eq!(
        known(Some("модель 2")),
        [("Strike".to_owned(), "Удар".to_owned())]
    );
}

#[test]
fn characters_and_the_hero_are_remembered() {
    let world = World::new();
    let rin = Character {
        name: "Rin".to_owned(),
        translation: Some("Рин".to_owned()),
        gender: Some(Gender::Woman),
        by_user: false,
    };
    let fox = Character {
        name: "Fox".to_owned(),
        translation: None,
        gender: None,
        by_user: false,
    };
    let cast = || world.database.cast(world.game).expect("персонажи читаются");
    assert_eq!(cast(), Cast::default());
    world
        .database
        .save_characters(world.game, &[rin.clone(), fox])
        .expect("персонажи сохраняются");
    world
        .database
        .save_hero(world.game, Some(Gender::Man))
        .expect("герой сохраняется");
    assert_eq!(cast().hero, Some(Gender::Man));
    assert_eq!(cast().characters.len(), 2);

    // Правка пользователя сильнее того, что нашла программа.
    world.sql("UPDATE characters SET origin = 'user', gender = 'man' WHERE name = 'Rin'");
    world
        .database
        .save_characters(world.game, &[rin])
        .expect("персонажи сохраняются");
    let [known] = cast().characters.try_into().expect("персонаж один");
    assert_eq!(known.gender, Some(Gender::Man));

    let unknown = GameId::random();
    assert!(matches!(
        world.database.save_hero(unknown, None),
        Err(StorageError::GameNotFound)
    ));
}
