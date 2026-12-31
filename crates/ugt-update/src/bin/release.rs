//! Выпуск обновления. Нужен только разработчику LDRUGT.
//!
//! - `ldrugt-release key`: один раз создаёт тайный ключ;
//! - `ldrugt-release pack`: готовит файлы для GitHub из собранной программы.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use ed25519_dalek::SigningKey;
use ugt_update::{LATEST, Release, Signed, checksum, pack};

/// Другое место тайного ключа: для проверок.
const KEY_VARIABLE: &str = "LDRUGT_KEY";
/// Где лежит ключ, если его перенесли из обычного места.
const KEY_LOCATION: &str = "release-key-location.txt";
const PROGRAM: &str = "target/release/LDRUGT.exe";
/// Установщик для новых игроков. Имя без версии, чтобы ссылка на него не менялась.
const INSTALLER: &str = "LDRUGT-setup.exe";
const NOTES: &str = "release-notes.txt";
const FOLDER: &str = "release";
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let result = match env::args().nth(1).as_deref() {
        Some("key") => create_key(),
        Some("pack") => prepare(),
        _ => Err("напишите key или pack".into()),
    };
    if let Err(error) = result {
        eprintln!("Не получилось: {error}");
        std::process::exit(1);
    }
}

/// Папка проекта.
fn project() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn key_path() -> Result<PathBuf, Box<dyn Error>> {
    if let Some(path) = env::var_os(KEY_VARIABLE) {
        return Ok(path.into());
    }
    if let Ok(moved) = fs::read_to_string(project().join(KEY_LOCATION))
        && !moved.trim().is_empty()
    {
        return Ok(moved.trim().into());
    }
    let home = env::var_os("USERPROFILE").ok_or("не нашлась папка пользователя")?;
    Ok(Path::new(&home).join("LDRUGT-key").join("update.key"))
}

fn create_key() -> Result<(), Box<dyn Error>> {
    let path = key_path()?;
    if path.exists() {
        // Новый ключ отрезал бы от обновлений всех, у кого программа уже есть.
        return Err(format!("ключ уже есть: {}", path.display()).into());
    }
    let public = project().join("crates/ugt-update/public-key.txt");
    if fs::read_to_string(&public).is_ok_and(|key| !key.trim().is_empty()) {
        return Err(format!(
            "ключ уже создавали, но в {} его нет. Если вы его перенесли, запишите новый путь \
             в файл {KEY_LOCATION}",
            path.display()
        )
        .into());
    }
    let mut seed = [0; 32];
    getrandom::fill(&mut seed).map_err(|error| error.to_string())?;
    let key = SigningKey::from_bytes(&seed);
    fs::create_dir_all(path.parent().ok_or("неверный путь ключа")?)?;
    fs::write(&path, BASE64_STANDARD.encode(seed))?;
    fs::write(
        public,
        BASE64_STANDARD.encode(key.verifying_key().to_bytes()),
    )?;
    println!("Тайный ключ создан: {}", path.display());
    println!("Скопируйте его на флешку и никому не показывайте.");
    println!("Если его потерять, обновления перестанут ставиться у всех.");
    Ok(())
}

fn prepare() -> Result<(), Box<dyn Error>> {
    let path = key_path()?;
    let seed = fs::read_to_string(&path).map_err(|_| {
        format!(
            "нет тайного ключа {}. Если вы его перенесли, запишите новый путь в файл {KEY_LOCATION}",
            path.display()
        )
    })?;
    let seed = BASE64_STANDARD.decode(seed.trim())?;
    let key = SigningKey::from_bytes(&seed.as_slice().try_into()?);
    let project = project();
    let public = fs::read_to_string(project.join("crates/ugt-update/public-key.txt"))?;
    if public.trim() != BASE64_STANDARD.encode(key.verifying_key().to_bytes()) {
        return Err(
            "тайный ключ не подходит к public-key.txt: такое обновление никто не примет".into(),
        );
    }

    let program = fs::read(project.join(PROGRAM))?;
    if !contains(&program, public.trim().as_bytes()) || !contains(&program, &wide(VERSION)) {
        return Err(
            "программа собрана раньше, чем изменились ключ или версия. Соберите её заново".into(),
        );
    }
    // Путь к папке пользователя выдал бы всем его имя в Windows.
    if let Ok(home) = env::var("USERPROFILE")
        && contains(&program, home.as_bytes())
    {
        return Err(
            "в программу попал путь к вашей папке пользователя. Соберите её командой npm run release"
                .into(),
        );
    }
    let installer = fs::read(project.join(format!(
        "target/release/bundle/nsis/LDRUGT_{VERSION}_x64-setup.exe"
    )))
    .map_err(|_| format!("нет установщика версии {VERSION}. Соберите программу заново"))?;
    let notes = fs::read_to_string(project.join(NOTES))
        .map_err(|_| format!("напишите, что нового, в файле {NOTES}"))?;
    let notes = notes.trim().replace("\r\n", "\n");
    if notes.is_empty() {
        return Err(format!("файл {NOTES} пустой: напишите, что нового").into());
    }

    let folder = project.join(FOLDER);
    fs::create_dir_all(&folder)?;
    let file = format!("LDRUGT-{VERSION}.update");
    // Сборку, которую ещё никто не получил, можно заменить новой.
    if folder.join(&file).exists() && is_published(&project)? {
        return Err(format!(
            "версия {VERSION} уже выпущена. Увеличьте version в файле Cargo.toml и соберите программу заново"
        )
        .into());
    }
    let packed = pack(&program)?;
    let release = Release {
        version: VERSION.to_owned(),
        notes,
        packed_bytes: packed.len() as u64,
        size_bytes: program.len() as u64,
        sha256: checksum(&program),
        file,
    };
    fs::write(folder.join(&release.file), packed)?;
    fs::write(
        folder.join(LATEST),
        serde_json::to_string(&Signed::new(&release, &key)?)?,
    )?;
    fs::write(folder.join(INSTALLER), installer)?;
    println!("Готово, версия {VERSION}. Файлы лежат в папке {FOLDER}:");
    println!("1. {}", release.file);
    println!("2. {LATEST}");
    println!("3. {INSTALLER}, его скачивают новые игроки");
    println!("Приложите все три к новому выпуску на GitHub и только потом публикуйте его.");
    Ok(())
}

/// Есть ли эта версия на GitHub: вместе с выпуском там появляется метка.
fn is_published(project: &Path) -> Result<bool, Box<dyn Error>> {
    let output = Command::new("git")
        .args(["ls-remote", "--tags", "origin"])
        .arg(format!("refs/tags/v{VERSION}"))
        .current_dir(project)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "не удалось узнать, выпущена ли версия {VERSION}. Проверьте интернет и повторите"
        )
        .into());
    }
    Ok(!output.stdout.is_empty())
}

/// Версия в свойствах файла Windows записана двухбайтовыми знаками.
fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn contains(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}
