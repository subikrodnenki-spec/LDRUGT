//! Каталог переводов на общем сервере. Функции, которые здесь вызываются,
//! описаны в `server/catalog.sql` и `server/statistics.sql`.
//!
//! Серверу верить нельзя так же, как и чужому файлу: ответы ограничены по
//! размеру, а скачанный перевод проверяет `ugt-sharing`.

mod reports;
mod statistics;

use std::io::Read;
use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use reqwest::blocking::{Client, Response};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use ugt_core::Engine;
use ugt_sharing::{Manifest, checksum};

pub use reports::{
    Answer, Facts, Inbox, LONGEST_ANSWER, LONGEST_MESSAGE, Report, SHORTEST_MESSAGE,
};
pub use statistics::{Bar, Deed, Event, Feed, Happened, Peak, Period, Statistics, Step, Version};

/// Адрес сервера и открытый ключ. Ключ не тайный: он есть в каждой копии
/// программы и разрешает только то, что описано в `server/catalog.sql`. Если
/// каталог переедет, менять нужно только здесь.
const ADDRESS: &str = "https://wnbmjvrbjdtmanyujidh.supabase.co";
const PUBLIC_KEY: &str = "sb_publishable_0tn4ngv7ghzIdu1l6XAFVw_Rrhv2FPF";

/// Больше сервер не примет: столько же указано в `server/catalog.sql`.
const LARGEST_PACKAGE: usize = 4 * 1024 * 1024;
/// Файл внутри ответа занимает на треть больше места.
const LARGEST_ANSWER: u64 = 6 * 1024 * 1024;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error(
        "каталог сейчас недоступен: нет связи с сервером. Проверьте интернет и попробуйте \
         позже. Остальное в LDRUGT работает и без каталога"
    )]
    Offline,
    #[error("каталог ещё не настроен: на сервере нет нужных таблиц")]
    NotSetUp,
    #[error("этого перевода в каталоге больше нет")]
    NotFound,
    #[error("сегодня вы отправили слишком много. Попробуйте завтра")]
    TooOften,
    #[error("вы уже выложили очень много переводов. Уберите лишние и попробуйте снова")]
    TooMany,
    #[error("перевод слишком большой для каталога. Им можно поделиться файлом")]
    TooBig,
    #[error("в каталоге закончилось место. Переводом можно поделиться файлом")]
    Full,
    #[error("жалоб сейчас очень много, и место для них закончилось. Попробуйте позже")]
    TooManyReports,
    #[error("это видит только хозяин каталога")]
    NotOwner,
    #[error("сервер не принял то, что вы отправили")]
    Refused,
    #[error("перевод скачался с ошибкой, попробуйте ещё раз")]
    Damaged,
    #[error("сервер ответил непонятно (ошибка {0}). Попробуйте позже")]
    Server(u16),
}

/// Перевод в каталоге.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    /// Название игры.
    pub title: String,
    pub author: Option<String>,
    pub note: Option<String>,
    pub based_on: Option<String>,
    /// Движок игры. `Unknown`, если его знает только более новая версия UGT.
    #[serde(deserialize_with = "known_engine")]
    pub engine: Engine,
    pub steam_id: Option<u32>,
    pub lines: usize,
    pub reviewed: usize,
    pub size_bytes: u64,
    pub sha256: String,
    pub downloads: u64,
    pub updated_at: String,
    /// Этот перевод выложен с этого компьютера.
    pub mine: bool,
    /// Сколько человек оценили перевод.
    #[serde(default)]
    pub votes: u64,
    /// Средняя оценка от 1 до 5; `None`, если оценок нет.
    #[serde(default)]
    pub rating: Option<f32>,
    /// Оценка этого пользователя.
    #[serde(default)]
    pub my_stars: Option<u8>,
}

fn known_engine<'de, D: serde::Deserializer<'de>>(source: D) -> Result<Engine, D::Error> {
    let name = Value::deserialize(source)?;
    Ok(serde_json::from_value(name).unwrap_or(Engine::Unknown))
}

/// Часть списка.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Found {
    pub total: usize,
    pub rows: Vec<Entry>,
    /// Сколько жалоб ждут ответа. Сервер говорит это только хозяину каталога.
    #[serde(default)]
    pub reports: Option<usize>,
}

#[derive(Deserialize)]
struct Downloaded {
    sha256: String,
    package: String,
}

#[derive(Deserialize)]
struct Published {
    id: String,
}

/// Отказ сервера. Причину называют функции из `server/catalog.sql`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
    code: String,
    message: String,
}

/// Связь с каталогом.
#[derive(Debug, Clone)]
pub struct Catalog {
    address: String,
}

impl Default for Catalog {
    fn default() -> Self {
        Self::at(ADDRESS)
    }
}

impl Catalog {
    /// Каталог по другому адресу: для проверок.
    #[must_use]
    pub fn at(address: &str) -> Self {
        Self {
            address: address.trim_end_matches('/').to_owned(),
        }
    }

