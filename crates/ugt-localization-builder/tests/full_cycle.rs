//! Полный путь на маленькой игре RPG Maker: настоящие база, сканер, адаптер и
//! копии файлов, ненастоящая только модель.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ugt_core::{
    CancelToken, Engine, GameId, GameRepository, JobState, LocalizationStore, Origin, ReviewStatus,
    StoredTranslation, TextAdapter,
};
use ugt_database::{Database, Filter};
use ugt_game_scanner::Scanner;
use ugt_localization_builder::{BuildError, Localizer, Lost, Progress, Request, Summary};
use ugt_plugin_bridge::{Package, PackageSource, PluginError};
use ugt_rpgmaker_adapter::RpgMakerAdapter;
use ugt_translation::{LineProvider, LineRequest, TranslationError, TranslationProvider};

const EVENTS: &str = "www/data/CommonEvents.json";
const ITEMS: &str = "www/data/Items.json";

/// Пишет «Перевод: » перед каждой фразой и считает обращения.
#[derive(Default)]
struct Fake {
    phrases: AtomicUsize,
    lose_variables: bool,
    /// Сколько раз модель ещё закроется посреди работы.
    crashes: AtomicUsize,
    is_closed: AtomicBool,
}

impl TranslationProvider for Fake {
    fn version(&self) -> &str {
        "проверка 1"
    }

    fn is_working(&self) -> bool {
        !self.is_closed.load(Ordering::Relaxed)
    }

    fn portion(&self) -> usize {
        1
    }

    fn translate(&self, phrases: &[String]) -> Result<Vec<String>, TranslationError> {
        let crashes = &self.crashes;
        let next = |left: usize| left.checked_sub(1);
        let done = self.phrases.load(Ordering::Relaxed);
        let is_later = done > 0;
        if is_later
            && crashes
                .try_update(Ordering::Relaxed, Ordering::Relaxed, next)
                .is_ok()
        {
            self.is_closed.store(true, Ordering::Relaxed);
            return Err(TranslationError::Provider("закрылась".into()));
        }
        self.phrases.fetch_add(phrases.len(), Ordering::Relaxed);
        Ok(phrases
            .iter()
            .map(|text| {
                let labels: String = text.chars().filter(|c| "[]1".contains(*c)).collect();
                let labels = if self.lose_variables { "" } else { &labels };
                format!("Перевод {labels}{}", "я".repeat(text.len() % 7 + 1))
            })
            .collect())
    }
}

/// Понимает строки целиком, поэтому годится и для японского.
struct Clever;

impl TranslationProvider for Clever {
    fn version(&self) -> &str {
        "проверка 2"
    }

    fn translate(&self, phrases: &[String]) -> Result<Vec<String>, TranslationError> {
        Ok(vec!["Перевод".to_owned(); phrases.len()])
    }

    fn lines(&self) -> Option<&dyn LineProvider> {
        Some(self)
    }
}

impl LineProvider for Clever {
    fn parallel(&self) -> usize {
        1
    }

    fn translate_lines(
        &self,
        request: &LineRequest,
        _: &AtomicBool,
    ) -> Result<Vec<String>, TranslationError> {
        Ok(vec!["Перевод".to_owned(); request.lines.len()])
    }
}

/// Переводу файлов моды не нужны.
struct NoInternet;

impl PackageSource for NoInternet {
    fn fetch(
        &self,
        package: &Package,
        _: &CancelToken,
        _: &mut dyn FnMut(u64),
    ) -> Result<Vec<u8>, PluginError> {
        panic!("попытка скачать {}", package.name)
    }

    fn unity_libraries(&self, version: &str) -> Option<Vec<u8>> {
        panic!("попытка скачать библиотеки Unity {version}")
    }
}

struct World {
    dir: tempfile::TempDir,
    database: Database,
    scanner: Scanner,
    adapters: Vec<(Engine, Arc<dyn TextAdapter>)>,
    backups: PathBuf,
    game: GameId,
}

impl World {
    fn new() -> Self {
        Self::with_events(
            r#"[null,{"id":1,"list":[{"code":101,"indent":0,"parameters":["",0,0,2]},{"code":401,"indent":0,"parameters":["Hello, \\N[1]! Welcome."]},{"code":0,"indent":0,"parameters":[]}]}]"#,
            r#"[null,{"id":1,"name":"Potion","description":"Heals you."}]"#,
        )
    }

