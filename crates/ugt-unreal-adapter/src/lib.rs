//! Unreal Engine 4 и 5. Текст читается из архивов игры, а перевод кладётся
//! рядом отдельным архивом: движок загружает его сам, файлы игры не меняются.

mod asset;
mod bytes;
mod container;
mod game;
mod inline;
mod locres;
mod loose;
mod pak;
mod properties;
mod talk;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use ugt_core::{
    BuiltFile, DiskFiles, Engine, EngineAdapter, EngineFindings, GameFiles, InspectError,
    LocalizeError, ScriptCounter, SourceString, TextAdapter, TextFormat, TextResource,
    Translations, list_files,
};

use crate::game::{Game, Problem, sort_paks};

pub struct UnrealAdapter;

impl EngineAdapter for UnrealAdapter {
    fn inspect(&self, root: &Path) -> Result<Option<EngineFindings>, InspectError> {
        let Some(project) = project(root)? else {
            return Ok(None);
        };
        let mut findings = EngineFindings::new(Engine::Unreal);
        // Рядом с папкой `Engine` файла запуска может и не быть.
        findings.exe_name = Some(format!(
            "{project}/Binaries/Win64/{project}-Win64-Shipping.exe"
        ));
        let files = list_files(root, &format!("{project}/Content/Paks"))?;
        let is_signed = files.iter().any(|path| path.ends_with(".sig"));
        // В новых версиях движка ресурсы часто лежат отдельно от архивов.
        let has_container = files.iter().any(|path| path.ends_with(".utoc"));
        let paks = sort_paks(files.clone());
        let is_complete = !paks.is_empty();
        let containers = files
            .into_iter()
            .filter(|path| path.ends_with(".utoc") && !path.ends_with("/global.utoc"));
        for path in paks.into_iter().chain(containers) {
            findings
                .text_files
                .push((PathBuf::from(path), TextFormat::UnrealArchive));
        }
        if is_signed {
            findings.blocker = Some(
                "разработчик подписал архивы игры: файлы с переводом она не примет".to_owned(),
            );
            return Ok(Some(findings));
        }
        if has_container && !is_complete {
            findings.blocker =
                Some("в игре нет ни одного архива .pak: она установлена не полностью".to_owned());
            return Ok(Some(findings));
        }
        match describe(root, &mut findings, has_container) {
            Ok(()) => {}
            Err(Problem::Read(error)) => return Err(error),
            Err(Problem::Reason(reason)) => findings.blocker = Some(reason),
        }
        Ok(Some(findings))
    }
}

fn describe(
    root: &Path,
    findings: &mut EngineFindings,
    has_container: bool,
) -> Result<(), Problem> {
    let resources: Vec<_> = findings
        .text_files
        .iter()
        .map(|(path, format)| TextResource {
            relative_path: path.to_string_lossy().replace('\\', "/"),
            format: *format,
            sha256: String::new(),
            size_bytes: 0,
        })
        .collect();
    let files = DiskFiles { root };
    let game = Game::open(&files, &resources)?;
    findings.languages = game.languages();
    if game.has_russian()? {
        findings.has_russian = true;
        findings.blocker =
            Some("в игре уже есть русский язык, его можно выбрать в её настройках".to_owned());
        return Ok(());
    }
    let is_sample = has_container && game.translated_lines()? < FEW_LINES;
    // Игра переведена на разные языки, но строк в файлах перевода нет: значит,
    // разработчик хранит текст по-своему.
    let is_elsewhere = is_sample && findings.languages.len() > 1;
    let scripts = if is_elsewhere {
        ScriptCounter::default()
    } else if is_sample {
        game.sample()?
    } else {
        game.text()?.scripts
    };
    if scripts.total() < FEW_LINES && has_container {
        findings.blocker = Some(
            "почти весь текст этой игры лежит в файлах, которые придумал сам разработчик, \
             а их LDRUGT не читает"
                .to_owned(),
        );
        return Ok(());
    }
    findings.judge(&scripts);
    if is_sample {
        // Прочитана только часть текста, и число строк было бы неправдой.
        findings.text_lines = None;
    }
    findings.languages.dedup();
    Ok(())
}

/// У игры с ресурсами нового вида их много. Меньше строк значит, что остальной
/// текст лежит где-то ещё.
pub const FEW_LINES: usize = 100;

/// У собранной игры ресурсы лежат в `<Название>/Content/Paks`.
fn project(root: &Path) -> Result<Option<String>, InspectError> {
    for entry in fs::read_dir(root).map_err(InspectError::at(root))? {
        let entry = entry.map_err(InspectError::at(root))?;
        if entry.path().join("Content/Paks").is_dir() {
            return Ok(entry.file_name().into_string().ok());
        }
    }
    Ok(None)
}

impl TextAdapter for UnrealAdapter {
    /// Все архивы вместе это одна игра, а сцена ближе всего к одному ресурсу.
    fn scene<'a>(&self, string: &'a SourceString) -> &'a str {
        let key = &string.id.key;
        key.split_once(':').map_or(key, |(file, _)| file)
    }

    fn speaker<'a>(&self, string: &'a SourceString) -> Option<&'a str> {
        string.context.as_deref()
    }

    fn extract(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
    ) -> Result<Vec<SourceString>, LocalizeError> {
        Ok(Game::open(files, resources)?.strings()?)
    }

    fn build(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        translations: &Translations,
    ) -> Result<Vec<BuiltFile>, LocalizeError> {
        let game = Game::open(files, resources)?;
        Ok(game.build(translations)?.into_iter().collect())
    }

    fn validate(
        &self,
        files: &dyn GameFiles,
        resources: &[TextResource],
        built: &[BuiltFile],
    ) -> Result<(), LocalizeError> {
        let game = Game::open(files, resources)?;
        for file in built {
            let patch = Built(HashMap::from([("patch.pak", file.bytes.as_slice())]));
            let resource = TextResource {
                relative_path: "patch.pak".to_owned(),
                format: TextFormat::UnrealArchive,
                sha256: String::new(),
                size_bytes: file.bytes.len() as u64,
            };
            if !game.is_same(&Game::open(&patch, &[resource])?)? {
                return Err(LocalizeError::Format {
                    path: PathBuf::from(&file.relative_path),
                    reason: "после сборки изменился не только текст, файл не установлен".to_owned(),
                });
            }
        }
        Ok(())
    }
}

/// Собранный архив, который ещё не записан на диск.
struct Built<'a>(HashMap<&'a str, &'a [u8]>);

impl GameFiles for Built<'_> {
    fn read(&self, path: &str) -> Result<Vec<u8>, InspectError> {
        Ok(self.0.get(path).copied().unwrap_or_default().to_vec())
    }

    fn size(&self, path: &str) -> Result<u64, InspectError> {
        Ok(self.0.get(path).map_or(0, |bytes| bytes.len() as u64))
    }

    fn list(&self, _folder: &str) -> Result<Vec<String>, InspectError> {
        Ok(self.0.keys().map(|&name| name.to_owned()).collect())
    }

    fn read_part(&self, path: &str, start: u64, length: usize) -> Result<Vec<u8>, InspectError> {
        let bytes = self.0.get(path).copied().unwrap_or_default();
        let start = usize::try_from(start)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        let end = start.saturating_add(length).min(bytes.len());
        Ok(bytes[start..end].to_vec())
    }
}
