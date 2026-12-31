//! Есть ли в шрифтах игры русские буквы и чем показываются недостающие.
//!
//! У RPG Maker шрифт лежит отдельным файлом, и его видно сразу. У Unity шрифты
//! внутри файлов игры, поэтому их проверяет дополнение `mod/Fonts.cs` прямо во
//! время игры и пишет итог в журнал мода, а здесь он читается. Для Ren'Py замену
//! шрифтов выбирает `ugt-renpy-adapter` и записывает её рядом с переводом.

mod bundled;
mod check;
mod draw;
mod game_maker;
mod rename;
mod renpy;
mod rpg_maker;
mod unity;

pub use bundled::{BUNDLED, LICENSE, similar};
pub use check::{RUSSIAN, check, needs_russian};
pub use draw::{Letter, Pen};
pub use rename::renamed;

use serde::Serialize;
use ugt_core::{DiskFiles, Engine, ScanReport, Support};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameFont {
    pub name: String,
    /// `None`: проверить этот шрифт не удалось.
    pub has_russian: Option<bool>,
    /// Шрифт, из которого берутся недостающие русские буквы.
    pub replacement: Option<String>,
}

/// Что известно о шрифтах игры.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fonts {
    Checked {
        fonts: Vec<GameFont>,
    },
    /// Шрифты проверяются и заменяются, когда ставится перевод.
    OnInstall,
    /// Недостающие буквы движок сам берёт из шрифтов Windows.
    System,
    /// Станет известно, когда игру запустят с переводом.
    AfterLaunch,
    Unknown,
}

pub fn inspect(report: &ScanReport) -> Fonts {
    match (report.engine, &report.support) {
        (Engine::RpgMakerMv | Engine::RpgMakerMz, _) => {
            let fonts = rpg_maker::fonts(&report.install_path);
            if fonts.is_empty() {
                Fonts::Unknown
            } else {
                Fonts::Checked { fonts }
            }
        }
        (Engine::RpgMakerVxAce | Engine::RpgMakerVx | Engine::RpgMakerXp, _) => {
            let fonts = rpg_maker::own_fonts(&report.install_path);
            if fonts.is_empty() {
                Fonts::Unknown
            } else {
                Fonts::Checked { fonts }
            }
        }
        // Шрифт лежит внутри программы игры, русские буквы в него рисует UGT.
        (Engine::RpgMaker2000, Support::Files) => Fonts::Checked {
            fonts: vec![GameFont {
                name: "шрифт внутри игры".to_owned(),
                has_russian: Some(false),
                replacement: Some("русские буквы LDRUGT".to_owned()),
            }],
        },
        (Engine::RenPy, _) => renpy::fonts(&report.install_path),
        (Engine::Unreal | Engine::Unreal3, Support::Files) => Fonts::OnInstall,
        (Engine::GameMaker, Support::Files) => {
            let root = &report.install_path;
            match game_maker::fonts(&DiskFiles { root }) {
                Ok(Some(mut fonts)) if !fonts.is_empty() => {
                    for font in &mut fonts {
                        if font.has_russian == Some(false) {
                            font.replacement = Some("русские буквы LDRUGT".to_owned());
                        }
                    }
                    Fonts::Checked { fonts }
                }
                _ => Fonts::Unknown,
            }
        }
        // Godot 3 этого не умеет.
        (Engine::Godot, Support::Files)
            if !report
                .engine_version
                .as_deref()
                .is_some_and(|version| version.starts_with("3.")) =>
        {
            Fonts::System
        }
        (Engine::Unity, Support::Plugin) => unity::fonts(&report.install_path),
        _ => Fonts::Unknown,
    }
}
