//! Где на этом компьютере лежит игра. У каждого игрока она на своём диске и в
//! своей папке, поэтому искать её должна программа, а не человек.

use std::path::{Path, PathBuf};

use serde::Serialize;
use ugt_core::{Game, GameRepository, LocalizationStore, ScanReport, StorageError, same_title};
use ugt_database::Database;
use ugt_steam::same_path;

/// Игра, которая установлена, но в LDRUGT ещё не добавлена.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    pub title: String,
    pub path: PathBuf,
    /// Номер в Steam, если игра оттуда.
    #[serde(skip)]
    pub steam_id: Option<u32>,
}

/// Все установленные игры: из библиотек Steam на любых дисках и из списка
/// программ Windows.
pub fn all(steam: Option<&Path>) -> Vec<Place> {
    let mut places: Vec<_> = steam
        .map(ugt_steam::installed)
        .unwrap_or_default()
        .into_iter()
        .map(|game| Place {
            title: game.title,
            path: game.path,
            steam_id: Some(game.app_id),
        })
        .collect();
    for program in ugt_steam::programs() {
        if !places
            .iter()
            .any(|known| same_path(&known.path, &program.path))
        {
            places.push(Place {
                title: program.title,
                path: program.path,
                steam_id: None,
            });
        }
    }
    places
}

/// Место игры с таким номером в Steam, а если номера нет, с таким названием.
pub fn find<'a>(places: &'a [Place], steam_id: Option<u32>, title: &str) -> Option<&'a Place> {
    let by_number = places
        .iter()
        .find(|place| steam_id.is_some() && place.steam_id == steam_id);
    by_number.or_else(|| {
        places.iter().find(|place| {
            let folder = place.path.file_name().unwrap_or_default().to_string_lossy();
            let is_other = place.steam_id.is_some() && steam_id.is_some();
            !is_other && (same_title(&place.title, title) || same_title(&folder, title))
        })
    })
}

/// Игры больше нет, хотя сам диск на месте. Отключённый диск может вернуться,
/// поэтому про него этого сказать нельзя.
pub fn is_gone(database: &Database, game: &Game) -> bool {
    let has_disk = game
        .install_path
        .ancestors()
        .last()
        .is_some_and(Path::is_dir);
    has_disk
        && (!game.exe_path.is_file()
            || database
                .game_report(game.id)
                .is_ok_and(|report| ugt_game_scanner::only_leftovers(&report)))
}

/// Игры, которые есть на компьютере. Удалённые в список не попадают, но в базе
/// остаются: если игру поставят снова, её строки не придётся переводить заново.
pub fn present(
    database: &Database,
    places: impl FnOnce() -> Vec<Place>,
) -> Result<Vec<Game>, StorageError> {
    let mut games = known(database)?;
    if games.iter().any(|game| is_gone(database, game)) {
        follow_moved(database, &places())?;
        games = known(database)?;
        games.retain(|game| !is_gone(database, game));
    }
    Ok(games)
}

/// Все игры из базы. Та, перевод которой очистили, переведённой не считается,
/// даже если убрать его из файлов ещё не вышло.
pub fn known(database: &Database) -> Result<Vec<Game>, StorageError> {
    let mut games = database.list_games()?;
    for game in &mut games {
        if game.translated_at.is_some() && database.is_cleared(game.id)? {
            game.translated_at = None;
        }
    }
    Ok(games)
}

/// Находит игры, которые переехали на другой диск или в другую библиотеку, и
/// запоминает их новое место.
pub fn follow_moved(database: &Database, places: &[Place]) -> Result<(), StorageError> {
    let games = database.list_games()?;
    for game in games.iter().filter(|game| is_gone(database, game)) {
        let Some((root, exe)) = places.iter().find_map(|place| moved_to(game, &place.path)) else {
            continue;
        };
        if let Err(error) = relocate(database, game, &root, &exe) {
            // Например, игру на новом месте уже добавили отдельно.
            tracing::warn!(%error, title = game.title, "новое место игры не записано");
        }
    }
    Ok(())
}

