use serde::{Deserialize, Serialize};

/// Откуда взялся перевод.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Model,
    /// Написал или исправил пользователь.
    User,
    /// Пришёл из файла другого человека.
    Import,
}

impl Origin {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::User => "user",
            Self::Import => "import",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Model, Self::User, Self::Import]
            .into_iter()
            .find(|origin| origin.as_str() == name)
    }
}

/// Проверил ли перевод человек.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewStatus {
    Draft,
    Reviewed,
    /// Не подошёл: больше не предлагается.
    Rejected,
}

impl ReviewStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Reviewed => "reviewed",
            Self::Rejected => "rejected",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Draft, Self::Reviewed, Self::Rejected]
            .into_iter()
            .find(|status| status.as_str() == name)
    }
}

/// Перевод, который нашёлся в памяти.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recalled {
    pub text: String,
    pub origin: Origin,
    pub status: ReviewStatus,
}

/// Слово из словаря.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub source: String,
    /// `None`: слово не переводится.
    pub translation: Option<String>,
}

/// Насколько перевод может быть длиннее оригинала. Точный размер надписи в
/// игре неизвестен, поэтому длинные строки только отмечаются.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LengthLimits {
    /// Строки до стольких знаков считаются короткими: это кнопки и названия.
    pub short_up_to: usize,
    /// Наибольшая длина в процентах от оригинала.
    pub short_percent: usize,
    pub long_percent: usize,
}

impl Default for LengthLimits {
    fn default() -> Self {
        Self {
            short_up_to: 20,
            short_percent: 200,
            long_percent: 150,
        }
    }
}

/// Чего пользователь ждёт от перевода игры.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    /// Слова пользователя: перевод без них считается неверным.
    pub terms: Vec<Term>,
    /// Слова мира игры, которым перевод выбрала программа. Это подсказки.
    pub found: Vec<Term>,
    pub length: LengthLimits,
}
