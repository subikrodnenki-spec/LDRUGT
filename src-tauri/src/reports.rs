//! Команды жалоб. Картинки ждут отправки в памяти программы, а окно знает
//! только их номера и показывает их через `covers.rs`.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Deserialize;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use ugt_catalog::{
    Answer, Catalog, Facts, Inbox, LONGEST_ANSWER, LONGEST_MESSAGE, SHORTEST_MESSAGE,
};
use ugt_core::{GameId, GameRepository, LocalizationStore};
use ugt_database::Database;
use ugt_report::MOST_PICTURES;
use ugt_sharing::{Shared, line_of, text_of};
use uuid::Uuid;

use crate::commands::{CommandError, database, in_background, into_path};
use crate::sharing::{author_key, known_key};
use crate::state::AppState;

/// Столько картинок может ждать отправки, если открыто несколько жалоб.
const MOST_WAITING: usize = 12;

/// На что жалуются.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Subject {
    /// Игра пользователя.
    Game(GameId),
    /// Перевод в каталоге.
    Entry(String),
}

/// Картинки, которые пользователь приложил, но ещё не отправил.
#[derive(Default)]
pub struct Drafts {
    waiting: Mutex<BTreeMap<u32, Arc<Vec<u8>>>>,
    next: AtomicU32,
}

impl Drafts {
    fn add(&self, picture: Vec<u8>) -> u32 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.insert(id, Arc::new(picture));
        // Забытые картинки не должны копиться.
        while waiting.len() > MOST_WAITING {
            waiting.pop_first();
        }
        id
    }

    pub fn get(&self, id: u32) -> Option<Arc<Vec<u8>>> {
        let waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.get(&id).cloned()
    }

    fn drop(&self, ids: &[u32]) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.retain(|id, _| !ids.contains(id));
    }
}

/// Что уйдёт вместе с описанием. Окно показывает это до отправки.
#[tauri::command]
pub async fn get_report_facts(
    subject: Subject,
    state: State<'_, AppState>,
) -> Result<Facts, CommandError> {
    let database = database(&state)?;
    let catalog = state.catalog.clone();
    in_background(move || facts(&database, &catalog, &subject)).await?
}

/// Картинка из файла, который выберет пользователь. `None`: он передумал.
#[tauri::command]
pub async fn pick_report_picture(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<u32>, CommandError> {
    let dialog = app
        .dialog()
        .file()
        .set_title("Выберите снимок экрана")
        .add_filter("Картинки", &["png", "jpg", "jpeg", "webp"]);
    let picture = in_background(move || {
        into_path(dialog.blocking_pick_file())
            .map(|path| ugt_report::from_file(&path))
            .transpose()
    })
    .await??;
    Ok(picture.map(|picture| state.drafts.add(picture)))
}

/// Картинка из буфера обмена. Он читается, только когда пользователь попросил.
#[tauri::command]
pub async fn paste_report_picture(state: State<'_, AppState>) -> Result<u32, CommandError> {
    let picture = in_background(ugt_report::from_clipboard).await??;
    Ok(state.drafts.add(picture))
}

#[tauri::command]
pub fn drop_report_pictures(ids: Vec<u32>, state: State<'_, AppState>) {
    state.drafts.drop(&ids);
}

#[tauri::command]
pub async fn send_report(
    subject: Subject,
    message: String,
    pictures: Vec<u32>,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    let message = text_of(&message, LONGEST_MESSAGE)
        .filter(|message| message.chars().count() >= SHORTEST_MESSAGE)
        .ok_or(CommandError::ShortReport)?;
    let ready: Vec<_> = pictures
        .iter()
        .take(MOST_PICTURES)
        .map(|id| state.drafts.get(*id).ok_or(CommandError::LostPicture))
        .collect::<Result<_, _>>()?;
    let database = database(&state)?;
    let catalog = state.catalog.clone();
    in_background(move || {
        let facts = facts(&database, &catalog, &subject)?;
        let ready: Vec<&[u8]> = ready.iter().map(|picture| picture.as_slice()).collect();
        Ok::<_, CommandError>(catalog.report(&author_key(&database)?, &facts, &message, &ready)?)
    })
    .await??;
    state.drafts.drop(&pictures);
    Ok(())
}

/// Непрочитанные ответы на жалобы пользователя. Если он ни разу не открывал
/// каталог и не жаловался, сервер не спрашивается.
#[tauri::command]
pub async fn get_answers(state: State<'_, AppState>) -> Result<Vec<Answer>, CommandError> {
    let database = database(&state)?;
    let catalog = state.catalog.clone();
    in_background(move || {
        let Some(key) = known_key(&database)? else {
            return Ok(Vec::new());
        };
        let answers = catalog.answers(&key)?;
        Ok(answers.into_iter().filter_map(readable).collect())
    })
    .await?
}

/// Убирает из ответа невидимые знаки. `None`, если читать в нём нечего.
fn readable(answer: Answer) -> Option<Answer> {
    Some(Answer {
        title: line_of(&answer.title)?,
        message: text_of(&answer.message, LONGEST_MESSAGE)?,
        answer: text_of(&answer.answer, LONGEST_ANSWER)?,
        ..answer
    })
}

#[tauri::command]
pub async fn mark_answer_seen(
    id: String,
    answered_at: String,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    with_key(&state, move |catalog, key| {
        Ok(catalog.answer_seen(key, &id, &answered_at)?)
    })
    .await
}

#[tauri::command]
pub async fn answer_report(
    id: String,
    answer: String,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    let answer = text_of(&answer, LONGEST_ANSWER).ok_or(CommandError::EmptyAnswer)?;
    with_key(&state, move |catalog, key| {
        Ok(catalog.answer(key, &id, &answer)?)
    })
    .await
}

/// Жалобы игроков. Сервер отдаёт их только хозяину каталога.
#[tauri::command]
pub async fn get_inbox(offset: usize, state: State<'_, AppState>) -> Result<Inbox, CommandError> {
    with_key(&state, move |catalog, key| Ok(catalog.inbox(key, offset)?)).await
}

#[tauri::command]
pub async fn close_report(id: String, state: State<'_, AppState>) -> Result<(), CommandError> {
    with_key(&state, move |catalog, key| {
        Ok(catalog.close_report(key, &id)?)
    })
    .await
}

#[tauri::command]
pub async fn hide_translation(
    entry: String,
    hidden: bool,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    with_key(&state, move |catalog, key| {
        Ok(catalog.hide(key, &entry, hidden)?)
    })
    .await
}

/// Обращение к каталогу с тайным ключом. Что по нему можно, решает сервер.
pub async fn with_key<T: Send + 'static>(
    state: &AppState,
    action: impl FnOnce(&Catalog, &str) -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    let database = database(state)?;
    let catalog = state.catalog.clone();
    in_background(move || action(&catalog, &author_key(&database)?)).await?
}

