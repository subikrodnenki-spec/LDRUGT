//! Перевод игры, у которой текст лежит внутри `data.win`.

mod sample;

use std::fs;
use std::path::Path;

use ugt_core::{
    BuiltFile, DiskFiles, EngineAdapter, EngineFindings, SourceString, TextAdapter, TextFormat,
    TextResource, Translations,
};
use ugt_gamemaker_adapter::GameMakerAdapter;

use crate::sample::{Kind, data};

fn game(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("временная папка");
    for (path, bytes) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().expect("папка есть")).expect("папка создаётся");
        fs::write(path, bytes).expect("файл пишется");
    }
    dir
}

fn inspect(root: &Path) -> EngineFindings {
    GameMakerAdapter
        .inspect(root)
        .expect("папка читается")
        .expect("это GameMaker")
}

fn resources(found: &EngineFindings) -> Vec<TextResource> {
    found
        .text_files
        .iter()
        .map(|(path, format)| TextResource {
            relative_path: path.to_string_lossy().into_owned(),
            format: *format,
            sha256: String::new(),
            size_bytes: 0,
        })
        .collect()
}

fn translated(strings: &[SourceString]) -> Translations {
    strings
        .iter()
        .map(|string| (string.id.clone(), string.text.replace("the", "это")))
        .collect()
}

#[test]
fn only_visible_text_is_translated() {
    let original = data(Kind::Usual);
    let dir = game(&[("data.win", &original)]);
    let found = inspect(dir.path());
    assert_eq!(found.blocker, None);
    assert_eq!(found.text_lines, Some(10));
    let resources = resources(&found);
    let files = DiskFiles { root: dir.path() };
    let strings = GameMakerAdapter
        .extract(&files, &resources)
        .expect("текст читается");
    let texts: Vec<_> = strings.iter().map(|string| string.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Hello^1, my friend./",
            "You found the key./",
            "The door is closed./%",
            "It is a cold night./",
            "What are you doing?/",
            "Do you have it?/%",
            "Yes",
            "Play",
            "Chapter",
            "Chapter"
        ]
    );
    assert_eq!(GameMakerAdapter.scene(&strings[0]), "main");

    let build = |translations: &Translations| {
        GameMakerAdapter
            .build(&files, &resources, translations)
            .expect("файл собирается")
    };
    assert!(build(&Translations::new()).is_empty());
    let built = build(&translated(&strings));
    let check = |bytes: Vec<u8>| {
        let built = [BuiltFile {
            relative_path: "data.win".to_owned(),
            bytes,
        }];
        GameMakerAdapter
            .validate(&files, &resources, &built)
            .is_ok()
    };
    let new = &built[0].bytes;
    assert!(check(new.clone()));
    assert!(!check(original.clone()), "русских букв ещё нет");

    // Музыка, код и звук не изменились, а перевод и буквы на месте.
    let has = |bytes: &[u8], text: &str| {
        bytes
            .windows(text.len())
            .any(|window| window == text.as_bytes())
    };
    assert!(has(new, "* You found это key./"));
    let after = game(&[("data.win", new)]);
    let again = GameMakerAdapter
        .extract(&DiskFiles { root: after.path() }, &resources)
        .expect("текст читается");
    assert_eq!(again.len(), strings.len());
    assert_eq!(again[1].text, "You found это key./");
    for word in ["battle", "OggS two", "You are here"] {
        let at = new
            .windows(word.len())
            .position(|window| window == word.as_bytes())
            .expect("слово на месте");
        let mut spoiled = new.clone();
        spoiled[at] ^= 1;
        assert!(!check(spoiled), "{word}");
    }
}

#[test]
fn language_file_is_translated_together_with_the_fonts() {
    let json = br#"{"date": "15", "door": "* The door is closed.", "key": "You found the key"}"#;
    let dir = game(&[
        ("data.win", &data(Kind::Compiled)),
        ("lang/lang_en.json", json),
        ("lang/lang_ja.json", "{\"door\": \"ドア\"}".as_bytes()),
    ]);
    let found = inspect(dir.path());
    assert_eq!(found.blocker, None);
    let resources = resources(&found);
    let formats: Vec<_> = resources.iter().map(|resource| resource.format).collect();
    assert_eq!(
        formats,
        [TextFormat::GameMakerLanguage, TextFormat::GameMakerData]
    );
    let files = DiskFiles { root: dir.path() };
    let strings = GameMakerAdapter
        .extract(&files, &resources)
        .expect("текст читается");
    let built = GameMakerAdapter
        .build(&files, &resources, &translated(&strings))
        .expect("файлы собираются");
    GameMakerAdapter
        .validate(&files, &resources, &built)
        .expect("изменился только текст");
    assert_eq!(built.len(), 2);
    assert_eq!(
        String::from_utf8_lossy(&built[0].bytes),
        r#"{"date": "15", "door": "* The door is closed.", "key": "You found это key"}"#
    );

    fs::write(dir.path().join("lang/lang_ru.json"), "{}").expect("файл пишется");
    let blocker = inspect(dir.path()).blocker.expect("переводить нечего");
    assert!(blocker.contains("уже есть русский"), "{blocker}");
}

#[test]
fn unsuitable_files_are_refused_before_the_translation() {
    let blocker = |bytes: &[u8]| {
        let dir = game(&[("data.win", bytes)]);
        inspect(dir.path()).blocker.expect("игра не подходит")
    };
    assert!(blocker(&data(Kind::Compiled)).contains("внутри её программы"));
    assert!(blocker(&data(Kind::Unusual)).contains("незнакомо"));
    let whole = data(Kind::Usual);
    assert!(!blocker(&whole[..whole.len() / 2]).is_empty());
    // Картинка с буквами повреждена: дорисовать их не получится.
    let mut spoiled = whole;
    let picture = spoiled
        .windows(4)
        .position(|window| window == b"fioq")
        .expect("картинка есть");
    spoiled[picture + 4..picture + 8].fill(0);
    assert!(blocker(&spoiled).contains("нет русских букв"));
}
