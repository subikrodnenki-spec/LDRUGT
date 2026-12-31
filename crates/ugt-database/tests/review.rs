use std::path::PathBuf;

use ugt_core::{
    Character, Engine, GameId, GameRepository, Gender, LocalizationStore, Origin, ReviewStatus,
    ScanReport, SourceString, StorageError, StoredTranslation, StringId, Support, Term, TextFormat,
    TextResource, VersionId,
};
use ugt_database::{
    Counts, Database, Entry, Filter, MemoryFilter, MemoryRow, SharedPackage, Show, StringRow,
};

const FILE: &str = "data/Items.json";

struct World {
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

fn source(key: &str, text: &str) -> SourceString {
    SourceString {
        id: StringId {
            resource: FILE.to_owned(),
            key: key.to_owned(),
        },
        text: text.to_owned(),
        context: None,
    }
}

fn stored(text: &str, model: Option<&str>) -> StoredTranslation {
    StoredTranslation {
        text: text.to_owned(),
        issue: None,
        model: model.map(str::to_owned),
        origin: Origin::Model,
        status: ReviewStatus::Draft,
    }
}

fn mine(text: &str) -> StoredTranslation {
    StoredTranslation {
        origin: Origin::User,
        status: ReviewStatus::Reviewed,
        ..stored(text, None)
    }
}

fn searched(search: &str) -> MemoryFilter {
    MemoryFilter {
        search: search.to_owned(),
        ..MemoryFilter::default()
    }
}

impl World {
    fn find(&self, search: &str) -> Vec<MemoryRow> {
        self.database
            .search_memory(&searched(search), 0, 10)
            .expect("память читается")
            .rows
    }

    /// Игра с двумя переведёнными строками и одной без перевода.
    fn new() -> Self {
        let database = Database::open_in_memory().expect("база создаётся");
        let game = database
            .add_game(&report("C:\\Игра", "1"))
            .expect("игра добавляется")
            .id;
        let (version, _) = database.current_version(game).expect("сборка есть");
        let strings = [
            source("1", "Potion"),
            source("2", "Fire sword"),
            source("3", "Later"),
        ];
        database
            .save_strings(&version, &strings)
            .expect("строки сохраняются");
        let mut suspicious = stored("Ёмкий меч", Some("модель"));
        suspicious.issue = Some("проверьте".to_owned());
        database
            .save_translations(
                game,
                &version,
                &[
                    (&strings[0], stored("Микстура", Some("модель"))),
                    (&strings[1], suspicious),
                ],
            )
            .expect("переводы сохраняются");
        Self {
            database,
            game,
            version,
        }
    }

    fn rows(&self, show: Show, search: &str) -> Vec<StringRow> {
        let filter = Filter {
            show,
            search: search.to_owned(),
        };
        self.database
            .strings(self.game, &filter, 0, 100)
            .expect("строки читаются")
            .rows
    }

    fn row(&self, key: &str) -> StringRow {
        self.rows(Show::All, "")
            .into_iter()
            .find(|row| row.key == key)
            .expect("строка есть")
    }

    fn change(&self, key: &str, after: StoredTranslation) -> usize {
        self.database
            .change(self.game, "правка", &[(self.row(key).id, Some(after))])
            .expect("правка сохраняется")
    }

    fn recall(&self, string: &SourceString) -> Option<(String, Origin, ReviewStatus)> {
        self.database
            .recall(self.game, std::slice::from_ref(string), None)
            .expect("память читается")
            .remove(0)
            .map(|found| (found.text, found.origin, found.status))
    }

