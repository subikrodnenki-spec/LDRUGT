//! Движки, которые UGT узнаёт, но переводить не умеет. Так человек видит
//! настоящую причину отказа, а не «движок не распознан».
//!
//! Здесь приметы, которые видно сразу в папке игры. Те, что лежат глубже,
//! собраны в `signs.rs`.

use std::path::{Path, PathBuf};

use ugt_core::{Engine, EngineAdapter, EngineFindings, InspectError};

use crate::guess::fits;

/// Стоит последним в списке: сначала игру смотрят настоящие адаптеры.
pub struct KnownEngines;

struct Known {
    name: &'static str,
    /// Все эти файлы или папки должны быть в игре. `*` заменяет любые буквы
    /// внутри одного имени.
    signs: &'static [&'static str],
    /// По любому из этих файлов видно, что русский язык уже есть.
    russian: &'static [&'static str],
    /// Почему игру нельзя трогать, даже если бы UGT знал её файлы.
    danger: Option<&'static str>,
}

const fn known(name: &'static str, signs: &'static [&'static str]) -> Known {
    Known {
        name,
        signs,
        russian: &[],
        danger: None,
    }
}

const ENGINES: [Known; 28] = [
    Known {
        name: "Source 2",
        signs: &["game/*/gameinfo.gi", "game/core/pak01_dir.vpk"],
        // У Counter-Strike 2 русский текст лежит внутри общего архива.
        russian: &["game/*_russian", "game/csgo/pak01_dir.vpk"],
        danger: Some("на этом движке работают сетевые игры Valve с античитом VAC"),
    },
    Known {
        name: "Evolution Engine",
        signs: &["Cache.Windows/*.toc"],
        russian: &["Cache.Windows/B.Misc_ru.toc"],
        danger: Some("это сетевая игра Warframe"),
    },
    Known {
        name: "Chrome Engine",
        signs: &["*/source/data0.pak"],
        russian: &["*/source/data_lang/dataru.pak"],
        danger: None,
    },
    Known {
        name: "собственный (Grim Dawn)",
        signs: &["resources/*.arc", "database/*.arz"],
        russian: &["resources/Text_RU.arc"],
        danger: None,
    },
    Known {
        name: "собственный (Project Zomboid, Java)",
        signs: &["projectzomboid.jar"],
        russian: &[
            "media/lua/shared/Translate/RU/UI.json",
            "media/lua/shared/Translate/RU/*.txt",
        ],
        danger: None,
    },
    // Русский есть только в дополнении Repentance.
    Known {
        name: "собственный (The Binding of Isaac)",
        signs: &["isaac-ng.exe", "resources/packed/*.a"],
        russian: &["resources/packed/repentance_ru.a"],
        danger: None,
    },
    // Euro Truck Simulator 2 и American Truck Simulator продаются с русским.
    Known {
        name: "Prism3D",
        signs: &["base.scs", "core.scs"],
        russian: &["bin/*/eurotrucks2.exe", "bin/*/amtrucks.exe"],
        danger: None,
    },
    known("Cocos2d-x", &["libcocos2d.dll"]),
    known("Source", &["*/gameinfo.txt", "bin/engine.dll"]),
    known("Creation Engine", &["Data/*.ba2"]),
    known("Creation Engine", &["Data/*.bsa"]),
    known("CryEngine", &["Engine/Engine.pak"]),
    known("CryEngine", &["Engine/*.pak", "Bin64"]),
    known("RE Engine", &["re_chunk_000.pak"]),
    known("REDengine", &["archive/pc/content"]),
    known("REDengine", &["content/content0"]),
    known("RAGE", &["common.rpf"]),
    known("Frostbite", &["Data/layout.toc"]),
    known("AnvilNext", &["*.forge"]),
    known("Dunia", &["data_win32/*.fat"]),
    known("id Tech", &["base/*.resources"]),
    known("Adventure Game Studio", &["acsetup.cfg"]),
    known("WOLF RPG Editor", &["Data/*.wolf"]),
    known("WOLF RPG Editor", &["Data.wolf"]),
    known("KiriKiri", &["data.xp3"]),
    known("LÖVE", &["love.dll"]),
    known("Electron", &["resources/app.asar"]),
    known("XNA/MonoGame", &["Content/*.xnb"]),
];

impl EngineAdapter for KnownEngines {
    fn inspect(&self, root: &Path) -> Result<Option<EngineFindings>, InspectError> {
        for engine in &ENGINES {
            let mut is_here = true;
            for sign in engine.signs {
                is_here = is_here && exists(root, sign)?;
            }
            if !is_here {
                continue;
            }
            let mut has_russian = false;
            for sign in engine.russian {
                has_russian = has_russian || exists(root, sign)?;
            }
            return Ok(Some(refusal(engine.name, has_russian, engine.danger)));
        }
        Ok(None)
    }
}

/// Вывод об игре, движок которой известен, но не поддерживается.
pub fn refusal(name: &str, has_russian: bool, danger: Option<&str>) -> EngineFindings {
    let mut findings = EngineFindings::new(Engine::Other);
    findings.engine_name = Some(name.to_owned());
    findings.has_russian = has_russian;
    findings.blocker = Some(match danger {
        _ if has_russian => {
            "в игре уже есть русский язык, его можно выбрать в её настройках".to_owned()
        }
        Some(danger) => format!("{danger}, за изменённые файлы могут заблокировать аккаунт"),
        None => {
            format!("движок игры — {name}, переводить игры на нём LDRUGT пока не умеет")
        }
    });
    findings
}

/// Есть ли в игре файл или папка по такому пути.
fn exists(root: &Path, pattern: &str) -> Result<bool, InspectError> {
    let mut level = vec![root.to_path_buf()];
    for part in pattern.split('/') {
        let mut next: Vec<PathBuf> = Vec::new();
        for folder in &level {
            if !part.contains('*') {
                next.extend(Some(folder.join(part)).filter(|path| path.exists()));
                continue;
            }
            if !folder.is_dir() {
                continue;
            }
            let part = part.to_lowercase();
            for entry in std::fs::read_dir(folder).map_err(InspectError::at(folder))? {
                let entry = entry.map_err(InspectError::at(folder))?;
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if fits(&name, &part) {
                    next.push(entry.path());
                }
            }
        }
        level = next;
    }
    Ok(!level.is_empty())
}
