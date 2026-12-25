//! Команды редактора перевода, словаря и памяти. Здесь только передача данных:
//! логика живёт в `ugt-editor` и `ugt-database`.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_dialog::DialogExt;
use ugt_core::{Character, GameId, Gender, LengthLimits, LocalizationStore};
use ugt_database::{Counts, Filter, MemoryRow, Page, Similar, Step, StringRow, TermRow};
use ugt_editor::{Affected, Editor, EditorError, Imported};

use crate::commands::{CommandError, JOB_EVENT, database, in_background, into_path, with_database};
use crate::jobs::Task;
use crate::state::AppState;

/// Строк или записей на одной странице.
const PAGE: usize = 50;
const SIMILAR: usize = 5;
const MEMORY_FILE: &str = "Память переводов LDRUGT.json";

/// Страница таблицы и всё, что показано вокруг неё.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StringsPage {
    page: Page<StringRow>,
    page_size: usize,
    counts: Counts,
    /// Действие, которое можно отменить.
    last_step: Option<Step>,
}

#[tauri::command]
pub async fn get_strings(
    id: GameId,
    filter: Filter,
    offset: usize,
    state: State<'_, AppState>,
) -> Result<StringsPage, CommandError> {
    with_database(&state, move |database| {
        Ok(StringsPage {
            page: database.strings(id, &filter, offset, PAGE)?,
            page_size: PAGE,
            counts: database.string_counts(id)?,
            last_step: database.last_step(id)?,
        })
    })
    .await
}

/// Обновляет замечания: словарь и правила могли измениться в другой игре.
#[tauri::command]
pub async fn check_strings(id: GameId, state: State<'_, AppState>) -> Result<(), CommandError> {
    with_editor(&state, id, |editor| editor.recheck()).await
}

#[tauri::command]
pub async fn save_string(
    id: GameId,
    string: String,
    text: String,
    with_same: bool,
    state: State<'_, AppState>,
) -> Result<usize, CommandError> {
    with_editor(&state, id, move |editor| {
        editor.save(&string, &text, with_same)
    })
    .await
}

#[tauri::command]
pub async fn review_strings(
    id: GameId,
    strings: Vec<String>,
    reviewed: bool,
    state: State<'_, AppState>,
) -> Result<usize, CommandError> {
    with_editor(&state, id, move |editor| editor.review(&strings, reviewed)).await
}

/// Начинает переводить строки заново и сразу возвращается: дальше приходят
/// события.
#[tauri::command]
pub fn retranslate_strings(
    id: GameId,
    strings: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    let database = database(&state)?;
    let jobs = Arc::clone(&state.jobs);
    let cancel = jobs
        .begin(id, Task::Retranslate)
        .ok_or(CommandError::Busy)?;
    tauri::async_runtime::spawn_blocking(move || {
        jobs.retranslate(id, &strings, &database, &cancel, &|job| {
            if let Err(error) = app.emit(JOB_EVENT, job) {
                tracing::error!(%error, "окно не узнало о ходе перевода");
            }
        });
    });
    Ok(())
}

/// Отменяет последнее действие. `None`, если отменять нечего.
#[tauri::command]
pub async fn undo_edit(
    id: GameId,
    state: State<'_, AppState>,
) -> Result<Option<Step>, CommandError> {
    with_editor(&state, id, move |editor| {
        let step = editor.database.undo(id)?;
        editor.recheck()?;
        Ok(step)
    })
    .await
}

