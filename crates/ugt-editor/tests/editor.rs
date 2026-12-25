use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use ugt_core::{
    CancelToken, Character, Engine, GameId, GameRepository, Gender, LengthLimits,
    LocalizationStore, Origin, ReviewStatus, ScanReport, SourceString, StoredTranslation, StringId,
    Support, TextFormat, TextResource,
};
use ugt_database::{Database, Filter, StringRow, TermRow};
use ugt_editor::{Editor, EditorError, export_memory, import_memory};
use ugt_translation::{LineProvider, LineRequest, TranslationError, TranslationProvider};

const FILE: &str = "data/Items.json";

struct World {
    database: Database,
    game: GameId,
}

impl World {
    /// Строки игры и их машинный перевод.
    fn new(lines: &[(&str, &str)]) -> Self {
        let database = Database::open_in_memory().expect("база создаётся");
        let report = ScanReport {
            title: "Игра".to_owned(),
            install_path: PathBuf::from("C:\\Игра"),
            exe_path: PathBuf::from("C:\\Игра\\game.exe"),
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
            fingerprint: "1".to_owned(),
            support: Support::Files,
        };
        let game = database.add_game(&report).expect("игра добавляется").id;
        let (version, _) = database.current_version(game).expect("сборка есть");
        let strings: Vec<_> = lines
            .iter()
            .enumerate()
            .map(|(index, (source, _))| SourceString {
                id: StringId {
                    resource: FILE.to_owned(),
                    key: format!("{}/name", index + 1),
                },
                text: (*source).to_owned(),
                context: None,
            })
            .collect();
        database
            .save_strings(&version, &strings)
            .expect("строки сохраняются");
        let translations: Vec<_> = strings
            .iter()
            .zip(lines)
            .map(|(string, (_, text))| {
                let stored = StoredTranslation {
                    text: (*text).to_owned(),
                    issue: None,
                    model: Some("модель".to_owned()),
                    origin: Origin::Model,
                    status: ReviewStatus::Draft,
                };
                (string, stored)
            })
            .collect();
        database
            .save_translations(game, &version, &translations)
            .expect("переводы сохраняются");
        Self { database, game }
    }

    fn editor(&self) -> Editor<'_> {
        Editor {
            database: &self.database,
            game: self.game,
            adapter: Some(&ugt_rpgmaker_adapter::RpgMakerAdapter),
        }
    }

    fn rows(&self) -> Vec<StringRow> {
        self.database
            .strings(self.game, &Filter::default(), 0, 100)
            .expect("строки читаются")
            .rows
    }

    fn texts(&self) -> Vec<String> {
        self.rows()
            .into_iter()
            .map(|row| row.translation.unwrap_or_default())
            .collect()
    }
}

fn term(source: &str, translation: Option<&str>) -> TermRow {
    TermRow {
        id: String::new(),
        source: source.to_owned(),
        translation: translation.map(str::to_owned),
        note: None,
        common: false,
        found: false,
    }
}

/// Отвечает словом «Новое» и запоминает вопросы.
#[derive(Default)]
struct Model {
    requests: Mutex<Vec<LineRequest>>,
}

impl TranslationProvider for Model {
    fn version(&self) -> &str {
        "модель 2"
    }

    fn translate(&self, _: &[String]) -> Result<Vec<String>, TranslationError> {
        unreachable!("переводятся строки целиком")
    }

    fn lines(&self) -> Option<&dyn LineProvider> {
        Some(self)
    }
}

impl LineProvider for Model {
    fn translate_lines(
        &self,
        request: &LineRequest,
        _: &AtomicBool,
    ) -> Result<Vec<String>, TranslationError> {
        self.requests
            .lock()
            .expect("никто не паниковал")
            .push(request.clone());
        Ok(vec!["Новое".to_owned(); request.lines.len()])
    }
}

