use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};
use ugt_backup::{BackupError, create, ensure_writable, install, is_intact, restore};
use ugt_core::{Backup, BuiltFile};

fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}

fn built(path: &str, text: &str) -> BuiltFile {
    BuiltFile {
        relative_path: path.to_owned(),
        bytes: text.as_bytes().to_vec(),
    }
}

fn read(root: &Path, path: &str) -> String {
    fs::read_to_string(root.join(path)).expect("файл читается")
}

/// Папка игры с двумя файлами и папка для копии.
fn game() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("временная папка");
    let (root, copies) = (dir.path().join("игра"), dir.path().join("копия"));
    fs::create_dir_all(root.join("data")).expect("папка создаётся");
    fs::write(root.join("data/a.json"), "a").expect("файл пишется");
    fs::write(root.join("data/b.json"), "b").expect("файл пишется");
    (dir, root, copies)
}

fn originals(path: &str) -> Option<String> {
    Some(hash(
        path.trim_start_matches("data/").trim_end_matches(".json"),
    ))
}

fn installed(root: &Path, copies: &Path) -> Backup {
    let files = [built("data/a.json", "А"), built("data/b.json", "Б")];
    let backup = create(copies, root, &files, originals).expect("копия создаётся");
    install(root, &files, &backup).expect("перевод ставится");
    backup
}

#[test]
fn installation_and_restore_are_a_full_circle() {
    let (_dir, root, copies) = game();
    let backup = installed(&root, &copies);
    assert_eq!(read(&root, "data/a.json"), "А");
    assert!(is_intact(&root, &backup).expect("файлы читаются"));

    let restored = restore(&root, &backup).expect("оригинал возвращается");
    assert_eq!(restored.left_alone, [""; 0]);
    assert_eq!(read(&root, "data/a.json"), "a");
    assert_eq!(read(&root, "data/b.json"), "b");
    let names = fs::read_dir(root.join("data"))
        .expect("папка читается")
        .count();
    assert_eq!(names, 2, "лишних файлов не осталось");
    restore(&root, &backup).expect("повторный возврат безвреден");
}

#[test]
fn updated_file_is_not_overwritten_by_old_original() {
    let (_dir, root, copies) = game();
    let backup = installed(&root, &copies);
    fs::write(root.join("data/a.json"), "новая версия").expect("файл пишется");
    assert!(!is_intact(&root, &backup).expect("файлы читаются"));

    let restored = restore(&root, &backup).expect("оригинал возвращается");
    assert_eq!(restored.left_alone, ["data/a.json"]);
    assert_eq!(read(&root, "data/a.json"), "новая версия");
    assert_eq!(read(&root, "data/b.json"), "b");
}

#[test]
fn missing_file_returns_unless_the_game_was_updated() {
    let (_dir, root, copies) = game();
    let backup = installed(&root, &copies);
    fs::remove_file(root.join("data/a.json")).expect("файл удаляется");
    assert!(!is_intact(&root, &backup).expect("файлы читаются"));
    restore(&root, &backup).expect("оригинал возвращается");
    assert_eq!(read(&root, "data/a.json"), "a");

    fs::remove_file(root.join("data/a.json")).expect("файл удаляется");
    fs::write(root.join("data/b.json"), "новая версия").expect("файл пишется");
    let restored = restore(&root, &backup).expect("оригинал возвращается");
    assert_eq!(restored.left_alone, ["data/b.json"]);
    assert!(!root.join("data/a.json").exists());
}

#[test]
fn damaged_copy_stops_restore_before_any_change() {
    let (_dir, root, copies) = game();
    let backup = installed(&root, &copies);
    fs::write(copies.join("files/data/b.json"), "порча").expect("файл пишется");
    assert!(matches!(
        restore(&root, &backup),
        Err(BackupError::DamagedCopy(_))
    ));
    assert_eq!(read(&root, "data/a.json"), "А");
}

#[test]
fn file_changed_after_translation_is_not_replaced() {
    let (_dir, root, copies) = game();
    fs::write(root.join("data/a.json"), "другое").expect("файл пишется");
    let result = create(&copies, &root, &[built("data/a.json", "А")], originals);
    assert!(matches!(result, Err(BackupError::Changed(_))));
}

