//! Анализ папки с игрой. Сканер только читает файлы: ничего не запускает
//! и не изменяет.

mod exe;
mod fingerprint;
mod guess;
mod known;
mod leftovers;
mod place;
mod protection;
mod signs;

use std::path::{Path, PathBuf};

pub use known::KnownEngines;
pub use leftovers::only_leftovers;
use thiserror::Error;
use ugt_core::{Engine, EngineAdapter, EngineFindings, InspectError, ScanReport, Support};

#[derive(Debug, Error)]
pub enum ScanError {
    #[error("папка «{}» не найдена", .0.display())]
    NotFound(PathBuf),
    #[error(
        "в папке «{}» нет файла игры (.exe). Если игра удалена, от неё могли \
         остаться только сохранения и настройки",
        .0.display()
    )]
    NoExecutable(PathBuf),
    #[error("выберите файл игры с расширением .exe")]
    NotExecutable,
    #[error(transparent)]
    Read(#[from] InspectError),
}

pub struct Scanner {
    adapters: Vec<Box<dyn EngineAdapter>>,
}

impl Scanner {
    /// Движок определяет первый адаптер, узнавший игру.
    #[must_use]
    pub fn new(adapters: Vec<Box<dyn EngineAdapter>>) -> Self {
        Self { adapters }
    }

    /// `path`: папка игры или сам файл игры, если пользователь выбрал его вручную.
    pub fn scan(&self, path: &Path) -> Result<ScanReport, ScanError> {
        let (mut root, mut findings, chosen_exe) = if path.is_dir() {
            let (root, findings) = self.find_in_folder(path)?;
            (root, findings, None)
        } else if path.is_file() {
            if !exe::has_exe_extension(path) {
                return Err(ScanError::NotExecutable);
            }
            let (root, findings) = self.find_by_exe(path)?;
            (root, findings, Some(path.to_path_buf()))
        } else {
            return Err(ScanError::NotFound(path.to_path_buf()));
        };
        let mut exe_path = chosen_exe;
        if exe_path.is_none() {
            exe_path = exe::find(&root, findings.exe_name.as_deref())?;
        }
        // Снаружи бывает только запускатель на том же движке, а игра глубже.
        if exe_path.as_deref().is_some_and(exe::is_launcher)
            && let Inside {
                known: Some(found), ..
            } = self.find_inside(&root)?
        {
            (root, findings) = found;
            exe_path = exe::find(&root, findings.exe_name.as_deref())?;
        }
        let root = root.as_path();
        // Незнакомую игру всё равно не перевести, но сказать, что игры нет, когда
        // она есть, было бы неправдой.
        if exe_path.is_none() && matches!(findings.engine, Engine::Unknown | Engine::Other) {
            // По глубоким приметам папку с несколькими играми не отличить от игры.
            let is_one_game =
                place::is_steam_game(root) || self.inspect(root)?.engine == Engine::Other;
            exe_path = exe::find_deeper(root, is_one_game)?;
        }
        let exe_path = exe_path.ok_or_else(|| ScanError::NoExecutable(root.to_path_buf()))?;
        let anticheat = protection::find(root)?;
        let (fingerprint, text_resources) = fingerprint::compute(root, &exe_path, &findings)?;
        let support = decide(&findings, &anticheat);
        tracing::info!(path = %root.display(), engine = ?findings.engine, ?support, "игра проверена");

        Ok(ScanReport {
            title: findings.title.unwrap_or_else(|| {
                // Вложенная папка обычно называется просто `game`.
                folder_name(if path.is_dir() { path } else { root })
            }),
            install_path: root.to_path_buf(),
            architecture: exe::architecture(&exe_path)?,
            exe_path,
            engine: findings.engine,
            engine_name: findings.engine_name,
            engine_version: findings.engine_version,
            scripting_backend: findings.scripting_backend,
            anticheat,
            protection: Some(findings.protection),
            caution: findings.caution,
            online: findings.online,
            languages: findings.languages,
            has_russian: findings.has_russian,
            text_resources,
            text_lines: findings.text_lines,
            fingerprint,
            support,
        })
    }

