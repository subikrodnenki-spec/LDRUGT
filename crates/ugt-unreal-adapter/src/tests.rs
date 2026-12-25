//! Маленькая игра на Unreal Engine: таблица с репликами, меню и архив.

use std::collections::HashMap;

use ugt_core::{EngineAdapter, SourceString, TextAdapter, TextFormat, TextResource, Translations};

use crate::UnrealAdapter;
use crate::asset::Asset;
use crate::bytes::{Reader, put_count, put_string};
use crate::container::tests::container;
use crate::inline::tests as inline;
use crate::locres::Locres;
use crate::locres::tests::locres;
use crate::pak::Pak;
use crate::pak::tests::{Memory, pack};
use crate::properties::visit;

const NAMES: [&str; 13] = [
    "None",
    "DataTable",
    "StrProperty",
    "TextProperty",
    "ArrayProperty",
    "StructProperty",
    "IntProperty",
    "Line",
    "Id",
    "Title",
    "Parts",
    "Row",
    "Part",
];

fn name(to: &mut Vec<u8>, name: &str) {
    let index = NAMES.iter().position(|known| *known == name);
    put_count(to, index.expect("имя есть в списке")).expect("пишется");
    to.extend([0; 4]);
}

fn string(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    put_string(&mut bytes, text).expect("пишется");
    bytes
}

fn property(to: &mut Vec<u8>, own_name: &str, kind: &str, extra: &[u8], value: &[u8]) {
    name(to, own_name);
    name(to, kind);
    put_count(to, value.len()).expect("пишется");
    to.extend([0; 4]);
    to.extend(extra);
    to.push(0);
    to.extend(value);
}

fn row(id: &str, line: &str, title: &str, part: &str) -> Vec<u8> {
    let mut row = Vec::new();
    property(&mut row, "Id", "StrProperty", &[], &string(id));
    property(&mut row, "Line", "StrProperty", &[], &string(line));
    let text = [&[0; 5][..], &string("Menu"), &string(title), &string(title)].concat();
    property(&mut row, "Title", "TextProperty", &[], &text);

    // Список записей: перед ними один раз описано, какие они.
    let mut parts = Vec::new();
    property(&mut parts, "Line", "StrProperty", &[], &string(part));
    name(&mut parts, "None");
    let mut kind = Vec::new();
    name(&mut kind, "Part");
    kind.extend([0; 16]);
    let mut list = 1_i32.to_le_bytes().to_vec();
    property(&mut list, "Parts", "StructProperty", &kind, &parts);
    let mut inner = Vec::new();
    name(&mut inner, "StructProperty");
    property(&mut row, "Parts", "ArrayProperty", &inner, &list);
    property(&mut row, "Id", "IntProperty", &[], &7_i32.to_le_bytes());
    name(&mut row, "None");
    row
}

/// Описание и содержимое ресурса с одной таблицей из двух строк.
fn asset() -> (Vec<u8>, Vec<u8>) {
    let mut table = Vec::new();
    name(&mut table, "None");
    table.extend([0; 4]);
    put_count(&mut table, 2).expect("пишется");
    let first = "I was looking for the old \ncastle, my friend.";
    for (number, bytes) in [
        row("npc_01", first, "Start", "We are here at last."),
        row("npc_02", "Good morning, traveler!", "Quit", "Let us go."),
    ]
    .iter()
    .enumerate()
    {
        put_count(&mut table, 11).expect("пишется");
        put_count(&mut table, number + 1).expect("пишется");
        table.extend(bytes);
    }

    let mut names = Vec::new();
    for name in NAMES {
        names.extend(string(name));
        names.extend([0; 4]);
    }
    let sizes_end = 4 * 5 + 4 + 4 + 9 + 4 + 8 * 4 + 4 + 8;
    let imports_at = sizes_end + names.len();
    let objects_at = imports_at + 28;
    let total = objects_at + 44;

    let mut header = 0x9E2A_83C1_u32.to_le_bytes().to_vec();
    header.extend((-7_i32).to_le_bytes());
    header.extend([0; 12]);
    let mut put = |number: usize| put_count(&mut header, number).expect("пишется");
    put(0);
    put(total);
    header.extend(string("None"));
    let mut put = |number: usize| put_count(&mut header, number).expect("пишется");
    for number in [
        0,
        NAMES.len(),
        sizes_end,
        0,
        0,
        1,
        objects_at,
        1,
        imports_at,
        total,
    ] {
        put(number);
    }
    header.extend(((total + table.len()) as u64).to_le_bytes());
    assert_eq!(header.len(), sizes_end);
    header.extend(names);
    header.extend([0; 20]);
    name(&mut header, "DataTable");
    header.extend((-1_i32).to_le_bytes());
    header.extend([0; 24]);
    header.extend((table.len() as u64).to_le_bytes());
    header.extend((total as u64).to_le_bytes());
    assert_eq!(header.len(), total);
    table.extend(0x9E2A_83C1_u32.to_le_bytes());
    (header, table)
}

