//! Маленькие игры на XP, VX и VX Ace: от папки до готовых файлов.

use std::fs;
use std::path::Path;

use serde_json::{Value as Json, json};
use ugt_core::{
    BuiltFile, DiskFiles, Engine, EngineAdapter, GameFiles, TextAdapter, TextFormat, TextResource,
    Translations,
};

use super::archive::Archive;
use super::archive::tests::pack;
use super::bridge::Bridge;
use super::bridge::tests::{command, ruby};
use super::marshal::Marshal;
use crate::RpgMakerAdapter;

fn system() -> Json {
    json!({"class": "RPG::System", "game_title": "Tale", "currency_unit": "Gold",
        "terms": {"class": "RPG::System::Terms", "commands": ["Fight"]}})
}

fn map(commands: &[Json]) -> Json {
    json!({"class": "RPG::Map", "display_name": "", "events": {"numbered": [
        {"class": "RPG::Event", "pages": [{"class": "RPG::Event::Page", "list": commands}]},
    ]}})
}

const LONG: &str = "Очень длинный ответ, который никак не помещается в одно окно сообщения, поэтому \
     игра обязана показать его в двух окнах подряд, и при этом ни одно слово не должно потеряться \
     по дороге, даже если сам ответ оказался намного длиннее, чем его английский оригинал, и \
     занимает больше четырёх строк.";

fn archive(map: &Json) -> Vec<u8> {
    pack(
        3,
        &[
            ("Data/Map001.rvdata2", &ruby(map, true).write()),
            ("Data/System.rvdata2", &ruby(&system(), true).write()),
            ("Graphics/a.png", b"picture"),
        ],
    )
}

/// Архив для проверки всего пути в `ugt-localization-builder`. Запускается
/// вручную, когда пример меняется.
#[test]
#[ignore = "переписывает tests/data"]
fn write_sample() {
    let map = map(&[
        command(101, &json!(["", 0, 0, 2])),
        command(401, &json!(["Hello there."])),
        command(0, &json!([])),
    ]);
    fs::write("tests/data/Game.rgss3a", archive(&map)).expect("файл пишется");
}

struct Game {
    dir: tempfile::TempDir,
    resources: Vec<TextResource>,
}

impl Game {
    fn new(files: &[(&str, Vec<u8>)]) -> Self {
        let dir = tempfile::tempdir().expect("временная папка");
        for (path, bytes) in files {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().expect("папка есть")).expect("папка создаётся");
            fs::write(path, bytes).expect("файл пишется");
        }
        Self {
            dir,
            resources: Vec::new(),
        }
    }

    fn inspect(&mut self, engine: Engine) {
        let found = RpgMakerAdapter
            .inspect(self.dir.path())
            .expect("папка читается")
            .expect("это RPG Maker");
        assert_eq!((found.engine, &found.blocker), (engine, &None));
        assert_eq!(found.title.as_deref(), Some("Tale"));
        self.resources = found
            .text_files
            .into_iter()
            .map(|(path, format)| TextResource {
                relative_path: path.to_string_lossy().replace('\\', "/"),
                format,
                sha256: String::new(),
                size_bytes: 0,
            })
            .collect();
    }

    fn texts(&self) -> Vec<String> {
        let files = DiskFiles {
            root: self.dir.path(),
        };
        RpgMakerAdapter
            .extract(&files, &self.resources)
            .expect("текст читается")
            .into_iter()
            .map(|string| string.text)
            .collect()
    }

    /// Переводит указанные строки и проверяет собранное.
    fn build(&self, words: &[(&str, &str)]) -> Vec<BuiltFile> {
        let files = DiskFiles {
            root: self.dir.path(),
        };
        let translations: Translations = RpgMakerAdapter
            .extract(&files, &self.resources)
            .expect("текст читается")
            .into_iter()
            .filter_map(|string| {
                let (_, translation) = words.iter().find(|(text, _)| *text == string.text)?;
                Some((string.id, (*translation).to_owned()))
            })
            .collect();
        let built = RpgMakerAdapter
            .build(&files, &self.resources, &translations)
            .expect("файлы собираются");
        RpgMakerAdapter
            .validate(&files, &self.resources, &built)
            .expect("изменился только текст");
        built
    }
}

fn commands(data: &[u8]) -> Vec<(i64, Json)> {
    let bridge = Bridge::new(Marshal::parse(data).expect("данные читаются"), false);
    let json = bridge.to_json();
    let list = &json["events"][1]["pages"][0]["list"];
    list.as_array()
        .expect("команды на месте")
        .iter()
        .map(|c| {
            (
                c["code"].as_i64().expect("код есть"),
                c["parameters"][0].clone(),
            )
        })
        .collect()
}