    fn undo(&self) -> Option<String> {
        self.database
            .undo(self.game)
            .expect("отмена работает")
            .map(|step| step.label)
    }
}

#[test]
fn strings_are_filtered_searched_and_paged() {
    let world = World::new();
    let keys = |show, search| -> Vec<String> {
        world
            .rows(show, search)
            .into_iter()
            .map(|row| row.key)
            .collect()
    };
    assert_eq!(keys(Show::All, ""), ["1", "2", "3"]);
    assert_eq!(keys(Show::Issues, ""), ["2"]);
    assert_eq!(keys(Show::Missing, ""), ["3"]);
    assert_eq!(keys(Show::Draft, ""), ["1", "2"]);
    assert_eq!(keys(Show::All, " МИКС "), ["1"]);
    assert_eq!(keys(Show::All, "емкий"), ["2"]);
    assert_eq!(keys(Show::All, "FIRE"), ["2"]);
    assert!(keys(Show::All, "%").is_empty(), "знаки поиска не особые");

    let page = world
        .database
        .strings(world.game, &Filter::default(), 2, 2)
        .expect("строки читаются");
    assert_eq!((page.total, page.rows.len()), (3, 1));

    world.change("1", mine("Зелье"));
    assert_eq!(keys(Show::Mine, ""), ["1"]);
    assert_eq!(
        world
            .database
            .string_counts(world.game)
            .expect("итог считается"),
        Counts {
            total: 3,
            issues: 1,
            missing: 1,
            draft: 1,
            reviewed: 1,
            mine: 1,
        }
    );
}

#[test]
fn edit_goes_to_memory_and_undo_returns_everything() {
    let world = World::new();
    let potion = source("1", "Potion");
    let before = world.recall(&potion);
    assert_eq!(world.change("1", mine("Зелье")), 1);
    assert_eq!(world.change("1", mine("Зелье")), 0, "ничего не изменилось");
    assert_eq!(world.change("1", mine("Настой")), 1);
    assert_eq!(
        world.recall(&potion),
        Some(("Настой".to_owned(), Origin::User, ReviewStatus::Reviewed))
    );

    assert_eq!(world.undo().as_deref(), Some("правка"));
    assert_eq!(world.recall(&potion).expect("есть").0, "Зелье");
    world.undo();
    assert_eq!(world.recall(&potion), before);
    assert_eq!(world.row("1").translation.as_deref(), Some("Микстура"));
    assert_eq!(world.undo(), None);
}

#[test]
fn approved_translation_of_the_model_stays_its_own() {
    let world = World::new();
    let mut approved = stored("Микстура", None);
    approved.status = ReviewStatus::Reviewed;
    world.change("1", approved);
    let potion = source("1", "Potion");
    assert_eq!(
        world.recall(&potion),
        Some(("Микстура".to_owned(), Origin::Model, ReviewStatus::Reviewed))
    );
    world.undo();
    assert_eq!(
        world.recall(&potion).expect("есть").2,
        ReviewStatus::Draft,
        "отметка снята"
    );
}

#[test]
fn first_translation_can_be_written_by_hand_and_undone() {
    let world = World::new();
    world.change("3", mine("Позже"));
    let later = source("3", "Later");
    assert_eq!(world.recall(&later).expect("есть").0, "Позже");
    world.undo();
    assert_eq!(world.recall(&later), None);
    assert_eq!(world.row("3").translation, None);
}

#[test]
fn new_variant_of_the_model_rejects_the_old_one() {
    let world = World::new();
    world.change("1", stored("Зелье", Some("модель")));
    let potion = source("1", "Potion");
    assert_eq!(world.recall(&potion).expect("есть").0, "Зелье");
    world.undo();
    assert_eq!(world.recall(&potion).expect("есть").0, "Микстура");
}

#[test]
fn edit_survives_an_update_of_the_game() {
    let world = World::new();
    world.change("1", mine("Зелье"));
    let version = world
        .database
        .save_version(world.game, &report("C:\\Игра", "2"))
        .expect("сборка сохраняется");
    assert_ne!(version, world.version);
    let potion = source("1", "Potion");
    world
        .database
        .save_strings(&version, std::slice::from_ref(&potion))
        .expect("строки сохраняются");
    let (text, origin, status) = world.recall(&potion).expect("правка помнится");
    let again = StoredTranslation {
        origin,
        status,
        ..stored(&text, None)
    };
    world
        .database
        .save_translations(world.game, &version, &[(&potion, again)])
        .expect("переводы сохраняются");
    let row = world.row("1");
    assert_eq!(row.translation.as_deref(), Some("Зелье"));
    assert_eq!(row.origin, Some(Origin::User));
    assert!(row.is_reviewed());
    assert_eq!(world.undo(), None, "правки прежней сборки не отменяются");
}

#[test]
fn strings_of_another_game_cannot_be_changed() {
    let world = World::new();
    let other = world
        .database
        .add_game(&report("C:\\Другая", "9"))
        .expect("игра добавляется")
        .id;
    let result =
        world
            .database
            .change(other, "правка", &[(world.row("1").id, Some(mine("Чужая")))]);
    assert!(matches!(result, Err(StorageError::StringNotFound)));
    assert_eq!(world.row("1").translation.as_deref(), Some("Микстура"));
}

#[test]
fn memory_is_edited_and_deleted_together_with_the_game() {
    let world = World::new();
    let find = |search: &str| world.find(search);
    let id = find("микстура")[0].id.clone();
    world
        .database
        .edit_memory(&id, "Зелье")
        .expect("правка сохраняется");
    assert_eq!(world.row("1").translation.as_deref(), Some("Зелье"));
    assert!(find("микстура").is_empty(), "прежний вариант только мешает");
    assert_eq!(find("potion").len(), 1);
    assert_eq!(world.undo().as_deref(), Some("правка в памяти переводов"));

    let id = find("микстура")[0].id.clone();
    world.database.delete_memory(&id).expect("запись удаляется");
    assert!(find("микстура").is_empty());
    assert_eq!(world.row("1").translation, None);
    assert_eq!(world.recall(&source("1", "Potion")), None);
}

#[test]
fn phrase_edited_in_memory_changes_everywhere_in_the_game() {
    let world = World::new();
    let strings = ["10", "11", "12"].map(|key| source(key, "Potion"));
    world
        .database
        .save_strings(&world.version, &strings)
        .expect("строки сохраняются");
    let translations: Vec<_> = strings
        .iter()
        .zip(["Микстура", "Настойка", "Снадобье"])
        .map(|(string, text)| (string, stored(text, Some("модель"))))
        .collect();
    world
        .database
        .save_translations(world.game, &world.version, &translations)
        .expect("переводы сохраняются");
    world.change("12", mine("Отвар"));
    let id = world.find("микстура")[0].id.clone();
    let games = world.database.edit_memory(&id, "Зелье");
    assert_eq!(games.expect("правка сохраняется"), [world.game]);
    let text = |key| world.row(key).translation;
    for key in ["1", "10", "11"] {
        assert_eq!(text(key).as_deref(), Some("Зелье"), "{key}");
        let recalled = world.recall(&source(key, "Potion")).expect("есть");
        assert_eq!(recalled.0, "Зелье", "{key}: это же попадёт в игру");
    }
    assert_eq!(text("12").as_deref(), Some("Отвар"), "так решил человек");
    assert_eq!(text("2").as_deref(), Some("Ёмкий меч"));
    assert_eq!(world.undo().as_deref(), Some("правка в памяти переводов"));
    assert_eq!(text("11").as_deref(), Some("Настойка"));
}

#[test]
fn last_edit_wins_in_a_game_with_the_mod() {
    let world = World::new();
    let mut newer = report("C:\\Игра", "2");
    newer.support = Support::Plugin;
    let version = world
        .database
        .save_version(world.game, &newer)
        .expect("сборка сохраняется");
    let strings = ["1", "2"].map(|key| source(key, "Potion"));
    world
        .database
        .save_strings(&version, &strings)
        .expect("строки сохраняются");
    let translations = [
        (&strings[0], mine("Отвар")),
        (&strings[1], stored("Настойка", Some("модель"))),
    ];
    world
        .database
        .save_translations(world.game, &version, &translations)
        .expect("переводы сохраняются");
    let id = world.find("настойка")[0].id.clone();
    let games = world.database.edit_memory(&id, "Зелье");
    assert_eq!(games.expect("правка сохраняется"), [world.game]);
    for string in &strings {
        let recalled = world.recall(string).expect("перевод есть");
        assert_eq!(recalled.0, "Зелье");
    }
}

#[test]
fn same_phrase_is_one_line_in_the_memory() {
    let world = World::new();
    let mut newer = report("C:\\Игра", "2");
    newer.support = Support::Plugin;
    let version = world
        .database
        .save_version(world.game, &newer)
        .expect("сборка сохраняется");
    // Первая строка была и раньше, вторая повторяет третью и перевода не ждёт.
    let strings = ["3", "4"].map(|key| source(key, "Potion"));
    world
        .database
        .save_strings(&version, &strings)
        .expect("строки сохраняются");
    let translations = [(&strings[0], stored("Настойка", Some("модель")))];
    world
        .database
        .save_translations(world.game, &version, &translations)
        .expect("переводы сохраняются");
    for text in ["Зелье", "Отвар", "Отвар", "Зелье"] {
        let id = world.find("potion")[0].id.clone();
        world
            .database
            .edit_memory(&id, text)
            .expect("правка сохраняется");
        let found = world.find("potion");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].translation, text);
        assert_eq!(found[0].status, Some(ReviewStatus::Reviewed));
    }
    let id = world.find("potion")[0].id.clone();
    world.database.delete_memory(&id).expect("запись удаляется");
    assert!(world.find("potion").is_empty(), "старое не всплывает");
    assert_eq!(world.recall(&strings[0]), None);
}