#[test]
fn edit_must_keep_variables_and_may_fix_the_same_lines() {
    let world = World::new(&[
        ("Hi, %1", "Хай, %1"),
        ("Hi, %1", "Хай, %1"),
        ("Hi, %1", "Хай, %1"),
        ("Bye", "Пока"),
    ]);
    let ids: Vec<_> = world.rows().into_iter().map(|row| row.id).collect();
    let editor = world.editor();
    let error = editor
        .save(&ids[0], "Привет", false)
        .expect_err("переменная потеряна");
    assert_eq!(error.to_string(), "не сохранено: в переводе не хватает %1");

    assert_eq!(editor.save(&ids[2], "Здорово, %1", false).expect("ок"), 1);
    assert_eq!(editor.save(&ids[0], "Привет, %1", true).expect("ок"), 2);
    assert_eq!(
        world.texts(),
        ["Привет, %1", "Привет, %1", "Здорово, %1", "Пока"],
        "проверенная строка осталась своей"
    );
    world.database.undo(world.game).expect("отмена работает");
    assert_eq!(world.texts()[0], "Хай, %1");

    // Сохранить без изменений значит одобрить перевод модели.
    editor.save(&ids[3], "Пока", false).expect("ок");
    let row = &world.rows()[3];
    assert_eq!(row.origin, Some(Origin::Model));
    assert!(row.is_reviewed());
}

#[test]
fn review_can_be_set_and_removed_for_many_lines() {
    let world = World::new(&[("Hi", "Привет"), ("Hi, %1", "Привет"), ("Bye", "Пока")]);
    let ids: Vec<_> = world.rows().into_iter().map(|row| row.id).collect();
    let editor = world.editor();
    assert_eq!(
        editor.review(&ids, true).expect("ок"),
        2,
        "строка без переменной проверенной не стала"
    );
    assert_eq!(editor.review(&ids[..1], false).expect("ок"), 1);
    let reviewed: Vec<_> = world.rows().iter().map(StringRow::is_reviewed).collect();
    assert_eq!(reviewed, [false, false, true]);
}

#[test]
fn new_term_shows_lines_that_contradict_it() {
    let world = World::new(&[
        ("Drink a potion", "Выпейте отвар"),
        ("Two potions", "Два зелья"),
        ("Potion shop", "Лавка отваров"),
        ("Door", "Дверь"),
    ]);
    let ids: Vec<_> = world.rows().into_iter().map(|row| row.id).collect();
    let editor = world.editor();
    editor.review(&ids[2..3], true).expect("ок");

    let affected = editor
        .save_term(&term(" Potion ", Some("Зелье")))
        .expect("слово сохраняется");
    assert_eq!(affected.drafts, ids[..1]);
    assert_eq!(affected.reviewed, 1);
    let issue = world.rows()[0].issue.clone().expect("замечание есть");
    assert!(issue.contains("словар"), "{issue}");
    assert_eq!(world.rows()[2].issue, None, "проверенное не помечается");

    let known = world.database.glossary(world.game).expect("словарь есть");
    editor.delete_term(&known[0].id).expect("слово удаляется");
    assert_eq!(world.rows()[0].issue, None);

    for wrong in [term(" ", Some("Зелье")), term("Potion", Some(" "))] {
        assert!(matches!(
            editor.save_term(&wrong),
            Err(EditorError::Wrong(_))
        ));
    }
}

#[test]
fn corrected_character_shows_lines_about_them() {
    let world = World::new(&[("Rin left", "Рин ушёл"), ("Fox left", "Лис ушёл")]);
    let editor = world.editor();
    let affected = editor
        .save_character(
            None,
            &Character {
                name: "Rin".to_owned(),
                translation: Some("Рин".to_owned()),
                gender: Some(Gender::Woman),
                by_user: false,
            },
        )
        .expect("персонаж сохраняется");
    assert_eq!(affected.drafts, [world.rows()[0].id.clone()]);
    editor.delete_character("Rin").expect("персонаж удаляется");
    assert_eq!(world.rows()[0].issue, None);
}