    fn with_events(events: &str, items: &str) -> Self {
        let dir = tempfile::tempdir().expect("временная папка");
        let root = dir.path().join("Моя игра");
        write(&root, "Game.exe", "");
        write(
            &root,
            "www/js/rpg_core.js",
            "Utils.RPGMAKER_VERSION = \"1.6.1\";",
        );
        write(&root, "www/js/plugins.js", "var $plugins =\n[\n];\n");
        write(&root, EVENTS, events);
        write(&root, ITEMS, items);

        let database = Database::open_in_memory().expect("база создаётся");
        let scanner = Scanner::new(vec![Box::new(RpgMakerAdapter)]);
        let report = scanner.scan(&root).expect("игра проверяется");
        let game = database.add_game(&report).expect("игра добавляется").id;
        Self {
            backups: dir.path().join("backups"),
            adapters: vec![(Engine::RpgMakerMv, Arc::new(RpgMakerAdapter))],
            dir,
            database,
            scanner,
            game,
        }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("Моя игра")
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).expect("файл читается")
    }

    fn localizer(&self) -> Localizer<'_> {
        Localizer {
            store: &self.database,
            scanner: &self.scanner,
            text_adapters: &self.adapters,
            backups: &self.backups,
            packages: &NoInternet,
        }
    }

    fn request(&self) -> Request {
        Request {
            game: self.game,
            mod_accepted: false,
            best_model: None,
            known_only: false,
        }
    }

    fn localize(&self, model: &Arc<Fake>) -> Result<Summary, BuildError> {
        self.localize_watched(model, &CancelToken::default(), &mut |_| {})
    }

    fn localize_watched(
        &self,
        model: &Arc<Fake>,
        cancel: &CancelToken,
        report: &mut dyn FnMut(Progress),
    ) -> Result<Summary, BuildError> {
        let load = || Ok(Arc::clone(model) as Arc<dyn TranslationProvider>);
        self.localizer()
            .localize(self.request(), &load, cancel, report)
    }

    fn is_translated(&self) -> bool {
        let games = self.database.list_games().expect("список читается");
        games[0].translated_at.is_some()
    }
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("у файла есть папка")).expect("папка создаётся");
    fs::write(path, text).expect("файл пишется");
}

#[test]
fn game_is_translated_and_returned_to_original() {
    let world = World::new();
    let (events, items) = (world.read(EVENTS), world.read(ITEMS));
    let mut states = Vec::new();
    let summary = world
        .localize_watched(&Arc::default(), &CancelToken::default(), &mut |progress| {
            if states.last() != Some(&progress.state) {
                states.push(progress.state);
            }
        })
        .expect("игра переводится");

    assert_eq!((summary.total, summary.files), (3, 2));
    assert_eq!(states.first(), Some(&JobState::Scanning));
    assert_eq!(states.last(), Some(&JobState::Installing));
    assert!(world.read(EVENTS).contains("Перевод"));
    assert!(world.read(EVENTS).contains(r"\\N[1]"));
    assert!(world.read(ITEMS).contains("Перевод"));
    assert!(world.is_translated());

    let restored = world
        .localizer()
        .uninstall(world.game)
        .expect("оригинал возвращается");
    assert_eq!(restored.left_alone, [""; 0]);
    assert_eq!((world.read(EVENTS), world.read(ITEMS)), (events, items));
    assert!(!world.is_translated());
    assert!(matches!(
        world.localizer().uninstall(world.game),
        Err(BuildError::NotInstalled)
    ));
}

#[test]
fn copies_do_not_pile_up_after_the_original_is_back() {
    let world = World::new();
    let copies = || match fs::read_dir(&world.backups) {
        Ok(folder) => folder.count(),
        Err(_) => 0,
    };
    let model = Arc::new(Fake::default());
    world.localize(&model).expect("игра переводится");
    world.localize(&model).expect("игра переводится ещё раз");
    assert_eq!(copies(), 1, "нужна только копия того, что стоит сейчас");
    world
        .localizer()
        .uninstall(world.game)
        .expect("оригинал возвращается");
    assert_eq!(copies(), 0);
}

