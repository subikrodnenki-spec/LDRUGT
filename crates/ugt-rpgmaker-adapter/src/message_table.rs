//! Плагин `Hendrix_Localization`: в данных игры стоит текст на языке автора, а
//! переводы лежат рядом с программой в `game_messages.csv`. Плагин ищет строку
//! в столбце `Original` и показывает ячейку выбранного языка.

use std::collections::HashMap;
use std::ops::Range;

use ugt_core::Script;

use crate::language_table::Cell;

pub const PLUGIN: &str = "Hendrix_Localization";
pub const FILE: &str = "game_messages.csv";

const EXCLUDED: &str = "Excluded";
const ORIGINAL: &str = "Original";
const CHANGE: &str = "Change";

/// Таблица, прочитанная так же, как её читает сам плагин: кавычки включают и
/// выключают особый режим в любом месте ячейки, а две подряд означают одну.
pub struct MessageTable<'a> {
    source: &'a str,
    /// Где в исходном тексте лежит каждая ячейка.
    rows: Vec<Vec<Range<usize>>>,
}

impl<'a> MessageTable<'a> {
    pub fn parse(source: &'a str) -> Self {
        let header = source.lines().next().unwrap_or_default();
        let count = |sign| header.matches(sign).count();
        let separator = if count(';') > count(',') { b';' } else { b',' };

        let bytes = source.as_bytes();
        let mut rows = Vec::new();
        let mut row = Vec::new();
        let mut start = 0;
        let mut quoted = false;
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                // Две кавычки подряд дважды переключают режим, то есть не меняют его.
                b'"' => quoted = !quoted,
                sign if sign == separator && !quoted => {
                    row.push(start..index);
                    start = index + 1;
                }
                b'\r' | b'\n' if !quoted => {
                    row.push(start..index);
                    rows.push(std::mem::take(&mut row));
                    if bytes[index] == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
                        index += 1;
                    }
                    start = index + 1;
                }
                _ => {}
            }
            index += 1;
        }
        if start < bytes.len() {
            row.push(start..bytes.len());
        }
        if !row.is_empty() {
            rows.push(row);
        }
        Self { source, rows }
    }

    pub fn languages(&self) -> Vec<String> {
        self.header()
            .filter(|name| ![CHANGE, EXCLUDED, ORIGINAL, ""].contains(&name.as_str()))
            .collect()
    }

    /// Ячейки языка, которые игра показывает как текст. Если строка повторяется,
    /// плагин берёт последнюю, поэтому остальные пропускаются.
    pub fn cells(&self, language: &str) -> Vec<Cell> {
        self.found(language)
            .into_iter()
            .map(|(_, cell)| cell)
            .collect()
    }

    /// Заменяет ячейки языка, для которых `edit` вернула новый текст.
    /// Всё остальное остаётся в таблице байт в байт.
    pub fn replace(&self, language: &str, mut edit: impl FnMut(&Cell) -> Option<String>) -> String {
        let mut result = String::with_capacity(self.source.len());
        let mut copied = 0;
        for (place, cell) in self.found(language) {
            let Some(text) = edit(&cell) else { continue };
            // Плагин подставляет перевод и в команды игры, где лишняя кавычка
            // оборвала бы строку.
            let text = if cell.text.contains('"') {
                text.replace('"', "\"\"")
            } else {
                text.replace('"', "'")
            };
            result.push_str(&self.source[copied..place.start]);
            result.push('"');
            result.push_str(&text.replace('\r', ""));
            result.push('"');
            copied = place.end;
        }
        result.push_str(&self.source[copied..]);
        result
    }

    /// Всё, кроме столбца языка.
    pub fn skeleton(&self, language: &str) -> Vec<Vec<String>> {
        let column = self.column(language);
        let cell = |(index, place): (usize, &Range<usize>)| {
            if Some(index) == column {
                String::new()
            } else {
                self.text(place)
            }
        };
        let mut rows: Vec<Vec<_>> = self
            .rows
            .iter()
            .map(|row| row.iter().enumerate().map(cell).collect())
            .collect();
        if let (Some(header), Some(first)) = (rows.first_mut(), self.rows.first()) {
            *header = first.iter().map(|place| self.text(place)).collect();
        }
        rows
    }

    fn header(&self) -> impl Iterator<Item = String> {
        self.rows
            .first()
            .into_iter()
            .flatten()
            .map(|place| self.text(place).trim_start_matches('\u{feff}').to_owned())
    }

    fn column(&self, name: &str) -> Option<usize> {
        self.header().position(|column| column == name)
    }

    fn text(&self, place: &Range<usize>) -> String {
        let mut text = String::with_capacity(place.len());
        let mut signs = self.source[place.clone()].chars().peekable();
        let mut quoted = false;
        while let Some(sign) = signs.next() {
            if sign != '"' {
                text.push(sign);
            } else if quoted && signs.next_if_eq(&'"').is_some() {
                text.push('"');
            } else {
                quoted = !quoted;
            }
        }
        text
    }

    /// Ячейки вместе с их местом в файле, по порядку.
    fn found(&self, language: &str) -> Vec<(Range<usize>, Cell)> {
        let (Some(original), Some(excluded), Some(column)) = (
            self.column(ORIGINAL),
            self.column(EXCLUDED),
            self.column(language),
        ) else {
            return Vec::new();
        };
        let mut last = HashMap::new();
        let mut found = Vec::new();
        for row in self.rows.iter().skip(1) {
            let (Some(source), Some(prefix), Some(place)) =
                (row.get(original), row.get(excluded), row.get(column))
            else {
                continue;
            };
            let (source, text) = (self.text(source), self.text(place));
            if source.is_empty() || text.trim().is_empty() {
                continue;
            }
            let key = self.text(prefix) + &source;
            last.insert(key.clone(), found.len());
            let is_text = !is_section(&source) && !is_file_name(&source, &text);
            let note = None;
            found.push((is_text, place.clone(), Cell { key, text, note }));
        }
        found
            .into_iter()
            .enumerate()
            .filter(|(index, (is_text, _, cell))| *is_text && last.get(&cell.key) == Some(index))
            .map(|(_, (_, place, cell))| (place, cell))
            .collect()
    }
}

