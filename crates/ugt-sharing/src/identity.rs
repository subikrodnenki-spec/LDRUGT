//! Та ли это игра. Перевод чужой игры испортил бы текст, поэтому без
//! доказательств он не ставится.
//!
//! Лучшие доказательства: тот же номер в Steam, та же сборка или те же
//! длинные строки. Короткие строки не в счёт: «New Game» есть почти везде.
//! Если текста в файлах не видно, остаётся сравнить названия.

use std::collections::HashSet;
use std::path::Path;

use ugt_core::{ScanReport, SourceString, same_title};
use ugt_database::{SharedString, source_hash};

use crate::Manifest;

/// Меньше общих длинных строк бывает и у разных игр.
const ENOUGH_LINES: usize = 5;
/// Какая часть длинных строк должна совпасть, в процентах. После обновления
/// игры или в неполном переводе совпадает не всё.
const ENOUGH_SHARE: usize = 30;
/// Номера в Steam разные, но у пробной и полной версий игры почти один текст.
const SURE_SHARE: usize = 60;
/// Столько слов в строке, чтобы она что-то говорила об игре.
const TELLING_WORDS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Same,
    Different,
    /// Ничего не доказано: ни того, что игра та же, ни того, что другая.
    Unknown,
}

pub fn compare(
    manifest: &Manifest,
    translations: &[SharedString],
    report: &ScanReport,
    steam_id: Option<u32>,
    strings: &[SourceString],
) -> Verdict {
    if manifest.engine != report.engine {
        return Verdict::Different;
    }
    let steam_ids = manifest.steam_id.zip(steam_id);
    if manifest.fingerprint == report.fingerprint || steam_ids.is_some_and(|(a, b)| a == b) {
        return Verdict::Same;
    }
    let evidence = Evidence::new(translations, strings);
    let share = if steam_ids.is_some() {
        SURE_SHARE
    } else {
        ENOUGH_SHARE
    };
    if evidence.common >= ENOUGH_LINES && evidence.common * 100 >= evidence.possible * share {
        return Verdict::Same;
    }
    if steam_ids.is_some() {
        return Verdict::Different;
    }
    if !has_same_name(manifest, report) {
        return if evidence.possible >= ENOUGH_LINES {
            Verdict::Different
        } else {
            Verdict::Unknown
        };
    }
    // Название то же, а текст совсем другой: игры просто назвали одинаково.
    if evidence.possible >= ENOUGH_LINES && evidence.common == 0 {
        Verdict::Different
    } else {
        Verdict::Same
    }
}

/// Сколько длинных строк общие и сколько их могло быть.
struct Evidence {
    common: usize,
    possible: usize,
}

impl Evidence {
    fn new(translations: &[SharedString], strings: &[SourceString]) -> Self {
        let game: HashSet<String> = strings
            .iter()
            .filter(|string| is_telling(&string.id.resource, &string.text))
            .map(|string| source_hash(&string.text))
            .collect();
        // Английского текста в файле нет, поэтому длину видно по переводу.
        let package: HashSet<&str> = translations
            .iter()
            .filter(|line| is_telling(&line.id.resource, &line.translation))
            .map(|line| line.hash.as_str())
            .collect();
        let all: HashSet<&str> = translations.iter().map(|line| line.hash.as_str()).collect();
        Self {
            common: game.iter().filter(|hash| all.contains(&***hash)).count(),
            possible: game.len().min(package.len()),
        }
    }
}

fn is_telling(resource: &str, text: &str) -> bool {
    let words = text
        .split_whitespace()
        .filter(|word| word.chars().filter(|c| c.is_alphabetic()).count() > 1);
    // В китайском и японском пробелов нет.
    let is_long = text.chars().filter(|c| !c.is_ascii()).count() >= 8 && !text.contains(' ');
    (words.take(TELLING_WORDS).count() == TELLING_WORDS || is_long) && !comes_with_engine(resource)
}

/// Файлы, которые движок кладёт в каждую игру вместе с готовым текстом.
fn comes_with_engine(resource: &str) -> bool {
    let name = resource.rsplit(['/', '\\']).next().unwrap_or(resource);
    let name = name.to_lowercase();
    name.starts_with("system.")
        || ["screens.rpy", "common.rpy", "options.rpy", "gui.rpy"].contains(&name.as_str())
}

/// Автор мог назвать игру по-своему, поэтому сравнивается и то название,
/// которое записано в её файлах.
fn has_same_name(manifest: &Manifest, report: &ScanReport) -> bool {
    let name = |path: &Path| {
        path.file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let folder = report.install_path.file_name();
    let own = [
        report.title.clone(),
        folder.map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        name(&report.exe_path),
    ];
    [Some(&manifest.title), manifest.product.as_ref()]
        .into_iter()
        .flatten()
        .any(|title| own.iter().any(|own| same_title(title, own)))
}
