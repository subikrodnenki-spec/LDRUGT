//! Работа над готовым переводом: правки, отметки «проверено», словарь,
//! персонажи, повторный перевод и обмен памятью через файл.

mod exchange;
mod retranslate;

use serde::Serialize;
use thiserror::Error;
use ugt_core::{
    Cast, Character, GameId, LengthLimits, LocalizationStore, Origin, ReviewStatus, Rules,
    StorageError, StoredTranslation, Term, TextAdapter,
};
use ugt_database::{Change, Database, Filter, StringRow, TermRow};
use ugt_translation::{Checker, TranslationError, check_human, has_term};

pub use exchange::{Imported, edit_memory, export_memory, import_memory};
pub use retranslate::Retranslated;

#[derive(Debug, Error)]
pub enum EditorError {
    #[error("не сохранено: {0}")]
    Broken(String),
    #[error("{0}")]
    Wrong(&'static str),
    #[error("перевод отменён")]
    Cancelled,
    #[error("{0}")]
    Model(String),
    #[error("не удалось {action}: {source}")]
    File {
        action: &'static str,
        source: std::io::Error,
    },
    #[error("это не файл памяти переводов LDRUGT или он повреждён: {0}")]
    BadFile(String),
    #[error(transparent)]
    Translation(#[from] TranslationError),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

/// Самое длинное слово или имя, которое есть смысл записывать в словарь.
const LONGEST_TERM: usize = 100;
/// Проценты длины, при которых проверка ещё имеет смысл.
const PERCENT: std::ops::RangeInclusive<usize> = 100..=500;

/// Строки, которые теперь переведены не по словарю.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Affected {
    /// Их можно перевести заново.
    pub drafts: Vec<String>,
    /// Их проверил человек, сами они не изменятся.
    pub reviewed: usize,
}

/// Перевод одной игры.
pub struct Editor<'a> {
    pub database: &'a Database,
    pub game: GameId,
    /// Читает текст этой игры: по нему видно, кто говорит. У текста, который
    /// прислал мод, этого не узнать.
    pub adapter: Option<&'a dyn TextAdapter>,
}

impl Editor<'_> {
    /// Записывает перевод, который написал пользователь. `with_same`: поправить
    /// и остальные такие же строки, кроме уже проверенных. Возвращает число
    /// изменённых строк.
    pub fn save(&self, id: &str, text: &str, with_same: bool) -> Result<usize, EditorError> {
        let row = self.row(id)?;
        check_human(&row.source, text).map_err(EditorError::Broken)?;
        let mut rows = vec![row];
        if with_same {
            let same = self.database.same_strings(self.game, id)?;
            rows.extend(same.into_iter().filter(|row| !row.is_reviewed()));
        }
        let changes: Vec<Change> = rows
            .into_iter()
            .map(|row| {
                let is_same = row.translation.as_deref() == Some(text);
                let origin = row.origin.filter(|_| is_same).unwrap_or(Origin::User);
                (row.id, Some(reviewed(text.to_owned(), origin)))
            })
            .collect();
        Ok(self.database.change(self.game, "правка", &changes)?)
    }

    /// Отмечает строки проверенными или снимает отметку. Строки, где сломаны
    /// переменные, проверенными не становятся. Возвращает число изменённых.
    pub fn review(&self, ids: &[String], is_reviewed: bool) -> Result<usize, EditorError> {
        let checks = self.checks()?;
        let changes: Vec<Change> = self
            .database
            .strings_by_id(self.game, ids)?
            .into_iter()
            .filter_map(|row| {
                let text = row.translation.clone()?;
                let origin = row.origin?;
                let after = if is_reviewed {
                    check_human(&row.source, &text).ok()?;
                    reviewed(text, origin)
                } else {
                    StoredTranslation {
                        issue: self.issue(&checks, &row),
                        status: ReviewStatus::Draft,
                        ..reviewed(text, origin)
                    }
                };
                Some((row.id, Some(after)))
            })
            .collect();
        let label = if is_reviewed {
            "отметка «проверено»"
        } else {
            "снятие отметки «проверено»"
        };
        Ok(self.database.change(self.game, label, &changes)?)
    }

