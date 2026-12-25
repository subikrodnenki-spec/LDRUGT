//! Где папка игры, если известен только её exe.

use std::path::Path;

/// Папка игры по её exe. У Unreal он лежит в `<Название>/Binaries/Win64`, а у
/// Unreal 3 в `Binaries/Win32` рядом с папкой `Engine`.
pub fn root_of(exe: &Path) -> Option<&Path> {
    let folder = exe.parent()?;
    if !folder.ends_with("Binaries/Win64") && !folder.ends_with("Binaries/Win32") {
        return Some(folder);
    }
    let above = folder.ancestors().nth(2)?;
    if above.join("Engine").is_dir() {
        Some(above)
    } else {
        above.parent()
    }
}

/// Папки, в которых exe лежит глубже самой игры.
const INNER: [&str; 20] = [
    "bin", "bin32", "bin64", "binaries", "x64", "x86", "x86_64", "win", "win32", "win64",
    "win_x64", "win_x86", "win-x64", "win-x86", "windows", "system", "retail", "release", "work",
    "game",
];

/// Что выше exe.
pub struct Above<'a> {
    /// Где искать движок, от exe вверх.
    pub folders: Vec<&'a Path>,
    /// Папка самой игры, даже если движок не узнан.
    pub game: &'a Path,
}

impl<'a> Above<'a> {
    pub fn of(exe: &'a Path) -> Option<Self> {
        let start = exe.parent()?;
        // В Steam папка игры известна точно.
        if let Some(game) = start.ancestors().find(|folder| is_steam_game(folder)) {
            let mut folders: Vec<&Path> = start
                .ancestors()
                .take_while(|folder| *folder != game)
                .collect();
            folders.push(game);
            return Some(Self { folders, game });
        }
        let mut folders = vec![start];
        let mut game = start;
        while is_inner(game)
            && let Some(parent) = game.parent().filter(|parent| parent.parent().is_some())
        {
            game = parent;
            folders.push(game);
        }
        // Над `bin` бывает ещё одна своя папка: `Dying Light/ph/work/bin/x64`.
        if game != start {
            folders.extend(game.parent().filter(|parent| parent.parent().is_some()));
        }
        Some(Self { folders, game })
    }
}

fn is_inner(folder: &Path) -> bool {
    folder
        .file_name()
        .is_some_and(|name| INNER.iter().any(|inner| name.eq_ignore_ascii_case(inner)))
}

/// Лежит ли папка прямо в `steamapps/common`.
pub fn is_steam_game(folder: &Path) -> bool {
    let above = |level: usize| folder.ancestors().nth(level)?.file_name();
    above(1).is_some_and(|name| name.eq_ignore_ascii_case("common"))
        && above(2).is_some_and(|name| name.eq_ignore_ascii_case("steamapps"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn above(exe: &str) -> (usize, String) {
        let above = Above::of(Path::new(exe)).expect("у файла есть папка");
        let game = above.game.to_string_lossy().replace('\\', "/");
        (above.folders.len(), game)
    }

    #[test]
    fn steam_game_is_the_folder_inside_common() {
        let game = "D:/Steam/steamapps/common/Dying Light";
        assert_eq!(
            above(&format!("{game}/ph/work/bin/x64/game.exe")),
            (5, game.to_owned())
        );
        assert_eq!(above(&format!("{game}/game.exe")), (1, game.to_owned()));
    }

    #[test]
    fn other_games_are_found_above_service_folders() {
        assert_eq!(
            above("D:/Games/Truck/bin/Win_x64/truck.exe"),
            (4, "D:/Games/Truck".to_owned())
        );
        // Соседние игры не трогаем, а диск целиком игрой не бывает.
        assert_eq!(
            above("D:/Games/Truck/truck.exe"),
            (1, "D:/Games/Truck".to_owned())
        );
        assert_eq!(above("D:/bin/truck.exe"), (1, "D:/bin".to_owned()));
    }
}
