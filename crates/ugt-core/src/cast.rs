use serde::{Deserialize, Serialize};

/// Род персонажа. В русском от него зависят глаголы и прилагательные.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Gender {
    Woman,
    Man,
}

impl Gender {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Woman => "woman",
            Self::Man => "man",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Woman, Self::Man]
            .into_iter()
            .find(|gender| gender.as_str() == name)
    }
}

/// Персонаж игры.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Character {
    /// Имя так, как оно написано в игре. Может быть и меткой: `{PlayerName}`.
    pub name: String,
    /// Как имя пишется по-русски.
    pub translation: Option<String>,
    /// `None`, если из текста игры род не понятен: угадывать его нельзя.
    pub gender: Option<Gender>,
    /// Пользователь проверил эту запись: написание имени обязательно.
    pub by_user: bool,
}

/// Кто есть в игре.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cast {
    /// Главный герой, если пользователь сказал, кто он.
    pub hero: Option<Gender>,
    pub characters: Vec<Character>,
}