/// Игра лежит в папке с тем же именем, и файл игры в ней там же.
fn moved_to(game: &Game, place: &Path) -> Option<(PathBuf, PathBuf)> {
    let name = place.file_name()?.to_string_lossy().to_lowercase();
    let before = game.install_path.ancestors().find(|folder| {
        folder
            .file_name()
            .is_some_and(|own| own.to_string_lossy().to_lowercase() == name)
    })?;
    // Без пересборки пустой остаток пути оставил бы в конце лишнюю черту.
    let root = place.join(game.install_path.strip_prefix(before).ok()?);
    let root = root.components().collect();
    let exe = place.join(game.exe_path.strip_prefix(before).ok()?);
    exe.is_file().then_some((root, exe))
}

/// Игра из списка, которая раньше лежала в другом месте: та же сборка или то же
/// название, а прежней папки уже нет.
pub fn before_move(games: &[Game], database: &Database, report: &ScanReport) -> Option<Game> {
    games
        .iter()
        .filter(|game| game.engine == report.engine && is_gone(database, game))
        .find(|game| {
            same_title(&game.title, &report.title)
                || database
                    .game_report(game.id)
                    .is_ok_and(|known| known.fingerprint == report.fingerprint)
        })
        .cloned()
}

/// Записывает новое место игры. Если перевод вместе с ней не переехал, он
/// считается снятым: на новом месте стоит оригинал.
pub fn relocate(
    database: &Database,
    game: &Game,
    root: &Path,
    exe: &Path,
) -> Result<(), StorageError> {
    let installation = database.installation(game.id)?;
    database.move_game(game.id, root, exe)?;
    if let Some(installation) = installation
        && !has_any_of(root, &installation.backup)
    {
        database.finish_installation(&installation)?;
    }
    tracing::info!(title = game.title, path = %root.display(), "игра найдена на новом месте");
    Ok(())
}

