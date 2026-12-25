//! Путь перевода от одного игрока к другому и защита от чужих файлов.

use std::io::{Cursor, Write};
use std::path::PathBuf;

use ugt_core::{
    Character, Engine, GameId, GameRepository, Gender, LocalizationStore, Origin, Recalled,
    ReviewStatus, ScanReport, SourceString, StoredTranslation, StringId, Support, Term, TextFormat,
    TextResource,
};
use ugt_database::{Database, SharedString, source_hash};
use ugt_sharing::{Details, Manifest, Package, SharingError, checksum, export, import, shared};
use ugt_translation::Checker;

const FILE: &str = "data/Items.json";

fn string(key: &str, text: &str) -> SourceString {
    SourceString {
        id: StringId {
            resource: FILE.to_owned(),
            key: key.to_owned(),
        },
        text: text.to_owned(),
        context: None,
    }
}

fn stored(text: &str) -> StoredTranslation {
    StoredTranslation {
        text: text.to_owned(),
        issue: None,
        model: Some("модель".to_owned()),
        origin: Origin::Model,
        status: ReviewStatus::Draft,
    }
}

/// Компьютер игрока, на котором есть игра.
struct Player {
    database: Database,
    game: GameId,
    strings: Vec<SourceString>,
}

impl Player {
    fn new(fingerprint: &str, strings: Vec<SourceString>) -> Self {
        let database = Database::open_in_memory().expect("база создаётся");
        let report = ScanReport {
            title: "Quest".to_owned(),
            install_path: PathBuf::from("C:\\Users\\Тайное имя\\Quest"),
            exe_path: PathBuf::from("C:\\Users\\Тайное имя\\Quest\\game.exe"),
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
            text_lines: Some(strings.len()),
            fingerprint: fingerprint.to_owned(),
            support: Support::Files,
        };
        let game = database.add_game(&report).expect("игра добавляется").id;
        Self {
            database,
            game,
            strings,
        }
    }

    fn author() -> Self {
        let author = Self::new(
            "1",
            vec![
                string("1/name", "Secret sword"),
                string("2/name", "Hello, %1!"),
                string("3/name", "Shield"),
            ],
        );
        author.translate(&["Тайный меч", "Привет, %1!", "Щит"]);
        author
    }

    fn translate(&self, texts: &[&str]) {
        let (version, _) = self
            .database
            .current_version(self.game)
            .expect("сборка есть");
        self.database
            .save_strings(&version, &self.strings)
            .expect("строки сохраняются");
        let ready: Vec<_> = self
            .strings
            .iter()
            .zip(texts.iter().map(|text| stored(text)))
            .collect();
        self.database
            .save_translations(self.game, &version, &ready)
            .expect("переводы сохраняются");
    }

    fn export(&self) -> Vec<u8> {
        let details = Details {
            title: " Quest \u{202E} ".to_owned(),
            author: Some("  Лис  ".to_owned()),
            note: Some("Всё проверено".to_owned()),
        };
        export(&self.database, self.game, &details, Some(480))
            .and_then(|package| package.to_bytes())
            .expect("файл собирается")
    }

    fn import(&self, bytes: &[u8]) -> Result<ugt_sharing::Received, SharingError> {
        import(&self.database, self.game, bytes, &self.strings, None, None)
    }

    /// Готовые переводы строк в том порядке, в котором их берёт русификация.
    fn known(&self) -> Vec<Option<(String, Origin)>> {
        let (cast, rules) = (
            self.database.cast(self.game).expect("персонажи читаются"),
            self.database.rules(self.game).expect("словарь читается"),
        );
        Checker {
            cast: &cast,
            rules: &rules,
        }
        .recall(&self.database, self.game, &self.strings, &|_| None, None)
        .expect("память читается")
        .into_iter()
        .map(|found| found.map(|found| (found.text, found.origin)))
        .collect()
    }
}

fn text(text: &str, origin: Origin) -> Option<(String, Origin)> {
    Some((text.to_owned(), origin))
}

