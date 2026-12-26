use std::fs;
use std::path::{Path, PathBuf};

use ugt_core::{EngineFindings, InspectError, TextFormat};

use crate::text;

/// Глубже этого файлы локализации не ищем.
const MAX_DEPTH: usize = 7;
/// Файлы локализации занимают мегабайты, а не сотни мегабайт.
const MAX_SIZE: u64 = 64 << 20;
const STRING_TABLES: &str = "localization-string-tables-";
/// Слова в пути, по которым обычный файл данных похож на локализацию.
const HINTS: [&str; 6] = [
    "locali",
    "language",
    "/lang",
    "i18n",
    "translation",
    "subtitle",
];

/// Здесь лежат код, библиотеки и описания самой Unity.
const SERVICE_FOLDERS: [&str; 4] = ["managed", "plugins", "resources", "il2cpp_data"];

/// Ищет в данных игры таблицы Unity Localization и отдельные файлы
/// локализации в JSON, XML и CSV. Остаются только файлы, где UGT нашёл
/// английский текст.
pub fn inspect(
    root: &Path,
    data: &Path,
    findings: &mut EngineFindings,
) -> Result<(), InspectError> {
    visit(root, data, 0, findings)?;
    findings.languages.sort_unstable();
    findings.languages.dedup();
    findings.has_russian |= findings
        .languages
        .iter()
        .any(|language| language.contains("(ru") || language == "russian");
    findings.text_files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(())
}

fn visit(
    root: &Path,
    folder: &Path,
    depth: usize,
    findings: &mut EngineFindings,
) -> Result<(), InspectError> {
    let full = root.join(folder);
    for entry in fs::read_dir(&full).map_err(InspectError::at(&full))? {
        let entry = entry.map_err(InspectError::at(&full))?;
        let kind = entry.file_type().map_err(InspectError::at(&full))?;
        let relative = folder.join(entry.file_name());
        if kind.is_dir() {
            let is_service = entry
                .file_name()
                .to_str()
                .is_some_and(|name| SERVICE_FOLDERS.contains(&name.to_lowercase().as_str()));
            if depth < MAX_DEPTH && !(depth == 0 && is_service) {
                visit(root, &relative, depth + 1, findings)?;
            }
        } else if kind.is_file()
            && let Some(name) = entry.file_name().to_str().map(str::to_lowercase)
        {
            if let Some(language) = table_language(&name) {
                findings.languages.push(language.to_owned());
                add(root, relative, TextFormat::UnityStringTable, findings)?;
            } else if let Some(format) = loose_format(&relative, &name) {
                findings.has_russian |= is_russian_file(&name);
                add(root, relative, format, findings)?;
            }
        }
    }
    Ok(())
}

fn add(
    root: &Path,
    file: PathBuf,
    format: TextFormat,
    findings: &mut EngineFindings,
) -> Result<(), InspectError> {
    let full = root.join(&file);
    let size = full.metadata().map_err(InspectError::at(&full))?.len();
    if size > MAX_SIZE {
        tracing::warn!(file = %file.display(), size, "файл слишком большой для локализации");
        return Ok(());
    }
    let bytes = fs::read(&full).map_err(InspectError::at(&full))?;
    match text::strings(&file.to_string_lossy().replace('\\', "/"), format, &bytes) {
        Ok(strings) if strings.is_empty() => {}
        Ok(strings) => {
            *findings.text_lines.get_or_insert(0) += strings.len();
            findings.text_files.push((file, format));
        }
        // Текст такой игры мод всё равно увидит во время игры.
        Err(reason) => {
            tracing::warn!(file = %file.display(), %reason, "файл локализации не прочитан");
        }
    }
    Ok(())
}

/// `localization-string-tables-english(en)_assets_all.bundle` → `english(en)`.
fn table_language(name: &str) -> Option<&str> {
    let rest = name.strip_prefix(STRING_TABLES)?.strip_suffix(".bundle")?;
    let (language, _) = rest.split_once("_assets_")?;
    Some(language)
}

fn loose_format(relative: &Path, name: &str) -> Option<TextFormat> {
    let format = match Path::new(name).extension()?.to_str()? {
        "json" => TextFormat::Json,
        "xml" => TextFormat::Xml,
        "csv" => TextFormat::Csv,
        _ => return None,
    };
    let path = relative.to_string_lossy().to_lowercase().replace('\\', "/");
    // В названии самой игры эти слова ничего не значат.
    let inside_data = &path[path.find("_data/")? + "_data".len()..];
    HINTS
        .iter()
        .any(|hint| inside_data.contains(hint))
        .then_some(format)
}

fn is_russian_file(name: &str) -> bool {
    name.split(|c: char| !c.is_alphanumeric())
        .any(|word| matches!(word, "ru" | "rus" | "russian"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_tables_and_loose_files_are_recognized() {
        assert_eq!(
            table_language("localization-string-tables-english(en)_assets_all.bundle"),
            Some("english(en)")
        );
        assert_eq!(
            table_language("localization-locales_assets_all.bundle"),
            None
        );

        let format = |path: &str| loose_format(Path::new(path), path);
        assert_eq!(
            format("game_data/streamingassets/localization/en.json"),
            Some(TextFormat::Json)
        );
        assert_eq!(format("game_data/lang/en.json"), Some(TextFormat::Json));
        assert_eq!(format("game_data/runtime.json"), None);
        assert_eq!(format("game_data/streamingassets/levels/1.json"), None);
        assert_eq!(format("localized_data/streamingassets/levels/1.json"), None);
        assert_eq!(
            format("game_data/streamingassets/localization/en.png"),
            None
        );
    }

    #[test]
    fn russian_is_matched_as_whole_word() {
        assert!(is_russian_file("strings_ru.json"));
        assert!(!is_russian_file("rules.json"));
    }
}
