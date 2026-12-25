//! Обложки игр. Сначала те, что Steam уже скачал для своей библиотеки, а для
//! игр, которых на компьютере нет, с открытых адресов Steam.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use reqwest::blocking::Client;
use serde_json::{Value, json};

/// Сервер, который знает, как называются картинки игры.
const NAMES: &str = "https://api.steampowered.com";
/// Сервер с самими картинками.
const FILES: &str = "https://shared.steamstatic.com";

const LARGEST: u64 = 12 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);

/// Для чего нужна картинка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Обложка, как в библиотеке Steam: 2 к 3.
    Portrait,
    /// Узкая полоса, как в магазине.
    Wide,
    /// Большая картинка для страницы игры, без названия.
    Hero,
    /// Название игры, нарисованное авторами, на прозрачном фоне.
    Logo,
}

impl Kind {
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "portrait" => Some(Self::Portrait),
            "wide" => Some(Self::Wide),
            "hero" => Some(Self::Hero),
            "logo" => Some(Self::Logo),
            _ => None,
        }
    }

    /// Названия файлов в папке Steam: старое и новое.
    fn files(self) -> &'static [&'static str] {
        match self {
            Self::Portrait => &["library_600x900", "library_capsule"],
            Self::Wide => &["library_header", "header"],
            Self::Hero => &["library_hero"],
            Self::Logo => &["logo"],
        }
    }

    /// Поле в ответе Steam. Названий-картинок там нет.
    fn field(self) -> Option<&'static str> {
        match self {
            Self::Portrait => Some("library_capsule"),
            Self::Wide => Some("header"),
            Self::Hero => Some("library_hero"),
            Self::Logo => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Portrait => "portrait",
            Self::Wide => "wide",
            Self::Hero => "hero",
            Self::Logo => "logo",
        }
    }
}

/// Картинка, формат которой определён по содержимому, а не по названию файла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
}

impl Image {
    /// `None`, если это не картинка.
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Option<Self> {
        let mime = match bytes.as_slice() {
            [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
            [0x89, b'P', b'N', b'G', ..] => "image/png",
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => "image/webp",
            _ => return None,
        };
        Some(Self { bytes, mime })
    }

    /// Читает картинку с диска. Слишком большие не читаются.
    #[must_use]
    pub fn read(path: &Path) -> Option<Self> {
        let is_fine = fs::metadata(path).is_ok_and(|file| file.is_file() && file.len() <= LARGEST);
        is_fine
            .then(|| fs::read(path).ok())
            .flatten()
            .and_then(Self::new)
    }
}

/// Где брать обложки.
#[derive(Debug, Clone)]
pub struct Pictures {
    /// Папка Steam. `None`, если он не установлен.
    steam: Option<PathBuf>,
    /// Папка UGT для скачанного.
    downloaded: PathBuf,
    names: String,
    files: String,
}

impl Pictures {
    #[must_use]
    pub fn new(steam: Option<PathBuf>, downloaded: PathBuf) -> Self {
        Self {
            steam,
            downloaded,
            names: NAMES.to_owned(),
            files: FILES.to_owned(),
        }
    }

    /// Картинка, которая уже есть на компьютере.
    #[must_use]
    pub fn local(&self, app_id: u32, kind: Kind) -> Option<Image> {
        self.steam
            .as_deref()
            .and_then(|steam| in_steam(steam, app_id, kind))
            .or_else(|| self.saved(app_id, kind))
            .and_then(|path| Image::read(&path))
    }

    /// То же самое, но недостающее скачивается и запоминается.
    #[must_use]
    pub fn local_or_online(&self, app_id: u32, kind: Kind) -> Option<Image> {
        self.local(app_id, kind).or_else(|| {
            let image = self
                .download(app_id, kind)
                .inspect_err(|error| {
                    tracing::warn!(app_id, error = reason(error), "обложка не скачалась");
                })
                .ok()
                .flatten()?;
            if let Err(error) = self.save(app_id, kind, &image) {
                tracing::warn!(%error, "обложка не сохранилась");
            }
            Some(image)
        })
    }

    fn saved_path(&self, app_id: u32, kind: Kind) -> PathBuf {
        self.downloaded.join(format!("{app_id}-{}", kind.name()))
    }

    fn saved(&self, app_id: u32, kind: Kind) -> Option<PathBuf> {
        Some(self.saved_path(app_id, kind)).filter(|path| path.is_file())
    }

    /// Сначала запись рядом: недописанный файл не должен сойти за обложку.
    fn save(&self, app_id: u32, kind: Kind, image: &Image) -> std::io::Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(&self.downloaded)?;
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let part = self
            .downloaded
            .join(format!("{app_id}-{}.{number}.part", kind.name()));
        fs::write(&part, &image.bytes)?;
        fs::rename(&part, self.saved_path(app_id, kind))
    }