/// Файл с такими строками: ключ, английский текст и перевод.
fn package(lines: &[(&str, &str, &str)]) -> Package {
    Package {
        manifest: Manifest::new("Quest".to_owned(), Engine::RpgMakerMv, "1".to_owned()),
        strings: lines
            .iter()
            .map(|(key, source, translation)| SharedString {
                id: string(key, source).id,
                hash: source_hash(source),
                translation: (*translation).to_owned(),
                is_reviewed: false,
            })
            .collect(),
        terms: vec![],
        characters: vec![],
        damaged: 0,
    }
}

fn bytes(lines: &[(&str, &str, &str)]) -> Vec<u8> {
    package(lines).to_bytes().expect("файл собирается")
}

#[test]
fn friend_gets_the_whole_translation_without_any_model() {
    let author = Player::author();
    let term = Term {
        source: "Shield".to_owned(),
        translation: Some("Щит".to_owned()),
    };
    author
        .database
        .save_term(Some(author.game), None, &term, Some("личная заметка"))
        .expect("слово сохраняется");
    author
        .database
        .save_term(
            None,
            None,
            &Term {
                source: "Common".to_owned(),
                ..term
            },
            None,
        )
        .expect("слово сохраняется");
    author
        .database
        .save_hero(author.game, Some(Gender::Woman))
        .expect("герой сохраняется");
    let bytes = author.export();
    assert_eq!(bytes, author.export(), "одинаковое собирается одинаково");

    let friend = Player::new("1", author.strings.clone());
    let received = friend.import(&bytes).expect("файл подходит");
    assert_eq!(
        (received.lines, received.damaged, received.terms),
        (3, 0, 1)
    );
    assert_eq!(received.author.as_deref(), Some("Лис"));
    assert_eq!(received.title, "Quest");
    assert_eq!(
        friend.known(),
        [
            text("Тайный меч", Origin::Import),
            text("Привет, %1!", Origin::Import),
            text("Щит", Origin::Import)
        ]
    );
    assert_eq!(
        friend.database.hero(friend.game).expect("герой читается"),
        Some(Gender::Woman)
    );
    let shared = shared(&friend.database, friend.game)
        .expect("описание читается")
        .expect("перевод загружен");
    assert_eq!((shared.matched, shared.total), (Some(3), Some(3)));
    assert!(shared.same_version);
    assert_eq!(shared.sha256, checksum(&bytes));
}

#[test]
fn file_has_neither_game_text_nor_traces_of_the_author() {
    let author = Player::author();
    let bytes = author.export();
    let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).expect("архив читается");
    let mut all = String::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("запись есть");
        std::io::Read::read_to_string(&mut entry, &mut all).expect("запись читается");
    }
    assert!(all.contains("Тайный меч"));
    for secret in ["Secret sword", "Hello", "Тайное имя", "Users", "game.exe"] {
        assert!(!all.contains(secret), "в файле есть «{secret}»");
    }
}

#[test]
fn own_edits_are_kept_and_drafts_are_replaced() {
    let author = Player::author();
    let friend = Player::new("1", author.strings.clone());
    friend.translate(&["Секрет", "Здравствуй, %1!", "Экран"]);
    let edited = &friend.strings[2].id.key;
    let rows = friend
        .database
        .strings(friend.game, &ugt_database::Filter::default(), 0, 10)
        .expect("строки читаются")
        .rows;
    let row = rows
        .iter()
        .find(|row| row.key == *edited)
        .expect("строка есть");
    let own = StoredTranslation {
        text: "Мой щит".to_owned(),
        issue: None,
        model: None,
        origin: Origin::User,
        status: ReviewStatus::Reviewed,
    };
    friend
        .database
        .change(friend.game, "правка", &[(row.id.clone(), Some(own))])
        .expect("правка сохраняется");

    friend.import(&author.export()).expect("файл подходит");
    assert_eq!(
        friend.known(),
        [
            text("Тайный меч", Origin::Import),
            text("Привет, %1!", Origin::Import),
            text("Мой щит", Origin::User)
        ]
    );

    friend
        .database
        .forget_shared_package(friend.game)
        .expect("перевод убирается");
    assert_eq!(
        friend.known(),
        [
            text("Секрет", Origin::Model),
            text("Здравствуй, %1!", Origin::Model),
            text("Мой щит", Origin::User)
        ]
    );
}