/// Картинка к чужой жалобе. Она разбирается и собирается заново: окно не
/// получает байты, которые прислал незнакомый человек.
pub fn inbox_picture(state: &AppState, report: &str, number: u32) -> Option<Vec<u8>> {
    let report = Uuid::parse_str(report).ok()?.to_string();
    let key = author_key(state.database.as_ref().ok()?).ok()?;
    let picture = state.catalog.inbox_picture(&key, &report, number).ok()?;
    ugt_report::from_bytes(&picture).ok()
}

fn facts(database: &Database, catalog: &Catalog, subject: &Subject) -> Result<Facts, CommandError> {
    let ugt_version = env!("CARGO_PKG_VERSION").to_owned();
    match subject {
        Subject::Game(id) => {
            let game = database.game(*id)?;
            let report = database.game_report(*id)?;
            let shared = ugt_sharing::shared(database, *id)?;
            let (translation, catalog_id) = describe(game.translated_at.as_deref(), shared);
            let engine_version = [report.engine_name, report.engine_version]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            Ok(Facts {
                title: line_of(&game.title).unwrap_or_else(|| "Без названия".to_owned()),
                engine: game.engine,
                engine_version: line_of(&engine_version)
                    .map(|version| version.chars().take(60).collect()),
                steam_id: ugt_steam::app_id(&game.install_path),
                fingerprint: Some(report.fingerprint),
                translation,
                catalog_id,
                ugt_version,
            })
        }
        Subject::Entry(id) => {
            let entry = catalog.entry(&author_key(database)?, id)?;
            Ok(Facts {
                title: entry.title,
                engine: entry.engine,
                engine_version: None,
                steam_id: entry.steam_id,
                fingerprint: None,
                translation: format!("из каталога, файл {}", short(&entry.sha256)),
                catalog_id: Some(entry.id),
                ugt_version,
            })
        }
    }
}

/// Какой перевод стоит в игре и его номер в каталоге.
fn describe(translated_at: Option<&str>, shared: Option<Shared>) -> (String, Option<String>) {
    let Some(translated_at) = translated_at else {
        return ("не установлен".to_owned(), None);
    };
    // Загруженный, но ещё не поставленный перевод ни при чём.
    match shared.filter(|shared| shared.imported_at.as_str() <= translated_at) {
        Some(shared) => {
            let place = if shared.catalog_id.is_some() {
                "из каталога"
            } else {
                "из файла друга"
            };
            let text = format!("{place}, файл {}", short(&shared.sha256));
            (text, shared.catalog_id)
        }
        None => ("сделан на этом компьютере".to_owned(), None),
    }
}

/// Начала суммы хватает, чтобы узнать версию перевода.
fn short(sha256: &str) -> &str {
    sha256.get(..12).unwrap_or(sha256)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(catalog_id: Option<&str>) -> Shared {
        Shared {
            title: "Игра".to_owned(),
            author: Some("Лис".to_owned()),
            note: None,
            lines: 1,
            reviewed: 0,
            matched: None,
            total: None,
            same_version: true,
            catalog_id: catalog_id.map(str::to_owned),
            sha256: "0123456789abcdef".to_owned(),
            imported_at: "2026-12-23T12:00:00.000Z".to_owned(),
        }
    }

    #[test]
    fn installed_translation_is_named() {
        let later = Some("2026-12-23T13:00:00.000Z");
        let earlier = Some("2026-12-23T11:00:00.000Z");
        assert_eq!(describe(None, Some(shared(None))).0, "не установлен");
        assert_eq!(describe(later, None).0, "сделан на этом компьютере");
        assert_eq!(
            describe(later, Some(shared(Some("7")))),
            (
                "из каталога, файл 0123456789ab".to_owned(),
                Some("7".to_owned())
            )
        );
        assert_eq!(
            describe(later, Some(shared(None))).0,
            "из файла друга, файл 0123456789ab"
        );
        assert_eq!(
            describe(earlier, Some(shared(Some("7")))),
            ("сделан на этом компьютере".to_owned(), None)
        );
    }

    #[test]
    fn forgotten_pictures_do_not_pile_up() {
        let drafts = Drafts::default();
        let ids: Vec<_> = (0..20).map(|_| drafts.add(vec![1])).collect();
        assert!(drafts.get(ids[0]).is_none());
        assert!(drafts.get(ids[19]).is_some());
        drafts.drop(&ids[18..]);
        assert!(drafts.get(ids[19]).is_none());
        assert!(drafts.get(ids[17]).is_some());
    }
}