#[test]
fn cleared_memory_forgets_one_game_or_everything() {
    let world = World::new();
    world.change("1", mine("Зелье"));
    let entry = Entry {
        source: "Door".to_owned(),
        translation: "Дверь".to_owned(),
        context: None,
        reviewed: true,
    };
    world
        .database
        .import_memory(&[entry])
        .expect("память пишется");
    let counts = |game| {
        let counts = world.database.count_memory(game).expect("память читается");
        (counts.total, counts.mine)
    };
    assert_eq!((counts(None), counts(Some(world.game))), ((3, 1), (2, 1)));
    let other = world
        .database
        .add_game(&report("C:\\Другая", "9"))
        .expect("игра добавляется")
        .id;
    let package = SharedPackage {
        sha256: "0".repeat(64),
        manifest: "{}".to_owned(),
        catalog_id: None,
        fits: None,
        imported_at: String::new(),
    };
    world
        .database
        .save_shared_package(world.game, &package, &[])
        .expect("чужой перевод пишется");
    let has_shared = || {
        let shared = world.database.shared_package(world.game);
        shared.expect("читается").is_some()
    };
    world.database.clear_memory(Some(other)).expect("стирается");
    assert_eq!(counts(Some(world.game)), (2, 1), "чужое не тронуто");
    assert!(has_shared());

    world
        .database
        .clear_memory(Some(world.game))
        .expect("стирается");
    assert_eq!((counts(None), counts(Some(world.game))), ((1, 0), (0, 0)));
    assert!(!has_shared(), "загруженный перевод тоже стёрт");
    assert_eq!(world.row("1").translation, None);
    assert_eq!(world.recall(&source("1", "Potion")), None);
    assert_eq!(world.undo(), None, "отменять уже нечего");
    let is_cleared = || world.database.is_cleared(world.game).expect("читается");
    assert!(is_cleared());
    world
        .database
        .forget_cleared(world.game)
        .expect("записывается");
    assert!(!is_cleared());

    world.database.clear_memory(None).expect("стирается");
    assert_eq!(counts(None), (0, 0));
    assert!(is_cleared());
}

