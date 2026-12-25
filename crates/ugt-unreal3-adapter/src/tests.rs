//! Проверка на игре, собранной по кусочкам: текст, меню и два вида шрифтов.

use std::fs;
use std::path::Path;

use super::*;
use crate::package::Package;

const TEXT: &str = "HeroGame/Localization/INT/Hero.int";
const MENU: &str = "HeroGame/Localization/INT/GFxUI.int";
const FONT_PACKAGE: &str = "HeroGame/Content/UI_Fonts.upk";

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("папка есть")).expect("папка создаётся");
    fs::write(path, bytes).expect("файл пишется");
}

fn int(value: usize) -> [u8; 4] {
    u32::try_from(value).expect("число мало").to_le_bytes()
}

const NAMES: [&str; 9] = [
    "None",
    "Characters",
    "ArrayProperty",
    "Font",
    "SwfMovie",
    "F_Main",
    "F_Main_TUR",
    "Core",
    "movie",
];

/// Нарисованный шрифт: 256 букв, а у русского ещё и таблица мест.
fn drawn_font(is_russian: bool) -> Vec<u8> {
    let count = if is_russian { 0x450 } else { 256 };
    let mut bytes = vec![7, 0, 0, if is_russian { 1 } else { 2 }];
    for value in [1, 0, 2, 0, 4 + 21 * count, 0, count] {
        bytes.extend(int(value));
    }
    for index in 0..count {
        for value in [0, 0, 8 + index % 7, 12 + index % 3] {
            bytes.extend(int(value));
        }
        bytes.extend([0; 5]);
    }
    bytes.extend([0; 8]);
    bytes.extend(int(if is_russian { count } else { 0 }));
    if is_russian {
        for index in 0..u16::try_from(count).expect("букв мало") {
            bytes.extend(index.to_le_bytes());
            bytes.extend(index.to_le_bytes());
        }
    }
    bytes
}

/// Меню Scaleform с шрифтами `Plain` и `Rich`: русские буквы есть во втором.
fn movie() -> Vec<u8> {
    let mut body = vec![0; 5];
    for (name, codes) in [("Plain", 0x41..=0x5A_u16), ("Rich", 0x410..=0x44F)] {
        let mut tag = vec![1, 0];
        tag.extend(name.as_bytes());
        tag.extend([0; 11]);
        tag.extend(int(codes.clone().count()));
        tag.extend(int(0));
        for code in codes {
            tag.extend(code.to_le_bytes());
            tag.extend([0; 6]);
        }
        body.extend(((1005_u16 << 6) | 63).to_le_bytes());
        body.extend(int(tag.len()));
        body.extend(tag);
    }
    body.extend([0; 2]);
    let mut bytes = vec![0; 12];
    bytes.extend(b"GFX\x08");
    bytes.extend(int(body.len() + 8));
    bytes.extend(body);
    bytes
}

fn package(resources: &[(usize, usize, Vec<u8>)]) -> Vec<u8> {
    const HEAD: usize = 12 + 4 + 5 + 4 + 28 + 32 + 4 + 8 + 8;
    let mut names = Vec::new();
    for name in NAMES {
        names.extend(int(name.len() + 1));
        names.extend(name.as_bytes());
        names.extend([0; 9]);
    }
    let mut imports = Vec::new();
    for class in [3, 4] {
        for value in [7, 0, 7, 0, 0, class, 0] {
            imports.extend(int(value));
        }
    }
    let mut start = HEAD + names.len() + imports.len() + 68 * resources.len();
    let mut exports = Vec::new();
    let mut data = Vec::new();
    for (class, name, bytes) in resources {
        exports.extend((-i32::try_from(*class).expect("номер мал") - 1).to_le_bytes());
        for value in [0, 0, *name, 0, 0, 0, 0, bytes.len(), start] {
            exports.extend(int(value));
        }
        exports.extend([0; 28]);
        start += bytes.len();
        data.extend(bytes);
    }
    let mut out = Vec::new();
    for value in [0x9E2A_83C1, 867, 0, 5] {
        out.extend(int(value));
    }
    out.extend(b"None\0");
    for value in [
        0,
        NAMES.len(),
        HEAD,
        resources.len(),
        HEAD + names.len() + imports.len(),
        2,
        HEAD + names.len(),
        0,
    ] {
        out.extend(int(value));
    }
    out.extend([0; 32 + 4 + 8 + 8]);
    assert_eq!(out.len(), HEAD);
    [out, names, imports, exports, data].concat()
}

fn game() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("временная папка");
    let root = dir.path();
    write(root, "Binaries/Win32/Hero.exe", b"");
    write(
        root,
        "Engine/Localization/INT/Engine.int",
        b"[A]\nB=Engine text",
    );
    write(
        root,
        TEXT,
        b"[Menu]\r\nPlay=\"New %MODE% game\"\r\nIsOn=True\r\n",
    );
    write(
        root,
        MENU,
        b"[Fonts]\r\nBody=Plain,normal\r\nOther=Unseen,bold\r\n[Say]\r\nHi=Hello there\r\n",
    );
    write(
        root,
        "HeroGame/Localization/INT/EULA.int",
        b"[A]\nB=Agree to this",
    );
    write(root, "HeroGame/Localization/DEU/Hero.deu", b"[A]\nB=Hallo");
    let fonts = package(&[(0, 5, drawn_font(false)), (0, 6, drawn_font(true))]);
    write(root, FONT_PACKAGE, &fonts);
    write(
        root,
        "HeroGame/CookedPC/Startup.upk",
        &lzo::pack(&package(&[(1, 8, movie())])),
    );
    dir
}

