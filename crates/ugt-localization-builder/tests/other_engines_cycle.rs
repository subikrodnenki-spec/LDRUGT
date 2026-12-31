//! Старые RPG Maker, Unreal Engine, Godot и GameMaker от проверки до возврата оригинала.

#[path = "../../ugt-gamemaker-adapter/tests/sample/mod.rs"]
mod game_maker;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use ugt_core::{CancelToken, Engine, GameRepository, TextAdapter, list_files};
use ugt_database::Database;
use ugt_game_scanner::Scanner;
use ugt_gamemaker_adapter::GameMakerAdapter;
use ugt_godot_adapter::GodotAdapter;
use ugt_localization_builder::{Localizer, Request};
use ugt_plugin_bridge::{Package, PackageSource, PluginError};
use ugt_rpgmaker_adapter::RpgMakerAdapter;
use ugt_translation::{TranslationError, TranslationProvider};
use ugt_unreal_adapter::UnrealAdapter;

struct Fake;

impl TranslationProvider for Fake {
    fn version(&self) -> &str {
        "проверка 1"
    }

    fn translate(&self, phrases: &[String]) -> Result<Vec<String>, TranslationError> {
        Ok(phrases
            .iter()
            .map(|text| {
                text.chars()
                    .map(|c| if c.is_ascii_alphabetic() { 'я' } else { c })
                    .collect()
            })
            .collect())
    }
}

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

fn contents(root: &Path) -> BTreeMap<String, Vec<u8>> {
    list_files(root, "")
        .expect("папка читается")
        .into_iter()
        .map(|name| {
            let bytes = fs::read(root.join(&name)).expect("файл читается");
            (name, bytes)
        })
        .collect()
}

/// Переводит игру дважды и возвращает оригинал. `changed`: файлы, которые
/// перевод меняет или добавляет.
fn cycle(engine: Engine, files: &[(&str, &[u8])], changed: &[&str]) {
    let dir = tempfile::tempdir().expect("временная папка");
    let root = dir.path().join("Little");
    for (path, bytes) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("папка есть")).expect("папка создаётся");
        fs::write(path, bytes).expect("файл пишется");
    }
    let original = contents(&root);

    let database = Database::open_in_memory().expect("база создаётся");
    let scanner = Scanner::new(vec![
        Box::new(RpgMakerAdapter),
        Box::new(UnrealAdapter),
        Box::new(GodotAdapter),
        Box::new(GameMakerAdapter),
    ]);
    let report = scanner.scan(&root).expect("игра проверяется");
    assert_eq!(report.engine, engine);
    let game = database.add_game(&report).expect("игра добавляется").id;
    let adapters: Vec<(Engine, Arc<dyn TextAdapter>)> = vec![
        (Engine::RpgMakerVxAce, Arc::new(RpgMakerAdapter)),
        (Engine::RpgMaker2000, Arc::new(RpgMakerAdapter)),
        (Engine::Unreal, Arc::new(UnrealAdapter)),
        (Engine::Godot, Arc::new(GodotAdapter)),
        (Engine::GameMaker, Arc::new(GameMakerAdapter)),
    ];
    let backups = dir.path().join("backups");
    let localizer = Localizer {
        store: &database,
        scanner: &scanner,
        text_adapters: &adapters,
        backups: &backups,
        packages: &NoInternet,
    };

    let mut translated = None;
    for _ in 0..2 {
        let request = Request {
            game,
            mod_accepted: false,
            best_model: None,
            known_only: false,
        };
        let load = || Ok(Arc::new(Fake) as Arc<dyn TranslationProvider>);
        let summary = localizer
            .localize(request, &load, &CancelToken::default(), &mut |_| {})
            .expect("игра переводится");
        assert!(summary.total > 0);
        let now = contents(&root);
        let different: Vec<_> = now
            .iter()
            .filter(|(name, bytes)| original.get(*name) != Some(*bytes))
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(different, changed);
        // Собственный перевод за обновление игры не принимается.
        let update = localizer.check_update(game).expect("игра проверяется");
        assert_eq!(update, ugt_localization_builder::GameUpdate::default());
        // Второй перевод берёт оригинал из копии, а не уже переведённый текст.
        assert!(translated.is_none_or(|first| first == now));
        translated = Some(now);
    }

    let restored = localizer.uninstall(game).expect("оригинал возвращается");
    assert_eq!(restored.left_alone, [""; 0]);
    assert_eq!(contents(&root), original);
}

#[test]
fn rpg_maker_vx_ace_archive() {
    cycle(
        Engine::RpgMakerVxAce,
        &[
            ("Game.exe", b""),
            (
                "Game.rgss3a",
                include_bytes!("../../ugt-rpgmaker-adapter/tests/data/Game.rgss3a"),
            ),
        ],
        &["Game.rgss3a"],
    );
}

#[test]
fn rpg_maker_2000_with_the_font_inside_the_program() {
    cycle(
        Engine::RpgMaker2000,
        &[
            (
                "Game.exe",
                include_bytes!("../../ugt-rpgmaker-adapter/tests/data/Game.exe"),
            ),
            (
                "Map0001.lmu",
                include_bytes!("../../ugt-rpgmaker-adapter/tests/data/Map0001.lmu"),
            ),
            (
                "RPG_RT.ldb",
                include_bytes!("../../ugt-rpgmaker-adapter/tests/data/RPG_RT.ldb"),
            ),
        ],
        &["Game.exe", "Map0001.lmu", "RPG_RT.ldb"],
    );
}

#[test]
fn unreal_gets_one_new_archive() {
    cycle(
        Engine::Unreal,
        &[
            ("Game/Binaries/Win64/Game-Win64-Shipping.exe", b""),
            (
                "Game/Content/Paks/Game-WindowsNoEditor.pak",
                include_bytes!("../../ugt-unreal-adapter/tests/data/game.pak"),
            ),
        ],
        &["Game/Content/Paks/UGT_999_P.pak"],
    );
}

#[test]
fn godot_archive_stays_as_it_was() {
    cycle(
        Engine::Godot,
        &[
            ("Game.exe", b""),
            (
                "Game.pck",
                include_bytes!("../../ugt-godot-adapter/tests/data/game.pck"),
            ),
        ],
        &["override.cfg", "ugt/ru.po"],
    );
}

#[test]
fn game_maker_language_table() {
    cycle(
        Engine::GameMaker,
        &[
            ("Game.exe", b""),
            ("data.win", b"FORM"),
            (
                "language/engLanguage/ui.jn",
                "New story|始\r\nExit|終".as_bytes(),
            ),
        ],
        &["language/engLanguage/ui.jn"],
    );
}

#[test]
fn game_maker_data_file() {
    cycle(
        Engine::GameMaker,
        &[
            ("Game.exe", b""),
            ("data.win", &game_maker::data(game_maker::Kind::Usual)),
        ],
        &["data.win"],
    );
}
