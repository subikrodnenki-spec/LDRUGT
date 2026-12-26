//! Игра обновилась после установки перевода: как это заметить и что из
//! сделанного сохранить.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use ugt_core::{
    Backup, Engine, Game, GameId, Installation, ReviewStatus, ScanReport, SourceString, StringId,
    Support, VersionId,
};
use ugt_game_scanner::only_leftovers;

use crate::changes::{Changes, compare};
use crate::{BuildError, Localizer, plugin};

/// Чего больше нет в папке переведённой игры.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lost {
    /// Игру удалили. От неё могли остаться сохранения, моды и сам exe.
    Game,
    /// Удалили перевод, или Steam вернул оригинальные файлы.
    Translation,
}

/// Обновилась ли переведённая игра.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameUpdate {
    pub updated: bool,
    /// Почему новую версию переводить нельзя, например в ней появился античит.
    pub blocked: Option<String>,
    /// Тогда игра не обновилась, хотя её файлы уже не те.
    pub lost: Option<Lost>,
}

impl From<Lost> for GameUpdate {
    fn from(lost: Lost) -> Self {
        Self {
            lost: Some(lost),
            ..Self::default()
        }
    }
}

/// Чем новая сборка отличается от той, на которую перевод уже ставили.
#[derive(Debug, Default)]
pub(crate) struct Patch {
    pub changes: Option<Changes>,
    /// Строки с новым английским текстом, которые раньше перевёл человек, и его
    /// перевод.
    pub edited: HashMap<StringId, String>,
}

/// Перевод записан поверх файлов игры, а не лежит рядом с ними.
pub(crate) fn replaces_files(backup: &Backup) -> bool {
    !plugin::is_plugin(backup)
        && backup
            .files
            .iter()
            .any(|file| file.original_sha256.is_some())
}

pub(crate) fn describe_edit(edit: &str) -> String {
    format!("английский текст изменился, а раньше здесь был ваш перевод: «{edit}»")
}

impl Localizer<'_> {
    /// Обновилась ли игра после установки перевода. Файлы только читаются.
    pub fn check_update(&self, id: GameId) -> Result<GameUpdate, BuildError> {
        let Some(installed) = self.store.installation(id)? else {
            return Ok(GameUpdate::default());
        };
        self.update(&self.store.game(id)?, &installed)
    }

    pub(crate) fn update(
        &self,
        game: &Game,
        installed: &Installation,
    ) -> Result<GameUpdate, BuildError> {
        let before = self.store.version_report(&installed.version)?;
        if !game.exe_path.is_file() || only_leftovers(&before) {
            return Ok(Lost::Game.into());
        }
        let now = self.scanner.scan(&game.exe_path)?;
        if now.engine == Engine::Unknown && before.engine != Engine::Unknown {
            return Ok(Lost::Game.into());
        }
        let backup = &installed.backup;
        let replaced = replaces_files(backup);
        let is_same_build = if replaced {
            // Файлы с переводом сверяются отдельно, остальные с прежней сборкой.
            other_files(&before, backup) == other_files(&now, backup)
        } else {
            before.fingerprint == now.fingerprint
        };
        if is_same_build && ugt_backup::is_undone(&game.install_path, backup)? {
            return Ok(Lost::Translation.into());
        }
        let updated =
            !is_same_build || (replaced && !ugt_backup::is_intact(&game.install_path, backup)?);
        let blocked = match now.support {
            // Русский текст на месте английского сам меняет вывод проверки, а
            // античит от перевода не появляется.
            Support::None { reason } if updated && (!replaced || !now.anticheat.is_empty()) => {
                Some(reason)
            }
            _ => None,
        };
        Ok(GameUpdate {
            updated,
            blocked,
            lost: None,
        })
    }

    /// Сравнивает строки со сборкой, на которую перевод ставили последний раз.
    /// Переводы и правки строк, которые только сменили место, идут за ними.
    pub(crate) fn compare(
        &self,
        game: GameId,
        version: &VersionId,
        strings: &[SourceString],
    ) -> Result<Patch, BuildError> {
        let Some(before) = self.store.last_translated(game)? else {
            return Ok(Patch::default());
        };
        if before == *version {
            return Ok(Patch::default());
        }
        let old = self.store.version_strings(&before)?;
        if old.is_empty() {
            return Ok(Patch::default());
        }
        let comparison = compare(&old, strings);
        self.store.move_translations(game, &comparison.moved)?;

        let previous: Vec<_> = comparison
            .changed
            .iter()
            .map(|(old, _)| (*old).clone())
            .collect();
        let edited: HashMap<_, _> = self
            .store
            .recall(game, &previous, None)?
            .into_iter()
            .zip(&comparison.changed)
            .filter_map(|(found, (_, new))| {
                let found = found.filter(|found| found.status == ReviewStatus::Reviewed)?;
                Some((new.id.clone(), found.text))
            })
            .collect();
        let changes = Changes {
            edited: edited.len(),
            ..comparison.counts
        };
        tracing::info!(?changes, "текст игры сравнен с прежней сборкой");
        Ok(Patch {
            changes: Some(changes),
            edited,
        })
    }
}

/// Файлы с текстом, которых перевод не касался.
fn other_files<'a>(report: &'a ScanReport, backup: &Backup) -> HashSet<(&'a str, &'a str)> {
    let own: HashSet<_> = backup
        .files
        .iter()
        .map(|file| file.relative_path.as_str())
        .collect();
    report
        .text_resources
        .iter()
        .map(|resource| (resource.relative_path.as_str(), resource.sha256.as_str()))
        .filter(|(path, _)| !own.contains(path))
        .collect()
}