#[test]
fn string_translated_again_does_not_return_to_the_foreign_version() {
    let author = Player::author();
    let friend = Player::new("1", author.strings.clone());
    friend.translate(&["Секрет", "Здравствуй, %1!", "Экран"]);
    friend.import(&author.export()).expect("файл подходит");
    let row = friend
        .database
        .strings(friend.game, &ugt_database::Filter::default(), 0, 1)
        .expect("строки читаются")
        .rows
        .remove(0);
    friend
        .database
        .change(
            friend.game,
            "повторный перевод",
            &[(row.id, Some(stored("Скрытый клинок")))],
        )
        .expect("перевод сохраняется");
    assert_eq!(friend.known()[0], text("Скрытый клинок", Origin::Model));
    assert_eq!(friend.known()[2], text("Щит", Origin::Import));
}

#[test]
fn after_game_update_moved_lines_are_found_by_text() {
    let author = Player::author();
    let friend = Player::new(
        "2",
        vec![
            string("1/name", "New sword"),
            string("2/name", "Secret sword"),
            string("9/name", "Shield"),
        ],
    );
    friend.import(&author.export()).expect("файл подходит");
    assert_eq!(
        friend.known(),
        [
            None,
            text("Тайный меч", Origin::Import),
            text("Щит", Origin::Import)
        ]
    );
    let shared = shared(&friend.database, friend.game)
        .expect("описание читается")
        .expect("перевод загружен");
    assert_eq!((shared.matched, shared.total), (Some(2), Some(3)));
    assert!(!shared.same_version);
}

#[test]
fn line_that_breaks_the_game_is_refused_and_own_draft_returns() {
    let friend = Player::new(
        "1",
        vec![
            string("1/name", "Hello, %1!"),
            string("2/name", "Sword"),
            string("3/name", "Plain text"),
        ],
    );
    friend.translate(&["Привет, %1!", "Меч", "Простой текст"]);
    let bytes = bytes(&[
        ("1/name", "Hello, %1!", "Привет!"),
        ("2/name", "Sword", "Клинок"),
        ("3/name", "Plain text", "Текст \\V[5] и [config.secret]"),
    ]);
    friend.import(&bytes).expect("файл подходит");
    let expected = [
        text("Привет, %1!", Origin::Model),
        text("Клинок", Origin::Import),
        text("Простой текст", Origin::Model),
    ];
    assert_eq!(friend.known(), expected);
    assert_eq!(friend.known(), expected, "отказ запомнен");
    let shared = shared(&friend.database, friend.game)
        .expect("описание читается")
        .expect("перевод загружен");
    assert_eq!(shared.matched, Some(1));
}

#[test]
fn translation_of_another_game_is_refused() {
    let author = Player::author();
    let other = Player::new("1", vec![string("1/name", "Completely different")]);
    assert!(matches!(
        other.import(&author.export()),
        Err(SharingError::WrongGame(_))
    ));
    let mut foreign = package(&[("1/name", "Completely different", "Совсем другое")]);
    foreign.manifest.engine = Engine::Unity;
    let foreign = foreign.to_bytes().expect("файл собирается");
    assert!(matches!(
        other.import(&foreign),
        Err(SharingError::WrongGame(_))
    ));
    assert_eq!(
        shared(&other.database, other.game).expect("описание читается"),
        None
    );
}

/// Строки, которые есть в любой игре на этом движке, и сюжет самой игры.
fn story(name: &str, lines: usize) -> Vec<SourceString> {
    let mut strings: Vec<_> = [
        "New Game",
        "Attack",
        "Potion",
        "Would you like to save now?",
    ]
    .iter()
    .enumerate()
    .map(|(index, text)| string(&format!("common/{index}"), text))
    .collect();
    strings.extend(
        (0..lines).map(|i| string(&format!("{i}/name"), &format!("{name} went to place {i}"))),
    );
    strings
}

