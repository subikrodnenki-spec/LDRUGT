//! Обновление самой программы.
//!
//! К выпуску на GitHub приложены два файла: `latest.json` с описанием версии и
//! сама программа в сжатом виде. Описание подписано тайным ключом разработчика, а
//! в нём записана сумма файла. Поэтому подменить обновление нельзя, даже если
//! кто-то получит доступ к странице выпусков.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use ugt_core::CancelToken;
use ugt_download::{DownloadError, Source, download};

/// Открытая половина ключа разработчика. Пока файл пустой, обновления выключены.
const PUBLIC_KEY: &str = include_str!("../public-key.txt");
/// Файлы последнего выпуска на GitHub. Версии до 0.1.3 включительно ищут
/// обновления в Supabase, поэтому там навсегда остаётся 0.1.4.
const ADDRESS: &str = "https://github.com/subikrodnenki-spec/LDRUGT/releases/latest/download";

pub const LATEST: &str = "latest.json";
/// Подпись не подойдёт ни к чему, кроме обновления.
const PURPOSE: &str = "LDRUGT update v1\n";

const LARGEST_DESCRIPTION: u64 = 64 * 1024;
const LARGEST_PROGRAM: u64 = 400 * 1024 * 1024;
/// Сколько ждать, пока закроется прежняя версия.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("обновления ещё не настроены")]
    NotSetUp,
    #[error("нет связи с сервером обновлений. Проверьте интернет и попробуйте позже")]
    Offline,
    #[error("обновление не прошло проверку подписи, поэтому не установлено")]
    BadSignature,
    #[error("обновление скачалось с ошибкой. Попробуйте ещё раз")]
    Damaged,
    #[error("обновление не скачалось: {0}")]
    Download(#[from] DownloadError),
    #[error(
        "не удалось заменить файл программы ({0}). Закройте другие окна LDRUGT и проверьте, что в её \
         папку можно записывать"
    )]
    Replace(std::io::Error),
}

/// Описание версии, которое подписывает разработчик.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: String,
    /// Что нового.
    pub notes: String,
    /// Имя сжатого файла рядом с описанием.
    pub file: String,
    pub packed_bytes: u64,
    /// Размер и сумма самой программы.
    pub size_bytes: u64,
    pub sha256: String,
}

/// То, что лежит в `latest.json`. Подписан текст `release` целиком.
#[derive(Debug, Serialize, Deserialize)]
pub struct Signed {
    release: String,
    signature: String,
}

impl Signed {
    pub fn new(release: &Release, key: &SigningKey) -> serde_json::Result<Self> {
        let release = serde_json::to_string(release)?;
        let signature = key.sign(message(&release).as_bytes());
        Ok(Self {
            release,
            signature: BASE64_STANDARD.encode(signature.to_bytes()),
        })
    }

    fn open(&self, key: &VerifyingKey) -> Result<Release, UpdateError> {
        let bytes = BASE64_STANDARD
            .decode(&self.signature)
            .map_err(|_| UpdateError::BadSignature)?;
        let signature = Signature::from_slice(&bytes).map_err(|_| UpdateError::BadSignature)?;
        key.verify_strict(message(&self.release).as_bytes(), &signature)
            .map_err(|_| UpdateError::BadSignature)?;
        serde_json::from_str(&self.release).map_err(|_| UpdateError::Damaged)
    }
}

fn message(release: &str) -> String {
    format!("{PURPOSE}{release}")
}

/// Сжимает программу для сервера.
pub fn pack(program: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(program)?;
    encoder.finish()
}

