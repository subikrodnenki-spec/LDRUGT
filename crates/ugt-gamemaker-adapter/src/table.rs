//! Таблица языка: в каждой строке текст, а после `|` он же на втором языке.
//! Игра находит текст по номеру строки, поэтому число строк менять нельзя.

/// Перенос на экране. Так его записывают в GameMaker.
const BREAK: char = '#';

#[derive(Debug, PartialEq, Eq)]
pub struct Table<'a> {
    separator: &'static str,
    rows: Vec<(&'a str, Option<&'a str>)>,
}

impl<'a> Table<'a> {
    /// `None`: это не таблица.
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let text = std::str::from_utf8(bytes).ok()?;
        let separator = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let rows = text
            .split(separator)
            .map(|row| {
                let mut cells = row.split('|');
                let cell = (cells.next()?, cells.next());
                (cells.next().is_none() && !row.contains(['\r', '\n', '\0'])).then_some(cell)
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self { separator, rows })
    }

    pub fn has_columns(&self) -> bool {
        self.rows.iter().any(|(_, second)| second.is_some())
    }

    /// Номер строки и текст первого столбца.
    pub fn texts(&self) -> impl Iterator<Item = (usize, String)> {
        self.rows
            .iter()
            .enumerate()
            .map(|(index, (text, _))| (index, text.replace(BREAK, "\n")))
    }

    /// Та же таблица с новым первым столбцом.
    pub fn with(&self, translation: impl Fn(usize) -> Option<String>) -> String {
        let rows: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .map(|(index, (text, second))| {
                let text =
                    translation(index).map_or_else(|| (*text).to_owned(), |text| cell(&text));
                match second {
                    Some(second) => format!("{text}|{second}"),
                    None => text,
                }
            })
            .collect();
        rows.join(self.separator)
    }

    /// Отличаются ли таблицы только первым столбцом.
    pub fn is_same_except_text(&self, other: &Self) -> bool {
        self.separator == other.separator
            && self.rows.len() == other.rows.len()
            && self
                .rows
                .iter()
                .zip(&other.rows)
                .all(|(a, b)| a.1 == b.1 && a.0.is_empty() == b.0.is_empty())
    }
}

/// Знаки, у которых в таблице своё значение, заменяются похожими.
fn cell(text: &str) -> String {
    text.replace('\r', "")
        .replace(BREAK, "№")
        .replace('|', "/")
        .replace('\n', "#")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_column_changes() {
        let source = "eng|jp\r\nStart.#Now|はじめ#\r\nalone\r\n|\r\n";
        let table = Table::parse(source.as_bytes()).expect("это таблица");
        assert!(table.has_columns());
        assert_eq!(table.with(|_| None), source);
        assert_eq!(table.texts().nth(1), Some((1, "Start.\nNow".to_owned())));

        let built = table.with(|index| (index == 1).then(|| "Старт|№1 #2\nсейчас".to_owned()));
        assert_eq!(
            built,
            "eng|jp\r\nСтарт/№1 №2#сейчас|はじめ#\r\nalone\r\n|\r\n"
        );
        let new = Table::parse(built.as_bytes()).expect("это таблица");
        assert!(table.is_same_except_text(&new));
        let other = Table::parse(b"eng|jp\r\nStart|other").expect("это таблица");
        assert!(!table.is_same_except_text(&other));
    }

    #[test]
    fn other_files_are_not_tables() {
        assert_eq!(Table::parse(b"a|b|c"), None);
        assert_eq!(Table::parse(b"\xff\xfe"), None);
        assert_eq!(Table::parse(b"a\0b"), None);
    }
}
