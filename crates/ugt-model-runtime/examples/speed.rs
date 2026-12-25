//! Скорость модели: `cargo run --release -p ugt-model-runtime --example speed -- фразы.txt`.

use std::path::Path;
use std::time::Instant;

use ugt_model_runtime::{ModelPackage, OpusModel};
use ugt_translation::TranslationProvider;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::args().nth(1).ok_or("укажите файл с фразами")?;
    let phrases: Vec<String> = std::fs::read_to_string(file)?
        .lines()
        .map(str::to_owned)
        .collect();
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models");
    let package = ModelPackage::find(&[models], "opus-mt-en-ru")?;
    let started = Instant::now();
    let model = OpusModel::load(&package)?;
    println!(
        "загрузка: {:.1?}, видеокарта: {}",
        started.elapsed(),
        model.on_gpu()
    );
    let started = Instant::now();
    let translated = model.translate(&phrases)?;
    println!("{} фраз: {:.2?}", phrases.len(), started.elapsed());
    for (source, text) in phrases.iter().zip(&translated).take(5) {
        println!("{source}\n    {text}");
    }
    Ok(())
}