    /// Игра в выбранной папке. Она бывает и глубже: `OFF/game`.
    fn find_in_folder(&self, chosen: &Path) -> Result<Found, InspectError> {
        let here = self.inspect(chosen)?;
        if here.engine != Engine::Unknown {
            return Ok((chosen.to_path_buf(), here));
        }
        let inside = self.find_inside(chosen)?;
        if let Some(found) = inside.known {
            return Ok(found);
        }
        if let Some(findings) = guess::inspect(chosen)? {
            return Ok((chosen.to_path_buf(), findings));
        }
        Ok(inside.other.unwrap_or_else(|| (chosen.to_path_buf(), here)))
    }

    /// Игры во вложенных папках.
    fn find_inside(&self, chosen: &Path) -> Result<Inside, InspectError> {
        let mut other = None;
        let mut level = vec![chosen.to_path_buf()];
        for _ in 0..NESTING {
            let mut next = Vec::new();
            for folder in &level {
                next.extend(subfolders(folder)?);
            }
            for folder in &next {
                let findings = self.inspect(folder)?;
                let is_other = findings.engine == Engine::Other;
                if findings.engine == Engine::Unknown
                    || (is_other && other.is_some())
                    || exe::find(folder, None)?.is_none()
                {
                    continue;
                }
                let found = (folder.clone(), findings);
                if !is_other {
                    return Ok(Inside {
                        known: Some(found),
                        other,
                    });
                }
                other = Some(found);
            }
            level = next;
        }
        Ok(Inside { known: None, other })
    }

    /// Игра, которой принадлежит exe. Он часто лежит глубоко в её папке:
    /// `game/bin/win64/cs2.exe`.
    fn find_by_exe(&self, exe: &Path) -> Result<Found, ScanError> {
        let not_found = || ScanError::NotFound(exe.to_path_buf());
        let folder = place::root_of(exe).ok_or_else(not_found)?;
        let findings = self.inspect(folder)?;
        if findings.engine != Engine::Unknown {
            return Ok((folder.to_path_buf(), findings));
        }
        let above = place::Above::of(exe).ok_or_else(not_found)?;
        for folder in above.folders {
            let findings = self.inspect(folder)?;
            if findings.engine != Engine::Unknown {
                return Ok((folder.to_path_buf(), findings));
            }
        }
        let findings = guess::inspect(above.game)?.unwrap_or(findings);
        Ok((above.game.to_path_buf(), findings))
    }

    fn inspect(&self, root: &Path) -> Result<EngineFindings, InspectError> {
        for adapter in &self.adapters {
            if let Some(findings) = adapter.inspect(root)? {
                return Ok(findings);
            }
        }
        Ok(EngineFindings {
            blocker: Some("движок игры не распознан".to_owned()),
            ..EngineFindings::new(Engine::Unknown)
        })
    }
}

/// Папка игры и что о ней узнали.
type Found = (PathBuf, EngineFindings);

/// Что нашлось глубже выбранной папки. Там может лежать и сама игра, и её
/// запускатель на другом движке, поэтому незнакомый движок уступает приметам
/// всей выбранной папки.
struct Inside {
    known: Option<Found>,
    other: Option<Found>,
}

/// На сколько папок вглубь искать игру и сколько папок смотреть на уровне:
/// по ошибке могут выбрать и целый диск.
const NESTING: usize = 2;
const MOST_FOLDERS: usize = 50;

/// Папки внутри папки по алфавиту.
fn subfolders(folder: &Path) -> Result<Vec<PathBuf>, InspectError> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(InspectError::at(folder))? {
        let entry = entry.map_err(InspectError::at(folder))?;
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            found.push(entry.path());
        }
    }
    found.sort_unstable();
    found.truncate(MOST_FOLDERS);
    Ok(found)
}

