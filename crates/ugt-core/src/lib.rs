//! Общие типы UGT. Здесь нет ни базы данных, ни интерфейса, ни сети:
//! остальные модули зависят от этого, а он не зависит ни от кого из них.

mod adapter;
mod cast;
mod game;
mod job;
mod language;
pub mod layout;
mod localization;
mod name_tag;
mod review;
mod scan;
mod storage;
mod titles;

pub use adapter::{ALREADY_RUSSIAN, EngineAdapter, EngineFindings, InspectError, NO_ENGLISH};
pub use cast::{Cast, Character, Gender};
pub use game::{Engine, Game, GameId};
pub use job::{InvalidTransition, JobState};
pub use language::{
    Language, Script, ScriptCounter, is_english, is_japanese_letter, is_other_latin_language,
    is_russian,
};
pub use localization::{
    Backup, BackupFile, BuiltFile, CancelToken, DiskFiles, GameFiles, LIVE_RESOURCE, LocalizeError,
    SourceString, StringId, TextAdapter, Translations, list_files, read_part,
};
pub use name_tag::NameTag;
pub use review::{LengthLimits, Origin, Recalled, ReviewStatus, Rules, Term};
pub use scan::{Architecture, ScanReport, ScriptingBackend, Support, TextFormat, TextResource};
pub use storage::{
    GameRepository, Installation, JobId, LocalizationStore, StorageError, StoredTranslation,
    VersionId,
};
pub use titles::same_title;
