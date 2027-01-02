use std::collections::HashMap;

use serde_json::{Value, json};
use ugt_core::{
    GameFiles, InspectError, SourceString, StringId, TextAdapter, TextFormat, TextResource,
    Translations,
};
use ugt_rpgmaker_adapter::RpgMakerAdapter;

/// Игра в памяти.
struct Files(HashMap<&'static str, String>);

impl GameFiles for Files {
    fn list(&self, _: &str) -> Result<Vec<String>, InspectError> {
        Ok(self.0.keys().map(|path| (*path).to_owned()).collect())
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, InspectError> {
        Ok(self.0[path].clone().into_bytes())
    }
}

fn resources(files: &[(&str, TextFormat)]) -> Vec<TextResource> {
    files
        .iter()
        .map(|(path, format)| TextResource {
            relative_path: (*path).to_owned(),
            format: *format,
            sha256: String::new(),
            size_bytes: 0,
        })
        .collect()
}

fn message(text: &str) -> Value {
    json!({"code": 401, "indent": 1, "parameters": [text]})
}

fn events() -> Value {
    json!([null, {"id": 1, "note": "keep me", "list": [
        {"code": 101, "indent": 1, "parameters": ["", 0, 0, 2, "Guard"]},
        message("Halt! Nobody enters the castle after the"),
        message("sunset."),
        {"code": 102, "indent": 1, "parameters": [["Fight", "\\say[a1]"], 1]},
        {"code": 356, "indent": 1, "parameters": ["Plugin do not touch"]},
        {"code": 0, "indent": 0, "parameters": []}
    ]}])
}

fn extract(files: &Files, resources: &[TextResource]) -> Vec<SourceString> {
    RpgMakerAdapter
        .extract(files, resources)
        .expect("текст извлекается")
}

fn translate(strings: &[SourceString], pairs: &[(&str, &str)]) -> Translations {
    strings
        .iter()
        .filter_map(|string| {
            let (_, translation) = pairs.iter().find(|(source, _)| *source == string.text)?;
            Some((string.id.clone(), (*translation).to_owned()))
        })
        .collect()
}

#[test]
fn event_text_is_joined_translated_and_wrapped_into_new_windows() {
    let path = "data/CommonEvents.json";
    let files = Files(HashMap::from([(path, events().to_string())]));
    let resources = resources(&[(path, TextFormat::RpgMakerData)]);
    let strings = extract(&files, &resources);
    assert_eq!(
        strings.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(),
        [
            "Guard",
            "Halt! Nobody enters the castle after the sunset.",
            "Fight"
        ]
    );
    assert_eq!(strings[1].context.as_deref(), Some("Guard"));

    let long = "слово ".repeat(45);
    let translations = translate(
        &strings,
        &[
            ("Guard", "Стражник"),
            (
                "Halt! Nobody enters the castle after the sunset.",
                long.trim(),
            ),
        ],
    );
    let built = RpgMakerAdapter
        .build(&files, &resources, &translations)
        .expect("файлы собираются");
    RpgMakerAdapter
        .validate(&files, &resources, &built)
        .expect("изменился только текст");
    let json: Value = serde_json::from_slice(&built[0].bytes).expect("JSON читается");
    let list = json[1]["list"].as_array().expect("есть команды");
    let codes: Vec<_> = list
        .iter()
        .map(|c| c["code"].as_u64().unwrap_or_default())
        .collect();
    // 45 слов по 6 знаков: шесть строк, то есть два окна с тем же именем.
    assert_eq!(codes, [101, 401, 401, 401, 401, 101, 401, 401, 102, 356, 0]);
    assert_eq!(list[5]["parameters"][4], "Стражник");
    assert_eq!(list[1]["indent"], 1);
    assert_eq!(list[8], events()[1]["list"][3], "непереведённое не тронуто");
    assert_eq!(json[1]["note"], "keep me");
}

#[test]
fn speaker_named_inside_the_line_is_known_and_stays_in_every_window() {
    let path = "data/CommonEvents.json";
    let show = json!({"code": 101, "indent": 0, "parameters": ["", 0, 0, 2]});
    let source = json!([null, {"id": 1, "list": [
        show,
        message("\\n<ソフィア>この城には、"),
        message("もう誰もいないようです。"),
        show,
        message("\\n<Cook>Who is there?"),
        show,
        message("【王様】"),
        message("よく来た、勇者よ。"),
        {"code": 102, "indent": 0, "parameters": [["HP", "はい"], 1]},
        {"code": 0, "indent": 0, "parameters": []}
    ]}]);
    let files = Files(HashMap::from([(path, source.to_string())]));
    let resources = resources(&[(path, TextFormat::RpgMakerData)]);
    let strings = extract(&files, &resources);
    let found: Vec<_> = strings
        .iter()
        .map(|string| (string.text.as_str(), RpgMakerAdapter.speaker(string)))
        .collect();
    let (sophia, cook, king) = (
        "\\n<ソフィア>この城には、もう誰もいないようです。",
        "\\n<Cook>Who is there?",
        "【王様】\nよく来た、勇者よ。",
    );
    assert_eq!(
        found,
        [
            (sophia, Some("ソフィア")),
            (cook, Some("Cook")),
            (king, Some("王様")),
            ("HP", None),
            ("はい", None),
        ]
    );
    let long = "слово ".repeat(40);
    let (to_cook, to_king) = (
        format!("\\n<Повар>{}", long.trim()),
        format!("【Король】\n{}", long.trim()),
    );
    let translations = translate(
        &strings,
        &[
            (sophia, "\\n<София>Кажется, в замке пусто."),
            (cook, &to_cook),
            (king, &to_king),
        ],
    );
    let built = RpgMakerAdapter
        .build(&files, &resources, &translations)
        .expect("файлы собираются");
    RpgMakerAdapter
        .validate(&files, &resources, &built)
        .expect("изменился только текст");
    let json: Value = serde_json::from_slice(&built[0].bytes).expect("JSON читается");
    let mut windows: Vec<Vec<&str>> = Vec::new();
    for command in json[1]["list"].as_array().expect("есть команды") {
        match command["code"].as_u64() {
            Some(101) => windows.push(Vec::new()),
            Some(401) => {
                let text = command["parameters"][0].as_str().unwrap_or_default();
                windows.last_mut().expect("окно открыто").push(text);
            }
            _ => {}
        }
    }
    assert_eq!(windows[0], ["\\n<София>Кажется, в замке пусто."]);
    assert!(windows.iter().all(|lines| lines.len() <= 4));
    let of = |name: &str| windows.iter().filter(|w| w[0].starts_with(name)).count();
    assert_eq!((of("\\n<Повар>слово"), of("【Король】")), (2, 2));
    assert_eq!(windows.len(), 5);
}

#[test]
fn japanese_battle_messages_stay_apart_from_the_name() {
    let path = "data/States.json";
    let source =
        json!([null, {"id": 1, "name": "戦闘不能", "message1": "は倒れた！", "message2": ""}]);
    let files = Files(HashMap::from([(path, source.to_string())]));
    let resources = resources(&[(path, TextFormat::RpgMakerData)]);
    let translations = translate(&extract(&files, &resources), &[("は倒れた！", "Падает!")]);
    let built = RpgMakerAdapter
        .build(&files, &resources, &translations)
        .expect("файлы собираются");
    RpgMakerAdapter
        .validate(&files, &resources, &built)
        .expect("изменился только текст");
    assert_eq!(
        String::from_utf8_lossy(&built[0].bytes),
        source.to_string().replace("は倒れた！", " падает!")
    );
}

#[test]
fn records_without_optional_fields_do_not_get_new_ones() {
    let path = "data/Items.json";
    let source = json!([null, {"id": 1, "name": "Potion", "price": 1.5}]);
    let files = Files(HashMap::from([(path, source.to_string())]));
    let resources = resources(&[(path, TextFormat::RpgMakerData)]);
    let translations = translate(&extract(&files, &resources), &[("Potion", "Зелье")]);
    let built = RpgMakerAdapter
        .build(&files, &resources, &translations)
        .expect("файлы собираются");
    assert_eq!(
        String::from_utf8_lossy(&built[0].bytes),
        source.to_string().replace("Potion", "Зелье")
    );
}

#[test]
fn language_table_survives_commas_and_quotes_in_translation() {
    let (table, actors) = ("data/text.csv", "data/Actors.json");
    let source = "\u{feff}key,who,JP,English\r\na1,Bob,一,\"Hi\\N[2] \\N[1].\"\r\na2,,二,Yes\r\n";
    let files = Files(HashMap::from([
        (table, source.to_owned()),
        (
            actors,
            r#"[null,{"id":1,"name":"!say name1"},{"id":2,"name":","},{"id":3,"name":"Diễn"}]"#
                .to_owned(),
        ),
    ]));
    let resources = resources(&[
        (table, TextFormat::RpgMakerLanguageTable),
        (actors, TextFormat::RpgMakerData),
    ]);
    let strings = extract(&files, &resources);
    assert_eq!(
        strings[0],
        SourceString {
            id: StringId {
                resource: table.to_owned(),
                key: "a1".to_owned()
            },
            text: "Hi, \\N[1].".to_owned(),
            context: Some("Bob".to_owned()),
        }
    );
    assert_eq!(strings.len(), 2, "имена на других языках не переводятся");

    let translations = translate(&strings, &[("Hi, \\N[1].", "Привет, \\N[1].")]);
    let built = RpgMakerAdapter
        .build(&files, &resources, &translations)
        .expect("файлы собираются");
    assert_eq!(built.len(), 1, "файлы без изменений не собираются");
    RpgMakerAdapter
        .validate(&files, &resources, &built)
        .expect("изменился только текст");
    assert_eq!(
        String::from_utf8_lossy(&built[0].bytes),
        source.replace("Hi\\N[2]", "Привет\\N[2]")
    );
}

#[test]
fn message_table_gets_russian_in_place_of_english() {
    let (table, data) = ("game_messages.csv", "data/CommonEvents.json");
    let source =
        "Change,Excluded,Original,ko,en\r\n,,“안녕”,“안녕”,\"“Hi, you.”\"\n,,그림,,pic_en\n";
    let files = Files(HashMap::from([
        (table, source.to_owned()),
        (
            data,
            r#"[null,{"list":[{"code":401,"parameters":["“안녕”"]}]}]"#.to_owned(),
        ),
    ]));
    let resources = resources(&[
        (table, TextFormat::RpgMakerMessageTable),
        (data, TextFormat::RpgMakerData),
    ]);
    let strings = extract(&files, &resources);
    let found: Vec<_> = strings
        .iter()
        .map(|string| (string.id.key.as_str(), string.text.as_str()))
        .collect();
    assert_eq!(found, [("“안녕”", "“Hi, you.”")], "имя картинки не текст");

    let translations = translate(&strings, &[("“Hi, you.”", "“Привет, ты.”")]);
    let built = RpgMakerAdapter
        .build(&files, &resources, &translations)
        .expect("файлы собираются");
    RpgMakerAdapter
        .validate(&files, &resources, &built)
        .expect("изменился только текст");
    assert_eq!(built.len(), 1);
    assert_eq!(
        String::from_utf8_lossy(&built[0].bytes),
        source.replace("Hi, you", "Привет, ты")
    );

    let broken = ugt_core::BuiltFile {
        relative_path: table.to_owned(),
        bytes: source
            .replace(",“안녕”,“안녕”", ",“안녕,“안녕”")
            .into_bytes(),
    };
    assert!(
        RpgMakerAdapter
            .validate(&files, &resources, &[broken])
            .is_err()
    );
}

#[test]
fn extra_changes_do_not_pass_validation() {
    let (data, table) = ("data/CommonEvents.json", "data/text.csv");
    let source = "key,JP,English\r\na1,一,Yes\r\n";
    let files = Files(HashMap::from([
        (data, events().to_string()),
        (table, source.to_owned()),
    ]));
    let resources = resources(&[
        (table, TextFormat::RpgMakerLanguageTable),
        (data, TextFormat::RpgMakerData),
    ]);
    for (path, broken) in [
        (data, events().to_string().replace("keep me", "changed")),
        (data, events().to_string().replace("Plugin do", "Плагин")),
        (table, source.replace("Yes", "Да, конечно")),
        (table, source.replace("一", "1")),
    ] {
        let built = ugt_core::BuiltFile {
            relative_path: path.to_owned(),
            bytes: broken.into_bytes(),
        };
        assert!(
            RpgMakerAdapter
                .validate(&files, &resources, &[built])
                .is_err(),
            "{path}"
        );
    }
}

#[test]
fn speaker_is_known_only_for_spoken_lines() {
    let string = |resource: &str, context: Option<&str>| SourceString {
        id: StringId {
            resource: resource.to_owned(),
            key: "1".to_owned(),
        },
        text: "Hi".to_owned(),
        context: context.map(str::to_owned),
    };
    for (resource, context, speaker) in [
        ("data/Map001.json", Some("Bob"), Some("Bob")),
        ("data/Map001.json", Some("имя"), None),
        ("data/Map001.json", Some("выбор"), None),
        ("data/Map001.json", None, None),
        ("data/text.csv", Some("заметка"), None),
    ] {
        let string = string(resource, context);
        assert_eq!(RpgMakerAdapter.speaker(&string), speaker, "{context:?}");
        assert_eq!(RpgMakerAdapter.scene(&string), resource);
    }
}
