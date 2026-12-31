//! Поиск по тексту. `SQLite` не умеет сравнивать кириллицу без учёта регистра,
//! а делать копию каждой строки ради сравнения слишком долго: в памяти бывают
//! сотни тысяч записей.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use rusqlite::functions::{Context, FunctionFlags};
use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};
use ugt_core::{GameId, StorageError};

use crate::games::backend;
use crate::memory::read_memory;
use crate::{Database, MemoryRow, Page};

/// Что показать на странице «Память».
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MemoryFilter {
    pub search: String,
    pub reviewed_only: bool,
    /// Только переводы этой игры.
    pub game: Option<GameId>,
}

/// Сколько в памяти записей и сколько из них исправил человек.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MemoryCounts {
    pub total: usize,
    pub mine: usize,
}

struct Found {
    rowid: i64,
    is_mine: bool,
    updated_at: String,
    /// Игра, оригинал и перевод одним числом: держать в памяти сами тексты дорого.
    phrase: u64,
}

/// Буква для сравнения: без регистра и без разницы между «е» и «ё».
fn fold_char(letter: char) -> char {
    match letter {
        'a'..='z' | ' '..='@' | 'а'..='я' => letter,
        'A'..='Z' => letter.to_ascii_lowercase(),
        'ё' | 'Ё' => 'е',
        _ => letter.to_lowercase().next().unwrap_or(letter),
    }
}

/// То, что ищут, в том виде, который понимает функция `found_in`.
pub fn needle(search: &str) -> String {
    search.trim().chars().map(fold_char).collect()
}

fn contains(text: &str, needle: &str) -> bool {
    let mut letters = needle.chars();
    let Some(first) = letters.next() else {
        return true;
    };
    let mut rest = text.chars();
    while let Some(letter) = rest.next() {
        if fold_char(letter) == first {
            let mut following = rest.clone().map(fold_char);
            if letters
                .clone()
                .all(|wanted| following.next() == Some(wanted))
            {
                return true;
            }
        }
    }
    false
}

/// `found_in(текст, что ищут)`: если текста нет, то и не нашлось. `folded(текст)`
/// нужна для порядка по алфавиту.
pub fn register(connection: &Connection) -> rusqlite::Result<()> {
    let found_in = |context: &mut Context<'_>| {
        let text = context.get_raw(0).as_str_or_null()?;
        let needle = context.get_raw(1).as_str()?;
        Ok(text.is_some_and(|text| contains(text, needle)))
    };
    let folded = |context: &mut Context<'_>| {
        let text = context.get_raw(0).as_str_or_null()?;
        Ok(text.map(|text| text.chars().map(fold_char).collect::<String>()))
    };
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    connection.create_scalar_function("found_in", 2, flags, found_in)?;
    connection.create_scalar_function("folded", 1, flags, folded)
}

/// Плюс перед столбцом запрещает искать по его индексу: языки у всех записей
/// одни, и прыгать по таблице вслед за индексом в восемь раз дольше, чем прочитать
/// её подряд.
///
/// Прежние варианты строки (`replaced`) не показываются: в игру попадает
/// последний, а правка человека важнее черновика. Порядок тот же, что у `recall`.
/// Вместо `{game}` подставляется условие на игру.
const FOUND: &str = "WITH places AS MATERIALIZED (
        SELECT game_id, string_key FROM translation_memory
        WHERE game_id IS NOT NULL AND string_key IS NOT NULL {game}
        GROUP BY game_id, string_key HAVING count(*) > 1
    ), replaced AS MATERIALIZED (
        SELECT this.rowid AS id FROM places
        JOIN translation_memory AS this USING (game_id, string_key)
        JOIN translation_memory AS other USING (game_id, string_key)
        WHERE other.source_text = this.source_text AND other.status <> 'rejected'
            AND (other.origin <> 'model', other.status = 'reviewed', other.updated_at,
                 other.rowid)
              > (this.origin <> 'model', this.status = 'reviewed', this.updated_at,
                 this.rowid)
    )
    SELECT rowid, origin = 'user', updated_at, game_id, source_text, translated_text
    FROM translation_memory
    WHERE +source_lang = 'en' AND +target_lang = 'ru' AND status <> 'rejected'
        AND (NOT ?1 OR status = 'reviewed')
        AND (?2 = '' OR found_in(source_text, ?2) OR found_in(translated_text, ?2))
        AND rowid NOT IN replaced {game}";

