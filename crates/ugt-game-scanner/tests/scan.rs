use std::fs;
use std::path::{Path, PathBuf};

use ugt_asset_extractor::unity::{Row, StringTable, samples};
use ugt_core::{Architecture, Engine, ScriptingBackend, Support, TextFormat};
use ugt_game_scanner::{KnownEngines, ScanError, Scanner};
use ugt_gamemaker_adapter::GameMakerAdapter;
use ugt_godot_adapter::GodotAdapter;
use ugt_rpgmaker_adapter::RpgMakerAdapter;
use ugt_unity_adapter::UnityAdapter;
use ugt_unreal_adapter::UnrealAdapter;
use ugt_unreal3_adapter::Unreal3Adapter;

fn scanner() -> Scanner {
    Scanner::new(vec![
        Box::new(RpgMakerAdapter),
        Box::new(UnrealAdapter),
        Box::new(GodotAdapter),
        Box::new(GameMakerAdapter),
        Box::new(UnityAdapter),
        Box::new(Unreal3Adapter),
        Box::new(KnownEngines),
    ])
}

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("у файла есть папка")).expect("папка создаётся");
    fs::write(path, bytes).expect("файл пишется");
}

/// Заголовок exe без кода: запустить такой файл нельзя.
fn exe(machine: u16) -> Vec<u8> {
    let mut bytes = vec![0; 64];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60] = 64;
    bytes.extend(b"PE\0\0");
    bytes.extend(machine.to_le_bytes());
    bytes
}

fn rpg_maker_game(root: &Path) {
    write(root, "Game.exe", &exe(0x8664));
    write(root, "notification_helper.exe", &[0; 5000]);
    write(
        root,
        "www/js/rpg_core.js",
        b"Utils.RPGMAKER_VERSION = \"1.6.1\";",
    );
    write(
        root,
        "www/data/Items.json",
        br#"[null,{"name":"Potion","description":"Heals 50 HP","note":"<tag>"}]"#,
    );
}

fn unity_game(root: &Path, libraries: &[&str]) {
    write(root, "Quest.exe", &exe(0x014C));
    write(root, "UnityCrashHandler32.exe", &[0; 5000]);
    write(
        root,
        "Quest_Data/globalgamemanagers",
        b"\0\0\x002021.3.4f1\0\0",
    );
    write(root, "Quest_Data/app.info", b"Studio\nThe Quest\n");
    write(root, "Quest_Data/Managed/Assembly-CSharp.dll", b"code");
    for library in libraries {
        write(root, &format!("Quest_Data/Managed/{library}"), b"");
    }
}

#[test]
fn rpg_maker_game_is_translated_through_files() {
    let dir = tempfile::tempdir().expect("временная папка");
    rpg_maker_game(dir.path());

    let report = scanner().scan(dir.path()).expect("игра читается");
    assert_eq!(report.engine, Engine::RpgMakerMv);
    assert_eq!(report.exe_path, dir.path().join("Game.exe"));
    assert_eq!(report.architecture, Some(Architecture::X64));
    assert_eq!(report.support, Support::Files);
    assert_eq!(report.text_lines, Some(2));
    assert_eq!(report.text_resources.len(), 1);
    assert_eq!(
        report.text_resources[0].relative_path,
        "www/data/Items.json"
    );
    assert_eq!(report.text_resources[0].format, TextFormat::RpgMakerData);
    // Названия в игре нет, поэтому берётся имя папки.
    assert_eq!(
        Some(report.title.as_str()),
        dir.path().file_name().and_then(|n| n.to_str())
    );
}

#[test]
fn offline_unity_game_is_translated_by_plugin_and_online_is_not() {
    let dir = tempfile::tempdir().expect("временная папка");
    unity_game(dir.path(), &["UnityEngine.dll"]);
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert_eq!(report.engine, Engine::Unity);
    assert_eq!(report.engine_version.as_deref(), Some("2021.3.4f1"));
    assert_eq!(report.scripting_backend, Some(ScriptingBackend::Mono));
    assert_eq!(report.architecture, Some(Architecture::X86));
    assert_eq!(report.title, "The Quest");
    assert_eq!(report.exe_path, dir.path().join("Quest.exe"));
    assert_eq!(report.support, Support::Plugin);

    write(dir.path(), "Quest_Data/Managed/Mirror.dll", b"");
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert_eq!(report.online, ["Mirror"]);
    assert!(matches!(report.support, Support::None { .. }));
}

