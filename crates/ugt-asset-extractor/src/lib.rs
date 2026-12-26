//! Чтение текста из файлов игры. О самих играх этот модуль ничего не знает:
//! он получает содержимое файла и возвращает строки.
//!
//! JSON, XML и CSV можно не только прочитать, но и собрать с переводом. Бандлы
//! Unity только читаются: UGT их не переписывает.

pub mod dotnet;
pub mod loose;
pub mod unity;

use thiserror::Error;

/// Файл не удалось разобрать. Внутри причина простыми словами.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct FormatError(pub String);

impl FormatError {
    fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

/// Есть ли в тексте хотя бы одно слово на латинице. Без этого переводить нечего.
#[must_use]
pub fn has_english_words(text: &str) -> bool {
    text.split(|c: char| !c.is_alphabetic())
        .any(|word| word.chars().count() > 1 && word.chars().all(|c| c.is_ascii_alphabetic()))
}