impl Database {
    pub fn search_memory(
        &self,
        filter: &MemoryFilter,
        offset: usize,
        limit: usize,
    ) -> Result<Page<MemoryRow>, StorageError> {
        let connection = self.connection();
        let found = find(&connection, filter)?;
        let mut row = connection
            .prepare_cached(
                "SELECT translation_memory.id, source_text, translated_text, context, title, origin,
                     status
                 FROM translation_memory LEFT JOIN games ON games.id = game_id
                 WHERE translation_memory.rowid = ?1",
            )
            .map_err(backend)?;
        let rows = found
            .iter()
            .skip(offset)
            .take(limit)
            .map(|found| row.query_row([found.rowid], read_memory))
            .collect::<Result<_, _>>()
            .map_err(backend)?;
        Ok(Page {
            total: found.len(),
            rows,
        })
    }

    /// Сколько записей сотрёт очистка: столько же, сколько видно в списке.
    pub fn count_memory(&self, game: Option<GameId>) -> Result<MemoryCounts, StorageError> {
        let filter = MemoryFilter {
            game,
            ..MemoryFilter::default()
        };
        let found = find(&self.connection(), &filter)?;
        Ok(MemoryCounts {
            total: found.len(),
            mine: found.iter().filter(|found| found.is_mine).count(),
        })
    }
}

/// Подходящие записи: сначала исправленное человеком, потом новое. Одна и та же
/// фраза записана в памяти для каждого места в игре, а в списке она одна.
fn find(connection: &Connection, filter: &MemoryFilter) -> Result<Vec<Found>, StorageError> {
    let game = filter.game.map(|game| game.to_string());
    let only_game = game.as_ref().map_or("", |_| "AND game_id = ?3");
    let mut statement = connection
        .prepare_cached(&FOUND.replace("{game}", only_game))
        .map_err(backend)?;
    let needle = needle(&filter.search);
    let read = |row: &Row<'_>| {
        let mut hasher = DefaultHasher::new();
        for column in 3..=5 {
            row.get_ref(column)?.as_str_or_null()?.hash(&mut hasher);
        }
        Ok(Found {
            rowid: row.get(0)?,
            is_mine: row.get(1)?,
            updated_at: row.get(2)?,
            phrase: hasher.finish(),
        })
    };
    let mut found: Vec<Found> = match &game {
        Some(game) => statement
            .query_map(params![filter.reviewed_only, needle, game], read)
            .and_then(Iterator::collect),
        None => statement
            .query_map(params![filter.reviewed_only, needle], read)
            .and_then(Iterator::collect),
    }
    .map_err(backend)?;
    found.sort_unstable_by(|left, right| {
        (right.is_mine, &right.updated_at, left.rowid).cmp(&(
            left.is_mine,
            &left.updated_at,
            right.rowid,
        ))
    });
    let mut seen = HashSet::with_capacity(found.len());
    found.retain(|found| seen.insert(found.phrase));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_and_yo_do_not_matter() {
        let found = |text: &str, search: &str| contains(text, &needle(search));
        for (text, search) in [
            ("Ёмкий меч", "емкий"),
            ("емкий меч", " ЁМКИЙ "),
            ("The DOOR is open", "door is"),
            ("ааб", "аб"),
            ("Дверь", ""),
            ("ÉTÉ", "été"),
        ] {
            assert!(found(text, search), "{text}: {search}");
        }
        assert!(!found("Дверь", "двери"));
        assert!(!found("", "д"));
    }
}