/// Меньше строк в отдельных файлах почти наверняка значит, что остальной текст
/// игры лежит где-то ещё.
const FEW_LINES: usize = 100;

/// Выбирает способ перевода. Игры с античитом не трогаем совсем, а плагин
/// запрещён ещё и для сетевых игр.
fn decide(findings: &EngineFindings, anticheat: &[String]) -> Support {
    let none = |reason: String| Support::None { reason };
    if !anticheat.is_empty() {
        return none(format!(
            "в игре есть античит ({}), за изменение файлов могут заблокировать аккаунт",
            anticheat.join(", ")
        ));
    }
    if let Some(reason) = &findings.blocker {
        return none(reason.clone());
    }
    let mut formats = findings.text_files.iter().map(|(_, format)| format);
    let has_files = formats.clone().any(|format| format.is_translatable());
    // Мод увидит весь текст игры, поэтому он лучше файлов, если в них только
    // часть текста.
    let is_partial = formats.any(|format| !format.is_translatable())
        || findings.text_lines.is_some_and(|lines| lines < FEW_LINES);
    let plugin_allowed = findings.plugin_possible && findings.online.is_empty();
    if has_files && !(is_partial && plugin_allowed) {
        return Support::Files;
    }
    if !findings.plugin_possible {
        return none("текст в поддерживаемом формате не найден".to_owned());
    }
    if findings.online.is_empty() {
        Support::Plugin
    } else {
        none(format!(
            "текст можно заменить только модом, а игра сетевая ({}): за мод могут заблокировать",
            findings.online.join(", ")
        ))
    }
}

fn folder_name(root: &Path) -> String {
    root.file_name().map_or_else(
        || root.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ugt_core::TextFormat;

    fn unity(online: bool, format: Option<TextFormat>) -> EngineFindings {
        EngineFindings {
            plugin_possible: true,
            online: if online {
                vec!["Mirror".to_owned()]
            } else {
                vec![]
            },
            text_files: format
                .map(|format| (PathBuf::from("text"), format))
                .into_iter()
                .collect(),
            ..EngineFindings::new(Engine::Unity)
        }
    }

    #[test]
    fn plugin_is_offered_only_to_offline_games_without_anticheat() {
        let anticheat = ["BattlEye".to_owned()];
        // Таблицы Unity UGT читает, но сами файлы не переписывает.
        for format in [None, Some(TextFormat::UnityStringTable)] {
            assert_eq!(decide(&unity(false, format), &[]), Support::Plugin);
            assert!(matches!(
                decide(&unity(true, format), &[]),
                Support::None { .. }
            ));
        }
        for online in [false, true] {
            for format in [None, Some(TextFormat::RpgMakerData)] {
                assert!(matches!(
                    decide(&unity(online, format), &anticheat),
                    Support::None { .. }
                ));
            }
        }
    }

    #[test]
    fn small_file_does_not_replace_the_mod_when_the_mod_is_allowed() {
        let small = |online| EngineFindings {
            text_lines: Some(FEW_LINES - 1),
            ..unity(online, Some(TextFormat::Json))
        };
        assert_eq!(decide(&small(false), &[]), Support::Plugin);
        // В сетевую игру мод ставить нельзя, а файл перевести можно.
        assert_eq!(decide(&small(true), &[]), Support::Files);
        let large = EngineFindings {
            text_lines: Some(FEW_LINES),
            ..small(false)
        };
        assert_eq!(decide(&large, &[]), Support::Files);
    }

    #[test]
    fn files_are_preferred_and_blocker_wins() {
        let files = || unity(false, Some(TextFormat::RpgMakerData));
        assert_eq!(decide(&files(), &[]), Support::Files);
        let blocked = EngineFindings {
            blocker: Some("причина".to_owned()),
            ..files()
        };
        assert_eq!(
            decide(&blocked, &[]),
            Support::None {
                reason: "причина".to_owned()
            }
        );
    }
}