    fn download(&self, app_id: u32, kind: Kind) -> Result<Option<Image>, reqwest::Error> {
        let Some(field) = kind.field() else {
            return Ok(None);
        };
        let client = Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(self.files.starts_with("https://"))
            .build()?;
        let question = json!({
            "ids": [{"appid": app_id}],
            "context": {"language": "russian", "country_code": "US"},
            "data_request": {"include_assets": true},
        });
        let answer: Value = client
            .get(format!("{}/IStoreBrowseService/GetItems/v1/", self.names))
            .query(&[("input_json", question.to_string())])
            .send()?
            .error_for_status()?
            .json()?;
        let assets = &answer["response"]["store_items"][0]["assets"];
        let (Some(format), Some(file)) =
            (assets["asset_url_format"].as_str(), assets[field].as_str())
        else {
            return Ok(None);
        };
        let path = format.replace("${FILENAME}", file);
        let response = client
            .get(format!("{}/store_item_assets/{path}", self.files))
            .send()?
            .error_for_status()?;
        let mut bytes = Vec::new();
        let is_read = response.take(LARGEST + 1).read_to_end(&mut bytes).is_ok();
        Ok((is_read && bytes.len() as u64 <= LARGEST)
            .then(|| Image::new(bytes))
            .flatten())
    }
}

/// Без адреса: в журнале он не нужен.
fn reason(error: &reqwest::Error) -> String {
    error
        .status()
        .map_or_else(|| "нет связи".to_owned(), |status| status.to_string())
}

/// У старых игр картинки лежат прямо в папке игры, у новых в папках с
/// длинными названиями внутри неё.
fn in_steam(steam: &Path, app_id: u32, kind: Kind) -> Option<PathBuf> {
    let game = steam
        .join("appcache")
        .join("librarycache")
        .join(app_id.to_string());
    let list = |folder: &Path| -> Vec<PathBuf> {
        fs::read_dir(folder)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect()
    };
    let (folders, mut files): (Vec<_>, Vec<_>) =
        list(&game).into_iter().partition(|path| path.is_dir());
    files.extend(folders.iter().flat_map(|folder| list(folder)));
    files
        .into_iter()
        .filter_map(|path| Some((rank(path.file_stem()?.to_str()?, kind)?, path)))
        .min()
        .map(|(_, path)| path)
}

/// Насколько подходит файл, меньше лучше. Картинки бывают на разных языках:
/// `library_capsule_russian`. Русская лучше, потом общая, потом английская.
fn rank(stem: &str, kind: Kind) -> Option<usize> {
    kind.files()
        .iter()
        .filter_map(|name| stem.strip_prefix(name))
        .find_map(|rest| match rest {
            "_russian" => Some(0),
            "" => Some(1),
            "_english" => Some(2),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use std::thread;

    use tiny_http::{Response, Server};

    use super::*;

    const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 1];
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 1];

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().expect("есть папка")).expect("папка создана");
        fs::write(path, bytes).expect("файл записан");
    }

    #[test]
    fn pictures_of_old_and_new_games_are_found() {
        let dir = tempfile::tempdir().expect("временная папка");
        let cache = dir.path().join("appcache").join("librarycache");
        write(&cache.join("1/library_600x900.jpg"), JPEG);
        write(&cache.join("1/library_hero_blur.jpg"), JPEG);
        write(&cache.join("2/abc/library_capsule.jpg"), JPEG);
        write(&cache.join("2/def/library_capsule_russian.jpg"), PNG);
        write(&cache.join("2/logo.png"), b"<svg>");
        let pictures = Pictures::new(Some(dir.path().to_path_buf()), dir.path().join("covers"));

        let mime = |app, kind| pictures.local(app, kind).map(|image| image.mime);
        assert_eq!(mime(1, Kind::Portrait), Some("image/jpeg"));
        assert_eq!(mime(1, Kind::Hero), None, "размытая картинка не подходит");
        assert_eq!(mime(2, Kind::Portrait), Some("image/png"), "русская лучше");
        assert_eq!(mime(2, Kind::Logo), None, "это не картинка");
        assert_eq!(mime(3, Kind::Portrait), None);
    }

    #[test]
    fn missing_picture_is_downloaded_once() {
        let dir = tempfile::tempdir().expect("временная папка");
        let server = Server::http("127.0.0.1:0").expect("сервер запущен");
        let address = format!("http://{}", server.server_addr());
        let steam = thread::spawn(move || {
            let mut asked = Vec::new();
            for answer in [
                r#"{"response":{"store_items":[{"assets":{"asset_url_format":"steam/apps/5/${FILENAME}?t=1","library_capsule":"ab/library_capsule.jpg"}}]}}"#.as_bytes(),
                JPEG,
                b"{}",
            ] {
                let request = server.recv().expect("запрос пришёл");
                asked.push(request.url().to_owned());
                request
                    .respond(Response::from_data(answer))
                    .expect("ответ отправлен");
            }
            asked
        });
        let pictures = Pictures {
            names: address.clone(),
            files: address,
            ..Pictures::new(None, dir.path().join("covers"))
        };

        assert_eq!(pictures.local(5, Kind::Portrait), None);
        let image = pictures.local_or_online(5, Kind::Portrait);
        assert_eq!(image.map(|image| image.bytes), Some(JPEG.to_vec()));
        assert!(
            pictures.local(5, Kind::Portrait).is_some(),
            "второй раз без сети"
        );
        assert_eq!(
            pictures.local_or_online(6, Kind::Wide),
            None,
            "Steam не знает игру"
        );
        let asked = steam.join().expect("сервер отработал");
        assert_eq!(
            asked[1],
            "/store_item_assets/steam/apps/5/ab/library_capsule.jpg?t=1"
        );
        assert_eq!(asked.len(), 3);
    }
}