    /// Ищет переводы по названию игры, порядок выбирает сервер. `key`: тайный ключ автора,
    /// по нему сервер узнаёт свои переводы.
    pub fn search(
        &self,
        key: &str,
        text: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Found, CatalogError> {
        self.call(
            "catalog_search",
            &json!({"p_key": key, "p_search": text, "p_offset": offset, "p_limit": limit}),
        )
    }

    /// Сведения об одном переводе.
    pub fn entry(&self, key: &str, id: &str) -> Result<Entry, CatalogError> {
        self.call("catalog_entry", &json!({"p_key": key, "p_id": id}))
    }

    /// Ставит или меняет оценку перевода, от 1 до 5.
    pub fn rate(&self, key: &str, id: &str, stars: u8) -> Result<Entry, CatalogError> {
        self.call(
            "catalog_rate",
            &json!({"p_key": key, "p_id": id, "p_stars": stars}),
        )
    }

    /// Скачивает файл перевода. Что внутри, проверяет `ugt-sharing`.
    pub fn download(&self, id: &str) -> Result<Vec<u8>, CatalogError> {
        let answer: Downloaded = self.call("catalog_download", &json!({"p_id": id}))?;
        let bytes = BASE64_STANDARD
            .decode(answer.package)
            .map_err(|_| CatalogError::Damaged)?;
        if checksum(&bytes) != answer.sha256 {
            return Err(CatalogError::Damaged);
        }
        Ok(bytes)
    }

    /// Выкладывает перевод и возвращает его номер. `id`: номер своего прежнего
    /// перевода, который нужно обновить.
    pub fn publish(
        &self,
        key: &str,
        id: Option<&str>,
        manifest: &Manifest,
        package: &[u8],
    ) -> Result<String, CatalogError> {
        if package.len() > LARGEST_PACKAGE {
            return Err(CatalogError::TooBig);
        }
        let published: Published = self.call(
            "catalog_publish",
            &json!({
                "p_key": key,
                "p_id": id,
                "p_title": manifest.title,
                "p_author": manifest.author,
                "p_note": manifest.note,
                "p_based_on": manifest.based_on,
                "p_engine": manifest.engine,
                "p_steam_id": manifest.steam_id,
                "p_fingerprint": manifest.fingerprint,
                "p_lines": manifest.lines,
                "p_reviewed": manifest.reviewed,
                "p_ugt_version": manifest.ugt_version,
                "p_package": BASE64_STANDARD.encode(package),
            }),
        )?;
        Ok(published.id)
    }

    /// Убирает свой перевод из каталога.
    pub fn remove(&self, key: &str, id: &str) -> Result<(), CatalogError> {
        self.call::<Value>("catalog_remove", &json!({"p_key": key, "p_id": id}))
            .map(|_| ())
    }

    fn call<T: DeserializeOwned>(&self, function: &str, body: &Value) -> Result<T, CatalogError> {
        let offline = |error: reqwest::Error| {
            // Адрес в журнале не нужен, а тела запроса в ошибке нет.
            tracing::warn!(error = %error.without_url(), function, "каталог не ответил");
            CatalogError::Offline
        };
        let response = Client::builder()
            .user_agent(concat!("ugt/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(self.address.starts_with("https://"))
            .build()
            .and_then(|client| {
                client
                    .post(format!("{}/rest/v1/rpc/{function}", self.address))
                    .header("apikey", PUBLIC_KEY)
                    .json(body)
                    .send()
            })
            .map_err(offline)?;
        let status = response.status().as_u16();
        let answer = read(response)?;
        if (200..300).contains(&status) {
            return serde_json::from_slice(&answer).map_err(|error| {
                tracing::error!(%error, function, "ответ каталога не разобран");
                CatalogError::Server(status)
            });
        }
        let refusal: Refusal = serde_json::from_slice(&answer).unwrap_or_default();
        tracing::warn!(
            status,
            code = refusal.code,
            message = refusal.message,
            function,
            "каталог отказал"
        );
        Err(explain(status, &refusal))
    }
}

fn read(response: Response) -> Result<Vec<u8>, CatalogError> {
    let mut bytes = Vec::new();
    response
        .take(LARGEST_ANSWER + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| CatalogError::Offline)?;
    if bytes.len() as u64 > LARGEST_ANSWER {
        return Err(CatalogError::Damaged);
    }
    Ok(bytes)
}

fn explain(status: u16, refusal: &Refusal) -> CatalogError {
    match (refusal.message.as_str(), refusal.code.as_str()) {
        ("not_found", _) => CatalogError::NotFound,
        ("too_often", _) => CatalogError::TooOften,
        ("too_many", _) => CatalogError::TooMany,
        ("too_big", _) => CatalogError::TooBig,
        ("full", _) => CatalogError::Full,
        ("not_owner", _) => CatalogError::NotOwner,
        // Такой функции или таблицы на сервере нет.
        (_, "PGRST202" | "42883" | "42P01") => CatalogError::NotSetUp,
        ("bad_request", _) | (_, "23514" | "23502" | "22023") => CatalogError::Refused,
        // Так отвечает сервер, который уснул или ещё просыпается.
        _ if status >= 500 => CatalogError::Offline,
        _ => CatalogError::Server(status),
    }
}