/// Unity 2019 кладёт эту библиотеку в каждую новую игру.
#[test]
fn unused_default_network_library_does_not_make_the_game_online() {
    const LIBRARY: &str = "com.unity.multiplayer-hlapi.Runtime";
    let dir = tempfile::tempdir().expect("временная папка");
    unity_game(dir.path(), &["UnityEngine.dll"]);
    let own = format!("\0{LIBRARY}\0");
    let path = format!("Quest_Data/Managed/{LIBRARY}.dll");
    write(dir.path(), &path, own.as_bytes());
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert!(report.online.is_empty());
    assert_eq!(report.support, Support::Plugin);

    let code = format!("code\0mscorlib{own}");
    write(
        dir.path(),
        "Quest_Data/Managed/Assembly-CSharp.dll",
        code.as_bytes(),
    );
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert_eq!(report.online, ["Unity HLAPI"]);
    assert!(matches!(report.support, Support::None { .. }));
}

#[test]
fn unity_string_tables_are_found_with_languages() {
    let dir = tempfile::tempdir().expect("временная папка");
    unity_game(dir.path(), &[]);
    for (language, locale) in [("english(en)", "en"), ("russian(ru)", "ru")] {
        let table = StringTable {
            name: "Menu".to_owned(),
            locale: locale.to_owned(),
            rows: ["Play", "...", "Settings"]
                .iter()
                .zip(1..)
                .map(|(text, id)| Row {
                    id,
                    text: (*text).to_owned(),
                })
                .collect(),
        };
        write(
            dir.path(),
            &format!(
                "Quest_Data/StreamingAssets/aa/StandaloneWindows64/localization-string-tables-{language}_assets_all.bundle"
            ),
            &samples::bundle(&[table], true),
        );
    }
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert_eq!(report.languages, ["english(en)", "russian(ru)"]);
    assert!(report.has_russian);
    // Переводить есть что только в английской таблице, и «...» не считается.
    assert_eq!(report.text_resources.len(), 1);
    assert_eq!(report.text_lines, Some(2));
    assert_eq!(report.support, Support::Plugin);
    assert!(!report.is_outdated());

    // Непонятный бандл не мешает переводить игру модом.
    write(
        dir.path(),
        &report.text_resources[0].relative_path,
        b"UnityFS\0broken",
    );
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert_eq!(report.languages.len(), 2);
    assert!(report.text_resources.is_empty());
    assert_eq!(report.support, Support::Plugin);
}

#[test]
fn unity_game_with_text_in_a_file_is_translated_through_files() {
    let dir = tempfile::tempdir().expect("временная папка");
    unity_game(dir.path(), &["Mirror.dll"]);
    let folder = "Quest_Data/StreamingAssets/Localization";
    write(
        dir.path(),
        &format!("{folder}/en.json"),
        br#"{"play":"Play","quit":"Quit","font":"Arial"}"#,
    );
    write(
        dir.path(),
        &format!("{folder}/fr.json"),
        br#"{"play":"Jouer"}"#,
    );
    write(dir.path(), &format!("{folder}/notes.json"), b"not json");
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert_eq!(report.text_resources.len(), 1);
    assert_eq!(report.text_resources[0].format, TextFormat::Json);
    assert_eq!(report.text_lines, Some(2));
    assert_eq!(report.support, Support::Files);
}

