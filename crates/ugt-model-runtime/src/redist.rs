//! Библиотеки Microsoft Visual C++. Они нужны программе модели, но есть не на
//! каждом компьютере: обычно их приносят с собой игры. Microsoft разрешает
//! класть их рядом с программой.

use std::path::Path;
use std::{fs, io};

const LIBRARIES: [(&str, &[u8]); 3] = [
    ("msvcp140.dll", include_bytes!("../redist/msvcp140.dll")),
    (
        "vcruntime140.dll",
        include_bytes!("../redist/vcruntime140.dll"),
    ),
    (
        "vcruntime140_1.dll",
        include_bytes!("../redist/vcruntime140_1.dll"),
    ),
];

/// Есть ли эти библиотеки в самой Windows.
pub fn are_in_windows() -> bool {
    std::env::var_os("SystemRoot").is_some_and(|windows| {
        let system = Path::new(&windows).join("System32");
        LIBRARIES
            .iter()
            .all(|(name, _)| system.join(name).is_file())
    })
}

/// Кладёт библиотеки рядом с программой модели. `false`, если они там уже есть.
pub fn put_beside(folder: &Path) -> io::Result<bool> {
    let mut is_changed = false;
    for (name, bytes) in LIBRARIES {
        let path = folder.join(name);
        if fs::metadata(&path).is_ok_and(|file| file.len() == bytes.len() as u64) {
            continue;
        }
        fs::write(path, bytes)?;
        is_changed = true;
    }
    Ok(is_changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_are_put_once() {
        let dir = tempfile::tempdir().expect("временная папка");
        assert!(put_beside(dir.path()).expect("файлы пишутся"));
        assert!(!put_beside(dir.path()).expect("файлы на месте"));
        assert_eq!(fs::read_dir(dir.path()).expect("папка есть").count(), 3);
        for (name, bytes) in LIBRARIES {
            assert!(bytes.starts_with(b"MZ"), "{name}");
        }
    }
}