/// Стоит ли в папке хоть один файл перевода.
fn has_any_of(root: &Path, backup: &ugt_core::Backup) -> bool {
    backup.files.iter().any(|file| {
        let single = ugt_core::Backup {
            directory: backup.directory.clone(),
            files: vec![file.clone()],
        };
        ugt_backup::is_intact(root, &single).unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use ugt_core::{Backup, BackupFile, Engine, Support, TextFormat, TextResource};

    use super::*;

    fn place(title: &str, path: &str, steam_id: Option<u32>) -> Place {
        Place {
            title: title.to_owned(),
            path: PathBuf::from(path),
            steam_id,
        }
    }

    #[test]
    fn game_is_found_on_any_disk_by_number_or_title() {
        let places = [
            place("Quest", r"D:\Games\Quest", None),
            place(
                "Forest",
                r"E:\SteamLibrary\steamapps\common\Forest",
                Some(7),
            ),
            place("Quest", r"C:\Steam\steamapps\common\Quest", Some(9)),
        ];
        let path = |steam_id, title| {
            find(&places, steam_id, title).map(|place| place.path.display().to_string())
        };
        assert_eq!(
            path(Some(9), "Квест").as_deref(),
            Some(r"C:\Steam\steamapps\common\Quest")
        );
        assert_eq!(path(None, "quest").as_deref(), Some(r"D:\Games\Quest"));
        assert_eq!(path(Some(8), "Forest"), None, "в Steam это другая игра");
        assert_eq!(
            path(Some(8), "Quest v1.1").as_deref(),
            Some(r"D:\Games\Quest")
        );
        assert_eq!(path(None, "Castle"), None);
    }

    fn report(root: &Path) -> ScanReport {
        ScanReport {
            title: "Quest".to_owned(),
            install_path: root.to_path_buf(),
            exe_path: root.join("Quest.exe"),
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
                relative_path: "data/Items.json".to_owned(),
                format: TextFormat::RpgMakerData,
                sha256: "0".repeat(64),
                size_bytes: 1,
            }],
            text_lines: Some(1),
            fingerprint: "1".to_owned(),
            support: Support::Files,
        }
    }

    /// Игра с установленным переводом, папку которой потом перенесли.
    fn translated(root: &Path) -> (Database, Game) {
        let database = Database::open_in_memory().expect("база создаётся");
        fs::create_dir_all(root.join("data")).expect("папка создана");
        fs::write(root.join("Quest.exe"), "MZ").expect("файл записан");
        fs::write(root.join("data/Items.json"), "перевод").expect("файл записан");
        let game = database.add_game(&report(root)).expect("игра добавлена");
        let (version, _) = database.current_version(game.id).expect("сборка есть");
        let job = database.start_job(&version).expect("задача создана");
        let backup = Backup {
            directory: root.join("копия"),
            files: vec![BackupFile {
                relative_path: "data/Items.json".to_owned(),
                original_sha256: Some("0".repeat(64)),
                installed_sha256: ugt_sharing::checksum("перевод".as_bytes()),
            }],
        };
        database
            .save_installation(&version, &job, &backup)
            .expect("установка записана");
        (database, game)
    }

    #[test]
    fn game_with_a_cleared_translation_is_not_shown_as_translated() {
        let dir = tempfile::tempdir().expect("временная папка");
        let (database, game) = translated(dir.path());
        let is_shown = || {
            let games = present(&database, Vec::new).expect("список читается");
            games[0].translated_at.is_some()
        };
        assert!(is_shown());
        database.clear_memory(Some(game.id)).expect("стирается");
        assert!(!is_shown());
        database.forget_cleared(game.id).expect("записывается");
        assert!(is_shown(), "игру перевели заново");
    }

    #[test]
    fn moved_game_keeps_its_translation() {
        let dir = tempfile::tempdir().expect("временная папка");
        let old = dir.path().join("C").join("Quest");
        let new = dir.path().join("D").join("quest");
        let (database, game) = translated(&old);
        let places = [place("Quest", &new.display().to_string(), Some(1))];
        follow_moved(&database, &places).expect("проверка прошла");
        assert_eq!(database.game(game.id).expect("игра есть").install_path, old);

        fs::create_dir_all(dir.path().join("D")).expect("папка создана");
        fs::rename(&old, &new).expect("папка перенесена");
        follow_moved(&database, &places).expect("проверка прошла");
        let moved = database.game(game.id).expect("игра есть");
        // Сами пути сравниваются без учёта лишней черты, а здесь она важна.
        assert_eq!(moved.install_path.as_os_str(), new.as_os_str());
        assert_eq!(moved.exe_path, new.join("Quest.exe"));
        assert!(moved.translated_at.is_some());
        let report = database.game_report(game.id).expect("отчёт есть");
        assert_eq!(
            (report.install_path, report.exe_path),
            (new.clone(), moved.exe_path)
        );
    }

    #[test]
    fn deleted_game_leaves_the_list_until_it_is_back() {
        let dir = tempfile::tempdir().expect("временная папка");
        let root = dir.path().join("Quest");
        let (database, game) = translated(&root);
        let titles = || {
            let games = present(&database, Vec::new).expect("список читается");
            games.into_iter().map(|game| game.id).collect::<Vec<_>>()
        };
        assert_eq!(titles(), [game.id]);

        // Steam оставляет папку, если в ней лежат чужие файлы.
        fs::remove_file(root.join("Quest.exe")).expect("файл удалён");
        assert_eq!(titles(), []);

        fs::write(root.join("Quest.exe"), "MZ").expect("файл записан");
        assert_eq!(titles(), [game.id]);

        // Иногда остаётся и сам exe, но играть уже не во что.
        fs::remove_dir_all(root.join("data")).expect("папка удалена");
        assert_eq!(titles(), []);
    }

    #[test]
    fn game_installed_again_elsewhere_is_no_longer_translated() {
        let dir = tempfile::tempdir().expect("временная папка");
        let (old, new) = (dir.path().join("C/Quest"), dir.path().join("D/Quest"));
        let (database, game) = translated(&old);
        fs::remove_dir_all(&old).expect("папка удалена");
        fs::create_dir_all(new.join("data")).expect("папка создана");
        fs::write(new.join("Quest.exe"), "MZ").expect("файл записан");
        fs::write(new.join("data/Items.json"), "оригинал").expect("файл записан");
        let games = database.list_games().expect("список читается");
        let found = before_move(&games, &database, &report(&new)).expect("игра узнана");
        relocate(&database, &found, &new, &new.join("Quest.exe")).expect("место записано");
        let moved = database.game(game.id).expect("игра есть");
        assert_eq!(moved.install_path, new);
        assert_eq!(moved.translated_at, None);
    }
}
