//! Обмен переводами: перевод игры собирается в один файл, а чужой файл
//! проверяется и ждёт в базе, пока его не поставят в игру.

mod format;
mod identity;

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use ugt_core::{
    Cast, GameId, GameRepository, Origin, Recalled, ReviewStatus, Rules, SourceString,
    StorageError, StringId, Support, Term,
};
use ugt_database::{Database, SharedPackage, SharedString, source_hash};
use ugt_translation::Checker;

use identity::Verdict;

pub use format::{
    LARGEST_FILE, LONGEST_LINE, LONGEST_NOTE, Manifest, Package, checksum, line_of, text_of,
};

#[derive(Debug, Error)]
pub enum SharingError {
    #[error("переведённых строк ещё нет. Сначала русифицируйте игру")]
    NothingToShare,
    #[error("в этом переводе нет ничего вашего: он целиком взят у другого игрока")]
    NotYours,
    #[error("напишите название игры")]
    NoTitle,
    #[error("файл с переводом не загружен: {0}")]
    BadFile(&'static str),
    #[error("этот перевод сделан для другой игры: «{0}». В вашу игру он не поставлен")]
    WrongGame(String),
    #[error(
        "LDRUGT не смогла убедиться, что это игра «{0}», поэтому перевод не поставлен: \
         перевод чужой игры испортил бы текст"
    )]
    NotSure(String),
    #[error("перевести эту игру нельзя: {0}")]
    Unsupported(String),
    #[error("не удалось собрать файл перевода: {0}")]
    Pack(String),
    #[error("не удалось {action}: {source}")]
    File {
        action: &'static str,
        source: std::io::Error,
    },
    #[error(transparent)]
    Storage(#[from] StorageError),
}

/// Что автор пишет о своём переводе сам.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub title: String,
    pub author: Option<String>,
    pub note: Option<String>,
}

/// Что вышло из загрузки чужого перевода.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Received {
    pub title: String,
    pub author: Option<String>,
    /// Строк в переводе.
    pub lines: usize,
    /// Испорченные строки: они пропущены.
    pub damaged: usize,
    /// Добавлено слов и персонажей в словарь игры.
    pub terms: usize,
}

/// Загруженный чужой перевод для показа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shared {
    pub title: String,
    pub author: Option<String>,
    pub note: Option<String>,
    pub lines: usize,
    pub reviewed: usize,
    /// Сколько строк игры нашлось в переводе и сколько их всего. `None`, если
    /// строки станут известны только во время игры.
    pub matched: Option<usize>,
    pub total: Option<usize>,
    /// Перевод сделан для точно такой же версии игры.
    pub same_version: bool,
    pub catalog_id: Option<String>,
    pub sha256: String,
    pub imported_at: String,
}

/// Собирает перевод игры. `steam_id`: номер игры в Steam, если она оттуда.
pub fn export(
    database: &Database,
    game: GameId,
    details: &Details,
    steam_id: Option<u32>,
) -> Result<Package, SharingError> {
    let report = database.game_report(game)?;
    let translations = database.translations_to_share(game)?;
    if translations.is_empty() {
        return Err(SharingError::NothingToShare);
    }
    let shared = shared(database, game)?;
    if shared.is_some()
        && translations
            .iter()
            .all(|(_, origin)| *origin == Origin::Import)
    {
        return Err(SharingError::NotYours);
    }
    let strings: Vec<_> = translations.into_iter().map(|(string, _)| string).collect();
    let title = line_of(&details.title).ok_or(SharingError::NoTitle)?;
    let manifest = Manifest {
        author: details.author.as_deref().and_then(line_of),
        note: details
            .note
            .as_deref()
            .and_then(|note| format::text_of(note, format::LONGEST_NOTE)),
        based_on: shared.map(|shared| shared.author.unwrap_or(shared.title)),
        product: line_of(&report.title),
        steam_id,
        lines: strings.len(),
        reviewed: strings.iter().filter(|string| string.is_reviewed).count(),
        hero: database.hero(game)?,
        ..Manifest::new(title, report.engine, report.fingerprint)
    };
    Ok(Package {
        manifest,
        strings,
        // Общий словарь и пояснения к словам остаются у автора: они не об игре.
        terms: database
            .glossary(game)?
            .into_iter()
            .filter(|term| !term.common && !term.found)
            .map(|term| Term {
                source: term.source,
                translation: term.translation,
            })
            .collect(),
        characters: database
            .characters(game)?
            .into_iter()
            .filter(|character| character.by_user)
            .collect(),
        damaged: 0,
    })
}

/// Записывает перевод в файл и возвращает число строк.
pub fn save(package: &Package, path: &Path) -> Result<usize, SharingError> {
    fs::write(path, package.to_bytes()?).map_err(|source| SharingError::File {
        action: "записать файл",
        source,
    })?;
    Ok(package.strings.len())
}

