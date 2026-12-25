//! Проверка умной модели. Её папку `models` указывает переменная `UGT_MODELS`,
//! а без неё тест пропускается: модель занимает почти пять гигабайтов.

use std::path::PathBuf;

use ugt_core::{Cast, Character, Gender};
use ugt_model_runtime::{BOOSTER, LlamaModel, ModelPackage, Pace, SMART};
use ugt_translation::{History, Line, Translator, find_characters};

#[test]
fn smart_model_understands_game_text() {
    let Some(models) = std::env::var_os("UGT_MODELS").map(PathBuf::from) else {
        eprintln!("ПРОПУЩЕНО: не указана папка с умной моделью");
        return;
    };
    let models = [models];
    let package = ModelPackage::find(&models, SMART.name).expect("модель есть");
    let booster = ModelPackage::find(&models, BOOSTER.name).ok();
    println!("ускорение: {}", booster.is_some());
    understands(&LlamaModel::load(&package, booster.as_ref(), Pace::Live).expect("загружается"));
    let model = LlamaModel::load(&package, None, Pace::Bulk).expect("загружается");
    understands(&model);
    knows_who_is_who(&model);
}

fn knows_who_is_who(model: &LlamaModel) {
    use ugt_translation::TranslationProvider;
    let texts = [
        "I met Rin and she smiled at me.",
        "Give it to Rin, she needs it.",
        "Everyone knows Rin. She is brave.",
        "Shinji opened his bag.",
        "Ask Shinji, he knows.",
        "Tell Shinji that he won.",
        "Rin came home late.",
        "Rin's room",
        "See you on Friday, Shinji",
        "Only on Friday",
        "It was a Friday",
        "I am so tired, I came home and fell asleep.",
        "Aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaah!!!",
    ];
    let mut lines: Vec<_> = texts.iter().map(|text| Line::new(text)).collect();
    lines[11].speaker = Some("Rin");
    let characters = find_characters(&lines, model.lines(), &Default::default());
    println!("{characters:#?}");
    let find = |name: &str| characters.iter().find(|c: &&Character| c.name == name);
    let rin = find("Rin").expect("Рин найдена");
    assert_eq!(rin.gender, Some(Gender::Woman));
    assert_eq!(rin.translation.as_deref(), Some("Рин"));
    assert_eq!(find("Shinji").and_then(|c| c.gender), Some(Gender::Man));
    assert_eq!(find("Friday"), None);

    let mut results = vec![String::new(); lines.len()];
    let cast = Cast {
        hero: None,
        characters,
    };
    let started = std::time::Instant::now();
    Translator::new(model)
        .with_cast(cast)
        .translate_all(&lines, &mut |batch| {
            for (index, translated) in batch {
                results[index] = translated.text;
            }
            ugt_translation::Wish::Continue
        })
        .expect("перевод готов");
    println!("{:?} {results:#?}", started.elapsed());
    assert!(results[6].contains("пришла") || results[6].contains("вернулась"));
    assert!(results[7].ends_with("Рин"), "{}", results[7]);
    assert!(results[11].contains("устала"), "{}", results[11]);
}

fn understands(model: &LlamaModel) {
    let mut translator = Translator::new(model).in_game("Tamer Vale", History::default());
    let sources = [
        "Deal <b>{#C} Damage</b><br>and <b>{#D} Weak</b>",
        "Gain <b>{#C}x Strength</b><br>for each<br><b>Attack Card</b> used",
        "Reckless Strike",
        "Gain <b>{#C}x Strength</b><br>for each<br><b>Attack Card</b> used <br><b><color=#ff{#D}d{#E}>Consume</color></b>",
        "Deal <b>Damage<br></b> equal to your <b>Shield</b><br>to <b>all enemies <br><color=#ff{#C}d{#D}>Lose all Shield</b></color>",
        "Unlock when <br>Shryke reaches <br>level {#C}",
        "Singe Injury",
        "Master",
        "Español",
        "You haven't finished your journey!\nStart a new one, \\N[1]?",
    ];
    let started = std::time::Instant::now();
    let result = translator.translate(&sources).expect("перевод готов");
    println!("{:?}, {result:#?}", started.elapsed());
    assert!(result.iter().all(|line| line.issue.is_none()), "{result:?}");
    assert!(result[0].text.contains("<b>{#C} урона</b>"), "{result:?}");
    assert!(result[2].text.contains("удар"), "{result:?}");
    assert_eq!(result[8].text, "Español");
    assert!(result[9].text.contains("\\N[1]"), "{result:?}");
}
