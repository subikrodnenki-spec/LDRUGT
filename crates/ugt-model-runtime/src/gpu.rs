//! Видеокарта NVIDIA. Программа работает и без неё, только медленнее.

use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use ct2rs_sys::{Device, get_device_count};
use libloading::Library;

use crate::package::hash_file;

/// Библиотеки cuBLAS 12.9.2.10 и их SHA-256. Порядок важен: вторая использует
/// первую. Другие версии подойдут, только если обновить суммы здесь.
const LIBRARIES: [(&str, &str); 2] = [
    (
        "cublasLt64_12.dll",
        "71705a7cf0923f4ab034d0d2620bbfc989ff669ac3d79f868b7a7c597ca559c5",
    ),
    (
        "cublas64_12.dll",
        "52ce5ba0ec5327d39be6021f0f9362d2ed4d64d7206f9b5afc06398d827b8e82",
    ),
];

/// Есть ли видеокарта и файлы для неё. Ничего не загружает, поэтому быстро.
pub fn is_present(folder: &Path) -> bool {
    LIBRARIES
        .iter()
        .all(|(name, _)| folder.join(name).is_file())
        && get_device_count(Device::CUDA) > 0
}

/// Загружает библиотеки. Они остаются в памяти до выхода из программы, поэтому
/// со второго раза это ничего не стоит.
///
/// Движок перевода ищет библиотеку по имени, а Windows отдаёт ему уже
/// загруженную, поэтому класть её рядом с программой не нужно.
#[allow(unsafe_code)]
pub fn load_libraries(folder: &Path) -> Result<(), String> {
    static LOADED: Mutex<bool> = Mutex::new(false);
    let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    if *loaded {
        return Ok(());
    }
    let started = Instant::now();
    // Файлы большие, а пока Windows загружает библиотеку, в программе не может
    // начаться ни один новый поток, и окно замирает. После проверки суммы файлы
    // уже в памяти, и сама загрузка занимает доли секунды.
    for (name, expected) in LIBRARIES {
        let path = folder.join(name);
        let (sha256, _) = hash_file(&path).map_err(|error| error.to_string())?;
        if sha256 != expected {
            return Err(format!("файл {name} повреждён или другой версии"));
        }
    }
    let checked = started.elapsed();
    for (name, _) in LIBRARIES {
        // SAFETY: при загрузке выполняется код библиотеки. Это файлы NVIDIA:
        // их суммы только что сверены с записанными в программе.
        let library =
            unsafe { Library::new(folder.join(name)) }.map_err(|error| error.to_string())?;
        // Выгружать нельзя: движок держит адреса функций до выхода.
        std::mem::forget(library);
    }
    tracing::info!(?checked, total = ?started.elapsed(), "библиотеки видеокарты загружены");
    *loaded = true;
    Ok(())
}
