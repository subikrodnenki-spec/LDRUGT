use std::collections::HashSet;
use std::sync::Arc;

use serde::Serialize;
use ugt_core::{CancelToken, LocalizationStore};
use ugt_database::Change;
use ugt_translation::{HISTORY, History, Line, TranslationProvider, Translator, Wish};

use crate::{Editor, EditorError};

/// Что вышло из повторного перевода.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Retranslated {
    pub total: usize,
    /// Строки, для которых модель нашла другой вариант.
    pub changed: usize,
    /// Проверенные строки: они не переводились.
    pub reviewed: usize,
}

impl Editor<'_> {
    /// Просит модель перевести строки иначе. Проверенные человеком не меняются,
    /// а всё остальное потом можно отменить одним действием.
    pub fn retranslate(
        &self,
        ids: &[String],
        load_model: &dyn Fn() -> Result<Arc<dyn TranslationProvider>, String>,
        cancel: &CancelToken,
        report: &mut dyn FnMut(usize, usize),
    ) -> Result<Retranslated, EditorError> {
        let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let rows = self.all()?;
        let is_wanted =
            |index: usize| ids.contains(rows[index].id.as_str()) && !rows[index].is_reviewed();
        let mut result = Retranslated {
            total: (0..rows.len()).filter(|index| is_wanted(*index)).count(),
            changed: 0,
            reviewed: rows
                .iter()
                .filter(|row| row.is_reviewed() && ids.contains(row.id.as_str()))
                .count(),
        };
        report(0, result.total);
        if result.total == 0 {
            return Ok(result);
        }

        let strings: Vec<_> = rows.iter().map(|row| row.to_source()).collect();
        let lines: Vec<Line<'_>> = rows
            .iter()
            .zip(&strings)
            .enumerate()
            .map(|(index, (row, string))| {
                let translation = row.translation.as_deref();
                let wanted = is_wanted(index);
                Line {
                    text: &row.source,
                    scene: self
                        .adapter
                        .map_or(string.id.resource.as_str(), |adapter| adapter.scene(string)),
                    speaker: self.adapter.and_then(|adapter| adapter.speaker(string)),
                    // Строки без перевода не нужны: их переводит русификация.
                    known: (!wanted).then_some(translation.unwrap_or(&row.source)),
                    rejected: translation.filter(|_| wanted),
                    room: None,
                }
            })
            .collect();
        let old: HashSet<&str> = lines.iter().filter_map(|line| line.rejected).collect();
        let mut history = History::default();
        for (source, translation) in self
            .database
            .known_translations(self.game, None, HISTORY)?
            .into_iter()
            .filter(|(_, translation)| !old.contains(translation.as_str()))
        {
            history.add(&source, &translation);
        }

        let model = load_model().map_err(EditorError::Model)?;
        let title = self.database.game(self.game)?.title;
        let (cast, rules) = self.checks()?;
        let mut translator = Translator::new(&*model)
            .in_game(&title, history)
            .with_cast(cast)
            .with_rules(rules);
        let mut done = 0;
        let mut changes: Vec<Change> = Vec::new();
        translator.translate_all(&lines, &mut |batch| {
            done += batch.len();
            for (index, translated) in batch {
                let row = &rows[index];
                // Оригинал вместо перевода значит, что модель не справилась.
                if translated.text != row.source
                    && Some(&translated.text) != row.translation.as_ref()
                {
                    let draft = translated.into_draft(model.version());
                    changes.push((row.id.clone(), Some(draft)));
                }
            }
            report(done, result.total);
            if cancel.is_cancelled() {
                Wish::Cancel
            } else {
                Wish::Continue
            }
        })?;
        if cancel.is_cancelled() {
            return Err(EditorError::Cancelled);
        }
        result.changed = self
            .database
            .change(self.game, "повторный перевод", &changes)?;
        Ok(result)
    }
}
