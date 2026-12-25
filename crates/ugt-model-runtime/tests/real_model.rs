//! Проверка на настоящей модели из папки `models` проекта. Без неё тест
//! пропускается: файлы модели не хранятся вместе с кодом.

use std::path::Path;

use ugt_model_runtime::{ModelPackage, OpusModel};
use ugt_translation::Translator;

#[test]
fn real_model_translates_and_keeps_variables() {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models");
    let Ok(package) = ModelPackage::find(&[models], "opus-mt-en-ru") else {
        eprintln!("ПРОПУЩЕНО: модели нет в папке models");
        return;
    };
    let model = OpusModel::load(&package).expect("модель загружается");
    assert_eq!(model.on_gpu(), ugt_model_runtime::uses_gpu(&package));
    let result = Translator::new(&model)
        .translate(&[
            "\\c[6]Good morning, \\N[1]!\\c[0] How are you?",
            "You found %1 gold coins.",
        ])
        .expect("перевод готов");
    println!("видеокарта: {}, {result:#?}", model.on_gpu());
    assert!(result[0].text.contains("Доброе утро"), "{result:?}");
    assert!(result[0].text.starts_with("\\c[6]"));
    assert!(result[1].text.contains("золот"), "{result:?}");
    assert!(result.iter().all(|line| line.issue.is_none()), "{result:?}");
}
