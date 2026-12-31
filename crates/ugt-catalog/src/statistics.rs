//! Сколько людей пользуются программой и что они переводят. Функции сервера
//! описаны в `server/statistics.sql`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ugt_core::Engine;

use crate::{Catalog, CatalogError, known_engine};

/// Что сделали с игрой.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Deed {
    /// Перевели сами.
    Translated,
    /// Поставили готовый перевод другого игрока.
    Taken,
    /// Поставили перевод ещё раз.
    Updated,
    /// Вернули оригинал.
    Restored,
}

/// Событие без указания, у кого оно произошло.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub deed: Deed,
    pub engine: Engine,
    /// Номер в Steam и название. У игр не из Steam название это имя папки, а в
    /// нём может оказаться что угодно, поэтому его нет.
    pub steam: Option<(u32, String)>,
    pub lines: usize,
}

/// За какое время показать.
#[derive(Debug, Clone, Deserialize)]
pub struct Period {
    /// ISO 8601. `None`: с самого начала.
    pub from: Option<String>,
    pub to: String,
}

/// Чему равен один столбик графика.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Hour,
    Day,
    Week,
    Month,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Statistics {
    /// Когда программа впервые сообщила о себе.
    pub since: Option<String>,
    pub online: u64,
    pub people_ever: u64,
    pub people: u64,
    pub newcomers: u64,
    pub peak: Option<Peak>,
    pub translated: u64,
    pub taken: u64,
    pub bars: Vec<Bar>,
    pub versions: Vec<Version>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Peak {
    pub people: u64,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    /// Местное время без пояса: «2026-12-31T10:00».
    pub at: String,
    pub people: u64,
    pub peak: u64,
    pub games: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub version: String,
    pub people: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Feed {
    pub total: usize,
    pub rows: Vec<Happened>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Happened {
    pub at: String,
    /// `Deed` или «joined», «published», «reported».
    pub kind: String,
    #[serde(default, deserialize_with = "maybe_engine")]
    pub engine: Option<Engine>,
    pub steam_id: Option<u32>,
    pub title: Option<String>,
    pub lines: Option<u64>,
}

fn maybe_engine<'de, D: serde::Deserializer<'de>>(source: D) -> Result<Option<Engine>, D::Error> {
    let name = Value::deserialize(source)?;
    if name.is_null() {
        return Ok(None);
    }
    known_engine(name)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

impl Catalog {
    /// Программа открыта. `person`: случайный номер этой установки.
    pub fn ping(&self, person: &str, version: &str) -> Result<(), CatalogError> {
        self.call::<Value>(
            "stats_ping",
            &json!({"p_person": person, "p_version": version}),
        )
        .map(|_| ())
    }

    pub fn tell(&self, person: &str, event: &Event) -> Result<(), CatalogError> {
        let (steam_id, title) = event.steam.as_ref().map(|(id, title)| (id, title)).unzip();
        self.call::<Value>(
            "stats_event",
            &json!({
                "p_person": person,
                "p_kind": event.deed,
                "p_engine": event.engine,
                "p_steam_id": steam_id,
                "p_title": title,
                "p_lines": event.lines,
            }),
        )
        .map(|_| ())
    }

    /// Числа и графики. `zone`: часовой пояс, например «Europe/Moscow».
    pub fn statistics(
        &self,
        key: &str,
        period: &Period,
        step: Step,
        zone: &str,
    ) -> Result<Statistics, CatalogError> {
        self.call(
            "stats_show",
            &json!({
                "p_key": key, "p_from": period.from, "p_to": period.to,
                "p_step": step, "p_zone": zone,
            }),
        )
    }

    /// Что и когда делали, новое сверху. `group`: «games», «people», «catalog».
    pub fn feed(
        &self,
        key: &str,
        period: &Period,
        group: Option<&str>,
        offset: usize,
    ) -> Result<Feed, CatalogError> {
        self.call(
            "stats_feed",
            &json!({
                "p_key": key, "p_from": period.from, "p_to": period.to,
                "p_group": group, "p_offset": offset,
            }),
        )
    }
}
