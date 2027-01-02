//! RPG Maker. Текст MV и MZ лежит в JSON, а более старых версий в двоичных
//! данных Ruby (модуль `ruby`), а у RPG Maker 2000 в собственном формате (`lcf`).

mod language;
mod language_table;
mod lcf;
mod localize;
mod message_table;
mod ruby;
mod text;

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;
use ugt_core::{
    ALREADY_RUSSIAN, Engine, EngineAdapter, EngineFindings, InspectError, Language, NO_ENGLISH,
    Script, ScriptCounter, TextFormat, is_english, is_other_latin_language, is_russian,
};

use crate::language::without_codes;
use crate::language_table::LanguageTable;
use crate::message_table::MessageTable;

pub struct RpgMakerAdapter;

impl EngineAdapter for RpgMakerAdapter {
    fn inspect(&self, root: &Path) -> Result<Option<EngineFindings>, InspectError> {
        for (engine, core) in [
            (Engine::RpgMakerMz, "js/rmmz_core.js"),
            (Engine::RpgMakerMv, "js/rpg_core.js"),
        ] {
            for content in ["www", ""] {
                if root.join(content).join(core).is_file() {
                    return inspect_web_version(root, Path::new(content), engine, core).map(Some);
                }
            }
        }
        match ruby::inspect(root)? {
            Some(findings) => Ok(Some(findings)),
            None => lcf::inspect(root),
        }
    }
}

/// `content`: папка с данными относительно папки игры, `www` или она сама.
fn inspect_web_version(
    root: &Path,
    content: &Path,
    engine: Engine,
    core: &str,
) -> Result<EngineFindings, InspectError> {
    let mut findings = EngineFindings::new(engine);
    findings.engine_version = engine_version(&read_text(&root.join(content).join(core))?);

    let plugins = content.join("js/plugins.js");
    let plugins_source = if root.join(&plugins).is_file() {
        findings.code_files.push(plugins.clone());
        read_text(&root.join(&plugins))?
    } else {
        String::new()
    };

    let mut scripts = ScriptCounter::default();
    let mut locale = None;
    for name in data_files(&root.join(content).join("data"))? {
        let relative = content.join("data").join(&name);
        let source = read_text(&root.join(&relative))?;
        let Ok(mut json) = serde_json::from_str::<Value>(&source) else {
            findings.blocker = Some(format!(
                "файл {} зашифрован или повреждён, прочитать из него текст нельзя",
                relative.display()
            ));
            return Ok(findings);
        };
        if name == "System.json" {
            findings.title = non_empty(json["gameTitle"].as_str());
            locale = non_empty(json["locale"].as_str());
        }
        let before = scripts.total();
        text::visit(&name, &mut json, text::UNLIMITED, &mut |entry| {
            scripts.add(&without_codes(entry.text));
            None
        });
        if scripts.total() > before {
            findings
                .text_files
                .push((relative, TextFormat::RpgMakerData));
        }
    }

    for table_path in language_table::paths(&plugins_source) {
        let Some(relative) = inside(content, &table_path) else {
            continue;
        };
        if !root.join(&relative).is_file() {
            continue;
        }
        let source = read_text(&root.join(&relative))?;
        let table = LanguageTable::parse(&source);
        let declared = language_table::language_keys(&plugins_source);
        findings.languages.extend(
            table
                .languages()
                .map(str::to_owned)
                .filter(|l| declared.contains(l)),
        );
        findings.has_russian = findings.languages.iter().any(|l| is_russian(l));
        findings
            .text_files
            .insert(0, (relative, TextFormat::RpgMakerLanguageTable));

        // Весь текст игры берётся из таблицы, поэтому язык определяет она.
        match table.languages().find(|language| is_english(language)) {
            Some(english) => findings.text_lines = Some(table.cells(english).len()),
            None => findings.blocker = Some(NO_ENGLISH.to_owned()),
        }
        return Ok(findings);
    }

    // Русский текст прямо в данных игра покажет на любом языке. Таблица нужна,
    // только если автор писал не по-английски.
    if !scripts.reads_english() && add_message_table(root, content, &plugins_source, &mut findings)?
    {
        return Ok(findings);
    }

    findings.text_lines = Some(scripts.total());
    match scripts.main() {
        Some(Script::Cyrillic) => {
            findings.has_russian = true;
            findings.languages.push("Русский".to_owned());
            findings.blocker = Some(ALREADY_RUSSIAN.to_owned());
        }
        Some(Script::Latin) => {
            // Локаль в данных это язык редактора, а не текста: в ней пишут по-английски
            // и испанцы, и корейцы. Поэтому сначала смотрим на сами слова.
            let language = locale
                .filter(|_| !scripts.reads_english())
                .unwrap_or_else(|| "en".to_owned());
            if is_other_latin_language(&language) {
                findings.blocker = Some(no_english(&plugins_source));
            }
            findings.languages.push(language);
        }
        Some(Script::Asian) if scripts.reads_japanese() => {
            findings
                .languages
                .push(Language::Japanese.code().to_owned());
            findings.caution = language_table::language_plugin(&plugins_source).map(|plugin| {
                format!(
                    "Языки в этой игре переключает дополнение «{plugin}». Перевод встанет на место \
                     японского текста, поэтому в настройках игры выберите японский язык."
                )
            });
        }
        Some(Script::Asian) => {
            findings.languages.extend(locale);
            findings.blocker = Some(no_english(&plugins_source));
        }
        None => findings.blocker = Some("в файлах игры не нашлось текста".to_owned()),
    }
    Ok(findings)
}

