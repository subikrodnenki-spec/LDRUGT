//! Ren'Py от проверки до возврата оригинала: игра сама создаёт файл из нашего.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use ugt_core::{CancelToken, Engine, GameRepository, TextAdapter};
use ugt_database::Database;
use ugt_game_scanner::Scanner;
use ugt_localization_builder::{Localizer, Request};
use ugt_plugin_bridge::{Package, PackageSource, PluginError};
use ugt_renpy_adapter::RenpyAdapter;
use ugt_translation::{TranslationError, TranslationProvider};

const ARCHIVE: &[u8] = include_bytes!("../../ugt-renpy-adapter/tests/data/archive.rpa");

const SCRIPT: &[u8] = include_bytes!("../../ugt-renpy-adapter/tests/data/script.rpyc");

struct Fake;

impl TranslationProvider for Fake {
    fn version(&self) -> &str {
        "проверка 1"
    }

    fn translate(&self, phrases: &[String]) -> Result<Vec<String>, TranslationError> {
        // Метки переменных остаются, слова меняются.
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

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .expect("папка читается")
        .map(|entry| entry.expect("файл виден").file_name().into_string())
        .collect::<Result<_, _>>()
        .expect("имена обычные");
    names.sort();
    names
}

#[test]
fn renpy_game_is_translated_twice_and_returned_without_a_trace() {
    let dir = tempfile::tempdir().expect("временная папка");
    let root = dir.path().join("Little");
    let folder = root.join("game");
    fs::create_dir_all(root.join("renpy")).expect("папка создаётся");
    fs::create_dir_all(&folder).expect("папка создаётся");
    fs::write(root.join("Little.exe"), "").expect("файл пишется");
    fs::write(root.join("Little.py"), "").expect("файл пишется");
    fs::write(folder.join("archive.rpa"), ARCHIVE).expect("файл пишется");

    let database = Database::open_in_memory().expect("база создаётся");
    let scanner = Scanner::new(vec![Box::new(RenpyAdapter)]);
    let report = scanner.scan(&root).expect("игра проверяется");
    let game = database.add_game(&report).expect("игра добавляется").id;
    let adapters: Vec<(Engine, Arc<dyn TextAdapter>)> =
        vec![(Engine::RenPy, Arc::new(RenpyAdapter))];
    let backups = dir.path().join("backups");
    let localizer = Localizer {
        store: &database,
        scanner: &scanner,
        text_adapters: &adapters,
        backups: &backups,
        packages: &NoInternet,
    };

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
        assert_eq!(summary.total, 9);
        assert!(
            names(&folder.join("ugt")).starts_with(&["ru.json".to_owned(), "ugt.rpy".to_owned()])
        );
        // Игру запустили: движок скомпилировал наш файл.
        fs::write(folder.join("ugt/ugt.rpyc"), "compiled").expect("файл пишется");
        // И обновили: перевод поверх этого не мешает.
        let is_new = !folder.join("script.rpyc").exists();
        fs::write(folder.join("script.rpyc"), SCRIPT).expect("файл пишется");
        let update = localizer.check_update(game).expect("игра проверяется");
        assert_eq!(update.updated, is_new);
    }

    let restored = localizer.uninstall(game).expect("оригинал возвращается");
    assert_eq!(restored.left_alone, [""; 0]);
    assert_eq!(names(&folder), ["archive.rpa", "script.rpyc"]);
    assert_eq!(
        fs::read(folder.join("archive.rpa")).expect("файл читается"),
        ARCHIVE
    );
}
