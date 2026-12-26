use super::*;

fn texts(format: Format, path: &str, file: &str) -> Vec<(String, String)> {
    read(format, path, file.as_bytes())
        .expect("файл читается")
        .into_iter()
        .map(|entry| (entry.key, entry.text))
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(key, text)| ((*key).to_owned(), (*text).to_owned()))
        .collect()
}

/// Переводит все строки и возвращает новый файл, заодно проверив его.
fn translate(format: Format, path: &str, file: &str, to: &str) -> String {
    let entries = read(format, path, file.as_bytes()).expect("файл читается");
    let built = replace(file.as_bytes(), &entries, &mut |_| Some(to.to_owned()))
        .expect("в файле есть текст");
    assert!(differs_only_in_text(format, file.as_bytes(), &built).expect("файл читается"));
    String::from_utf8(built).expect("файл остаётся текстом")
}

#[test]
fn json_of_one_language_keeps_everything_but_text() {
    let file = "\u{feff}{\r\n\t\"menu\": { \"play\": \"Play\",  \"font\": \"Arial Bold\" },\r\n\
                \t\"lines\": [\"Hello, {name}!\", \"\", 5, true],\r\n\
                \t\"icon\":\"ui\\/icons\\/play\\/big\", \"HP\": \"HP\\u0021\"\r\n}\r\n";
    assert_eq!(
        texts(Format::Json, "lang/en.json", file),
        pairs(&[
            ("menu.play", "Play"),
            ("lines.0", "Hello, {name}!"),
            ("HP", "HP!")
        ])
    );
    let built = translate(Format::Json, "lang/en.json", file, "«Да»\n\"\\");
    assert!(
        built.starts_with("\u{feff}{\r\n\t\"menu\": { \"play\": \"«Да»\\n\\\"\\\\\",  \"font\"")
    );
    assert!(built.contains("\"icon\":\"ui\\/icons\\/play\\/big\""));
    assert!(built.ends_with("\r\n}\r\n"));
}

#[test]
fn json_with_several_languages_gives_only_english() {
    let by_language = r#"{"en":{"yes":"Yes"},"fr":{"yes":"Oui"},"ru":{"yes":"Да"}}"#;
    assert_eq!(
        texts(Format::Json, "localization.json", by_language),
        pairs(&[("en.yes", "Yes")])
    );
    let by_line =
        r#"[{"id":"ok","en-US":"Fine","de":"Gut"},{"id":"no","en-US":"Never","de":"Nie"}]"#;
    assert_eq!(
        texts(Format::Json, "localization.json", by_line),
        pairs(&[("#ok.en-US", "Fine"), ("#no.en-US", "Never")])
    );
}