#[test]
fn failed_installation_returns_already_replaced_files() {
    let (_dir, root, copies) = game();
    let files = [built("data/a.json", "А"), built("data/b.json", "Б")];
    let backup = create(&copies, &root, &files, originals).expect("копия создаётся");
    // На месте временного файла стоит папка, поэтому второй файл не запишется.
    fs::create_dir(root.join("data/b.json.ugt-new")).expect("папка создаётся");
    assert!(install(&root, &files, &backup).is_err());
    assert_eq!(read(&root, "data/a.json"), "a");
    assert_eq!(read(&root, "data/b.json"), "b");
}

#[test]
fn paths_outside_the_game_are_refused() {
    let (_dir, root, copies) = game();
    for path in ["../a.json", "C:\\a.json", "/a.json", ""] {
        let result = create(&copies, &root, &[built(path, "А")], originals);
        assert!(matches!(result, Err(BackupError::UnsafePath(_))), "{path}");
    }
}

#[test]
fn created_files_are_removed_and_foreign_ones_are_not_replaced() {
    let (_dir, root, copies) = game();
    let files = [built("mods/deep/a.dll", "мод"), built("mods/b.dll", "мод")];
    let backup = create(&copies, &root, &files, |_| None).expect("копия создаётся");
    install(&root, &files, &backup).expect("файлы создаются");
    assert!(is_intact(&root, &backup).expect("файлы читаются"));
    fs::write(root.join("mods/чужой.dll"), "чужой").expect("файл пишется");
    fs::write(root.join("mods/b.dll"), "изменён").expect("файл пишется");

    let restored = restore(&root, &backup).expect("файлы убираются");
    assert_eq!(restored.left_alone, ["mods/b.dll"]);
    assert!(!root.join("mods/deep").exists(), "пустая папка убрана");
    assert_eq!(read(&root, "mods/чужой.dll"), "чужой");

    let occupied = [built("data/a.json", "мод")];
    let result = create(&copies, &root, &occupied, |_| None);
    assert!(matches!(result, Err(BackupError::Occupied(path)) if path == "data/a.json"));
}

/// По этому времени Unreal решает, не сбросить ли настройки игрока.
#[test]
fn settings_of_the_game_keep_their_time() {
    let (_dir, root, copies) = game();
    let path = root.join("data/a.ini");
    let time = || {
        let data = fs::metadata(&path).expect("файл есть");
        data.modified().expect("время известно")
    };
    fs::write(&path, "a").expect("файл пишется");
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    fs::File::options()
        .write(true)
        .open(&path)
        .and_then(|file| file.set_modified(old))
        .expect("время меняется");

    let files = [built("data/a.ini", "А")];
    let backup = create(&copies, &root, &files, |_| Some(hash("a"))).expect("копия создаётся");
    install(&root, &files, &backup).expect("перевод ставится");
    assert_eq!((read(&root, "data/a.ini").as_str(), time()), ("А", old));
    restore(&root, &backup).expect("оригинал возвращается");
    assert_eq!((read(&root, "data/a.ini").as_str(), time()), ("a", old));
}

#[test]
fn read_only_files_are_translated_and_stay_read_only() {
    let (_dir, root, copies) = game();
    let path = root.join("data/a.json");
    let mark = |read_only| {
        let mut permissions = fs::metadata(&path).expect("файл есть").permissions();
        permissions.set_readonly(read_only);
        fs::set_permissions(&path, permissions).expect("отметка ставится");
    };
    let is_marked = || {
        let metadata = fs::metadata(&path).expect("файл есть");
        metadata.permissions().readonly()
    };
    mark(true);
    let backup = installed(&root, &copies);
    assert_eq!(read(&root, "data/a.json"), "А");
    assert!(is_marked());
    restore(&root, &backup).expect("оригинал возвращается");
    assert_eq!(read(&root, "data/a.json"), "a");
    assert!(is_marked());
    mark(false);
}

#[test]
fn folder_is_checked_before_the_work() {
    let (_dir, root, _) = game();
    ensure_writable(&root).expect("писать можно");
    assert_eq!(fs::read_dir(&root).expect("папка читается").count(), 1);
    let error = ensure_writable(&root.join("нет такой")).expect_err("писать некуда");
    assert!(matches!(error, BackupError::ReadOnly { .. }), "{error}");
}
