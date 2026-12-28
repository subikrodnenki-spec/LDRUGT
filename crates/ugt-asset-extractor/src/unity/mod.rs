//! Таблицы строк Unity Localization внутри бандлов.

mod bundle;
mod reader;
pub mod scripts;
mod serialized;
mod source;
pub mod speech;

#[cfg(feature = "samples")]
pub mod samples;

use crate::FormatError;
use serialized::{SerializedFile, Value};

/// Таблица строк одного языка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StringTable {
    /// Имя таблицы без кода языка: `Item` из `Item_en`.
    pub name: String,
    /// Код языка: `en`, `en-US`, `ja`.
    pub locale: String,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Постоянный номер строки: он не меняется, когда правят её текст.
    pub id: i64,
    pub text: String,
}

/// Читает все таблицы строк из бандла.
pub fn string_tables(bundle: &[u8]) -> Result<Vec<StringTable>, FormatError> {
    let mut tables = Vec::new();
    for bytes in bundle::files(bundle)? {
        // Рядом с объектами в бандле лежат картинки и звуки (`.resS`).
        if let Some(file) = SerializedFile::parse(&bytes)? {
            for object in file.objects_with("m_TableData")? {
                tables.extend(table(&object)?);
            }
        }
    }
    Ok(tables)
}

/// `None`: это таблица картинок или звуков, текста в ней нет.
fn table(object: &Value) -> Result<Option<StringTable>, FormatError> {
    let broken = || FormatError::new("таблица строк устроена незнакомым образом");
    let locale = object
        .get("m_LocaleId")
        .and_then(|locale| locale.get("m_Code"))
        .and_then(Value::text)
        .ok_or_else(broken)?;
    let name = object
        .get("m_Name")
        .and_then(Value::text)
        .unwrap_or_default();
    let mut rows = Vec::new();
    for row in object
        .get("m_TableData")
        .and_then(Value::list)
        .ok_or_else(broken)?
    {
        let (Some(id), Some(text)) = (
            row.get("m_Id").and_then(Value::number),
            row.get("m_Localized").and_then(Value::text),
        ) else {
            return Ok(None);
        };
        rows.push(Row {
            id,
            text: text.to_owned(),
        });
    }
    Ok(Some(StringTable {
        name: name
            .strip_suffix(locale)
            .and_then(|name| name.strip_suffix('_'))
            .unwrap_or(name)
            .to_owned(),
        locale: locale.to_owned(),
        rows,
    }))
}

#[cfg(all(test, feature = "samples"))]
mod tests {
    use super::*;

    fn sample() -> StringTable {
        StringTable {
            name: "Menu".to_owned(),
            locale: "en".to_owned(),
            rows: vec![
                Row {
                    id: 31_756_181_823_488,
                    text: "Owned: {ItemNumber}".to_owned(),
                },
                Row {
                    id: -5,
                    text: "Привет, <b>мир</b>\n\"да\"".to_owned(),
                },
            ],
        }
    }

    #[test]
    fn tables_survive_the_round_trip_through_a_bundle() {
        let tables = [
            sample(),
            StringTable {
                name: "Empty".to_owned(),
                locale: "ja".to_owned(),
                rows: vec![],
            },
        ];
        for compressed in [false, true] {
            let bundle = samples::bundle(&tables, compressed);
            assert_eq!(string_tables(&bundle).expect("бандл читается"), tables);
        }
    }

    #[test]
    fn damaged_bundle_is_an_error_and_never_a_panic() {
        let bundle = samples::bundle(&[sample()], true);
        assert!(string_tables(b"").is_err());
        assert!(string_tables(b"UnityFS\0").is_err());
        for length in 0..bundle.len() {
            assert!(
                string_tables(&bundle[..length]).is_err(),
                "длина {length}: обрезанный бандл принят за целый"
            );
        }
        for place in 0..bundle.len() {
            let mut broken = bundle.clone();
            broken[place] ^= 0xFF;
            // Любой ответ годится, лишь бы не паника.
            let _ = string_tables(&broken);
        }
    }
}