#[test]
fn entry_of_an_old_build_still_changes_the_phrase() {
    let world = World::new();
    let id = world.find("микстура")[0].id.clone();
    let mut newer = report("C:\\Игра", "2");
    newer.title = "Игра".to_owned();
    let version = world
        .database
        .save_version(world.game, &newer)
        .expect("сборка сохраняется");
    let moved = source("100", "Potion");
    world
        .database
        .save_strings(&version, std::slice::from_ref(&moved))
        .expect("строки сохраняются");
    let games = world.database.edit_memory(&id, "Зелье");
    assert_eq!(games.expect("правка сохраняется"), [world.game]);
    let recalled = world.recall(&moved).expect("перевод есть");
    assert_eq!(recalled.0, "Зелье");
}

#[test]
fn memory_is_filtered_by_game() {
    let world = World::new();
    let other = world
        .database
        .add_game(&report("C:\\Другая", "9"))
        .expect("игра добавляется")
        .id;
    let entry = Entry {
        source: "Potion".to_owned(),
        translation: "Эликсир".to_owned(),
        context: None,
        reviewed: false,
    };
    world
        .database
        .import_memory(&[entry])
        .expect("память пишется");
    let count = |search: &str, game| {
        let filter = MemoryFilter {
            game,
            ..searched(search)
        };
        world
            .database
            .search_memory(&filter, 0, 10)
            .expect("память читается")
            .total
    };
    assert_eq!(count("potion", None), 2);
    assert_eq!(count("potion", Some(world.game)), 1);
    assert_eq!(count("", Some(world.game)), 2);
    assert_eq!(count("", Some(other)), 0);
    let games = world.database.memory_games().expect("игры читаются");
    assert_eq!(games.len(), 1, "у другой игры переводов нет");
    assert_eq!(games[0].id, world.game.to_string());
}

