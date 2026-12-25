//! Плагин `NekoGakuen_MulitLanguage`: в данных игры стоят ссылки `\say[ключ]`,
//! а сам текст лежит в таблице, где у каждого языка свой столбец.

use std::collections::HashSet;

use serde_json::Value;

const PLUGIN: &str = "NekoGakuen_MulitLanguage";

/// Слова в названиях плагинов, которые переключают язык игры.
const LANGUAGE_WORDS: [&str; 4] = ["locali", "translat", "language", "multilang"];

/// Пути таблиц из настроек включённого плагина.
pub fn paths(plugins_source: &str) -> Vec<String> {
    parameter_list(plugins_source, "Lancsv List", "Lancsv Path")
}

/// Названия столбцов, которые игра считает языками.
pub fn language_keys(plugins_source: &str) -> Vec<String> {
    parameter_list(plugins_source, "Custom Langlist", "Lang Key")
}

/// Настройки плагинов вложены друг в друга как строки с JSON внутри.
fn parameter_list(plugins_source: &str, list: &str, field: &str) -> Vec<String> {
    let nested = |value: &Value| {
        value
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .unwrap_or_default()
    };
    let Some(plugin) = enabled(plugins_source).find(|plugin| plugin["name"] == PLUGIN) else {
        return Vec::new();
    };
    nested(&plugin["parameters"][list])
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| nested(item)[field].as_str().map(str::to_owned))
        .collect()
}

pub fn is_enabled(plugins_source: &str, name: &str) -> bool {
    enabled(plugins_source).any(|plugin| plugin["name"] == name)
}

/// Включённый плагин, который, судя по названию, переключает язык игры.
pub fn language_plugin(plugins_source: &str) -> Option<String> {
    enabled(plugins_source)
        .filter_map(|plugin| plugin["name"].as_str().map(str::to_owned))
        .find(|name| {
            let name = name.to_lowercase();
            LANGUAGE_WORDS.iter().any(|word| name.contains(word))
        })
}

/// Включённые плагины.
fn enabled(source: &str) -> impl Iterator<Item = Value> {
    plugins(source)
        .unwrap_or_default()
        .into_iter()
        .filter(|plugin| plugin["status"] == true)
}

/// `plugins.js` — это `var $plugins = [...];`. Файл не исполняется: из него
/// берётся только сам массив.
fn plugins(source: &str) -> Option<Vec<Value>> {
    let start = source.find("$plugins")?;
    let start = start + source[start..].find('[')?;
    let end = source.rfind(']')?;
    serde_json::from_str(source.get(start..=end)?).ok()
}

/// Таблица, прочитанная так же, как её читает сам плагин: строки разделены
/// `\r\n` или `\r`, столбцы запятыми, кавычки ничего не значат, кроме одной в
/// начале и в конце ячейки. Одиночный `\n` внутри ячейки означает перенос
/// строки на экране.
pub struct LanguageTable<'a> {
    source: &'a str,
}

/// Ячейка нужного языка.
pub struct Cell {
    pub key: String,
    pub text: String,
    /// Первый столбец после ключа: в нём разработчики подписывают, кто говорит.
    pub note: Option<String>,
}

impl<'a> LanguageTable<'a> {
    pub const fn parse(source: &'a str) -> Self {
        Self { source }
    }

    pub fn languages(&self) -> impl Iterator<Item = &'a str> {
        self.source
            .split('\r')
            .next()
            .into_iter()
            .flat_map(|header| header.split(','))
            .map(|name| name.trim_start_matches('\u{feff}'))
            .filter(|name| !name.is_empty())
    }

    /// Непустые ячейки языка. Если ключ повторяется, игра показывает только
    /// первую из них, поэтому остальные пропускаются.
    pub fn cells(&self, language: &str) -> Vec<Cell> {
        let mut cells = Vec::new();
        self.walk(language, |_, cell| cells.extend(cell));
        cells
    }

    /// Заменяет ячейки языка, для которых `edit` вернула новый текст.
    /// Всё остальное остаётся в таблице байт в байт.
    pub fn replace(&self, language: &str, mut edit: impl FnMut(&Cell) -> Option<String>) -> String {
        let mut result = String::with_capacity(self.source.len());
        self.walk(language, |raw, cell| match cell.and_then(|c| edit(&c)) {
            Some(text) => {
                result.push('"');
                result.push_str(&text);
                result.push('"');
            }
            None => result.push_str(raw),
        });
        result
    }

    /// Проходит всю таблицу по кусочкам. Вместе с кусочком передаётся ячейка
    /// языка, если это она.
    fn walk(&self, language: &str, mut visit: impl FnMut(&'a str, Option<Cell>)) {
        let mut column = None;
        let mut seen = HashSet::new();
        for (index, row) in self.source.split_inclusive('\r').enumerate() {
            // Вторая половина разделителя `\r\n` попадает в начало строки.
            let (start, row) = match row.strip_prefix('\n') {
                Some(rest) if index > 0 => ("\n", rest),
                _ => ("", row),
            };
            let (row, end) = match row.strip_suffix('\r') {
                Some(row) => (row, "\r"),
                None => (row, ""),
            };
            visit(start, None);
            if index == 0 {
                column = row
                    .split(',')
                    .position(|name| name.trim_start_matches('\u{feff}') == language);
            }
            let mut key = "";
            let mut note = None;
            for (position, raw) in row.split(',').enumerate() {
                if position > 0 {
                    visit(",", None);
                }
                if position == 0 {
                    key = raw;
                } else if position == 1 {
                    note = Some(raw.trim()).filter(|note| !note.is_empty());
                }
                let is_cell = index > 0 && Some(position) == column && !key.is_empty();
                let cell = (is_cell && seen.insert(key))
                    .then(|| Cell {
                        key: key.to_owned(),
                        text: unquoted(raw).to_owned(),
                        note: note.filter(|_| column != Some(1)).map(str::to_owned),
                    })
                    .filter(|cell| !cell.text.trim().is_empty());
                visit(raw, cell);
            }
            visit(end, None);
        }
    }
}