const PAK: &str = "Game/Content/Paks/Game-WindowsNoEditor.pak";

fn game(version: u32) -> (Memory, Vec<TextResource>) {
    let (header, body) = asset();
    let menu = locres(3, &[("Start", "Start"), ("Option_1", "Sound volume")]);
    let bytes = pack(
        version,
        &[
            ("Engine/Content/Localization/Engine/en/Engine.locres", &menu),
            ("Game/Content/Localization/Game/de/Game.locres", &menu),
            ("Game/Content/Localization/Game/en/Game.locres", &menu),
            ("Game/Content/TalkDE.uasset", &header),
            ("Game/Content/TalkDE.uexp", &body),
            ("Game/Content/TalkEN.uasset", &header),
            ("Game/Content/TalkEN.uexp", &body),
        ],
    );
    let resource = TextResource {
        relative_path: PAK.to_owned(),
        format: TextFormat::UnrealArchive,
        sha256: String::new(),
        size_bytes: 0,
    };
    (
        Memory(HashMap::from([(PAK.to_owned(), bytes)])),
        vec![resource],
    )
}

fn texts(strings: &[SourceString]) -> Vec<&str> {
    strings.iter().map(|string| string.text.as_str()).collect()
}

#[test]
fn text_is_found_translated_and_nothing_else_changes() {
    for version in [4, 11] {
        let (mut files, mut resources) = game(version);
        let strings = UnrealAdapter
            .extract(&files, &resources)
            .expect("текст читается");
        assert_eq!(
            texts(&strings),
            [
                "Start",
                "Sound volume",
                // Перенос был вынужденным, поэтому фраза снова целая.
                "I was looking for the old castle, my friend.",
                "We are here at last.",
                "Good morning, traveler!",
                "Quit",
                "Let us go.",
            ]
        );
        let translations: Translations = strings
            .iter()
            .map(|string| (string.id.clone(), format!("«{}»", string.text)))
            .collect();
        let built = UnrealAdapter
            .build(&files, &resources, &translations)
            .expect("архив собирается");
        assert_eq!(built.len(), 1);
        assert_eq!(built[0].relative_path, "Game/Content/Paks/UGT_999_P.pak");
        UnrealAdapter
            .validate(&files, &resources, &built)
            .expect("изменился только текст");

        // Игра видит оба архива, и верхним становится перевод.
        let patch = "Game/Content/Paks/Other_999_P.pak".to_owned();
        files.0.insert(patch.clone(), built[0].bytes.clone());
        resources.push(TextResource {
            relative_path: patch,
            ..resources[0].clone()
        });
        let strings = UnrealAdapter
            .extract(&files, &resources)
            .expect("текст читается");
        assert_eq!(texts(&strings)[1], "«Sound volume»");
        assert!(texts(&strings)[2].starts_with("«I was looking"));
        assert_eq!(texts(&strings).len(), 7);
    }
}

#[test]
fn text_of_a_new_engine_gets_its_own_translation_file() {
    let menu = [
        inline::text("Menu", inline::ONE, "New game"),
        inline::text("", "ABCD456789ABCDEF0123456789ABCDEF", "Text Block"),
    ]
    .concat();
    let talk = inline::words(&[("hello", "Good morning!"), ("id", "npc_01")]);
    let (list, content) = container(
        5,
        "Tale",
        &[
            ("Menu.uasset", &menu),
            ("ST_Talk.uasset", &talk),
            ("E_Mode.uasset", &menu),
        ],
    );
    let folder = "Tale/Content/Paks/";
    let paths = ["Tale.pak", "Tale.utoc"].map(|name| format!("{folder}{name}"));
    let mut files = Memory(HashMap::from([
        (
            paths[0].clone(),
            pack(11, &[("Tale/Config/Game.ini", b"-")]),
        ),
        (paths[1].clone(), list),
        (format!("{folder}Tale.ucas"), content),
    ]));
    let resources = paths.map(|path| TextResource {
        relative_path: path,
        format: TextFormat::UnrealArchive,
        sha256: String::new(),
        size_bytes: 0,
    });
    let strings = UnrealAdapter
        .extract(&files, &resources)
        .expect("текст читается");
    assert_eq!(texts(&strings), ["New game", "Good morning!"]);
    assert_eq!(UnrealAdapter.scene(&strings[1]), "Tale/ST_Talk.uasset");

    let translations = strings
        .iter()
        .map(|string| (string.id.clone(), format!("«{}»", string.text)))
        .collect();
    let built = UnrealAdapter
        .build(&files, &resources, &translations)
        .expect("архив собирается");
    UnrealAdapter
        .validate(&files, &resources, &built)
        .expect("архив верный");
    assert_eq!(built.len(), 1);

    files
        .0
        .insert("patch.pak".to_owned(), built[0].bytes.clone());
    let patch = Pak::open(&files, "patch.pak").expect("архив читается");
    assert_eq!(patch.entries.len(), 2);
    for language in ["en", "ru"] {
        let name = format!("Tale/Content/Localization/Game/{language}/Game.locres");
        let bytes = patch.read(&files, &name).expect("файл читается");
        let lines = Locres::parse(&bytes).expect("файл верный").lines;
        let lines: Vec<_> = lines
            .iter()
            .map(|line| (&*line.section, &*line.key, &*line.text))
            .collect();
        assert_eq!(
            lines,
            [
                ("Menu", inline::ONE, "«New game»"),
                ("ST_Menu", "hello", "«Good morning!»")
            ]
        );
    }
}

