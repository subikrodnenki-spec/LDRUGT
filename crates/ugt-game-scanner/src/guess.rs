//! Последняя попытка узнать движок: по файлам в глубине папки игры. Сюда
//! доходят только игры, которые не узнал ни один адаптер.

use std::collections::VecDeque;
use std::path::Path;

use ugt_core::{EngineFindings, InspectError};

use crate::known;
use crate::signs::{SIGNS, SUPPORTED};

/// Приметы лежат неглубоко, а выбрать по ошибке могут и целый диск.
const DEPTH: usize = 7;
const MOST_FILES: usize = 30_000;

pub fn inspect(root: &Path) -> Result<Option<EngineFindings>, InspectError> {
    Ok(engine(&files(root)?).map(|name| {
        let mut findings = known::refusal(name, false, None);
        if SUPPORTED.contains(&name) {
            findings.blocker = Some(format!(
                "движок игры — {name}, но устроена она необычно, и найти её текст LDRUGT не смог"
            ));
        }
        findings
    }))
}

/// Движок по путям файлов и папок; пути записаны маленькими буквами через `/`.
fn engine(paths: &[String]) -> Option<&'static str> {
    let paths: Vec<Vec<&str>> = paths.iter().map(|path| path.split('/').collect()).collect();
    let is_here = |sign: &&str| {
        let sign = sign.to_lowercase();
        let sign: Vec<&str> = sign.split('/').collect();
        paths.iter().any(|path| {
            path.len() >= sign.len()
                && path[path.len() - sign.len()..]
                    .iter()
                    .zip(&sign)
                    .all(|(name, pattern)| fits(name, pattern))
        })
    };
    SIGNS
        .iter()
        .find(|(_, signs)| signs.iter().any(&is_here))
        .map(|(name, _)| *name)
}

/// Подходит ли имя под образец, где `*` заменяет любые буквы.
pub fn fits(name: &str, pattern: &str) -> bool {
    let Some((start, rest)) = pattern.split_once('*') else {
        return name == pattern;
    };
    let Some(mut left) = name.strip_prefix(start) else {
        return false;
    };
    let mut parts = rest.split('*').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return left.ends_with(part);
        }
        let Some(at) = left.find(part) else {
            return false;
        };
        left = &left[at + part.len()..];
    }
    true
}

/// Файлы и папки игры: сначала те, что ближе к её корню.
fn files(root: &Path) -> Result<Vec<String>, InspectError> {
    let mut found = Vec::new();
    let mut queue = VecDeque::from([(root.to_path_buf(), String::new(), 1)]);
    while let Some((folder, prefix, depth)) = queue.pop_front() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            // Закрытая папка внутри игры не мешает узнать движок по остальным.
            Err(error) if depth > 1 => {
                tracing::debug!(folder = %folder.display(), %error, "папка не читается");
                continue;
            }
            Err(error) => return Err(InspectError::at(&folder)(error)),
        };
        for entry in entries {
            let entry = entry.map_err(InspectError::at(&folder))?;
            if found.len() == MOST_FILES {
                return Ok(found);
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let path = format!("{prefix}{name}");
            // `file_type` не идёт по ссылкам, поэтому обход не выйдет из папки игры.
            if depth < DEPTH && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                queue.push_back((entry.path(), format!("{path}/"), depth + 1));
            }
            found.push(path);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(paths: &[&str]) -> Option<&'static str> {
        engine(
            &paths
                .iter()
                .map(|path| path.to_lowercase())
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn pattern_matches_whole_names() {
        assert!(fits("dlc_common.ovl", "*common.ovl"));
        assert!(fits("engine.buildinfo_win64.dll", "engine.buildinfo*.dll"));
        assert!(fits("a.phyre.b", "*.phyre.*"));
        assert!(!fits("base.scs.bak", "base.scs"));
        assert!(!fits("mybase.scs", "base.scs"));
        assert!(!fits("ab", "ab*b"));
    }

    #[test]
    fn engine_is_found_by_deep_files() {
        assert_eq!(named(&["GTAV/x64a.rpf"]), Some("RAGE"));
        assert_eq!(
            named(&["Game", "Game/Data0.bdt"]),
            Some("собственный (FromSoftware)")
        );
        assert_eq!(named(&["readme.txt", "bin/game.exe"]), None);
    }

    #[test]
    fn supported_engines_are_in_the_list() {
        for name in SUPPORTED {
            assert!(SIGNS.iter().any(|(own, _)| *own == name), "{name}");
        }
    }

    #[test]
    fn exact_engine_wins_over_the_shell_around_it() {
        // Запускатель на Electron бывает у игр на любом движке.
        let paths = ["launcher/resources/app.asar", "data/startpos.esf"];
        assert_eq!(named(&paths), Some("Warscape"));
        assert_eq!(named(&paths[..1]), Some("Electron"));
    }
}