#[test]
fn closed_model_is_started_again_and_ready_lines_are_kept() {
    for (crashes, is_translated) in [(2, true), (4, false)] {
        let world = World::new();
        let model = Arc::new(Fake {
            crashes: AtomicUsize::new(crashes),
            ..Fake::default()
        });
        let loads = AtomicUsize::new(0);
        let load = || {
            loads.fetch_add(1, Ordering::Relaxed);
            model.is_closed.store(false, Ordering::Relaxed);
            Ok(Arc::clone(&model) as Arc<dyn TranslationProvider>)
        };
        let result = world.localizer().localize(
            world.request(),
            &load,
            &CancelToken::default(),
            &mut |_| {},
        );
        assert_eq!(result.is_ok(), is_translated, "{result:?}");
        assert_eq!(world.is_translated(), is_translated);
        assert_eq!(loads.load(Ordering::Relaxed), crashes.min(3) + 1);
        assert!(
            model.phrases.load(Ordering::Relaxed) <= 4,
            "готовое не повторяется"
        );
    }
}

#[test]
fn second_translation_uses_memory_and_original_text() {
    let world = World::new();
    let original = world.read(EVENTS);
    let model = Arc::new(Fake::default());
    world.localize(&model).expect("игра переводится");
    let first = world.read(EVENTS);
    let asked = model.phrases.load(Ordering::Relaxed);

    // Поверх уже установленного перевода.
    let summary = world.localize(&model).expect("игра переводится ещё раз");
    assert_eq!(summary.from_memory, summary.total);
    assert_eq!(model.phrases.load(Ordering::Relaxed), asked);
    assert_eq!(world.read(EVENTS), first);
    world
        .localizer()
        .uninstall(world.game)
        .expect("оригинал возвращается");
    assert_eq!(world.read(EVENTS), original);
}

#[test]
fn cancellation_leaves_the_game_untouched() {
    for stop_at in [
        JobState::Scanning,
        JobState::Translating,
        JobState::Validating,
    ] {
        let world = World::new();
        let original = world.read(EVENTS);
        let cancel = CancelToken::default();
        let result = world.localize_watched(&Arc::default(), &cancel, &mut |progress| {
            if progress.state == stop_at {
                cancel.cancel();
            }
        });
        assert!(matches!(result, Err(BuildError::Cancelled)), "{stop_at:?}");
        assert_eq!(world.read(EVENTS), original);
        assert!(!world.is_translated());
    }
}

#[test]
fn lost_variables_never_reach_the_game() {
    let world = World::new();
    let model = Arc::new(Fake {
        lose_variables: true,
        ..Fake::default()
    });
    world.localize(&model).expect("игра переводится");
    assert!(world.read(EVENTS).contains(r"\\N[1]"));
}

/// Одна реплика в событиях карты.
fn dialogue(lines: &[&str]) -> String {
    let lines: Vec<_> = lines
        .iter()
        .map(|line| {
            format!(
                r#"{{"code":101,"indent":0,"parameters":["",0,0,2]}},{{"code":401,"indent":0,"parameters":["{line}"]}}"#
            )
        })
        .collect();
    format!(
        r#"[null,{{"id":1,"list":[{},{{"code":0,"indent":0,"parameters":[]}}]}}]"#,
        lines.join(",")
    )
}

impl World {
    /// Правит перевод строки, как это делает редактор.
    fn edit(&self, source: &str, text: &str) {
        let rows = self
            .database
            .strings(self.game, &Filter::default(), 0, 50)
            .expect("строки читаются")
            .rows;
        let row = rows.iter().find(|row| row.source == source);
        let edited = StoredTranslation {
            text: text.to_owned(),
            issue: None,
            model: None,
            origin: Origin::User,
            status: ReviewStatus::Reviewed,
        };
        let changes = [(row.expect("строка есть").id.clone(), Some(edited))];
        self.database
            .change(self.game, "правка", &changes)
            .expect("правка сохраняется");
    }

    fn is_updated(&self) -> bool {
        let update = self.localizer().check_update(self.game);
        update.expect("игра проверяется").updated
    }
}