#[must_use]
pub fn checksum(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

/// Место, откуда берутся обновления.
#[derive(Debug, Clone)]
pub struct Updates {
    address: String,
    key: Option<VerifyingKey>,
}

impl Default for Updates {
    fn default() -> Self {
        Self::at(ADDRESS)
    }
}

impl Updates {
    /// Обновления по другому адресу: для проверок. Подпись нужна та же самая.
    #[must_use]
    pub fn at(address: &str) -> Self {
        Self {
            address: address.trim_end_matches('/').to_owned(),
            key: read_key(PUBLIC_KEY),
        }
    }

    /// Последняя версия, если она новее `current`.
    pub fn newer_than(&self, current: &str) -> Result<Option<Release>, UpdateError> {
        let key = self.key.as_ref().ok_or(UpdateError::NotSetUp)?;
        let Some(text) = self.latest()? else {
            return Ok(None);
        };
        let signed: Signed = serde_json::from_slice(&text).map_err(|_| UpdateError::Damaged)?;
        let release = signed.open(key)?;
        // Старую версию с настоящей подписью тоже подсунуть нельзя.
        Ok((numbers(&release.version) > numbers(current)).then_some(release))
    }

    /// `None`, если обновлений ещё не выпускали.
    fn latest(&self) -> Result<Option<Vec<u8>>, UpdateError> {
        // Без меняющейся части сервер мог бы целый час отдавать прежний ответ.
        let minute = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_secs() / 60);
        let response = Client::builder()
            .user_agent(concat!("ugt/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(30))
            .https_only(self.address.starts_with("https://"))
            .build()
            .and_then(|client| {
                client
                    .get(format!("{}/{LATEST}?t={minute}", self.address))
                    .send()
            })
            .map_err(|error| {
                tracing::info!(error = %error.without_url(), "сервер обновлений не ответил");
                UpdateError::Offline
            })?;
        match response.status().as_u16() {
            200 => {}
            // Выпусков ещё нет, или к последнему не приложено описание.
            404 => return Ok(None),
            status => {
                tracing::info!(status, "сервер обновлений отказал");
                return Err(UpdateError::Offline);
            }
        }
        let mut text = Vec::new();
        response
            .take(LARGEST_DESCRIPTION)
            .read_to_end(&mut text)
            .map_err(|_| UpdateError::Offline)?;
        Ok(Some(text))
    }

    /// Скачивает программу и проверяет её. `advance` получает число новых байтов.
    pub fn fetch(
        &self,
        release: &Release,
        advance: &mut dyn FnMut(u64),
    ) -> Result<Vec<u8>, UpdateError> {
        if release.packed_bytes.max(release.size_bytes) > LARGEST_PROGRAM {
            return Err(UpdateError::Damaged);
        }
        let mut packed = Vec::new();
        let source = Source {
            url: &format!("{}/{}", self.address, release.file),
            size_bytes: release.packed_bytes,
            done: 0,
        };
        download(source, &mut packed, &CancelToken::default(), advance)?;
        let mut program = Vec::new();
        ZlibDecoder::new(packed.as_slice())
            .take(release.size_bytes + 1)
            .read_to_end(&mut program)
            .map_err(|_| UpdateError::Damaged)?;
        if checksum(&program) == release.sha256 {
            Ok(program)
        } else {
            Err(UpdateError::Damaged)
        }
    }
}

/// Ставит новую программу на место `exe`. Работающую программу Windows стереть не
/// даёт, но разрешает переименовать.
pub fn replace(exe: &Path, program: &[u8]) -> Result<(), UpdateError> {
    let (new, old) = (beside(exe, ".new"), beside(exe, ".old"));
    let write = || -> std::io::Result<()> {
        let mut file = File::create(&new)?;
        file.write_all(program)?;
        file.sync_all()?;
        remove(&old)?;
        fs::rename(exe, &old)?;
        fs::rename(&new, exe).inspect_err(|_| {
            // Программа должна остаться на месте при любой ошибке.
            if let Err(error) = fs::rename(&old, exe) {
                tracing::error!(%error, "прежняя версия не вернулась на место");
            }
        })
    };
    write().map_err(|error| {
        let _ = fs::remove_file(&new);
        UpdateError::Replace(error)
    })
}

/// Вызывается при запуске: ждёт, пока закроется прежняя версия, и убирает её.
/// Пока она работает, её файл не удаляется.
pub fn finish(exe: &Path) {
    let old = beside(exe, ".old");
    let started = Instant::now();
    while let Err(error) = remove(&old) {
        if started.elapsed() > PATIENCE {
            tracing::warn!(%error, "прежняя версия программы ещё не убрана");
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn remove(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn beside(exe: &Path, ending: &str) -> PathBuf {
    let mut name = OsString::from(exe);
    name.push(ending);
    PathBuf::from(name)
}

fn read_key(text: &str) -> Option<VerifyingKey> {
    let bytes = BASE64_STANDARD.decode(text.trim()).ok()?;
    VerifyingKey::from_bytes(&bytes.try_into().ok()?).ok()
}

/// «0.10.2» новее, чем «0.9.9». Непонятная версия не новее никакой.
#[must_use]
pub fn numbers(version: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = version
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}

#[cfg(test)]
mod tests {
    use tiny_http::{Response, Server};

    use super::*;

    const PROGRAM: &[u8] = b"MZ new program new program new program";

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn release(version: &str) -> Release {
        let packed = pack(PROGRAM).expect("сжимается");
        Release {
            version: version.to_owned(),
            notes: "Новое".to_owned(),
            file: "app.update".to_owned(),
            packed_bytes: packed.len() as u64,
            size_bytes: PROGRAM.len() as u64,
            sha256: checksum(PROGRAM),
        }
    }

    /// Сервер с одним описанием и одним файлом. Доверяет ключу 1.
    fn server(description: Option<String>, file: Vec<u8>) -> Updates {
        let server = Server::http("127.0.0.1:0").expect("порт свободен");
        let address = server.server_addr().to_ip().expect("адрес есть");
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                let answer = if request.url().starts_with("/latest.json?") {
                    description.clone().map(String::into_bytes)
                } else {
                    Some(file.clone())
                };
                let _ = match answer {
                    Some(bytes) => request.respond(Response::from_data(bytes)),
                    None => request.respond(Response::from_string("нет").with_status_code(404)),
                };
            }
        });
        Updates {
            key: Some(key(1).verifying_key()),
            ..Updates::at(&format!("http://{address}"))
        }
    }

    fn signed(release: &Release, by: u8) -> String {
        let signed = Signed::new(release, &key(by)).expect("подписывается");
        serde_json::to_string(&signed).expect("записывается")
    }

    #[test]
    fn only_newer_versions_are_offered() {
        for (version, is_offered) in [
            ("0.2.0", true),
            ("0.10.0", true),
            ("1.0.0", true),
            ("0.1.0", false),
            ("0.0.9", false),
            ("новая", false),
        ] {
            let updates = server(Some(signed(&release(version), 1)), Vec::new());
            let found = updates.newer_than("0.1.0").expect("подпись верна");
            assert_eq!(found.is_some(), is_offered, "{version}");
        }
        let none = server(None, Vec::new());
        assert!(none.newer_than("0.1.0").expect("ответ понятен").is_none());
    }

    #[test]
    fn foreign_signature_and_changed_description_are_refused() {
        let good = signed(&release("0.2.0"), 1);
        for bad in [
            signed(&release("0.2.0"), 2),
            good.replace("0.2.0", "0.3.0"),
            good.replace("\"signature\":\"", "\"signature\":\"AA"),
        ] {
            let error = server(Some(bad), Vec::new()).newer_than("0.1.0");
            assert!(matches!(error, Err(UpdateError::BadSignature)));
        }
        let not_set_up = Updates {
            key: None,
            ..server(Some(good), Vec::new())
        };
        assert!(matches!(
            not_set_up.newer_than("0.1.0"),
            Err(UpdateError::NotSetUp)
        ));
    }

    #[test]
    fn changed_program_is_refused() {
        let good = pack(PROGRAM).expect("сжимается");
        let mut count = 0;
        let program = server(None, good.clone())
            .fetch(&release("0.2.0"), &mut |bytes| count += bytes)
            .expect("файл подходит");
        assert_eq!(program, PROGRAM);
        assert_eq!(count, good.len() as u64);

        let mut other = PROGRAM.to_vec();
        other[10] ^= 1;
        let other = pack(&other).expect("сжимается");
        let mut description = release("0.2.0");
        description.packed_bytes = other.len() as u64;
        let refused = server(None, other).fetch(&description, &mut |_| {});
        assert!(matches!(refused, Err(UpdateError::Damaged)));
    }

    #[test]
    fn program_is_replaced_and_the_old_one_is_removed() {
        let dir = tempfile::tempdir().expect("временная папка");
        let exe = dir.path().join("LDRUGT.exe");
        fs::write(&exe, "old").expect("файл пишется");
        fs::write(beside(&exe, ".old"), "older").expect("файл пишется");
        replace(&exe, PROGRAM).expect("файл заменён");
        assert_eq!(fs::read(&exe).expect("файл есть"), PROGRAM);
        assert_eq!(fs::read(beside(&exe, ".old")).expect("файл есть"), b"old");
        finish(&exe);
        let left = fs::read_dir(dir.path()).expect("папка есть").count();
        assert_eq!(left, 1);
    }

    #[test]
    fn failed_replacement_leaves_the_program_in_place() {
        let dir = tempfile::tempdir().expect("временная папка");
        let exe = dir.path().join("LDRUGT.exe");
        fs::write(&exe, "old").expect("файл пишется");
        // На месте прежней версии папка: её так не убрать.
        fs::create_dir(beside(&exe, ".old")).expect("папка создаётся");
        assert!(matches!(
            replace(&exe, PROGRAM),
            Err(UpdateError::Replace(_))
        ));
        assert_eq!(fs::read(&exe).expect("файл есть"), b"old");
        assert!(!beside(&exe, ".new").exists());
    }
}