/// Заголовок раздела, например `[Common Events]` на отдельной строке. Его пишет
/// сам плагин, в игре такого текста нет.
fn is_section(original: &str) -> bool {
    original
        .strip_prefix("\n[")
        .is_some_and(|rest| rest.ends_with("]\n"))
}

/// Плагин подменяет и картинки с видео: тогда в таблице стоят имена файлов.
fn is_file_name(original: &str, text: &str) -> bool {
    if original.contains(char::is_whitespace) || text.contains(char::is_whitespace) {
        return false;
    }
    text.contains(['_', '/'])
        || [".png", ".webm", ".mp4", ".ogg"]
            .iter()
            .any(|end| text.to_lowercase().ends_with(end))
        || (text != original && Script::of(original) == Some(Script::Latin))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "\u{feff}Change,Excluded,Original,ko,en\r\n,,\"\n[도입]\n\",x,\"\n[Intro]\n\"\n,,“안녕”,“안녕”,\"“Hi, \"\"Bob\"\"”\"\n,,반복,,First\n,Bob: ,반복,,Third\n,,반복,,\"Second\nline\"\nNEW,,제목,,title_en\n,,logo,,logoEN\n,,END,,END\n,,비어,,";

    #[test]
    fn cells_are_found_the_way_the_plugin_reads_them() {
        let table = MessageTable::parse(SOURCE);
        assert_eq!(table.languages(), ["ko", "en"]);
        let cells = table.cells("en");
        let cells: Vec<_> = cells
            .iter()
            .map(|cell| (cell.key.as_str(), cell.text.as_str()))
            .collect();
        assert_eq!(
            cells,
            [
                ("“안녕”", "“Hi, \"Bob\"”"),
                ("Bob: 반복", "Third"),
                ("반복", "Second\nline"),
                ("END", "END"),
            ]
        );
    }

    #[test]
    fn replacing_keeps_everything_else_byte_for_byte() {
        let table = MessageTable::parse(SOURCE);
        assert_eq!(table.replace("en", |_| None), SOURCE);
        let changed = table.replace("en", |cell| match cell.key.as_str() {
            "“안녕”" => Some("“Привет, \"Боб\"”".to_owned()),
            "반복" => Some("Второй \"раз\"\nтут".to_owned()),
            _ => None,
        });
        assert_eq!(
            changed,
            SOURCE
                .replace("Hi, \"\"Bob\"\"", "Привет, \"\"Боб\"\"")
                .replace("Second\nline", "Второй 'раз'\nтут")
        );
        assert_eq!(
            MessageTable::parse(&changed).skeleton("en"),
            table.skeleton("en")
        );
        let broken = SOURCE.replace("제목", "другое");
        assert_ne!(
            MessageTable::parse(&broken).skeleton("en"),
            table.skeleton("en")
        );
    }

    #[test]
    fn excel_tables_with_semicolons_are_read_too() {
        let table = MessageTable::parse("Change;Excluded;Original;en\n;;가;Yes, sir\n");
        assert_eq!(table.cells("en")[0].text, "Yes, sir");
    }
}