#[test]
fn after_a_patch_only_new_lines_are_translated_and_edits_stay() {
    let world = World::new();
    write(
        &world.root(),
        EVENTS,
        &dialogue(&["Good morning", "Come here", "Take this", "Farewell"]),
    );
    let model = Arc::new(Fake::default());
    assert!(!world.is_updated(), "перевода ещё нет");
    world.localize(&model).expect("игра переводится");
    world.edit("Come here", "Иди сюда");
    world.edit("Take this", "Держи");
    world.localize(&model).expect("правки ставятся");
    assert!(!world.is_updated());
    let asked = model.phrases.load(Ordering::Relaxed);
    let items = world.read(ITEMS);

    // Одну фразу вставили, одну изменили, одну убрали, остальные сдвинулись.
    let patched = dialogue(&["Good morning", "Who are you?", "Come here", "Take that"]);
    write(&world.root(), EVENTS, &patched);
    assert!(world.is_updated());
    let summary = world.localize(&model).expect("новая сборка переводится");

    let changes = summary.changes.expect("сборки сравнили");
    assert_eq!((changes.same, changes.edited), (4, 1), "{changes:?}");
    assert_eq!(changes.added + changes.changed, 2, "{changes:?}");
    assert_eq!(summary.from_memory, 4);
    assert_eq!(model.phrases.load(Ordering::Relaxed), asked + 2);
    assert!(world.read(EVENTS).contains("Иди сюда"), "правка сдвинулась");
    assert_eq!(world.read(ITEMS), items, "остальное осталось переведённым");
    let rows = world
        .database
        .strings(world.game, &Filter::default(), 0, 50)
        .expect("строки читаются")
        .rows;
    let note = rows.iter().find(|row| row.source == "Take that");
    let note = note
        .and_then(|row| row.issue.as_deref())
        .unwrap_or_default();
    assert!(note.contains("«Держи»"), "{note}");

    // Дальше сборка уже известна: сравнивать нечего и переводить тоже.
    assert!(!world.is_updated());
    let summary = world.localize(&model).expect("игра переводится ещё раз");
    assert_eq!(summary.changes, None);
    assert_eq!(model.phrases.load(Ordering::Relaxed), asked + 2);
    let restored = world
        .localizer()
        .uninstall(world.game)
        .expect("оригинал возвращается");
    assert_eq!(restored.left_alone, [""; 0]);
    assert_eq!(world.read(EVENTS), patched, "вернулась новая версия файла");
}

#[test]
fn deleted_files_are_not_an_update() {
    let world = World::new();
    let original = world.read(ITEMS);
    let model = Arc::new(Fake::default());
    world.localize(&model).expect("игра переводится");
    let lost = || {
        let update = world.localizer().check_update(world.game);
        let update = update.expect("игра проверяется");
        assert!(!update.updated, "{update:?}");
        update.lost
    };
    assert_eq!(lost(), None);
    let asked = model.phrases.load(Ordering::Relaxed);

    // Steam поставил игру заново: файлы на месте, а перевода в них нет.
    let installation = LocalizationStore::installation(&world.database, world.game);
    let backup = installation
        .expect("база читается")
        .expect("перевод стоит")
        .backup;
    for file in &backup.files {
        let path = world.root().join(&file.relative_path);
        if file.original_sha256.is_some() {
            fs::copy(
                backup.directory.join("files").join(&file.relative_path),
                path,
            )
            .expect("файл возвращён");
        } else {
            fs::remove_file(path).expect("файл удалён");
        }
    }
    assert_eq!(world.read(ITEMS), original);
    assert_eq!(lost(), Some(Lost::Translation));
    world.localize(&model).expect("перевод ставится снова");
    assert_eq!(lost(), None);
    assert_eq!(
        model.phrases.load(Ordering::Relaxed),
        asked,
        "всё из памяти"
    );

    // От удалённой игры остались exe и чужие файлы.
    for resource in &world
        .database
        .game_report(world.game)
        .expect("отчёт есть")
        .text_resources
    {
        fs::remove_file(world.root().join(&resource.relative_path)).expect("файл удалён");
    }
    assert_eq!(lost(), Some(Lost::Game));
    let error = world.localize(&model).expect_err("переводить нечего");
    assert!(error.to_string().contains("нет на диске"), "{error}");
    fs::remove_dir_all(world.root()).expect("папка удалена");
    let error = world
        .localizer()
        .uninstall(world.game)
        .expect_err("игры нет");
    assert!(matches!(error, BuildError::NothingToRestore), "{error}");
}