/// Перевод всех строк, сделанный в игре с таким названием.
fn translation(title: &str, strings: &[SourceString], steam_id: Option<u32>) -> Package {
    let mut package = package(&[]);
    package.strings = strings
        .iter()
        .map(|string| SharedString {
            id: string.id.clone(),
            hash: source_hash(&string.text),
            translation: format!("Перевод этой строки {}", string.id.key),
            is_reviewed: false,
        })
        .collect();
    package.manifest = Manifest {
        steam_id,
        ..Manifest::new(title.to_owned(), Engine::RpgMakerMv, "автора".to_owned())
    };
    package
}

fn put(player: &Player, package: &Package, steam_id: Option<u32>) -> Result<(), SharingError> {
    let bytes = package.to_bytes().expect("файл собирается");
    let strings = &player.strings;
    import(
        &player.database,
        player.game,
        &bytes,
        strings,
        steam_id,
        None,
    )
    .map(|_| ())
}

#[test]
fn common_words_do_not_make_games_the_same() {
    let player = Player::new("игрока", story("Rin", 20));
    let other = story("Shinji", 20);
    for (title, theirs, own) in [
        ("Forest", None, None),
        ("Forest", Some(5), None),
        ("Forest", Some(5), Some(7)),
        // Название такое же, но номера в Steam разные.
        ("Quest", Some(5), Some(7)),
    ] {
        let result = put(&player, &translation(title, &other, theirs), own);
        assert!(
            matches!(result, Err(SharingError::WrongGame(_))),
            "{title} {theirs:?} {own:?}: {result:?}"
        );
    }
    assert_eq!(
        shared(&player.database, player.game).expect("описание читается"),
        None
    );
}

#[test]
fn same_game_is_recognised_wherever_it_came_from() {
    let story = story("Rin", 20);
    let player = Player::new("игрока", story.clone());
    // Другое название, другая сборка и номер только у автора: текст тот же.
    put(&player, &translation("Квест", &story, Some(5)), None).expect("текст совпал");
    // После большого обновления осталась только часть строк.
    let few: Vec<_> = story.iter().take(4 + 7).cloned().collect();
    let mut updated = few;
    updated.extend((50..63).map(|i| string(&format!("{i}/name"), &format!("Quite new text {i}"))));
    let updated = Player::new("игрока", updated);
    put(&updated, &translation("Quest", &story, Some(5)), Some(5)).expect("номер совпал");
    put(&updated, &translation("Квест", &story, None), None).expect("общих строк хватает");
    // Пробная и полная версии: номера разные, а текст почти один.
    put(
        &player,
        &translation("Quest Demo", &story[..14], Some(6)),
        Some(5),
    )
    .expect("это демо");
}

#[test]
fn without_visible_text_the_name_decides() {
    let player = Player::new("игрока", vec![]);
    let live = story("Rin", 20);
    let mut package = translation("Моя версия", &live, None);
    assert!(matches!(
        put(&player, &package, None),
        Err(SharingError::NotSure(_))
    ));
    package.manifest.product = Some("quest".to_owned());
    put(&player, &package, None).expect("название из файлов игры совпало");
    package.manifest.steam_id = Some(5);
    assert!(matches!(
        put(&player, &package, Some(7)),
        Err(SharingError::WrongGame(_))
    ));
    put(&player, &package, Some(5)).expect("номер совпал");
}

#[test]
fn someone_elses_work_is_not_published_as_own() {
    let author = Player::author();
    let friend = Player::new("1", author.strings.clone());
    let details = Details {
        title: "Quest".to_owned(),
        ..Details::default()
    };
    let export = |player: &Player| export(&player.database, player.game, &details, None);
    assert!(matches!(export(&friend), Err(SharingError::NothingToShare)));

    friend.import(&author.export()).expect("файл подходит");
    let (version, _) = friend
        .database
        .current_version(friend.game)
        .expect("сборка есть");
    friend
        .database
        .save_strings(&version, &friend.strings)
        .expect("строки сохраняются");
    let taken: Vec<_> = friend
        .strings
        .iter()
        .zip(friend.known())
        .map(|(string, known)| {
            let (text, origin) = known.expect("перевод есть");
            let ready = StoredTranslation {
                origin,
                model: None,
                ..stored(&text)
            };
            (string, ready)
        })
        .collect();
    friend
        .database
        .save_translations(friend.game, &version, &taken)
        .expect("переводы сохраняются");
    assert!(matches!(export(&friend), Err(SharingError::NotYours)));

    let row = friend
        .database
        .strings(friend.game, &ugt_database::Filter::default(), 0, 1)
        .expect("строки читаются")
        .rows
        .remove(0);
    let own = StoredTranslation {
        origin: Origin::User,
        model: None,
        ..stored("Потайной меч")
    };
    friend
        .database
        .change(friend.game, "правка", &[(row.id, Some(own))])
        .expect("правка сохраняется");
    let package = export(&friend).expect("свои правки есть");
    assert_eq!(package.manifest.based_on.as_deref(), Some("Лис"));
}