#[test]
fn vx_ace_archive_is_translated_and_the_rest_of_it_is_untouched() {
    let map = map(&[
        command(101, &json!(["", 0, 0, 2])),
        command(401, &json!(["Hello there."])),
        command(102, &json!([["Yes", "No"], 2])),
        command(0, &json!([])),
    ]);
    let archive = archive(&map);
    let mut game = Game::new(&[("Game.rgss3a", archive)]);
    game.inspect(Engine::RpgMakerVxAce);
    assert_eq!(game.resources[0].format, TextFormat::RpgMakerArchive);
    assert_eq!(game.texts(), ["Hello there.", "Yes", "No", "Gold", "Fight"]);

    let built = game.build(&[("Hello there.", LONG), ("Yes", "Да")]);
    let archive = Archive::parse(built[0].bytes.clone()).expect("архив читается");
    assert_eq!(
        archive.read("Graphics/a.png").as_deref(),
        Some(&b"picture"[..])
    );
    let data = archive.read("Data/Map001.rvdata2").expect("карта на месте");
    let commands = commands(&data);
    let codes: Vec<_> = commands.iter().map(|(code, _)| *code).collect();
    assert_eq!(codes.iter().filter(|code| **code == 101).count(), 2);
    let text: Vec<_> = commands
        .iter()
        .filter(|(code, _)| *code == 401)
        .filter_map(|(_, text)| text.as_str())
        .collect();
    assert_eq!(text.join(" "), LONG);
    assert_eq!(commands[codes.len() - 2].1, json!(["Да", "No"]));
    // У каждой новой строки та же пометка о кодировке, что и у старых.
    let marked = data
        .windows(4)
        .filter(|part| *part == b"\x06;\x08T" || *part == b"\x06:\x06E");
    assert!(marked.count() > 0);
}

#[test]
fn japanese_archive_is_translated_too() {
    let map = map(&[
        command(101, &json!(["", 0, 0, 2])),
        command(401, &json!(["\\n<王様>よく来た、"])),
        command(401, &json!(["勇者よ。"])),
        command(102, &json!([["はい", "いいえ"], 2])),
        command(0, &json!([])),
    ]);
    let mut game = Game::new(&[("Game.rgss3a", archive(&map))]);
    game.inspect(Engine::RpgMakerVxAce);
    assert_eq!(
        game.texts(),
        [
            "\\n<王様>よく来た、勇者よ。",
            "はい",
            "いいえ",
            "Gold",
            "Fight"
        ]
    );
    let built = game.build(&[("\\n<王様>よく来た、勇者よ。", "\\n<Король>Привет, герой.")]);
    let archive = Archive::parse(built[0].bytes.clone()).expect("архив читается");
    let data = archive.read("Data/Map001.rvdata2").expect("карта на месте");
    assert_eq!(
        commands(&data)[1],
        (401, json!("\\n<Король>Привет, герой."))
    );
}

#[test]
fn xp_message_keeps_its_own_form() {
    let map = map(&[
        command(
            101,
            &json!(["First line of the message, which is long and"]),
        ),
        command(401, &json!(["goes on."])),
        command(101, &json!(["Second."])),
        command(0, &json!([])),
    ]);
    let mut game = Game::new(&[
        ("Data/Map001.rxdata", ruby(&map, false).write()),
        ("Data/System.rxdata", ruby(&system(), false).write()),
    ]);
    game.inspect(Engine::RpgMakerXp);
    let first = "First line of the message, which is long and goes on.";
    assert_eq!(game.texts(), [first, "Second.", "Gold", "Fight"]);
    let built = game.build(&[(first, LONG)]);
    assert_eq!(built.len(), 1);
    let commands = commands(&built[0].bytes);
    let codes: Vec<_> = commands.iter().map(|(code, _)| *code).collect();
    // Два окна вместо одного, а вторая реплика осталась как была.
    assert_eq!(codes[..5], [101, 401, 401, 401, 101]);
    assert_eq!(commands[codes.len() - 2], (101, json!("Second.")));
}

#[test]
fn damaged_archive_is_refused_with_a_reason() {
    let dir = tempfile::tempdir().expect("временная папка");
    fs::write(dir.path().join("Game.rgss2a"), b"RGSSAD\0\x01broken").expect("файл пишется");
    let found = RpgMakerAdapter
        .inspect(dir.path())
        .expect("папка читается")
        .expect("это RPG Maker");
    assert_eq!(found.engine, Engine::RpgMakerVx);
    assert!(
        found
            .blocker
            .is_some_and(|reason| reason.contains("Game.rgss2a"))
    );
}

#[test]
fn text_in_folders_of_languages_is_noticed() {
    let game = Game::new(&[
        ("Data/System.rxdata", ruby(&system(), false).write()),
        ("Data/Map001.rxdata", ruby(&map(&[]), false).write()),
        ("Text/ENG/common.txt", b"Hello".to_vec()),
        ("Text/KOR/common.txt", b"Hello".to_vec()),
    ]);
    let reason = || {
        let found = RpgMakerAdapter.inspect(game.dir.path());
        let found = found.expect("папка читается").expect("это RPG Maker");
        (found.has_russian, found.blocker.unwrap_or_default())
    };
    let (has_russian, blocker) = reason();
    assert!(
        !has_russian && blocker.contains("папкам языков"),
        "{blocker}"
    );

    fs::create_dir(game.dir.path().join("Text/RUS")).expect("папка создаётся");
    let (has_russian, blocker) = reason();
    assert!(has_russian && blocker.contains("уже есть"), "{blocker}");
}

#[test]
fn font_without_russian_letters_is_replaced_under_its_own_name() {
    let font = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mod/fonts/PTSans.ttf");
    let bytes = fs::read(font).expect("шрифт есть");
    // Со всеми буквами шрифт менять незачем.
    let mut game = Game::new(&[
        ("Data/System.rvdata2", ruby(&system(), true).write()),
        ("Fonts/Full.ttf", bytes),
    ]);
    game.inspect(Engine::RpgMakerVxAce);
    assert!(
        game.resources
            .iter()
            .all(|r| r.format != TextFormat::RpgMakerFont)
    );
    let files = DiskFiles {
        root: game.dir.path(),
    };
    assert!(files.read("Fonts/Full.ttf").is_ok());
}
