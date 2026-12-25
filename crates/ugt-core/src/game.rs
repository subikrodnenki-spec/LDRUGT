use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Постоянный номер игры в приложении.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GameId(Uuid);

impl GameId {
    #[must_use]
    pub fn random() -> Self {
        Self(Uuid::new_v4())
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Uuid::parse_str(text).ok().map(Self)
    }
}

impl fmt::Display for GameId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Движок игры. Переводить UGT умеет не все: решение принимает сканер.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Unity,
    RpgMakerMv,
    RpgMakerMz,
    RpgMakerVxAce,
    RpgMakerVx,
    RpgMakerXp,
    #[serde(rename = "rpg_maker_2000")]
    RpgMaker2000,
    RenPy,
    GameMaker,
    Godot,
    Unreal,
    /// Unreal Engine 3: он устроен совсем не так, как 4 и 5.
    #[serde(rename = "unreal_3")]
    Unreal3,
    /// Движок известен, но переводить игры на нём UGT не умеет. Его название
    /// лежит в отчёте о проверке.
    Other,
    Unknown,
}

impl Engine {
    pub const ALL: [Self; 14] = [
        Self::Unity,
        Self::RpgMakerMv,
        Self::RpgMakerMz,
        Self::RpgMakerVxAce,
        Self::RpgMakerVx,
        Self::RpgMakerXp,
        Self::RpgMaker2000,
        Self::RenPy,
        Self::GameMaker,
        Self::Godot,
        Self::Unreal,
        Self::Unreal3,
        Self::Other,
        Self::Unknown,
    ];

    /// Имя, под которым движок хранится в базе.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unity => "unity",
            Self::RpgMakerMv => "rpg_maker_mv",
            Self::RpgMakerMz => "rpg_maker_mz",
            Self::RpgMakerVxAce => "rpg_maker_vx_ace",
            Self::RpgMakerVx => "rpg_maker_vx",
            Self::RpgMakerXp => "rpg_maker_xp",
            Self::RpgMaker2000 => "rpg_maker_2000",
            Self::RenPy => "ren_py",
            Self::GameMaker => "game_maker",
            Self::Godot => "godot",
            Self::Unreal => "unreal",
            Self::Unreal3 => "unreal_3",
            Self::Other => "other",
            Self::Unknown => "unknown",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|engine| engine.as_str() == text)
    }
}

/// Игра, уже сохранённая в приложении.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: GameId,
    pub title: String,
    pub install_path: PathBuf,
    pub exe_path: PathBuf,
    pub engine: Engine,
    /// Время добавления, UTC, ISO 8601.
    pub created_at: String,
    /// Когда установлен перевод; `None`, если в игре стоит оригинал.
    pub translated_at: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_id_survives_text_round_trip() {
        let id = GameId::random();
        assert_eq!(GameId::parse(&id.to_string()), Some(id));
        assert_eq!(GameId::parse("не номер"), None);
    }

    #[test]
    fn engine_names_match_between_database_and_interface() {
        for engine in Engine::ALL {
            assert_eq!(Engine::parse(engine.as_str()), Some(engine));
            let json = serde_json::to_string(&engine).expect("движок сериализуется");
            assert_eq!(json, format!("\"{}\"", engine.as_str()));
        }
    }
}
