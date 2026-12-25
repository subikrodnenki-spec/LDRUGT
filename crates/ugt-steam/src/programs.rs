//! Игры, установленные мимо Steam: GOG, Epic и обычные установщики. Они
//! записывают себя в список программ Windows. Здесь он только читается.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

const LISTS: [&str; 2] = [
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
];

/// Программа и папка, где она лежит.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub title: String,
    pub path: PathBuf,
}

/// Установленные программы, у которых записана папка. Игра это или нет, отсюда
/// не видно: решает тот, кто ищет её по названию.
#[must_use]
pub fn programs() -> Vec<Program> {
    let mut all: Vec<_> = [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .flat_map(|hive| LISTS.map(|list| (hive, list)))
        .filter_map(|(hive, list)| RegKey::predef(hive).open_subkey(list).ok())
        .flat_map(|list| {
            let names: Vec<_> = list.enum_keys().filter_map(Result::ok).collect();
            names
                .into_iter()
                .filter_map(|name| {
                    let program = list.open_subkey(name).ok()?;
                    let value = |name| program.get_value::<String, _>(name).ok();
                    read(&value("DisplayName")?, &value("InstallLocation")?)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    if let Some(data) = std::env::var_os("ProgramData") {
        all.extend(epic(
            &Path::new(&data).join(r"Epic\EpicGamesLauncher\Data\Manifests"),
        ));
    }
    all
}

fn read(title: &str, path: &str) -> Option<Program> {
    let path = PathBuf::from(path.trim().trim_matches('"'));
    // Корень диска вместо папки означал бы поиск по всему диску.
    let is_folder = path.is_absolute() && path.parent().is_some() && path.is_dir();
    (is_folder && !title.trim().is_empty()).then(|| Program {
        title: title.trim().to_owned(),
        path,
    })
}

/// Записи магазина Epic Games.
fn epic(manifests: &Path) -> Vec<Program> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Item {
        display_name: String,
        install_location: String,
    }
    fs::read_dir(manifests)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|ending| ending == "item"))
        .filter_map(|path| serde_json::from_slice::<Item>(&fs::read(path).ok()?).ok())
        .filter_map(|item| read(&item.display_name, &item.install_location))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_folders_are_listed() {
        let dir = tempfile::tempdir().expect("временная папка");
        let game = dir.path().join("Моя игра");
        fs::create_dir(&game).expect("папка создана");
        let quoted = format!("\"{}\"", game.display());
        assert_eq!(
            read(" Игра ", &quoted).map(|it| it.path),
            Some(game.clone())
        );
        for (title, path) in [
            ("Игра", dir.path().join("нет").display().to_string()),
            ("Игра", r"C:\".to_owned()),
            ("Игра", "Игра".to_owned()),
            ("Игра", String::new()),
            (" ", game.display().to_string()),
        ] {
            assert_eq!(read(title, &path), None, "{title} {path}");
        }
    }

    #[test]
    fn epic_games_are_found_and_damaged_records_are_skipped() {
        let dir = tempfile::tempdir().expect("временная папка");
        let item = serde_json::json!({
            "DisplayName": "Forest", "InstallLocation": dir.path(), "AppName": "x",
        });
        fs::write(dir.path().join("a.item"), item.to_string()).expect("файл записан");
        fs::write(dir.path().join("b.item"), "{").expect("файл записан");
        let found = epic(dir.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Forest");
    }
}