/// Читает файл перевода, но не больше разрешённого.
pub fn load(path: &Path) -> Result<Vec<u8>, SharingError> {
    let read = |source| SharingError::File {
        action: "прочитать файл",
        source,
    };
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(read)?
        .take(LARGEST_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(read)?;
    Ok(bytes)
}

/// Проверяет чужой перевод и записывает его для игры. В саму игру он попадёт
/// при следующей русификации. `strings`: весь текст игры, который видно в её
/// файлах, `steam_id`: номер игры в Steam, `catalog_id`: откуда перевод, если он
/// из каталога.
pub fn import(
    database: &Database,
    game: GameId,
    bytes: &[u8],
    strings: &[SourceString],
    steam_id: Option<u32>,
    catalog_id: Option<&str>,
) -> Result<Received, SharingError> {
    let package = Package::read(bytes)?;
    let report = database.game_report(game)?;
    if let Support::None { reason } = report.support {
        return Err(SharingError::Unsupported(reason));
    }
    let wrong = || SharingError::WrongGame(package.manifest.title.clone());
    match identity::compare(
        &package.manifest,
        &package.strings,
        &report,
        steam_id,
        strings,
    ) {
        Verdict::Same => {}
        Verdict::Different => return Err(wrong()),
        Verdict::Unknown => return Err(SharingError::NotSure(package.manifest.title)),
    }
    let matched = count_fitting(&package.strings, strings);
    if !strings.is_empty() && matched == 0 {
        return Err(wrong());
    }
    let manifest = serde_json::to_string(&package.manifest)
        .map_err(|error| SharingError::Pack(error.to_string()))?;
    database.save_shared_package(
        game,
        &SharedPackage {
            sha256: checksum(bytes),
            manifest,
            catalog_id: catalog_id.map(str::to_owned),
            fits: (!strings.is_empty()).then_some((matched, strings.len())),
            imported_at: String::new(),
        },
        &package.strings,
    )?;
    let terms = database.add_terms(game, &package.terms)?
        + database.add_characters(game, &package.characters)?;
    if database.hero(game)?.is_none() && package.manifest.hero.is_some() {
        database.save_hero(game, package.manifest.hero)?;
    }
    let received = Received {
        title: package.manifest.title,
        author: package.manifest.author,
        lines: package.strings.len(),
        damaged: package.damaged,
        terms,
    };
    tracing::info!(?received, matched, "загружен чужой перевод");
    Ok(received)
}

/// Какой чужой перевод загружен для игры.
pub fn shared(database: &Database, game: GameId) -> Result<Option<Shared>, StorageError> {
    let Some(package) = database.shared_package(game)? else {
        return Ok(None);
    };
    let manifest: Manifest = serde_json::from_str(&package.manifest)
        .map_err(|_| StorageError::CorruptedRecord("описание чужого перевода".to_owned()))?;
    let report = database.game_report(game)?;
    Ok(Some(Shared {
        title: manifest.title,
        author: manifest.author,
        note: manifest.note,
        lines: manifest.lines,
        reviewed: manifest.reviewed,
        matched: package.fits.map(|(matched, _)| matched),
        total: package.fits.map(|(_, total)| total),
        same_version: manifest.fingerprint == report.fingerprint,
        catalog_id: package.catalog_id,
        sha256: package.sha256,
        imported_at: package.imported_at,
    }))
}

/// Сколько строк игры есть в переводе и проходит проверку: там же, где у
/// автора, или хотя бы с тем же текстом.
fn count_fitting(translations: &[SharedString], strings: &[SourceString]) -> usize {
    let mut same_place: HashMap<(&StringId, &str), &SharedString> = HashMap::new();
    let mut same_text: HashMap<&str, &SharedString> = HashMap::new();
    for translation in translations {
        same_place.insert((&translation.id, &translation.hash), translation);
        same_text.entry(&translation.hash).or_insert(translation);
    }
    let (cast, rules) = (Cast::default(), Rules::default());
    let checker = Checker {
        cast: &cast,
        rules: &rules,
    };
    strings
        .iter()
        .filter(|string| {
            let hash = source_hash(&string.text);
            let found = same_place
                .get(&(&string.id, hash.as_str()))
                .or_else(|| same_text.get(hash.as_str()));
            found.is_some_and(|found| {
                let recalled = Recalled {
                    text: found.translation.clone(),
                    origin: Origin::Import,
                    status: if found.is_reviewed {
                        ReviewStatus::Reviewed
                    } else {
                        ReviewStatus::Draft
                    },
                };
                checker.known(&string.text, None, recalled).is_some()
            })
        })
        .count()
}