#[test]
fn encrypted_il2cpp_code_is_not_supported() {
    let dir = tempfile::tempdir().expect("временная папка");
    let metadata = "Quest_Data/il2cpp_data/Metadata/global-metadata.dat";
    write(dir.path(), "Quest.exe", &exe(0x8664));
    write(dir.path(), "GameAssembly.dll", b"code");
    write(
        dir.path(),
        "Quest_Data/data.unity3d",
        b"UnityFS\x005.x.x\x006000.0.1f1\0",
    );

    let report = scanner().scan(dir.path()).expect("игра читается");
    assert!(matches!(report.support, Support::None { reason } if reason.contains("спрятал")));

    write(dir.path(), metadata, b"\xAF\x1B\xB1\xFAmscorlib.dll\0");
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert_eq!(report.scripting_backend, Some(ScriptingBackend::Il2cpp));
    assert_eq!(report.support, Support::Plugin);

    write(dir.path(), metadata, b"encrypted");
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert!(matches!(report.support, Support::None { reason } if reason.contains("зашифрован")));
}

#[test]
fn anticheat_blocks_every_mode() {
    let dir = tempfile::tempdir().expect("временная папка");
    rpg_maker_game(dir.path());
    write(dir.path(), "EasyAntiCheat/EasyAntiCheat_EOS_Setup.exe", b"");
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert_eq!(report.anticheat, ["Easy Anti-Cheat"]);
    assert!(matches!(report.support, Support::None { .. }));
}

#[test]
fn fingerprint_follows_content_and_not_location() {
    let first = tempfile::tempdir().expect("временная папка");
    let second = tempfile::tempdir().expect("временная папка");
    rpg_maker_game(first.path());
    rpg_maker_game(second.path());
    let fingerprint = |dir: &Path| scanner().scan(dir).expect("игра читается").fingerprint;

    let original = fingerprint(first.path());
    assert_eq!(original.len(), 64);
    assert_eq!(original, fingerprint(second.path()));

    write(second.path(), "www/save/file1.rpgsave", b"save");
    assert_eq!(original, fingerprint(second.path()), "сохранения не влияют");

    write(
        second.path(),
        "www/data/Items.json",
        br#"[null,{"name":"Elixir"}]"#,
    );
    assert_ne!(original, fingerprint(second.path()));
}

#[test]
fn unknown_game_gets_a_reason_and_wrong_paths_get_errors() {
    let dir = tempfile::tempdir().expect("временная папка");
    assert!(matches!(
        scanner().scan(dir.path()),
        Err(ScanError::NoExecutable(_))
    ));

    write(dir.path(), "other.exe", b"not a real exe");
    write(dir.path(), "readme.txt", b"");
    let report = scanner()
        .scan(&dir.path().join("other.exe"))
        .expect("игра читается");
    assert_eq!(report.engine, Engine::Unknown);
    assert_eq!(report.architecture, None);
    assert!(matches!(report.support, Support::None { .. }));

    assert!(matches!(
        scanner().scan(&dir.path().join("readme.txt")),
        Err(ScanError::NotExecutable)
    ));
    assert!(matches!(
        scanner().scan(&PathBuf::from("Z:\\нет такой папки")),
        Err(ScanError::NotFound(_))
    ));
}

#[test]
fn unknown_game_in_deep_folders_is_found_unless_there_are_several() {
    let dir = tempfile::tempdir().expect("временная папка");
    write(dir.path(), "Binaries/Redist/amdcpusetup.exe", b"");
    write(dir.path(), "Binaries/Win32/Borderlands.exe", b"");
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert!(report.exe_path.ends_with("Win32/Borderlands.exe"));
    assert!(matches!(report.support, Support::None { reason } if reason.contains("не распознан")));

    write(dir.path(), "Other/bin/other.exe", b"");
    assert!(matches!(
        scanner().scan(dir.path()),
        Err(ScanError::NoExecutable(_))
    ));
}

#[test]
fn engines_are_named_even_when_the_game_is_refused() {
    for (file, bytes, engine) in [
        ("RPG_RT.ldb", &b"LcfDataBase"[..], Engine::RpgMaker2000),
        ("data.win", b"FORM", Engine::GameMaker),
        ("Game.pck", b"GDPC....", Engine::Godot),
        ("Game/Content/Paks/Game.pak", b"", Engine::Unreal),
        ("Game.pck", b"other", Engine::Unknown),
    ] {
        let dir = tempfile::tempdir().expect("временная папка");
        write(dir.path(), "Game.exe", b"");
        write(dir.path(), file, bytes);
        let report = scanner().scan(dir.path()).expect("игра читается");
        assert_eq!(report.engine, engine, "{file}");
        assert!(matches!(report.support, Support::None { .. }));
    }
}