#[test]
fn cancelled_update_leaves_the_new_version_of_the_game() {
    let world = World::new();
    let items = world.read(ITEMS);
    world.localize(&Arc::default()).expect("игра переводится");
    let patched = dialogue(&["Brand new line"]);
    write(&world.root(), EVENTS, &patched);
    let cancel = CancelToken::default();
    let result = world.localize_watched(&Arc::default(), &cancel, &mut |progress| {
        if progress.state == JobState::Translating {
            cancel.cancel();
        }
    });
    assert!(matches!(result, Err(BuildError::Cancelled)));
    assert_eq!((world.read(EVENTS), world.read(ITEMS)), (patched, items));
    assert!(!world.is_translated());

    let summary = world.localize(&Arc::default()).expect("игра переводится");
    assert!(summary.changes.is_some(), "сравнение не потерялось");
}

#[test]
fn patch_is_noticed_in_files_the_translation_did_not_touch() {
    let world = World::new();
    world.localize(&Arc::default()).expect("игра переводится");
    let map = "www/data/Map001.json";
    write(
        &world.root(),
        map,
        r#"{"displayName":"Old mill","events":[]}"#,
    );
    assert!(world.is_updated());
    let summary = world.localize(&Arc::default()).expect("игра переводится");
    assert_eq!(summary.changes.map(|changes| changes.added), Some(1));
    assert!(world.read(map).contains("Перевод"));

    // Файл, который обновление убрало, не возвращается из старой копии.
    fs::remove_file(world.root().join(map)).expect("файл удаляется");
    write(&world.root(), EVENTS, &dialogue(&["Another line"]));
    assert!(world.is_updated());
    world.localize(&Arc::default()).expect("игра переводится");
    assert!(!world.root().join(map).exists());
}

