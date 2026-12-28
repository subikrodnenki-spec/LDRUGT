//! Жалобы: отправить может каждый, прочитать только хозяин каталога.

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ugt_core::Engine;

use crate::{Catalog, CatalogError, known_engine};

/// Самое короткое и самое длинное описание, в знаках: столько же указано в
/// `server/catalog.sql`.
pub const SHORTEST_MESSAGE: usize = 10;
pub const LONGEST_MESSAGE: usize = 2000;
pub const LONGEST_ANSWER: usize = 1000;

/// Что уходит вместе с описанием, чтобы ошибку можно было повторить.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    /// Название игры.
    pub title: String,
    pub engine: Engine,
    pub engine_version: Option<String>,
    pub steam_id: Option<u32>,
    /// Отпечаток сборки игры.
    pub fingerprint: Option<String>,
    /// Какой перевод стоит, словами.
    pub translation: String,
    /// Его номер, если он взят из каталога.
    pub catalog_id: Option<String>,
    pub ugt_version: String,
}

/// Жалоба, которую читает хозяин каталога.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub id: String,
    pub title: String,
    pub message: String,
    #[serde(deserialize_with = "known_engine")]
    pub engine: Engine,
    pub engine_version: Option<String>,
    pub steam_id: Option<u32>,
    pub fingerprint: Option<String>,
    pub translation: String,
    pub ugt_version: String,
    pub created_at: String,
    /// Номер перевода в каталоге; `None`, если он не оттуда или уже убран.
    pub entry: Option<String>,
    /// Этот перевод уже спрятан из каталога.
    pub hidden: bool,
    /// Сколько картинок приложено.
    pub pictures: u32,
    /// Сервер знает, кому вернуть ответ. У старых жалоб это не записано.
    #[serde(default)]
    pub can_answer: bool,
    #[serde(default)]
    pub answer: Option<String>,
    /// Игрок прочитал ответ.
    #[serde(default)]
    pub seen: bool,
}

/// Ответ хозяина каталога на жалобу этого пользователя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// Номер жалобы.
    pub id: String,
    pub title: String,
    /// Что написал пользователь.
    pub message: String,
    pub answer: String,
    pub answered_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inbox {
    pub total: usize,
    pub rows: Vec<Report>,
}

#[derive(Deserialize)]
struct Picture {
    picture: String,
}

impl Catalog {
    /// Отправляет жалобу. `pictures`: картинки JPEG.
    pub fn report(
        &self,
        key: &str,
        facts: &Facts,
        message: &str,
        pictures: &[impl AsRef<[u8]>],
    ) -> Result<(), CatalogError> {
        let pictures: Vec<_> = pictures
            .iter()
            .map(|picture| BASE64_STANDARD.encode(picture))
            .collect();
        self.call::<Value>(
            "catalog_report",
            &json!({
                "p_key": key,
                "p_title": facts.title,
                "p_message": message,
                "p_engine": facts.engine,
                "p_engine_version": facts.engine_version,
                "p_steam_id": facts.steam_id,
                "p_fingerprint": facts.fingerprint,
                "p_translation": facts.translation,
                "p_catalog_id": facts.catalog_id,
                "p_ugt_version": facts.ugt_version,
                "p_pictures": pictures,
            }),
        )
        .map(|_| ())
        .map_err(|error| match error {
            CatalogError::Full => CatalogError::TooManyReports,
            error => error,
        })
    }

    /// Жалобы, новые сверху.
    pub fn inbox(&self, key: &str, offset: usize) -> Result<Inbox, CatalogError> {
        self.call("catalog_inbox", &json!({"p_key": key, "p_offset": offset}))
    }

    /// Картинка к жалобе. Её прислал чужой человек: перед показом её нужно
    /// проверить.
    pub fn inbox_picture(
        &self,
        key: &str,
        report: &str,
        number: u32,
    ) -> Result<Vec<u8>, CatalogError> {
        let answer: Picture = self.call(
            "catalog_inbox_picture",
            &json!({"p_key": key, "p_id": report, "p_number": number}),
        )?;
        BASE64_STANDARD
            .decode(answer.picture)
            .map_err(|_| CatalogError::Damaged)
    }

    /// Отвечает на жалобу или меняет прежний ответ.
    pub fn answer(&self, key: &str, report: &str, answer: &str) -> Result<(), CatalogError> {
        self.call::<Value>(
            "catalog_inbox_answer",
            &json!({"p_key": key, "p_id": report, "p_answer": answer}),
        )
        .map(|_| ())
    }

    /// Непрочитанные ответы на жалобы этого пользователя.
    pub fn answers(&self, key: &str) -> Result<Vec<Answer>, CatalogError> {
        self.call("catalog_answers", &json!({"p_key": key}))
    }

    /// Этот ответ больше показывать не нужно.
    pub fn answer_seen(
        &self,
        key: &str,
        report: &str,
        answered_at: &str,
    ) -> Result<(), CatalogError> {
        self.call::<Value>(
            "catalog_answer_seen",
            &json!({"p_key": key, "p_id": report, "p_answered_at": answered_at}),
        )
        .map(|_| ())
    }

    /// Удаляет разобранную жалобу.
    pub fn close_report(&self, key: &str, report: &str) -> Result<(), CatalogError> {
        self.call::<Value>(
            "catalog_inbox_close",
            &json!({"p_key": key, "p_id": report}),
        )
        .map(|_| ())
    }

    /// Прячет чужой перевод из каталога или показывает его снова.
    pub fn hide(&self, key: &str, entry: &str, hidden: bool) -> Result<(), CatalogError> {
        self.call::<Value>(
            "catalog_hide",
            &json!({"p_key": key, "p_id": entry, "p_hidden": hidden}),
        )
        .map(|_| ())
    }
}