    /// Проверяет черновики заново: правила могли измениться.
    pub fn recheck(&self) -> Result<(), EditorError> {
        let checks = self.checks()?;
        let changed: Vec<_> = self
            .all()?
            .into_iter()
            .filter(|row| row.status == Some(ReviewStatus::Draft))
            .filter_map(|row| {
                let issue = self.issue(&checks, &row);
                (issue != row.issue).then_some((row.id, issue))
            })
            .collect();
        tracing::info!(count = changed.len(), "замечания к переводу обновлены");
        Ok(self.database.save_issues(&changed)?)
    }

    /// Записывает слово и показывает, какие строки ему противоречат.
    pub fn save_term(&self, term: &TermRow) -> Result<Affected, EditorError> {
        let source = clean(&term.source)
            .filter(|source| source.chars().any(char::is_alphanumeric))
            .ok_or(EditorError::Wrong(
                "напишите слово так, как оно стоит в игре",
            ))?;
        let translation = match &term.translation {
            Some(text) => Some(clean(text).ok_or(EditorError::Wrong(
                "напишите перевод слова или отметьте, что оно не переводится",
            ))?),
            None => None,
        };
        let saved = Term {
            source,
            translation,
        };
        let game = (!term.common).then_some(self.game);
        let id = Some(term.id.as_str()).filter(|id| !id.is_empty());
        let note = term.note.as_deref().and_then(clean);
        self.database.save_term(game, id, &saved, note.as_deref())?;
        self.affected(&saved.source)
    }

    pub fn delete_term(&self, id: &str) -> Result<(), EditorError> {
        self.database.delete_term(id)?;
        self.recheck()
    }

    /// Записывает персонажа и показывает строки, где о нём написано иначе.
    pub fn save_character(
        &self,
        before: Option<&str>,
        character: &Character,
    ) -> Result<Affected, EditorError> {
        let name = clean(&character.name)
            .ok_or(EditorError::Wrong("напишите имя, как оно стоит в игре"))?;
        let character = Character {
            name,
            translation: character.translation.as_deref().and_then(clean),
            gender: character.gender,
            by_user: true,
        };
        self.database
            .save_character(self.game, before, &character)?;
        self.affected(&character.name)
    }

    pub fn delete_character(&self, name: &str) -> Result<(), EditorError> {
        self.database.delete_character(self.game, name)?;
        self.recheck()
    }

    pub fn save_length_limits(&self, limits: &LengthLimits) -> Result<(), EditorError> {
        if !PERCENT.contains(&limits.short_percent) || !PERCENT.contains(&limits.long_percent) {
            return Err(EditorError::Wrong("укажите от 100 до 500 процентов"));
        }
        self.database.save_length_limits(limits)?;
        self.recheck()
    }

    /// Строки с этим словом, перевод которых теперь вызывает замечание.
    fn affected(&self, word: &str) -> Result<Affected, EditorError> {
        self.recheck()?;
        let checks = self.checks()?;
        let mut affected = Affected::default();
        for row in self.all()? {
            if !has_term(&row.source, word) || self.issue(&checks, &row).is_none() {
                continue;
            }
            if row.is_reviewed() {
                affected.reviewed += 1;
            } else {
                affected.drafts.push(row.id);
            }
        }
        Ok(affected)
    }

    fn checks(&self) -> Result<(Cast, Rules), StorageError> {
        Ok((
            self.database.cast(self.game)?,
            self.database.rules(self.game)?,
        ))
    }

    fn issue(&self, (cast, rules): &(Cast, Rules), row: &StringRow) -> Option<String> {
        let string = row.to_source();
        let speaker = self.adapter.and_then(|adapter| adapter.speaker(&string));
        Checker { cast, rules }
            .issue(&row.source, speaker, None, row.translation.as_deref()?)
            .map(|issue| issue.describe().to_owned())
    }

    fn row(&self, id: &str) -> Result<StringRow, StorageError> {
        self.database
            .strings_by_id(self.game, &[id.to_owned()])?
            .pop()
            .ok_or(StorageError::StringNotFound)
    }

    fn all(&self) -> Result<Vec<StringRow>, StorageError> {
        let page = self
            .database
            .strings(self.game, &Filter::default(), 0, i64::MAX as usize)?;
        Ok(page.rows)
    }
}

fn reviewed(text: String, origin: Origin) -> StoredTranslation {
    StoredTranslation {
        text,
        issue: None,
        model: None,
        origin,
        status: ReviewStatus::Reviewed,
    }
}

/// Слово без лишних пробелов. `None`, если его нет или это целый текст.
fn clean(text: &str) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty() && text.chars().count() <= LONGEST_TERM).then_some(text)
}