/// Быстрая модель знает только английский, поэтому игра остаётся нетронутой, а
/// умная её переводит.
#[test]
fn japanese_game_needs_the_smart_model() {
    let world = World::with_events(
        r#"[null,{"id":1,"list":[{"code":101,"indent":0,"parameters":["",0,0,2]},{"code":401,"indent":0,"parameters":["\\n<王様>よく来た、勇者よ。"]},{"code":0,"indent":0,"parameters":[]}]}]"#,
        r#"[null,{"id":1,"name":"回復薬","description":"体力を回復する。"}]"#,
    );
    let original = world.read(EVENTS);
    let refused = world.localize(&Arc::default()).expect_err("модель не та");
    assert!(refused.to_string().contains("умная модель"), "{refused}");
    assert_eq!(world.read(EVENTS), original);

    let load = || Ok(Arc::new(Clever) as Arc<dyn TranslationProvider>);
    let summary = world
        .localizer()
        .localize(world.request(), &load, &CancelToken::default(), &mut |_| {})
        .expect("игра переводится");
    assert_eq!((summary.total, summary.with_issues), (3, 0));
    assert!(world.read(EVENTS).contains(r#"\\n<Перевод>Перевод"#));
    world
        .localizer()
        .uninstall(world.game)
        .expect("оригинал возвращается");
    assert_eq!(world.read(EVENTS), original);
}

/// Прежние версии не знали, кто говорит, и оставляли имя как было.
#[test]
fn names_appear_in_a_game_translated_before_and_edits_stay() {
    let hello = "\\n<Cook>Hello there!";
    let world = World::with_events(
        &dialogue(&["\\\\n<Cook>Hello there!", "\\\\n<Cook>Go away."]),
        "[null]",
    );
    let mut strings = world
        .localizer()
        .read_strings(world.game)
        .expect("строки читаются");
    for string in &mut strings {
        assert_eq!(string.context.take().as_deref(), Some("Cook"));
    }
    let (version, _) = world
        .database
        .current_version(world.game)
        .expect("сборка записана");
    let before: Vec<_> = strings
        .iter()
        .map(|string| {
            let draft = StoredTranslation {
                text: "\\n<Cook>Уходи.".to_owned(),
                issue: None,
                model: Some("прежняя".to_owned()),
                origin: Origin::Model,
                status: ReviewStatus::Draft,
            };
            (string, draft)
        })
        .collect();
    world
        .database
        .save_strings(&version, &strings)
        .and_then(|()| {
            world
                .database
                .save_translations(world.game, &version, &before)
        })
        .expect("прежний перевод сохраняется");
    world.edit(hello, "\\n<Повариха>Привет!");

    let load = || Ok(Arc::new(Clever) as Arc<dyn TranslationProvider>);
    let summary = world
        .localizer()
        .localize(world.request(), &load, &CancelToken::default(), &mut |_| {})
        .expect("перевод обновляется");
    assert_eq!((summary.total, summary.from_memory), (2, 1));
    let events = world.read(EVENTS);
    for line in [r"\\n<Повариха>Привет!", r"\\n<Повариха>Перевод"] {
        assert!(events.contains(line), "{line}: {events}");
    }
}

#[test]
fn missing_model_is_reported_and_game_is_untouched() {
    let world = World::new();
    let original = world.read(EVENTS);
    let result = world.localizer().localize(
        world.request(),
        &|| Err("модели нет".to_owned()),
        &CancelToken::default(),
        &mut |_| {},
    );
    assert_eq!(result.expect_err("перевода нет").to_string(), "модели нет");
    assert_eq!(world.read(EVENTS), original);
}

/// Игра читает эти файлы сама, поэтому они обязаны быть правильным JSON.
#[test]
fn built_files_are_valid_json() {
    let world = World::new();
    world.localize(&Arc::default()).expect("игра переводится");
    for path in [EVENTS, ITEMS] {
        serde_json::from_str::<serde_json::Value>(&world.read(path)).expect("JSON читается");
    }
}

#[test]
fn edits_reach_the_game_without_the_model() {
    let world = World::new();
    let original = (world.read(EVENTS), world.read(ITEMS));
    world.localize(&Arc::default()).expect("игра переводится");
    let rows = world
        .database
        .strings(world.game, &Filter::default(), 0, 10)
        .expect("строки читаются")
        .rows;
    let id = |source: &str| {
        let row = rows.iter().find(|row| row.source == source);
        row.expect("строка есть").id.clone()
    };
    let edited = StoredTranslation {
        text: "Зелье".to_owned(),
        issue: None,
        model: None,
        origin: Origin::User,
        status: ReviewStatus::Reviewed,
    };
    // Вторую строку оставляем без перевода: в игре она останется английской.
    let changes = [(id("Potion"), Some(edited)), (id("Heals you."), None)];
    world
        .database
        .change(world.game, "правка", &changes)
        .expect("правка сохраняется");

    let apply = Request {
        known_only: true,
        ..world.request()
    };
    let summary = world
        .localizer()
        .localize(
            apply,
            &|| panic!("для правок модель не нужна"),
            &CancelToken::default(),
            &mut |_| {},
        )
        .expect("правки ставятся");
    assert!(world.read(ITEMS).contains("Зелье"));
    assert!(world.read(EVENTS).contains("Перевод"));
    assert_eq!(summary.total - summary.from_memory, summary.left);

    world
        .localizer()
        .uninstall(world.game)
        .expect("оригинал возвращается");
    assert_eq!((world.read(EVENTS), world.read(ITEMS)), original);
}

#[test]
fn translation_of_another_player_is_installed_without_a_model() {
    let author = World::new();
    author.localize(&Arc::default()).expect("игра переводится");
    let details = ugt_sharing::Details {
        title: "Моя игра".to_owned(),
        ..ugt_sharing::Details::default()
    };
    let bytes = ugt_sharing::export(&author.database, author.game, &details, None)
        .and_then(|package| package.to_bytes())
        .expect("файл собирается");

    let friend = World::new();
    let original = (friend.read(EVENTS), friend.read(ITEMS));
    let import = |friend: &World| {
        let strings = friend
            .localizer()
            .read_strings(friend.game)
            .expect("текст читается");
        assert_eq!(strings.len(), 3);
        ugt_sharing::import(&friend.database, friend.game, &bytes, &strings, None, None)
            .expect("перевод подходит")
    };
    import(&friend);
    let summary = friend
        .localizer()
        .localize(
            friend.request(),
            &|| panic!("модель здесь не нужна"),
            &CancelToken::default(),
            &mut |_| {},
        )
        .expect("перевод ставится");
    assert_eq!(
        (summary.total, summary.from_shared, summary.left),
        (3, 3, 0)
    );
    assert_eq!(friend.read(EVENTS), author.read(EVENTS));
    assert_eq!(friend.read(ITEMS), author.read(ITEMS));

    // Английский текст читается из копий, даже когда перевод уже стоит.
    import(&friend);
    friend
        .localizer()
        .uninstall(friend.game)
        .expect("оригинал возвращается");
    assert_eq!((friend.read(EVENTS), friend.read(ITEMS)), original);
}