#[test]
fn keys_do_not_depend_on_neighbours() {
    let before = r#"{"items":[{"key":"a","value":"First"},{"key":"b","value":"Second"}]}"#;
    let after = r#"{"items":[{"key":"c","value":"New"},{"key":"b","value":"Second"}]}"#;
    let second = ("items.#b.value".to_owned(), "Second".to_owned());
    assert!(texts(Format::Json, "en.json", before).contains(&second));
    assert!(texts(Format::Json, "en.json", after).contains(&second));
    assert_eq!(
        texts(Format::Json, "en.json", r#"{"a":"One","a":"Two"}"#),
        pairs(&[("a", "One"), ("a~2", "Two")])
    );
}

#[test]
fn foreign_and_unclear_files_are_left_alone() {
    let french = r#"{"yes":"Oui","start":"Commencer la partie"}"#;
    assert!(texts(Format::Json, "lang/fr.json", french).is_empty());
    assert!(texts(Format::Json, "lang/french/ui.json", french).is_empty());
    // Язык нигде не указан и на английский не похоже.
    assert!(texts(Format::Json, "lang/ui.json", french).is_empty());
    // Английского перевода в файле нет.
    assert!(
        texts(
            Format::Json,
            "lang.json",
            r#"{"fr":{"a":"Oui"},"de":{"a":"Ja"}}"#
        )
        .is_empty()
    );
    let unnamed = r#"{"a":"Start the game","b":"Are you sure you want to quit?","c":"Settings"}"#;
    assert_eq!(texts(Format::Json, "lang/ui.json", unnamed).len(), 3);
}

#[test]
fn csv_columns_are_chosen_by_language() {
    let file = "Key,Id,English(en),French(fr)\r\nplay,1,Play,Jouer\r\n\
                hello,2,\"Hello, \"\"friend\"\"\",Salut\r\nicon,3,play_icon,x\r\n";
    assert_eq!(
        texts(Format::Csv, "localization/table.csv", file),
        pairs(&[
            ("play@English(en)", "Play"),
            ("hello@English(en)", "Hello, \"friend\"")
        ])
    );
    assert_eq!(
        translate(Format::Csv, "localization/table.csv", file, "Раз, \"два\""),
        "Key,Id,English(en),French(fr)\r\nplay,1,\"Раз, \"\"два\"\"\",Jouer\r\n\
         hello,2,\"Раз, \"\"два\"\"\",Salut\r\nicon,3,play_icon,x\r\n"
    );
}

#[test]
fn csv_of_one_language_works_with_and_without_header() {
    let expected = pairs(&[("play", "Play"), ("quit", "Quit; now")]);
    for file in [
        "key;text\nplay;Play\nquit;\"Quit; now\"",
        "play;Play\nquit;\"Quit; now\"\n",
    ] {
        assert_eq!(texts(Format::Csv, "lang/en.csv", file), expected);
    }
    assert!(read(Format::Csv, "en.csv", b"key,text\na,\"open").is_err());
}

#[test]
fn xml_text_attributes_and_cdata_are_replaced() {
    let file = "<?xml version=\"1.0\"?>\n<!-- menu -->\n<resources>\n\
        \x20 <string name=\"play\">Play &amp; win</string>\n\
        \x20 <string name=\"rich\"><![CDATA[Press <b>A</b>]]></string>\n\
        \x20 <entry key=\"quit\" value='Quit' icon=\"Big Icon\"/>\n\
        \x20 <mixed>Some <b>bold</b> text</mixed>\n</resources>";
    assert_eq!(
        texts(Format::Xml, "lang/english.xml", file),
        pairs(&[
            ("resources.string#play", "Play & win"),
            ("resources.string#rich", "Press <b>A</b>"),
            ("resources.entry#quit@value", "Quit"),
            ("resources.mixed.b", "bold"),
        ])
    );
    let built = translate(Format::Xml, "lang/english.xml", file, "<Да> & 'нет'");
    assert!(built.contains("<string name=\"play\">&lt;Да&gt; &amp; 'нет'</string>"));
    assert!(built.contains("<![CDATA[<Да> & 'нет']]>"));
    assert!(built.contains("value='&lt;Да&gt; &amp; &apos;нет&apos;' icon=\"Big Icon\""));
}

#[test]
fn xml_languages_are_recognised_in_tags_and_attributes() {
    for file in [
        r#"<t><s id="a"><en>Yes</en><fr>Oui</fr></s></t>"#,
        r#"<t><s id="a" en="Yes" fr="Oui"/></t>"#,
        r#"<t><language name="English"><s id="a">Yes</s></language><language name="French"><s id="a">Oui</s></language></t>"#,
        r#"<t><s id="a" lang="en">Yes</s><s id="a" lang="fr">Oui</s></t>"#,
        r#"<t><s><key>a</key><en>Yes</en><de>Ja</de></s></t>"#,
    ] {
        let found = texts(Format::Xml, "localization.xml", file);
        assert_eq!(found.len(), 1, "{file}: {found:?}");
        assert_eq!(found[0].1, "Yes");
    }
}

#[test]
fn word_chosen_from_a_few_is_not_a_text() {
    let notes = |styles: &[&str]| {
        let notes: Vec<_> = (styles.iter().enumerate())
            .map(|(i, style)| format!(r#"{{"Item1":"I am lost, day {i}","Item3":"{style}"}}"#))
            .collect();
        let file = format!(r#"{{"notes":[[{}]]}}"#, notes.join(","));
        let found = texts(Format::Json, "Lang/EN.json", &file);
        found.iter().filter(|(_, text)| !text.contains(' ')).count()
    };
    let styles = ["hand", "print", "hand", "hand", "", "print", "hand", "hand"];
    assert_eq!(notes(&[styles, styles].concat()), 0);
    // Разные слова это уже текст, и слова с большой буквы тоже.
    let words = [
        "rope", "knife", "water", "bread", "lamp", "map", "coat", "salt",
    ];
    assert_eq!(notes(&words), 8);
    assert_eq!(notes(&["Rare"; 9]), 9);
}

#[test]
fn damage_outside_the_text_is_noticed() {
    let file = br#"{"a":"Hello there","n":1}"#;
    let same = |built: &[u8]| differs_only_in_text(Format::Json, file, built);
    assert_eq!(same(r#"{"a":"Привет","n":1}"#.as_bytes()), Ok(true));
    assert_eq!(same(r#"{"a":"Привет","n":2}"#.as_bytes()), Ok(false));
    assert_eq!(same(r#"{"b":"Привет","n":1}"#.as_bytes()), Ok(false));
    assert!(same(br#"{"a":"#).is_err());
}

#[test]
fn language_is_read_from_names() {
    use language::{Language::*, of_label, of_path};
    for (path, language) in [
        ("A_Data/StreamingAssets/lang/en.json", Some(English)),
        ("A_Data/StreamingAssets/lang/en-US.json", Some(English)),
        ("A_Data/StreamingAssets/English/items.xml", Some(English)),
        ("A_Data/StreamingAssets/English/items_fr.xml", Some(Other)),
        ("A_Data/StreamingAssets/lang/strings_ru.csv", Some(Russian)),
        ("A_Data/StreamingAssets/lang/pt-BR.json", Some(Other)),
        ("English Game_Data/StreamingAssets/lang/ui.json", None),
        ("A_Data/StreamingAssets/lang/ui.json", None),
    ] {
        assert_eq!(of_path(path), language, "{path}");
    }
    assert_eq!(of_label("Chinese (Simplified)(zh-Hans)"), Some(Other));
    for label in ["it_was_late", "no_items", "menu", "description"] {
        assert_eq!(of_label(label), None, "{label}");
    }
}
