use std::fs;
use std::path::Path;

use ugt_core::InspectError;

/// Античиты лежат рядом с игрой или на пару папок глубже.
const MAX_DEPTH: usize = 3;

/// Начало имени файла или папки (в нижнем регистре) и название античита.
const SIGNS: [(&str, &str); 20] = [
    ("easyanticheat", "Easy Anti-Cheat"),
    ("start_protected_game.exe", "Easy Anti-Cheat"),
    ("battleye", "BattlEye"),
    ("beservice", "BattlEye"),
    ("beclient", "BattlEye"),
    ("gameguard", "nProtect GameGuard"),
    ("npggnt", "nProtect GameGuard"),
    ("xigncode", "XIGNCODE3"),
    ("equ8", "EQU8"),
    ("pbsvc", "PunkBuster"),
    ("anticheatexpert", "Anti-Cheat Expert"),
    ("aceantibotclient", "Anti-Cheat Expert"),
    ("eaanticheat", "EA AntiCheat"),
    ("randgrid.sys", "Ricochet"),
    ("neacsafe", "NetEase Anti-Cheat"),
    ("tp3helper.exe", "TenProtect"),
    ("hshield", "HackShield"),
    ("blackcall", "BlackCipher"),
    ("anybrainsdk", "AnyBrain"),
    ("mhyprot", "античит HoYoverse"),
];

pub fn find(root: &Path) -> Result<Vec<String>, InspectError> {
    let mut found = Vec::new();
    visit(root, 0, &mut found)?;
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

fn visit(folder: &Path, depth: usize, found: &mut Vec<String>) -> Result<(), InspectError> {
    for entry in fs::read_dir(folder).map_err(InspectError::at(folder))? {
        let entry = entry.map_err(InspectError::at(folder))?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        found.extend(
            SIGNS
                .iter()
                .filter(|(sign, _)| name.starts_with(sign))
                .map(|(_, title)| (*title).to_owned()),
        );
        // `file_type` не идёт по ссылкам, поэтому обход не выйдет из папки игры.
        let kind = entry.file_type().map_err(InspectError::at(folder))?;
        if kind.is_dir() && depth + 1 < MAX_DEPTH {
            visit(&entry.path(), depth + 1, found)?;
        }
    }
    Ok(())
}
