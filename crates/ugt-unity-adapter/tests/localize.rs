//! Перевод Unity-игры через её файлы: чтение, сборка и проверка.

use std::collections::HashMap;

use ugt_asset_extractor::unity::{Row, StringTable, samples};
use ugt_core::{
    GameFiles, InspectError, SourceString, TextAdapter, TextFormat, TextResource, Translations,
};
use ugt_unity_adapter::UnityAdapter;

struct Files(HashMap<&'static str, Vec<u8>>);

impl GameFiles for Files {
    fn list(&self, _: &str) -> Result<Vec<String>, InspectError> {
        Ok(self.0.keys().map(|path| (*path).to_owned()).collect())
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, InspectError> {
        Ok(self.0[path].clone())
    }
}

const JSON: &str = "Game_Data/StreamingAssets/lang/en.json";
const XML: &str = "Game_Data/StreamingAssets/lang/english/items.xml";
const CSV: &str = "Game_Data/StreamingAssets/lang/all.csv";
const TABLE: &str = "Game_Data/StreamingAssets/aa/table.bundle";

fn resource(path: &str, format: TextFormat) -> TextResource {
    TextResource {
        relative_path: path.to_owned(),
        format,
        sha256: String::new(),
        size_bytes: 0,
    }
}

fn files() -> Files {
    let table = |locale: &str, text: &str| StringTable {
        name: "Items".to_owned(),
        locale: locale.to_owned(),
        rows: vec![Row {
            id: 77,
            text: text.to_owned(),
        }],
    };
    Files(HashMap::from([
        (JSON, br#"{ "menu": {"play": "Play"} }"#.to_vec()),
        (
            XML,
            br#"<items><item id="sword">Sword</item></items>"#.to_vec(),
        ),
        (CSV, b"Key,English,German\nhp,Health,Leben\n".to_vec()),
        (
            TABLE,
            samples::bundle(&[table("en-US", "Apple"), table("de", "Apfel")], true),
        ),
    ]))
}

fn loose() -> Vec<TextResource> {
    vec![
        resource(JSON, TextFormat::Json),
        resource(XML, TextFormat::Xml),
        resource(CSV, TextFormat::Csv),
    ]
}

fn translate(strings: &[SourceString]) -> Translations {
    strings
        .iter()
        .map(|string| (string.id.clone(), format!("Рус, {}", string.text)))
        .collect()
}

#[test]
fn every_format_gives_text_with_a_permanent_number() {
    let mut resources = loose();
    resources.push(resource(TABLE, TextFormat::UnityStringTable));
    let strings = UnityAdapter
        .extract(&files(), &resources)
        .expect("текст читается");
    let found: Vec<_> = strings
        .iter()
        .map(|s| (s.id.key.as_str(), s.text.as_str(), s.context.as_deref()))
        .collect();
    assert_eq!(
        found,
        [
            ("menu.play", "Play", Some("menu")),
            ("items.item#sword", "Sword", Some("items")),
            ("hp@English", "Health", None),
            ("Items/en-US/77", "Apple", Some("Items")),
        ]
    );
}

#[test]
fn built_files_differ_only_in_text() {
    let (files, resources) = (files(), loose());
    let strings = UnityAdapter
        .extract(&files, &resources)
        .expect("текст читается");
    let mut built = UnityAdapter
        .build(&files, &resources, &translate(&strings))
        .expect("файлы собираются");
    UnityAdapter
        .validate(&files, &resources, &built)
        .expect("файлы верны");
    let texts: Vec<_> = built
        .iter()
        .map(|file| String::from_utf8_lossy(&file.bytes).into_owned())
        .collect();
    assert_eq!(
        texts,
        [
            r#"{ "menu": {"play": "Рус, Play"} }"#,
            r#"<items><item id="sword">Рус, Sword</item></items>"#,
            "Key,English,German\nhp,\"Рус, Health\",Leben\n",
        ]
    );
    built[0].bytes = br#"{ "menu": {"game": "Play"} }"#.to_vec();
    assert!(UnityAdapter.validate(&files, &resources, &built).is_err());

    // Без переводов собирать нечего.
    let nothing = UnityAdapter
        .build(&files, &resources, &Translations::new())
        .expect("файлы собираются");
    assert!(nothing.is_empty());
}

#[test]
fn unity_bundles_are_never_written() {
    let resources = [resource(TABLE, TextFormat::UnityStringTable)];
    let result = UnityAdapter.build(&files(), &resources, &Translations::new());
    assert!(result.is_err());
}