/// Переводы похожих строк: только подсказка.
#[tauri::command]
pub async fn get_similar(
    source: String,
    current: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<Similar>, CommandError> {
    with_database(&state, move |database| {
        database.similar(&source, current.as_deref(), SIMILAR)
    })
    .await
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterView {
    name: String,
    /// `None`: имя остаётся английским.
    translation: Option<String>,
    gender: Option<Gender>,
    #[serde(default)]
    by_user: bool,
}

impl From<Character> for CharacterView {
    fn from(character: Character) -> Self {
        Self {
            name: character.name,
            translation: character.translation,
            gender: character.gender,
            by_user: character.by_user,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Glossary {
    terms: Vec<TermRow>,
    characters: Vec<CharacterView>,
}

#[tauri::command]
pub async fn get_glossary(
    id: GameId,
    state: State<'_, AppState>,
) -> Result<Glossary, CommandError> {
    with_database(&state, move |database| {
        let characters = database.cast(id)?.characters;
        Ok(Glossary {
            terms: database.glossary(id)?,
            characters: characters.into_iter().map(CharacterView::from).collect(),
        })
    })
    .await
}

#[tauri::command]
pub async fn save_term(
    id: GameId,
    term: TermRow,
    state: State<'_, AppState>,
) -> Result<Affected, CommandError> {
    with_editor(&state, id, move |editor| editor.save_term(&term)).await
}

#[tauri::command]
pub async fn delete_term(
    id: GameId,
    term: String,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    with_editor(&state, id, move |editor| editor.delete_term(&term)).await
}

/// `before`: прежнее имя, если персонаж уже был в списке.
#[tauri::command]
pub async fn save_character(
    id: GameId,
    before: Option<String>,
    character: CharacterView,
    state: State<'_, AppState>,
) -> Result<Affected, CommandError> {
    let character = Character {
        name: character.name,
        translation: character.translation,
        gender: character.gender,
        by_user: true,
    };
    with_editor(&state, id, move |editor| {
        editor.save_character(before.as_deref(), &character)
    })
    .await
}

#[tauri::command]
pub async fn delete_character(
    id: GameId,
    name: String,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    with_editor(&state, id, move |editor| editor.delete_character(&name)).await
}

#[tauri::command]
pub async fn get_length_limits(state: State<'_, AppState>) -> Result<LengthLimits, CommandError> {
    with_database(&state, |database| database.length_limits()).await
}

#[tauri::command]
pub async fn save_length_limits(
    id: GameId,
    limits: LengthLimits,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    with_editor(&state, id, move |editor| editor.save_length_limits(&limits)).await
}

#[tauri::command]
pub async fn search_memory(
    search: String,
    reviewed_only: bool,
    offset: usize,
    state: State<'_, AppState>,
) -> Result<Page<MemoryRow>, CommandError> {
    with_database(&state, move |database| {
        database.search_memory(&search, reviewed_only, offset, PAGE)
    })
    .await
}

#[tauri::command]
pub async fn edit_memory(
    entry: String,
    text: String,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    let database = database(&state)?;
    Ok(in_background(move || ugt_editor::edit_memory(&database, &entry, &text)).await??)
}

#[tauri::command]
pub async fn delete_memory(entry: String, state: State<'_, AppState>) -> Result<(), CommandError> {
    with_database(&state, move |database| database.delete_memory(&entry)).await
}

/// Записывает память в файл, который выберет пользователь. `None`, если он
/// передумал.
#[tauri::command]
pub async fn export_memory(
    reviewed_only: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<usize>, CommandError> {
    let database = database(&state)?;
    let dialog = app
        .dialog()
        .file()
        .set_title("Куда сохранить память переводов")
        .set_file_name(MEMORY_FILE)
        .add_filter("Память переводов", &["json"]);
    in_background(move || {
        into_path(dialog.blocking_save_file())
            .map(|path| ugt_editor::export_memory(&database, &path, reviewed_only))
            .transpose()
    })
    .await?
    .map_err(CommandError::from)
}

#[tauri::command]
pub async fn import_memory(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<Imported>, CommandError> {
    let database = database(&state)?;
    let dialog = app
        .dialog()
        .file()
        .set_title("Выберите файл памяти переводов")
        .add_filter("Память переводов", &["json"]);
    in_background(move || {
        into_path(dialog.blocking_pick_file())
            .map(|path| ugt_editor::import_memory(&database, &path))
            .transpose()
    })
    .await?
    .map_err(CommandError::from)
}

/// Выполняет действие редактора, не останавливая окно.
async fn with_editor<T: Send + 'static>(
    state: &AppState,
    game: GameId,
    action: impl FnOnce(&Editor<'_>) -> Result<T, EditorError> + Send + 'static,
) -> Result<T, CommandError> {
    let database = database(state)?;
    let jobs = Arc::clone(&state.jobs);
    let result = in_background(move || {
        let adapter = jobs.adapter(database.game(game)?.engine);
        action(&Editor {
            database: &database,
            game,
            adapter: adapter.as_deref(),
        })
    });
    Ok(result.await??)
}