fn unquoted(cell: &str) -> &str {
    let cell = cell.strip_prefix('"').unwrap_or(cell);
    cell.strip_suffix('"').unwrap_or(cell)
}

/// Знаки, которые нельзя хранить в таблице напрямую. Разработчики заводят для
/// них «персонажей» с именем из одного знака и пишут `\N[номер]`.
#[derive(Debug, Default)]
pub struct Substitutes {
    list: Vec<(String, char)>,
}

impl Substitutes {
    pub fn from_actors(actors: &Value) -> Self {
        let list = actors
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|actor| {
                let mut name = actor["name"].as_str()?.chars();
                let sign = name.next().filter(char::is_ascii_punctuation)?;
                (name.next().is_none()).then(|| (format!("\\N[{}]", actor["id"]), sign))
            })
            .collect();
        Self { list }
    }

    pub fn decode(&self, text: &str) -> String {
        self.list
            .iter()
            .fold(text.to_owned(), |text, (code, sign)| {
                text.replace(code, sign.encode_utf8(&mut [0; 4]))
            })
    }

    pub fn encode(&self, text: &str) -> String {
        let text = self
            .list
            .iter()
            .filter(|(_, sign)| matches!(sign, ',' | '"'))
            .fold(text.to_owned(), |text, (code, sign)| {
                text.replace(*sign, code)
            });
        // Запятая сломала бы всю строку таблицы, поэтому без замены от разработчика
        // ставится похожий на неё знак.
        text.replace(',', "\u{201A}").replace('\r', "")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SOURCE: &str = "\u{feff}key,who,JP,English,x\r\na1,Bob,一,\"First\nline\",x\r\na2,,二,,x\r\na1,,三,Again,x\ra3,,四,\"Third\"\r\n";

    #[test]
    fn cells_are_found_and_shadowed_duplicates_are_skipped() {
        let table = LanguageTable::parse(SOURCE);
        let cells: Vec<_> = table
            .cells("English")
            .into_iter()
            .map(|cell| (cell.key, cell.text, cell.note))
            .collect();
        let cells: Vec<_> = cells
            .iter()
            .map(|(key, text, note)| (key.as_str(), text.as_str(), note.as_deref()))
            .collect();
        assert_eq!(
            cells,
            [("a1", "First\nline", Some("Bob")), ("a3", "Third", None)]
        );
        assert!(table.languages().any(|name| name == "English"));
    }

    #[test]
    fn replacing_keeps_everything_else_byte_for_byte() {
        let table = LanguageTable::parse(SOURCE);
        assert_eq!(table.replace("English", |_| None), SOURCE);
        let changed = table.replace("English", |cell| {
            (cell.key == "a3").then(|| "Третья".to_owned())
        });
        assert_eq!(changed, SOURCE.replace("Third", "Третья"));
    }

    #[test]
    fn punctuation_actors_replace_forbidden_signs() {
        let actors = json!([null, {"id": 1, "name": "Bob"}, {"id": 16, "name": ","}]);
        let signs = Substitutes::from_actors(&actors);
        assert_eq!(signs.decode("Hi\\N[16] \\N[1]"), "Hi, \\N[1]");
        assert_eq!(signs.encode("Привет, \\N[1]"), "Привет\\N[16] \\N[1]");
        assert!(!Substitutes::default().encode("а, б").contains(','));
    }
}