/// Английский из таблицы плагина `Hendrix_Localization`. `false`, если его там нет.
fn add_message_table(
    root: &Path,
    content: &Path,
    plugins_source: &str,
    findings: &mut EngineFindings,
) -> Result<bool, InspectError> {
    if !language_table::is_enabled(plugins_source, message_table::PLUGIN) {
        return Ok(false);
    }
    // Плагин ищет таблицу рядом с программой, а потом в папке `www`.
    let places = [
        PathBuf::from(message_table::FILE),
        content.join(message_table::FILE),
    ];
    let Some(relative) = places.into_iter().find(|path| root.join(path).is_file()) else {
        return Ok(false);
    };
    let source = read_text(&root.join(&relative))?;
    let table = MessageTable::parse(&source);
    let languages = table.languages();
    let Some(english) = languages.iter().find(|language| is_english(language)) else {
        return Ok(false);
    };
    let lines = table.cells(english).len();
    if lines == 0 {
        return Ok(false);
    }
    findings.text_lines = Some(lines);
    findings.has_russian = languages.iter().any(|language| is_russian(language));
    findings.languages = languages;
    findings
        .text_files
        .insert(0, (relative, TextFormat::RpgMakerMessageTable));
    Ok(true)
}

/// Отказ. Если язык в игре переключает незнакомый плагин, английский, возможно,
/// есть, и сказать, что его нет, было бы неправдой.
fn no_english(plugins_source: &str) -> String {
    language_table::language_plugin(plugins_source).map_or_else(
        || NO_ENGLISH.to_owned(),
        |plugin| {
            format!(
                "языки в этой игре хранит дополнение «{plugin}», и LDRUGT не нашёл в нём \
                 английского текста. Если в самой игре английский есть, нажмите «Сообщить о \
                 проблеме», чтобы это дополнение добавили"
            )
        },
    )
}

/// Файлы данных, в которых бывает текст, по алфавиту.
fn data_files(folder: &Path) -> Result<Vec<String>, InspectError> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder).map_err(InspectError::at(folder))? {
        let entry = entry.map_err(InspectError::at(folder))?;
        if let Ok(name) = entry.file_name().into_string()
            && text::has_text(&name)
        {
            names.push(name);
        }
    }
    names.sort_unstable();
    Ok(names)
}

/// Версия из строки вида `Utils.RPGMAKER_VERSION = "1.6.1";`.
fn engine_version(core_source: &str) -> Option<String> {
    let (_, rest) = core_source.split_once("RPGMAKER_VERSION = ")?;
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let (version, _) = rest[1..].split_once(quote)?;
    (version.len() < 20).then(|| version.to_owned())
}

/// Путь из настроек игры, если он не выводит за пределы её папки.
fn inside(content: &Path, path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    path.components()
        .all(|part| matches!(part, Component::Normal(_)))
        .then(|| content.join(path))
}

fn read_text(path: &Path) -> Result<String, InspectError> {
    let bytes = fs::read(path).map_err(InspectError::at(path))?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}

fn non_empty(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_version_is_read_from_core_script() {
        assert_eq!(
            engine_version("Utils.RPGMAKER_NAME = 'MV';\nUtils.RPGMAKER_VERSION = \"1.6.1\";"),
            Some("1.6.1".to_owned())
        );
        assert_eq!(engine_version("Utils.RPGMAKER_VERSION = version;"), None);
    }

    #[test]
    fn plugin_cannot_point_outside_game_folder() {
        let content = Path::new("www");
        assert_eq!(
            inside(content, "data/text.csv"),
            Some(PathBuf::from("www").join("data/text.csv"))
        );
        for path in [
            "../../secret.csv",
            "C:\\secret.csv",
            "/secret.csv",
            "data/../../x",
        ] {
            assert_eq!(inside(content, path), None, "{path}");
        }
    }
}