#[test]
fn game_with_little_readable_text_is_refused() {
    let folder = "Tale/Content/Paks";
    let inspect = |count: usize, own: &[(&str, &[u8])]| {
        let dir = tempfile::tempdir().expect("временная папка");
        let lines: Vec<_> = (0..count)
            .map(|number| (format!("key{number}"), "Good morning!"))
            .collect();
        let lines: Vec<_> = lines.iter().map(|(key, text)| (&**key, *text)).collect();
        let talk = inline::words(&lines);
        let (list, content) = container(3, "Tale", &[("ST_Talk.uasset", &talk)]);
        let folder = dir.path().join(folder);
        std::fs::create_dir_all(&folder).expect("папка создаётся");
        let mut files = vec![("Tale.utoc", list), ("Tale.ucas", content)];
        if !own.is_empty() {
            files.push(("Tale.pak", pack(11, own)));
        }
        for (name, bytes) in files {
            std::fs::write(folder.join(name), bytes).expect("файл пишется");
        }
        let found = UnrealAdapter.inspect(dir.path()).expect("папка читается");
        let found = found.expect("это Unreal");
        (found.blocker.unwrap_or_default(), found.text_files.len())
    };
    let plain: [(&str, &[u8]); 1] = [("Tale/Config/Game.ini", b"-")];
    assert_eq!(inspect(300, &plain), (String::new(), 2));
    assert!(inspect(3, &plain).0.contains("придумал сам"));
    assert!(inspect(300, &[]).0.contains("не полностью"));

    // Языков много, а строк в них нет.
    let empty = locres(3, &[]);
    let languages: [(&str, &[u8]); 2] = [
        ("Tale/Content/Localization/Game/de/Game.locres", &empty),
        ("Tale/Content/Localization/Game/en/Game.locres", &empty),
    ];
    assert!(inspect(300, &languages).0.contains("придумал сам"));
}

#[test]
fn nothing_is_built_without_translations() {
    let (files, resources) = game(4);
    let built = UnrealAdapter.build(&files, &resources, &Translations::new());
    assert!(built.expect("архив собирается").is_empty());
}

#[test]
fn sizes_in_the_description_follow_the_content() {
    let (header, body) = asset();
    let asset = Asset::parse(&header, &body).expect("ресурс читается");
    let same = asset.rebuild(&[None]).expect("ресурс собирается");
    assert_eq!(same, (header.clone(), body.clone()));

    let (new_header, new_body) = asset
        .rebuild(&[Some(vec![1; 5])])
        .expect("ресурс собирается");
    assert_eq!(new_body, [&[1; 5][..], &body[body.len() - 4..]].concat());
    let end = ((header.len() + 5) as u64).to_le_bytes();
    assert!(new_header.windows(8).any(|part| part == end));
    let asset = Asset::parse(&new_header, &new_body).expect("ресурс читается");
    assert_eq!(asset.objects[0].data, 0..5);
}

#[test]
fn wrong_size_next_to_a_text_does_not_hide_it() {
    let (header, mut body) = asset();
    let quit = string("Quit");
    let at = body.windows(quit.len()).position(|part| part == quit);
    // Первым стоит ключ, а размер записан перед пометками и разделом.
    let size_at = at.expect("ключ есть") - (5 + 9) - 1 - 8;
    assert_eq!(body[size_at], 5 + 9 + 9 + 9);
    body[size_at] = 3;
    let asset = Asset::parse(&header, &body).expect("ресурс читается");
    let mut texts = Vec::new();
    visit(&asset, &asset.objects[0], &mut |line| {
        texts.push(line.text.to_owned());
        None
    });
    assert!(texts.contains(&"Let us go.".to_owned()));
}

#[test]
fn damaged_resources_are_refused() {
    let (header, body) = asset();
    assert!(Asset::parse(&header[..header.len() - 1], &body).is_none());
    assert!(Asset::parse(&header, &body[..10]).is_none());
    // Unreal Engine 5 описывает ресурсы иначе.
    let mut newer = header;
    newer[4..8].copy_from_slice(&(-8_i32).to_le_bytes());
    assert!(Asset::parse(&newer, &body).is_none());
    assert!(Reader::new(&[]).count().is_none());
}

/// Архив для проверки всего пути в `ugt-localization-builder`. Запускается
/// вручную, когда формат примера меняется.
#[test]
#[ignore = "переписывает tests/data"]
fn write_sample() {
    let (files, _) = game(4);
    std::fs::write("tests/data/game.pak", &files.0[PAK]).expect("файл пишется");
}