#[test]
fn engines_without_support_are_named_and_russian_is_noticed() {
    let refusal = |files: &[&str]| {
        let dir = tempfile::tempdir().expect("временная папка");
        write(dir.path(), "Game.exe", b"");
        for file in files {
            write(dir.path(), file, b"");
        }
        let report = scanner().scan(dir.path()).expect("игра читается");
        let Support::None { reason } = report.support else {
            panic!("такую игру UGT не переводит");
        };
        assert_eq!(report.engine, Engine::Other);
        (report.engine_name.expect("название известно"), reason)
    };
    let (name, reason) = refusal(&["base.scs", "core.scs"]);
    assert_eq!(name, "Prism3D");
    assert!(reason.contains("пока не умеет"));
    let (name, reason) = refusal(&["game/dota/gameinfo.gi", "game/core/pak01_dir.vpk"]);
    assert_eq!(name, "Source 2");
    assert!(reason.contains("VAC"));
    let (_, reason) = refusal(&["resources/Text_RU.arc", "database/database.arz"]);
    assert!(reason.contains("уже есть русский"));
}

#[test]
fn unreal_3_game_is_recognized_and_its_program_is_found() {
    let dir = tempfile::tempdir().expect("временная папка");
    write(dir.path(), "Binaries/Tool.exe", b"");
    write(dir.path(), "Binaries/Win32/Small.exe", b"1");
    write(dir.path(), "Binaries/Win32/Hero.exe", b"123");
    write(dir.path(), "Engine/Localization/INT/Engine.int", b"");
    write(
        dir.path(),
        "HeroGame/Localization/INT/Hero.int",
        b"[A]\nB=Hello there",
    );
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert_eq!(report.engine, Engine::Unreal3);
    assert_eq!(report.text_lines, Some(1));
    assert!(report.exe_path.ends_with("Hero.exe"));
    // Русских букв взять негде: обещать перевод нельзя.
    assert!(matches!(report.support, Support::None { reason } if reason.contains("шрифт")));
    let again = scanner().scan(&report.exe_path).expect("игра читается");
    assert_eq!(again.install_path, report.install_path);
}

#[test]
fn main_program_is_named_like_the_folder() {
    let dir = tempfile::tempdir().expect("временная папка");
    let root = dir.path().join("Grim Dawn");
    write(&root, "Editor.exe", b"123456");
    write(&root, "GrimDawn.exe", b"1");
    let report = scanner().scan(&root).expect("игра читается");
    assert!(report.exe_path.ends_with("GrimDawn.exe"));
}

#[test]
fn unreal_game_without_a_launcher_is_recognized() {
    let dir = tempfile::tempdir().expect("временная папка");
    write(dir.path(), "Tale/Content/Paks/Tale.pak", b"");
    write(
        dir.path(),
        "Tale/Binaries/Win64/Tale-Win64-Shipping.exe",
        b"",
    );
    let report = scanner().scan(dir.path()).expect("игра читается");
    assert_eq!(report.engine, Engine::Unreal);
    assert!(report.exe_path.ends_with("Tale-Win64-Shipping.exe"));
    let again = scanner().scan(&report.exe_path).expect("игра читается");
    assert_eq!(
        (again.engine, again.install_path),
        (Engine::Unreal, report.install_path)
    );
}

#[test]
fn game_is_found_inside_the_chosen_folder() {
    let dir = tempfile::tempdir().expect("временная папка");
    let chosen = dir.path().join("Моя игра v1.2");
    write(&chosen, "readme.txt", b"");
    write(&chosen, "docs/viewer.exe", b"");
    let inner = chosen.join("files/game");
    unity_game(&inner, &[]);
    let report = scanner().scan(&chosen).expect("игра находится");
    assert_eq!(report.engine, Engine::Unity);
    assert_eq!(report.install_path, inner);
}