#[test]
fn memory_travels_through_a_file_without_duplicates() {
    let world = World::new();
    world.change("1", mine("Зелье"));
    let reviewed = world.database.export_memory(true).expect("память читается");
    assert_eq!(
        reviewed,
        [Entry {
            source: "Potion".to_owned(),
            translation: "Зелье".to_owned(),
            context: None,
            reviewed: true,
        }]
    );
    assert_eq!(
        world
            .database
            .import_memory(&reviewed)
            .expect("память пишется"),
        0,
        "такая запись уже есть"
    );

    let friend = Database::open_in_memory().expect("база создаётся");
    assert_eq!(friend.import_memory(&reviewed).expect("память пишется"), 1);
    assert_eq!(friend.import_memory(&reviewed).expect("память пишется"), 0);
    let game = friend
        .add_game(&report("C:\\Игра", "1"))
        .expect("игра добавляется")
        .id;
    let found = friend
        .recall(game, &[source("77", "Potion")], None)
        .expect("память читается")
        .remove(0)
        .expect("проверенный перевод подходит");
    assert_eq!(
        (found.text.as_str(), found.origin),
        ("Зелье", Origin::Import)
    );

    // Запись без игры правится сама по себе.
    let id = friend
        .search_memory(&searched(""), 0, 10)
        .expect("память читается")
        .rows[0]
        .id
        .clone();
    friend.edit_memory(&id, "Настой").expect("правка пишется");
    assert_eq!(friend.memory_row(&id).expect("есть").translation, "Настой");
}

#[test]
fn similar_lines_are_only_suggested() {
    let world = World::new();
    let similar = |source: &str, current| -> Vec<(String, usize)> {
        world
            .database
            .similar(source, current, 5)
            .expect("память читается")
            .into_iter()
            .map(|found| (found.translation, found.likeness))
            .collect()
    };
    assert_eq!(similar("Ice sword", None), [("Ёмкий меч".to_owned(), 50)]);
    assert_eq!(similar("potion", None), [("Микстура".to_owned(), 100)]);
    assert!(similar("Potion", Some("Микстура")).is_empty());
    assert!(similar("Door", None).is_empty());
    assert_eq!(world.recall(&source("8", "Ice sword")), None);
}