#[test]
fn length_limits_mark_lines_again() {
    let world = World::new(&[("Load", "Загрузить сохранение")]);
    let editor = world.editor();
    editor.recheck().expect("проверка идёт");
    assert!(world.rows()[0].issue.is_some());
    let limits = |percent| LengthLimits {
        short_percent: percent,
        ..LengthLimits::default()
    };
    editor
        .save_length_limits(&limits(500))
        .expect("настройка сохраняется");
    assert_eq!(world.rows()[0].issue, None);
    assert!(editor.save_length_limits(&limits(5)).is_err());
}

#[test]
fn only_chosen_unreviewed_lines_are_translated_again() {
    let world = World::new(&[
        ("One bird", "Одна птица"),
        ("Two birds", "Две птицы"),
        ("Three birds", "Три птицы"),
    ]);
    let ids: Vec<_> = world.rows().into_iter().map(|row| row.id).collect();
    let editor = world.editor();
    editor.review(&ids[..1], true).expect("ок");
    let model = Arc::new(Model::default());
    let load = || Ok(Arc::clone(&model) as Arc<dyn TranslationProvider>);
    let mut seen = Vec::new();
    let result = editor
        .retranslate(
            &ids[..2],
            &load,
            &CancelToken::default(),
            &mut |done, total| seen.push((done, total)),
        )
        .expect("перевод готов");
    assert_eq!((result.total, result.changed, result.reviewed), (1, 1, 1));
    assert_eq!(seen.last(), Some(&(1, 1)));
    assert_eq!(world.texts(), ["Одна птица", "Новое", "Три птицы"]);
    let request = model.requests.lock().expect("никто не паниковал")[0].clone();
    assert_eq!(request.lines, ["Two birds"]);
    assert_eq!(request.rejected, [Some("Две птицы".to_owned())]);
    assert_eq!(request.before[0].translation.as_deref(), Some("Одна птица"));

    world.database.undo(world.game).expect("отмена работает");
    assert_eq!(world.texts()[1], "Две птицы");

    let cancel = CancelToken::default();
    cancel.cancel();
    assert!(matches!(
        editor.retranslate(&ids, &load, &cancel, &mut |_, _| {}),
        Err(EditorError::Cancelled)
    ));
    assert_eq!(world.texts()[1], "Две птицы", "отмена ничего не меняет");
}

#[test]
fn damaged_memory_file_is_refused_and_bad_entries_are_skipped() {
    let dir = tempfile::tempdir().expect("временная папка");
    let path = dir.path().join("память.json");
    let world = World::new(&[("Hi", "Привет"), ("Bye", "Пока")]);
    let ids: Vec<_> = world.rows().into_iter().map(|row| row.id).collect();
    world.editor().review(&ids[..1], true).expect("ок");
    assert_eq!(
        export_memory(&world.database, &path, true).expect("файл пишется"),
        1
    );
    assert_eq!(
        export_memory(&world.database, &path, false).expect("файл пишется"),
        2
    );
    let friend = Database::open_in_memory().expect("база создаётся");
    let imported = import_memory(&friend, &path).expect("файл читается");
    assert_eq!((imported.added, imported.damaged), (2, 0));

    let write = |text: &str| fs::write(&path, text).expect("файл пишется");
    write(
        r#"{"format":"ugt-memory","version":1,"entries":[
            {"source":"Hi, %1","translation":"Привет","reviewed":true},
            {"source":" ","translation":"Пусто","reviewed":true},
            {"source":"Door","translation":"Дверь","reviewed":true}]}"#,
    );
    let imported = import_memory(&friend, &path).expect("файл читается");
    assert_eq!((imported.added, imported.damaged), (1, 2));
    for bad in [
        "мусор",
        r#"{"format":"другое","version":1,"entries":[]}"#,
        r#"{"format":"ugt-memory","version":9,"entries":[]}"#,
    ] {
        write(bad);
        assert!(
            matches!(import_memory(&friend, &path), Err(EditorError::BadFile(_))),
            "{bad}"
        );
    }
}
