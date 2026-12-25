//! Игры из Steam: какие стоят на компьютере, как их запустить и где их обложки.
//!
//! Файлы Steam только читаются.

mod pictures;
mod programs;
mod tastes;

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

pub use pictures::{Image, Kind, Pictures};
pub use programs::{Program, programs};
pub use tastes::{Tags, Tastes, play_time};

/// Программы самого Steam: библиотеки для игр и `SteamVR`. Это не игры.
const PROGRAMS: [u32; 2] = [228_980, 250_820];

/// Папка, в которую установлен Steam.
#[must_use]
pub fn folder() -> Option<PathBuf> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam")
        .and_then(|key| key.get_value::<String, _>("SteamPath"))
        .ok()
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
}

/// Игра, установленная через Steam.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub app_id: u32,
    pub title: String,
    pub path: PathBuf,
}

/// Все установленные игры из всех библиотек Steam, по алфавиту.
#[must_use]
pub fn installed(steam: &Path) -> Vec<Installed> {
    let mut games: Vec<_> = libraries(steam)
        .iter()
        .flat_map(|library| manifests(library).filter_map(|manifest| read_game(library, &manifest)))
        .collect();
    games.sort_by_cached_key(|game| (game.title.to_lowercase(), game.app_id));
    games.dedup_by_key(|game| game.app_id);
    games
}

fn read_game(library: &Path, manifest: &str) -> Option<Installed> {
    let app_id = value(manifest, "appid")?.parse().ok()?;
    let folder = value(manifest, "installdir")?;
    // Название папки приходит из файла: выйти за пределы библиотеки оно не должно.
    let is_plain = !folder.is_empty() && folder != ".." && !folder.contains(['/', '\\', ':']);
    let path = library.join("common").join(folder);
    if PROGRAMS.contains(&app_id) || !is_plain || !path.is_dir() {
        return None;
    }
    // Иногда вместо названия Steam записывает «appid_730».
    let title = value(manifest, "name").filter(|name| !name.starts_with("appid_"));
    Some(Installed {
        app_id,
        title: title.unwrap_or(folder).to_owned(),
        path,
    })
}

