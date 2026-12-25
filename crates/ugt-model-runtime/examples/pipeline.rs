//! Скорость всего пути с большой моделью и доля строк, которые она переводит
//! дважды: `cargo run --release -p ugt-model-runtime --example pipeline -- строки.json`.
//! В файле лежит список троек: текст, сцена и прежний перевод.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use ugt_core::Cast;
use ugt_model_runtime::{BOOSTER, LlamaModel, ModelPackage, Pace, SMART};
use ugt_translation::{
    History, Line, LineProvider, LineRequest, TranslationError, TranslationProvider, Translator,
    Wish, find_characters,
};

/// Модель, которая запоминает, сколько и чего у неё просили.
struct Counting<'a> {
    model: &'a LlamaModel,
    asked: Mutex<Vec<(LineRequest, Vec<String>, Duration)>>,
}

impl TranslationProvider for Counting<'_> {
    fn version(&self) -> &str {
        self.model.version()
    }

    fn portion(&self) -> usize {
        self.model.portion()
    }

    fn translate(&self, phrases: &[String]) -> Result<Vec<String>, TranslationError> {
        println!("по фразам: {}", phrases.len());
        self.model.translate(phrases)
    }

    fn lines(&self) -> Option<&dyn LineProvider> {
        Some(self)
    }
}

impl LineProvider for Counting<'_> {
    fn parallel(&self) -> usize {
        self.model.parallel()
    }

    fn translate_lines(
        &self,
        request: &LineRequest,
        stop: &AtomicBool,
    ) -> Result<Vec<String>, TranslationError> {
        let started = Instant::now();
        let answer = self.model.translate_lines(request, stop)?;
        let entry = (request.clone(), answer.clone(), started.elapsed());
        self.asked.lock().expect("никто не паниковал").push(entry);
        Ok(answer)
    }

    fn ask(
        &self,
        instructions: &str,
        question: &str,
        length: usize,
        stop: &AtomicBool,
    ) -> Result<String, TranslationError> {
        self.model.ask(instructions, question, length, stop)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args().skip(1);
    let file = arguments.next().ok_or("укажите файл со строками")?;
    let skip = arguments.next().map_or(Ok(0), |number| number.parse())?;
    let take = arguments.next().map_or(Ok(400), |number| number.parse())?;
    let rows: Vec<(String, String, Option<String>)> =
        serde_json::from_str(&std::fs::read_to_string(&file)?)?;
    let lines: Vec<_> = rows
        .iter()
        .skip(skip)
        .take(take)
        .map(|(text, scene, _)| Line {
            scene,
            ..Line::new(text)
        })
        .collect();
    let models = [Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models")];
    let package = ModelPackage::find(&models, SMART.name)?;
    let booster = ModelPackage::find(&models, BOOSTER.name).ok();
    let model = LlamaModel::load(&package, booster.as_ref(), Pace::Bulk)?;
    let model = Counting {
        model: &model,
        asked: Mutex::default(),
    };

    let started = Instant::now();
    let characters = find_characters(&lines, model.lines(), &AtomicBool::new(false));
    let on_cast = started.elapsed();
    let started = Instant::now();
    let (mut done, mut marked, mut half) = (0, 0, None);
    let mut texts = vec![String::new(); lines.len()];
    Translator::new(&model)
        .in_game("Game", History::default())
        .with_cast(Cast {
            hero: None,
            characters,
        })
        .translate_all(&lines, &mut |ready| {
            for (index, line) in ready {
                done += 1;
                marked += usize::from(line.issue.is_some());
                texts[index] = line.text;
            }
            if done * 10 >= lines.len() * 9 {
                half.get_or_insert_with(|| started.elapsed());
            }
            Wish::Continue
        })?;
    let time = started.elapsed();
    let letters: usize = lines.iter().map(|line| line.text.chars().count()).sum();
    println!(
        "строк {done}, букв {letters}, персонажи {on_cast:.1?}, перевод {time:.1?} (90% за {:.1?}), \
         {:.1} строк/с, {:.0} букв/с, с замечаниями {marked}",
        half.unwrap_or_default(),
        lines.len() as f64 / time.as_secs_f64(),
        letters as f64 / time.as_secs_f64()
    );
    let asked = model.asked.into_inner()?;
    for careful in [false, true] {
        let kind: Vec<_> = asked.iter().filter(|a| a.0.careful == careful).collect();
        let time: Duration = kind.iter().map(|a| a.2).sum();
        println!(
            "осторожно {careful}: просьб {}, вместе {time:.1?}",
            kind.len()
        );
    }
    let report: Vec<_> = asked
        .iter()
        .map(|(request, answer, time)| {
            (
                request.careful,
                request.at_most,
                &request.lines,
                answer,
                time.as_millis(),
            )
        })
        .collect();
    std::fs::write(format!("{file}.asked"), serde_json::to_string(&report)?)?;
    std::fs::write(format!("{file}.done"), serde_json::to_string(&texts)?)?;
    Ok(())
}