#[test]
fn own_term_of_the_game_beats_the_common_one() {
    let world = World::new();
    let term = |source: &str, translation: Option<&str>| Term {
        source: source.to_owned(),
        translation: translation.map(str::to_owned),
    };
    let database = &world.database;
    let save = |game, term: &Term| {
        database
            .save_term(game, None, term, None)
            .expect("слово сохраняется");
    };
    save(None, &term("Potion", Some("Зелье")));
    save(None, &term("HP", None));
    save(None, &term("hp", Some("ОЗ")));
    save(Some(world.game), &term("potion", Some("Настой")));
    let rules = database.rules(world.game).expect("словарь читается");
    assert_eq!(
        rules.terms,
        [term("hp", Some("ОЗ")), term("potion", Some("Настой"))]
    );

    let rows = database.glossary(world.game).expect("словарь читается");
    assert_eq!(rows.len(), 3);
    let own = rows.iter().find(|row| !row.common).expect("слово есть");
    assert_eq!(
        database.delete_term(&own.id).expect("слово удаляется"),
        Some(term("potion", Some("Настой")))
    );
    assert_eq!(
        database.rules(world.game).expect("словарь читается").terms[1],
        term("Potion", Some("Зелье"))
    );
}

#[test]
fn found_words_only_hint_until_the_user_saves_them() {
    let world = World::new();
    let database = &world.database;
    let term = |source: &str, translation: &str| Term {
        source: source.to_owned(),
        translation: Some(translation.to_owned()),
    };
    let rules = || database.rules(world.game).expect("словарь читается");
    let find = |terms: &[Term]| {
        database
            .save_found_terms(world.game, terms)
            .expect("слова сохраняются");
    };
    find(&[term("Vault", "Свод"), term("Angel", "Ангел")]);
    assert!(rules().terms.is_empty());
    assert_eq!(rules().found.len(), 2);

    database
        .save_term(Some(world.game), None, &term("vault", "Хранилище"), None)
        .expect("слово сохраняется");
    assert_eq!(rules().terms, [term("vault", "Хранилище")]);
    assert_eq!(rules().found, [term("Angel", "Ангел")]);

    find(&[term("Vault", "Склеп"), term("Hyperion", "Гиперион")]);
    assert_eq!(rules().terms, [term("vault", "Хранилище")]);
    assert_eq!(rules().found, [term("Hyperion", "Гиперион")]);

    let received = [term("Hyperion", "Гипер"), term("vault", "Подвал")];
    let added = database
        .add_terms(world.game, &received)
        .expect("слова добавляются");
    assert_eq!(added, 1, "слово пользователя осталось прежним");
    assert_eq!(
        rules().terms,
        [term("Hyperion", "Гипер"), term("vault", "Хранилище")]
    );
    assert!(rules().found.is_empty());
}

#[test]
fn character_of_the_user_is_kept_when_the_game_is_read_again() {
    let world = World::new();
    let rin = |gender, by_user| Character {
        name: "Rin".to_owned(),
        translation: Some("Рин".to_owned()),
        gender,
        by_user,
    };
    let database = &world.database;
    database
        .save_character(world.game, Some("Rinn"), &rin(Some(Gender::Man), true))
        .expect("персонаж сохраняется");
    database
        .save_characters(world.game, &[rin(Some(Gender::Woman), false)])
        .expect("персонажи сохраняются");
    let known = || {
        database
            .cast(world.game)
            .expect("персонажи читаются")
            .characters
    };
    assert_eq!(known(), [rin(Some(Gender::Man), true)]);
    database
        .delete_character(world.game, "Rin")
        .expect("персонаж удаляется");
    assert!(known().is_empty());
}