fn resources(findings: &EngineFindings) -> Vec<TextResource> {
    findings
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

fn inspect(root: &Path) -> EngineFindings {
    Unreal3Adapter
        .inspect(root)
        .expect("папка читается")
        .expect("это Unreal 3")
}

#[test]
fn text_and_fonts_are_replaced_together() {
    let dir = game();
    let found = inspect(dir.path());
    assert_eq!(found.blocker, None);
    assert_eq!(found.languages, ["en", "DEU"]);
    assert_eq!(found.exe_name.as_deref(), Some("Binaries/Win32/Hero.exe"));
    let resources = resources(&found);
    let files = DiskFiles { root: dir.path() };
    let strings = Unreal3Adapter
        .extract(&files, &resources)
        .expect("текст читается");
    let texts: Vec<_> = strings.iter().map(|string| string.text.as_str()).collect();
    assert_eq!(texts, ["Hello there", "New {%MODE%} game"]);

    let translations =
        Translations::from([(strings[1].id.clone(), "Новая игра {%MODE%}".to_owned())]);
    let built = Unreal3Adapter
        .build(&files, &resources, &translations)
        .expect("файлы собираются");
    Unreal3Adapter
        .validate(&files, &resources, &built)
        .expect("изменился только текст");
    let file = |path: &str| {
        let file = built.iter().find(|file| file.relative_path == path);
        &file.expect("файл собран").bytes
    };
    let line = Text::parse(file(TEXT)).section("Menu").swap_remove(0).1;
    assert_eq!(line, "\"Новая игра %MODE%\"");
    let fonts = Text::parse(file(MENU)).section(FONTS);
    assert_eq!(fonts[0].1, "Rich,normal");
    assert_eq!(fonts[1].1, "Unseen,bold");
    let package = Package::parse(file(FONT_PACKAGE).clone()).expect("архив читается");
    assert!(
        !fonts::can_replace(&package),
        "во всех шрифтах есть русские буквы"
    );

    let mut broken = built.clone();
    let position = broken
        .iter()
        .position(|file| file.relative_path == TEXT)
        .expect("файл собран");
    broken[position].bytes = Text::parse(b"[Menu]\r\nPlay=\"A\"\r\nIsOn=False\r\n").into_bytes();
    assert!(
        Unreal3Adapter
            .validate(&files, &resources, &broken)
            .is_err()
    );
}

#[test]
fn speaker_is_known_from_the_name_of_the_line() {
    let speaker = |key: &str| {
        let string = SourceString {
            id: id(TEXT, key),
            text: String::new(),
            context: None,
        };
        Unreal3Adapter.speaker(&string).map(str::to_owned)
    };
    assert_eq!(
        speaker("vo_ep11_echo_jack/Subtitles[0]").as_deref(),
        Some("jack")
    );
    for nobody in [
        "vo_mumble_04/Subtitles[0]",
        "Menu_Main/Play",
        "Menu/Subtitles[0]",
    ] {
        assert_eq!(speaker(nobody), None);
    }
}

#[test]
fn nothing_is_changed_without_translations() {
    let dir = game();
    let resources = resources(&inspect(dir.path()));
    let files = DiskFiles { root: dir.path() };
    let built = Unreal3Adapter
        .build(&files, &resources, &Translations::new())
        .expect("файлы собираются");
    assert_eq!(built, []);
}

#[test]
fn unsuitable_games_are_refused_with_a_reason() {
    let dir = game();
    write(dir.path(), "HeroGame/Localization/RUS/Hero.rus", b"");
    let found = inspect(dir.path());
    assert!(found.has_russian && found.blocker.is_some());

    let dir = game();
    fs::remove_file(dir.path().join(FONT_PACKAGE)).expect("файл удаляется");
    assert_eq!(inspect(dir.path()).blocker, None, "шрифт есть в меню");
    fs::remove_dir_all(dir.path().join("HeroGame/CookedPC")).expect("папка удаляется");
    assert!(
        inspect(dir.path())
            .blocker
            .is_some_and(|reason| reason.contains("шрифт"))
    );

    fs::remove_dir_all(dir.path().join("Engine")).expect("папка удаляется");
    assert_eq!(
        Unreal3Adapter.inspect(dir.path()).expect("папка читается"),
        None
    );
}

/// Borderlands 2 с изменённым архивом из своего списка не запускается.
#[test]
fn archive_checked_by_the_game_is_left_alone() {
    let dir = game();
    let mut program = b"MZ\x01\x02other.upk\0".to_vec();
    program.extend([7; 20]);
    program.extend(b"ui_fonts.upk\0");
    program.extend([9; 20]);
    write(dir.path(), "Binaries/Win32/Hero.exe", &program);
    let found = inspect(dir.path());
    assert_eq!(found.blocker, None, "шрифт есть в меню");
    assert!(
        !found
            .text_files
            .iter()
            .any(|(_, format)| *format == TextFormat::UnrealFonts)
    );
}

/// С этой пометкой Borderlands 2 искала шрифт в прежнем архиве и не рисовала
/// субтитры вовсе.
#[test]
fn archive_with_a_new_name_keeps_its_own_resources() {
    let plain = package(&[(0, 5, drawn_font(false)), (1, 8, movie())]);
    let place = |bytes: &[u8]| {
        let package = Package::parse(bytes.to_vec()).expect("архив читается");
        package.exports("Font")[0].record + 8
    };
    let mut required = plain.clone();
    required[place(&plain)] = 1;
    let changed = Package::parse(lzo::pack(&required)).and_then(Package::standalone);
    assert_eq!(changed.expect("архив читается").bytes, plain);
}
