//! Удалённая игра: в папке бывают сохранения, моды и сам exe.

use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use ugt_core::{Engine, ScanReport};

/// Данные, без которых игра на Unity не запустится. Хватает любого из файлов.
const UNITY_DATA: [&str; 3] = ["globalgamemanagers", "data.unity3d", "mainData"];

/// Файлов, из которых состояла проверенная игра, больше нет. Обновление может
/// их переименовать, поэтому файл того же вида на том же месте тоже считается.
#[must_use]
pub fn only_leftovers(report: &ScanReport) -> bool {
    if report.engine == Engine::Unity {
        return !has_unity_data(&report.install_path);
    }
    !report.text_resources.is_empty()
        && report.text_resources.iter().all(|resource| {
            let path = report.install_path.join(&resource.relative_path);
            !path.is_file() && !has_similar(&path)
        })
}

/// Имя папки `Игра_Data` по exe не узнать: пользователь мог выбрать другой.
fn has_unity_data(root: &Path) -> bool {
    // Папку, которую не дают прочитать, удалённой считать нельзя.
    let Ok(entries) = fs::read_dir(root) else {
        return root.exists();
    };
    entries.filter_map(Result::ok).any(|entry| {
        let is_data = entry.file_name().to_string_lossy().ends_with("_Data");
        is_data
            && UNITY_DATA
                .iter()
                .any(|file| entry.path().join(file).is_file())
    })
}

fn has_similar(file: &Path) -> bool {
    let kind = file.extension().map(OsStr::to_ascii_lowercase);
    let Some(entries) = file.parent().and_then(|folder| fs::read_dir(folder).ok()) else {
        return false;
    };
    entries.filter_map(Result::ok).any(|entry| {
        let path = entry.path();
        path.extension().map(OsStr::to_ascii_lowercase) == kind && path.is_file()
    })
}

#[cfg(test)]
mod tests {
    use ugt_core::{EngineAdapter, EngineFindings, InspectError};

    use super::*;
    use crate::Scanner;

    struct Always(Engine);

    impl EngineAdapter for Always {
        fn inspect(&self, _: &Path) -> Result<Option<EngineFindings>, InspectError> {
            let mut findings = EngineFindings::new(self.0);
            if self.0 != Engine::Unity {
                findings.text_files = vec![("data/a.json".into(), ugt_core::TextFormat::Json)];
            }
            Ok(Some(findings))
        }
    }

    fn scan(engine: Engine, root: &Path) -> ScanReport {
        fs::write(root.join("Launcher.exe"), "MZ").expect("файл записан");
        let scanner = Scanner::new(vec![Box::new(Always(engine))]);
        scanner
            .scan(&root.join("Launcher.exe"))
            .expect("игра проверяется")
    }

    #[test]
    fn game_is_gone_only_when_its_own_files_are() {
        let dir = tempfile::tempdir().expect("временная папка");
        let root = dir.path();
        fs::create_dir_all(root.join("data")).expect("папка создана");
        fs::write(root.join("data/a.json"), "{}").expect("файл записан");
        let report = scan(Engine::RpgMakerMv, root);
        assert!(!only_leftovers(&report));
        fs::rename(root.join("data/a.json"), root.join("data/b.json")).expect("переименован");
        assert!(
            !only_leftovers(&report),
            "в новой версии файл зовётся иначе"
        );
        fs::rename(root.join("data/b.json"), root.join("data/save.dat")).expect("переименован");
        assert!(only_leftovers(&report));
    }

    #[test]
    fn unity_game_is_known_by_its_data_and_not_by_the_exe() {
        let dir = tempfile::tempdir().expect("временная папка");
        let root = dir.path();
        fs::create_dir_all(root.join("Quest_Data")).expect("папка создана");
        fs::write(root.join("Quest_Data/data.unity3d"), "").expect("файл записан");
        let report = scan(Engine::Unity, root);
        assert!(!only_leftovers(&report));
        fs::remove_file(root.join("Quest_Data/data.unity3d")).expect("файл удалён");
        assert!(only_leftovers(&report));
    }
}