/// Папки `steamapps` на всех дисках. Основная стоит последней: её путь взят из
/// реестра, где он записан маленькими буквами, а в списке он настоящий.
fn libraries(steam: &Path) -> Vec<PathBuf> {
    let main = steam.join("steamapps");
    let list = fs::read_to_string(main.join("libraryfolders.vdf")).unwrap_or_default();
    let mut all: Vec<PathBuf> = Vec::new();
    for library in list
        .lines()
        .filter_map(|line| value(line, "path"))
        .map(|path| Path::new(&path.replace(r"\\", r"\")).join("steamapps"))
        .chain([main])
    {
        if !all.iter().any(|known| same_path(known, &library)) {
            all.push(library);
        }
    }
    all
}

/// Одна и та же ли это папка: Windows не различает регистр и виды черты.
#[must_use]
pub fn same_path(left: &Path, right: &Path) -> bool {
    let plain = |path: &Path| path.to_string_lossy().replace('/', "\\").to_lowercase();
    plain(left) == plain(right)
}

/// Записи об играх в одной библиотеке.
fn manifests(library: &Path) -> impl Iterator<Item = String> + use<> {
    fs::read_dir(library)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ending| ending == "acf"))
        .filter_map(|path| fs::read_to_string(path).ok())
}

/// Адрес, по которому Steam запускает игру. `None`, если игра не из Steam.
/// Без Steam не работают время в игре, достижения и облачные сохранения.
#[must_use]
pub fn launch_url(install_path: &Path) -> Option<String> {
    app_id(install_path).map(|id| format!("steam://rungameid/{id}"))
}

/// Игра из Steam лежит в `steamapps/common/<папка>`, а её номер записан в
/// файле `steamapps/appmanifest_<номер>.acf` с названием этой папки.
#[must_use]
pub fn app_id(install_path: &Path) -> Option<u32> {
    let (folder, library) = install_path.ancestors().find_map(|game| {
        let common = game.parent()?;
        let library = common.parent()?;
        (named(common, "common") && named(library, "steamapps"))
            .then_some((game.file_name()?.to_str()?, library))
    })?;
    manifests(library)
        .find(|manifest| value(manifest, "installdir").is_some_and(|name| same_name(name, folder)))
        .and_then(|manifest| value(&manifest, "appid")?.parse().ok())
}

fn named(path: &Path, name: &str) -> bool {
    path.file_name()
        .and_then(|own| own.to_str())
        .is_some_and(|own| same_name(own, name))
}

/// Windows не различает регистр в названиях папок.
fn same_name(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

/// Значение из строки вида `"appid"  "2053940"`.
fn value<'a>(manifest: &'a str, key: &str) -> Option<&'a str> {
    manifest.lines().find_map(|line| {
        let mut parts = line.trim().split('"');
        (parts.nth(1)? == key).then(|| parts.nth(1)).flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_games_are_found_in_all_libraries() {
        let dir = tempfile::tempdir().expect("временная папка");
        let (steam, second) = (dir.path().join("Steam"), dir.path().join("Диск D"));
        let add = |root: &Path, id: &str, name: &str, folder: &str, exists: bool| {
            let library = root.join("steamapps");
            fs::create_dir_all(library.join("common")).expect("папка создана");
            if exists {
                fs::create_dir_all(library.join("common").join(folder)).expect("папка создана");
            }
            let text = format!(
                "\"AppState\"\n{{\n\"appid\" \"{id}\"\n\"name\" \"{name}\"\n\"installdir\" \"{folder}\"\n}}"
            );
            fs::write(library.join(format!("appmanifest_{id}.acf")), text).expect("файл записан");
        };
        add(&steam, "2", "Яблоко", "Apple", true);
        add(
            &steam,
            "228980",
            "Steamworks Common Redistributables",
            "Steamworks",
            true,
        );
        add(&steam, "3", "Удалённая", "Gone", false);
        add(&steam, "4", "Чужая папка", "..", false);
        add(&second, "730", "appid_730", "Counter-Strike", true);
        let paths = [&steam, &second].map(|path| {
            format!(
                "\"path\" \"{}\"",
                path.display().to_string().replace('\\', r"\\")
            )
        });
        fs::write(
            steam.join("steamapps").join("libraryfolders.vdf"),
            paths.join("\n"),
        )
        .expect("файл записан");

        let found: Vec<_> = installed(&steam)
            .into_iter()
            .map(|game| (game.app_id, game.title, game.path.is_dir()))
            .collect();
        assert_eq!(
            found,
            [
                (730, "Counter-Strike".to_owned(), true),
                (2, "Яблоко".to_owned(), true)
            ]
        );
        assert_eq!(installed(&dir.path().join("Нет такой")), []);

        // В реестре путь к Steam записан иначе, чем в списке библиотек.
        let in_registry = steam.to_string_lossy().replace('\\', "/").to_lowercase();
        let paths: Vec<_> = installed(Path::new(&in_registry))
            .into_iter()
            .map(|game| game.path)
            .collect();
        assert_eq!(paths.len(), 2);
        assert!(paths[1].starts_with(&steam), "{}", paths[1].display());
    }

    #[test]
    fn steam_game_is_recognised_by_its_folder() {
        let dir = tempfile::tempdir().expect("временная папка");
        let library = dir.path().join("steamapps");
        let game = library.join("common").join("My Game");
        fs::create_dir_all(game.join("bin")).expect("папка создана");
        for (id, folder) in [("10", "Other"), ("2053940", "my game")] {
            let text = format!(
                "\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"installdir\"\t\t\"{folder}\"\n}}\n"
            );
            fs::write(library.join(format!("appmanifest_{id}.acf")), text).expect("файл записан");
        }

        let url = Some("steam://rungameid/2053940".to_owned());
        assert_eq!(launch_url(&game), url);
        assert_eq!(launch_url(&game.join("bin")), url);
        assert_eq!(launch_url(&library.join("common").join("Unknown")), None);
        assert_eq!(launch_url(dir.path()), None);
    }

    #[test]
    fn damaged_record_is_not_launched() {
        let dir = tempfile::tempdir().expect("временная папка");
        let library = dir.path().join("steamapps");
        let game = library.join("common").join("Game");
        fs::create_dir_all(&game).expect("папка создана");
        fs::write(
            library.join("appmanifest_1.acf"),
            "\"appid\" \"1 -applaunch\"\n\"installdir\" \"Game\"\n",
        )
        .expect("файл записан");
        assert_eq!(launch_url(&game), None);
    }
}