#[test]
fn game_behind_its_launcher_is_found() {
    let dir = tempfile::tempdir().expect("временная папка");
    let root = dir.path();
    write(root, "Quest Launcher.exe", &exe(0x014C));
    write(
        root,
        "Quest Launcher_Data/globalgamemanagers",
        b"\0\0\x002021.3.4f1\0\0",
    );
    write(
        root,
        "Quest Launcher_Data/Managed/Assembly-CSharp.dll",
        b"code",
    );
    let launcher = root.join("Quest Launcher.exe");
    // Самой игры нет: переводить можно только то, что есть.
    let alone = scanner().scan(root).expect("папка проверяется");
    assert_eq!(alone.exe_path, launcher);

    let inner = root.join("GameBin");
    unity_game(&inner, &[]);
    for chosen in [root, &launcher, &inner, &inner.join("Quest.exe")] {
        let report = scanner().scan(chosen).expect("папка проверяется");
        assert_eq!(report.exe_path, inner.join("Quest.exe"), "{chosen:?}");
        assert_eq!(report.install_path, inner);
        assert_eq!(report.title, "The Quest");
    }
}

#[test]
fn engine_is_known_when_the_program_deep_inside_is_chosen() {
    for (exe, signs, engine) in [
        (
            "game/bin/win64/cs2.exe",
            &["game/csgo/gameinfo.gi", "game/core/pak01_dir.vpk"][..],
            "Source 2",
        ),
        (
            "bin/win_x64/eurotrucks2.exe",
            &["base.scs", "core.scs"],
            "Prism3D",
        ),
        (
            "ph_ft/work/bin/x64/DyingLight.exe",
            &["ph_ft/source/data0.pak"],
            "Chrome Engine",
        ),
        // Приметы видно только в глубине.
        (
            "Game/game.exe",
            &["Game/Data0.bdt"],
            "собственный (FromSoftware)",
        ),
    ] {
        for library in ["steamapps/common", "Games"] {
            let dir = tempfile::tempdir().expect("временная папка");
            let root = dir.path().join(library).join("Игра");
            for file in signs.iter().chain([&exe, &"game/bin/win64/vconsole2.exe"]) {
                write(&root, file, b"");
            }
            // Большая консоль разработчика не должна сойти за игру.
            write(&root, "game/bin/win64/vconsole2.exe", b"1234");
            for path in [root.clone(), root.join(exe)] {
                let report = scanner().scan(&path).expect("игра читается");
                assert_eq!(report.engine_name.as_deref(), Some(engine), "{exe}");
                assert_eq!(report.install_path, root, "{exe}");
                assert_eq!(report.title, "Игра");
                assert_eq!(report.exe_path, root.join(exe));
            }
        }
    }
}

#[test]
fn game_ugt_translates_wins_over_deep_signs() {
    let dir = tempfile::tempdir().expect("временная папка");
    let chosen = dir.path().join("Сборка");
    write(&chosen, "launcher/launcher.exe", b"");
    write(&chosen, "launcher/resources/app.asar", b"");
    write(&chosen, "old/data/startpos.esf", b"");
    unity_game(&chosen.join("files/game"), &[]);
    let report = scanner().scan(&chosen).expect("игра читается");
    assert_eq!(report.engine, Engine::Unity);

    fs::remove_dir_all(chosen.join("files")).expect("папка удаляется");
    let report = scanner().scan(&chosen).expect("игра читается");
    assert_eq!(report.engine_name.as_deref(), Some("Warscape"));
}

#[test]
fn neighbour_game_does_not_lend_its_engine() {
    let dir = tempfile::tempdir().expect("временная папка");
    let games = dir.path().join("Games");
    write(&games, "Truck/base.scs", b"");
    write(&games, "Truck/core.scs", b"");
    write(&games, "Other/bin/other.exe", b"");
    write(&games, "Other/data.bin", b"");
    let exe = games.join("Other/bin/other.exe");
    let report = scanner().scan(&exe).expect("игра читается");
    assert_eq!(report.engine, Engine::Unknown);
    assert_eq!(report.install_path, games.join("Other"));
}
