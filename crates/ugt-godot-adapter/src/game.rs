//! Игра целиком: архив, настройки и весь текст.

use std::collections::HashSet;

use ugt_core::{GameFiles, InspectError, SourceString, StringId, is_english};
use ugt_font_engine::needs_russian;

use crate::pck::{Archive, Problem};
use crate::project::{self, Project, language};
use crate::table::Table;
use crate::text;

/// Строка для перевода и она же точно как в игре.
pub struct Line {
    pub string: SourceString,
    pub original: String,
}

pub struct Game<'a> {
    pub archive: Archive<'a>,
    pub project: Project,
    /// Английские таблицы игры и их пути, если текст лежит в них.
    pub tables: Vec<(String, Table)>,
    path: String,
}

impl<'a> Game<'a> {
    pub fn open(
        files: &'a dyn GameFiles,
        path: &str,
    ) -> Result<Result<Self, Problem>, InspectError> {
        let archive = match Archive::open(files, path)? {
            Ok(archive) => archive,
            Err(problem) => return Ok(Err(problem)),
        };
        let mut project = None;
        if let Some(entry) = archive.find("project.binary") {
            match archive.read(entry)? {
                Ok(bytes) => project = project::from_binary(&bytes),
                Err(problem) => return Ok(Err(problem)),
            }
        } else if let Some(entry) = archive.find("project.godot") {
            match archive.read(entry)? {
                Ok(bytes) => project = Some(project::from_text(&String::from_utf8_lossy(&bytes))),
                Err(problem) => return Ok(Err(problem)),
            }
        }
        let Some(project) = project else {
            return Ok(Err(Problem::Damaged));
        };
        let mut tables = Vec::new();
        for path in &project.translations {
            let name = path.trim_start_matches("res://");
            if !is_english(language(path)) {
                continue;
            }
            if let Some(entry) = archive.find(name)
                && let Ok(bytes) = archive.read(entry)?
                && let Some(table) = Table::parse(&bytes)
            {
                tables.push((path.clone(), table));
            }
        }
        Ok(Ok(Self {
            archive,
            project,
            tables,
            path: path.to_owned(),
        }))
    }

    /// Строки для игрока. Одинаковый текст встречается один раз: движок ищет
    /// перевод по самому тексту.
    pub fn strings(&self) -> Result<Result<Vec<Line>, Problem>, InspectError> {
        let mut seen = HashSet::new();
        let mut strings = Vec::new();
        for (path, table) in &self.tables {
            for message in table.messages().unwrap_or_default() {
                if message.text.trim().is_empty() {
                    continue;
                }
                strings.push(Line {
                    string: SourceString {
                        id: self.table_id(path, message.place),
                        text: text::to_common(&message.text),
                        context: None,
                    },
                    original: message.text,
                });
            }
        }
        for entry in &self.archive.entries {
            if !text::is_text_file(&entry.name) || entry.size > text::MAX_FILE {
                continue;
            }
            let bytes = match self.archive.read(entry)? {
                Ok(bytes) => bytes,
                Err(problem) => return Ok(Err(problem)),
            };
            // Один непонятный ресурс не мешает перевести остальное.
            let found = text::strings(&entry.name, &bytes).unwrap_or_default();
            for (index, text) in found.into_iter().enumerate() {
                // Ключ таблицы это не текст: его игрок не увидит.
                let is_key = self.tables.iter().any(|(_, table)| table.has_key(&text));
                if is_key || !seen.insert(text.clone()) {
                    continue;
                }
                strings.push(Line {
                    string: SourceString {
                        id: StringId {
                            resource: self.path.clone(),
                            key: format!("{}:{index}", entry.name),
                        },
                        text: text::to_common(&text),
                        context: Some(scene_name(&entry.name).to_owned()),
                    },
                    original: text,
                });
            }
        }
        Ok(Ok(strings))
    }

    pub fn table_id(&self, path: &str, place: usize) -> StringId {
        StringId {
            resource: self.path.clone(),
            key: format!("{path}:{place}"),
        }
    }

    /// Godot 4 берёт недостающие буквы из шрифтов Windows, а Godot 3 нет.
    pub fn can_show_russian(&self) -> Result<bool, InspectError> {
        if self.archive.engine[0] >= 4 {
            return Ok(true);
        }
        let mut has_fonts = false;
        for entry in &self.archive.entries {
            let name = entry.name.to_ascii_lowercase();
            let is_font = [".ttf", ".otf", ".fontdata"]
                .iter()
                .any(|kind| name.ends_with(kind));
            if !is_font {
                continue;
            }
            if let Ok(bytes) = self.archive.read(entry)? {
                has_fonts = true;
                if needs_russian(&bytes).is_none() {
                    return Ok(true);
                }
            }
        }
        Ok(!has_fonts)
    }
}

/// `.godot/exported/123/export-0a1b…-Menu.scn` это просто `Menu`.
fn scene_name(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = name.split('.').next().unwrap_or(name);
    name.strip_prefix("export-")
        .and_then(|rest| rest.split_once('-'))
        .map_or(name, |(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::scene_name;

    #[test]
    fn exported_scenes_have_readable_names() {
        assert_eq!(scene_name("Scenes/Menu.tscn"), "Menu");
        assert_eq!(
            scene_name(".godot/exported/1/export-0a1b-MT_Potato.res"),
            "MT_Potato"
        );
    }
}
