//! Какой движок UGT узнаёт в играх. Игры только читаются.
//!
//! `cargo run --release -p ugt-game-scanner --example engines -- "C:\Games"`
//! проверяет каждую папку внутри названных: сначала саму папку, потом файл игры,
//! ведь человек может выбрать и то и другое.

use std::path::{Path, PathBuf};
use std::time::Instant;

use ugt_core::Support;
use ugt_game_scanner::{KnownEngines, Scanner};

fn main() {
    let scanner = Scanner::new(vec![
        Box::new(ugt_rpgmaker_adapter::RpgMakerAdapter),
        Box::new(ugt_renpy_adapter::RenpyAdapter),
        Box::new(ugt_unreal_adapter::UnrealAdapter),
        Box::new(ugt_godot_adapter::GodotAdapter),
        Box::new(ugt_gamemaker_adapter::GameMakerAdapter),
        Box::new(ugt_unity_adapter::UnityAdapter),
        Box::new(ugt_unreal3_adapter::Unreal3Adapter),
        Box::new(KnownEngines),
    ]);
    for library in std::env::args_os().skip(1).map(PathBuf::from) {
        let Ok(entries) = std::fs::read_dir(&library) else {
            println!("не читается: {}", library.display());
            continue;
        };
        for folder in entries.flatten().map(|entry| entry.path()) {
            if folder.is_dir() {
                let exe = show(&scanner, &folder, "папка");
                if let Some(exe) = exe {
                    show(&scanner, &exe, "  exe");
                }
            }
        }
    }
}

fn show(scanner: &Scanner, path: &Path, kind: &str) -> Option<PathBuf> {
    let started = Instant::now();
    let result = scanner.scan(path);
    let time = started.elapsed().as_millis();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match result {
        Ok(report) => {
            let engine = report
                .engine_name
                .unwrap_or_else(|| report.engine.as_str().to_owned());
            let reason = match report.support {
                Support::None { reason } => reason,
                other => format!("{other:?}"),
            };
            println!(
                "{kind} | {name} | {engine} | {} | {} | {reason} | {time} мс",
                report.title,
                report.install_path.display()
            );
            Some(report.exe_path)
        }
        Err(error) => {
            println!("{kind} | {name} | ОШИБКА: {error} | {time} мс");
            None
        }
    }
}