#[test]
fn harmful_files_are_refused() {
    let good = bytes(&[("1/name", "Sword", "Меч")]);
    assert!(Package::read(&good).is_ok());
    assert!(Package::read(b"").is_err());
    assert!(Package::read(&good[..good.len() / 2]).is_err());

    let entries = |bytes: &[u8]| -> Vec<(String, Vec<u8>)> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("архив читается");
        (0..archive.len())
            .map(|index| {
                let mut entry = archive.by_index(index).expect("запись есть");
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut entry, &mut bytes).expect("запись читается");
                (entry.name().expect("имя есть").into_owned(), bytes)
            })
            .collect()
    };
    let pack = |entries: &[(String, Vec<u8>)]| {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            archive
                .start_file(name.as_str(), zip::write::SimpleFileOptions::default())
                .expect("запись создаётся");
            archive.write_all(bytes).expect("запись пишется");
        }
        archive.finish().expect("архив собирается").into_inner()
    };
    let known = entries(&good);
    assert!(Package::read(&pack(&known)).is_ok());

    // Лишний файл, даже если он хочет попасть в чужую папку.
    for name in ["..\\..\\evil.exe", "../evil.exe", "winhttp.dll"] {
        let mut extra = known.clone();
        extra.push((name.to_owned(), b"MZ".to_vec()));
        assert!(Package::read(&pack(&extra)).is_err(), "{name}");
    }
    // Подменённая запись: сумма не сойдётся.
    let mut changed = known.clone();
    changed[1].1.push(b' ');
    assert!(Package::read(&pack(&changed)).is_err());
    // Архив, который при распаковке занимает во много раз больше.
    let mut bomb = known;
    bomb[0].1 = vec![b' '; 50 * 1024 * 1024];
    assert!(Package::read(&pack(&bomb)).is_err());
}

#[test]
fn bad_lines_are_skipped_and_names_are_cleaned() {
    let mut package = package(&[
        ("1/name", "Sword", "Меч"),
        ("2/name", "Bow", "   "),
        ("3/name", "Axe", "Топор"),
        ("4/name", "Spear", "Копьё\0"),
    ]);
    package.strings[2].hash = "не отпечаток".to_owned();
    package.manifest.lines = 1_000_000;
    package.manifest.author = Some("Лис\u{202E}\u{7}\nобманщик".to_owned());
    package.characters = vec![Character {
        name: " ".to_owned(),
        translation: None,
        gender: None,
        by_user: true,
    }];
    let read = Package::read(&package.to_bytes().expect("файл собирается")).expect("годится");
    assert_eq!((read.strings.len(), read.damaged), (1, 3));
    assert_eq!(read.manifest.lines, 1);
    assert_eq!(read.manifest.author.as_deref(), Some("Лис обманщик"));
    assert_eq!(read.characters, []);
}

#[test]
fn recalled_types_stay_compatible() {
    // Черновик другого игрока остаётся черновиком: его ещё не проверил человек.
    let friend = Player::new("1", vec![string("1/name", "Sword")]);
    friend
        .import(&bytes(&[("1/name", "Sword", "Меч")]))
        .expect("файл подходит");
    let found = friend
        .database
        .recall(friend.game, &friend.strings, Some("другая модель"))
        .expect("память читается");
    assert_eq!(
        found,
        [Some(Recalled {
            text: "Меч".to_owned(),
            origin: Origin::Import,
            status: ReviewStatus::Draft
        })]
    );
}
