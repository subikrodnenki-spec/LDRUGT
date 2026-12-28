//! Команды обмена переводами: файл и каталог. Здесь только передача данных:
//! логика живёт в `ugt-sharing` и `ugt-catalog`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use ugt_catalog::Entry;
use ugt_core::{
    Game, GameId, GameRepository, LocalizationStore, StorageError, Support, same_title,
};
use ugt_database::{Database, Publication};
use ugt_sharing::{Details, Received, Shared, line_of};
use uuid::Uuid;

use crate::commands::{
    CommandError, database, in_background, into_path, scan, start_job, with_database,
};
use crate::places::{self, Place};
use crate::state::AppState;

/// Переводов на одной странице каталога.
const PAGE: usize = 20;
const EXTENSION: &str = "ugt";

/// Тайный ключ автора: только с ним можно обновить или убрать свой перевод.
const AUTHOR_KEY: &str = "catalog_author_key";
/// Как пользователь подписывает свои переводы.
const AUTHOR_NAME: &str = "catalog_author_name";

/// Всё, что относится к обмену переводом одной игры.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sharing {
    /// В игре есть переведённые строки, ими можно поделиться.
    can_share: bool,
    shared: Option<Shared>,
    publication: Option<Publication>,
    /// Прежняя подпись пользователя.
    author: Option<String>,
}

impl Sharing {
    pub fn read(database: &Database, id: GameId) -> Result<Self, StorageError> {
        Ok(Self {
            can_share: database.has_translations(id)?,
            shared: ugt_sharing::shared(database, id)?,
            publication: database.publication(id)?,
            author: database.text(AUTHOR_NAME)?,
        })
    }
}

/// Сохраняет перевод игры в файл, который выберет пользователь. Возвращает число
/// строк или `None`, если он передумал.
#[tauri::command]
pub async fn export_translation(
    id: GameId,
    details: Details,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<usize>, CommandError> {
    let database = database(&state)?;
    let dialog = app
        .dialog()
        .file()
        .set_title("Куда сохранить перевод")
        .set_file_name(file_name(&details.title))
        .add_filter("Перевод LDRUGT", &[EXTENSION]);
    in_background(move || {
        // Если делиться нечем, об этом лучше узнать до выбора папки.
        let package = pack(&database, id, &details)?;
        into_path(dialog.blocking_save_file())
            .map(|path| Ok(ugt_sharing::save(&package, &path)?))
            .transpose()
    })
    .await?
}

/// Загружает перевод из файла, который выберет пользователь, и сразу ставит.
#[tauri::command]
pub async fn import_translation(
    id: GameId,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<Accepted>, CommandError> {
    let dialog = app
        .dialog()
        .file()
        .set_title("Выберите файл с переводом")
        .add_filter("Перевод LDRUGT", &[EXTENSION]);
    let Some(path) = in_background(move || into_path(dialog.blocking_pick_file())).await? else {
        return Ok(None);
    };
    let fetch = move || Ok(ugt_sharing::load(&path)?);
    receive(&app, &state, id, None, fetch).await.map(Some)
}

/// Убирает загруженный чужой перевод. Файлы игры не меняются.
#[tauri::command]
pub async fn forget_translation(
    id: GameId,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    if state.jobs.is_running() {
        return Err(CommandError::Busy);
    }
    with_database(&state, move |database| database.forget_shared_package(id)).await
}

/// Перевод в каталоге и что с ним уже сделано на этом компьютере.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogRow {
    #[serde(flatten)]
    entry: Entry,
    /// Такая же игра, добавленная в UGT.
    game: Option<FoundGame>,
    /// Где лежит эта игра, если в UGT её ещё не добавляли.
    place: Option<Place>,
}

/// Чужой перевод принят.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Accepted {
    #[serde(flatten)]
    received: Received,
    /// Перевод уже ставится. `false`: в игру нужно добавить мод, а на это
    /// сначала должен согласиться пользователь.
    installing: bool,
}

#[derive(Debug, Serialize)]
pub struct FoundGame {
    id: GameId,
    title: String,
    taken: Taken,
    /// Перевод уже стоит в игре: можно оценить.
    installed: bool,
}

/// Загружен ли этот перевод для игры.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Taken {
    No,
    Yes,
    /// С тех пор автор выложил новую версию.
    Outdated,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPage {
    total: usize,
    page_size: usize,
    rows: Vec<CatalogRow>,
    /// Сколько жалоб ждут ответа; `None` для всех, кроме хозяина каталога.
    reports: Option<usize>,
}

#[tauri::command]
pub async fn search_catalog(
    search: String,
    offset: usize,
    state: State<'_, AppState>,
) -> Result<CatalogPage, CommandError> {
    let database = database(&state)?;
    let catalog = state.catalog.clone();
    let steam = state.covers.steam.clone();
    in_background(move || {
        let found = catalog.search(&author_key(&database)?, &search, offset, PAGE)?;
        let games = Games::read(&database, steam.as_deref())?;
        Ok(CatalogPage {
            total: found.total,
            reports: found.reports,
            page_size: PAGE,
            rows: found
                .rows
                .into_iter()
                .map(|entry| games.row(entry))
                .collect(),
        })
    })
    .await?
}

/// Сведения о переводе в каталоге, в том числе его оценка.
#[tauri::command]
pub async fn get_catalog_entry(
    entry: String,
    state: State<'_, AppState>,
) -> Result<Entry, CommandError> {
    let database = database(&state)?;
    let catalog = state.catalog.clone();
    in_background(move || Ok(catalog.entry(&author_key(&database)?, &entry)?)).await?
}

/// Оценивает чужой перевод: от 1 до 5.
#[tauri::command]
pub async fn rate_translation(
    entry: String,
    stars: u8,
    state: State<'_, AppState>,
) -> Result<Entry, CommandError> {
    let database = database(&state)?;
    let catalog = state.catalog.clone();
    in_background(move || Ok(catalog.rate(&author_key(&database)?, &entry, stars)?)).await?
}

/// Игры пользователя. По ним видно, какие переводы ему подойдут.
pub struct Games {
    all: Vec<Game>,
    /// Номера игр в Steam.
    steam: HashMap<u32, usize>,
    /// Взятые переводы по номеру в каталоге.
    taken: HashMap<String, TakenPackage>,
    /// Всё, что установлено на компьютере.
    places: Vec<Place>,
}

struct TakenPackage {
    game: usize,
    sha256: String,
    installed: bool,
}

impl Games {
    pub fn read(database: &Database, steam: Option<&Path>) -> Result<Self, StorageError> {
        let places = places::all(steam);
        places::follow_moved(database, &places)?;
        let mut all = database.list_games()?;
        all.retain(|game| game.exe_path.is_file());
        let steam = all
            .iter()
            .enumerate()
            .filter_map(|(index, game)| Some((ugt_steam::app_id(&game.install_path)?, index)))
            .collect();
        let mut taken: HashMap<String, TakenPackage> = HashMap::new();
        for (index, game) in all.iter().enumerate() {
            let Some(shared) = database.shared_package(game.id)? else {
                continue;
            };
            let Some(entry) = shared.catalog_id else {
                continue;
            };
            let translated = game.translated_at.as_ref();
            let package = TakenPackage {
                game: index,
                sha256: shared.sha256,
                installed: translated.is_some_and(|date| shared.imported_at <= *date),
            };
            // У игры бывает две копии: важнее та, где перевод уже стоит.
            if package.installed || !taken.contains_key(&entry) {
                taken.insert(entry, package);
            }
        }
        Ok(Self {
            all,
            steam,
            taken,
            places,
        })
    }

    /// Взятый перевод показывается у своей игры, даже если она называется иначе.
    pub fn row(&self, entry: Entry) -> CatalogRow {
        let package = self.taken.get(&entry.id);
        let game = package
            .map(|package| &self.all[package.game])
            .or_else(|| self.find(&entry));
        let place = match game {
            Some(_) => None,
            None => places::find(&self.places, entry.steam_id, &entry.title).cloned(),
        };
        CatalogRow {
            place,
            game: game.map(|game| FoundGame {
                id: game.id,
                title: game.title.clone(),
                taken: match package {
                    Some(package) if package.sha256 == entry.sha256 => Taken::Yes,
                    Some(_) => Taken::Outdated,
                    None => Taken::No,
                },
                installed: package.is_some_and(|package| package.installed),
            }),
            entry,
        }
    }

    fn find(&self, entry: &Entry) -> Option<&Game> {
        let by_steam = entry.steam_id.and_then(|id| self.steam.get(&id));
        by_steam
            .map(|index| &self.all[*index])
            .or_else(|| {
                self.all.iter().enumerate().find_map(|(index, game)| {
                    // С другим номером в Steam это другая игра с тем же названием.
                    let is_other = entry.steam_id.is_some()
                        && self.steam.values().any(|known| *known == index);
                    let folder = game.install_path.file_name().unwrap_or_default();
                    let is_same = same_title(&game.title, &entry.title)
                        || same_title(&folder.to_string_lossy(), &entry.title);
                    (is_same && !is_other).then_some(game)
                })
            })
            .filter(|game| game.engine == entry.engine)
    }
}

/// Скачивает перевод из каталога, проверяет, что он для этой игры, и ставит.
#[tauri::command]
pub async fn take_translation(
    id: GameId,
    entry: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Accepted, CommandError> {
    let catalog = state.catalog.clone();
    let source = entry.clone();
    let fetch = move || Ok(catalog.download(&source)?);
    receive(&app, &state, id, Some(entry), fetch).await
}

/// Находит игру по папке, а если её ещё нет, добавляет. Игра, которая раньше
/// лежала в другом месте, остаётся той же самой вместе с переводом.
#[tauri::command]
pub async fn find_or_add_game(
    path: PathBuf,
    state: State<'_, AppState>,
) -> Result<Game, CommandError> {
    let report = scan(&state, path).await?;
    with_database(&state, move |database| {
        let games = database.list_games()?;
        let is_here = |game: &&Game| ugt_steam::same_path(&game.install_path, &report.install_path);
        if let Some(known) = games.iter().find(is_here) {
            return Ok(known.clone());
        }
        let Some(moved) = places::before_move(&games, database, &report) else {
            return database.add_game(&report);
        };
        places::relocate(database, &moved, &report.install_path, &report.exe_path)?;
        database.game(moved.id)
    })
    .await
}

/// Выкладывает перевод в каталог или обновляет выложенный раньше.
#[tauri::command]
pub async fn publish_translation(
    id: GameId,
    details: Details,
    state: State<'_, AppState>,
) -> Result<Publication, CommandError> {
    let database = database(&state)?;
    let catalog = state.catalog.clone();
    in_background(move || {
        let package = pack(&database, id, &details)?;
        let bytes = package.to_bytes()?;
        let before = database.publication(id)?;
        let key = author_key(&database)?;
        let manifest = &package.manifest;
        let catalog_id = catalog.publish(
            &key,
            before.as_ref().map(|before| before.catalog_id.as_str()),
            manifest,
            &bytes,
        )?;
        database.save_publication(
            id,
            &Publication {
                catalog_id,
                title: manifest.title.clone(),
                note: manifest.note.clone(),
                sha256: ugt_sharing::checksum(&bytes),
                published_at: String::new(),
            },
        )?;
        tracing::info!(title = manifest.title, "перевод выложен в каталог");
        database
            .publication(id)?
            .ok_or_else(|| StorageError::CorruptedRecord("нет записи о каталоге".to_owned()).into())
    })
    .await?
}

/// Убирает свой перевод из каталога.
#[tauri::command]
pub async fn unpublish_translation(
    entry: String,
    state: State<'_, AppState>,
) -> Result<(), CommandError> {
    let database = database(&state)?;
    let catalog = state.catalog.clone();
    in_background(move || {
        match catalog.remove(&author_key(&database)?, &entry) {
            // Его уже нет: этого пользователь и хотел.
            Ok(()) | Err(ugt_catalog::CatalogError::NotFound) => {}
            Err(error) => return Err(error.into()),
        }
        Ok(database.forget_publication(&entry)?)
    })
    .await?
}

/// Собирает перевод и запоминает подпись автора.
fn pack(
    database: &Database,
    id: GameId,
    details: &Details,
) -> Result<ugt_sharing::Package, CommandError> {
    let game = database.game(id)?;
    let package =
        ugt_sharing::export(database, id, details, ugt_steam::app_id(&game.install_path))?;
    let author = package.manifest.author.as_deref().unwrap_or_default();
    database.save_text(AUTHOR_NAME, author)?;
    Ok(package)
}

/// Получает файл перевода, загружает его для игры и начинает установку.
async fn receive(
    app: &AppHandle,
    state: &AppState,
    id: GameId,
    catalog_id: Option<String>,
    fetch: impl FnOnce() -> Result<Vec<u8>, CommandError> + Send + 'static,
) -> Result<Accepted, CommandError> {
    if state.jobs.is_running() {
        return Err(CommandError::Busy);
    }
    let database = database(state)?;
    let scanner = Arc::clone(&state.scanner);
    let jobs = Arc::clone(&state.jobs);
    let (received, needs_consent) = in_background(move || {
        let game = database.game(id)?;
        let strings = jobs.localizer(&database, &scanner).read_strings(id)?;
        let bytes = fetch()?;
        // Пока файл скачивался, пользователь мог начать перевод.
        if jobs.is_running() {
            return Err(CommandError::Busy);
        }
        let received = ugt_sharing::import(
            &database,
            id,
            &bytes,
            &strings,
            ugt_steam::app_id(&game.install_path),
            catalog_id.as_deref(),
        )?;
        let uses_mod = database.game_report(id)?.support == Support::Plugin;
        Ok::<_, CommandError>((received, uses_mod && game.translated_at.is_none()))
    })
    .await??;
    if !needs_consent {
        // Чужой перевод уже готов, поэтому ставится за секунды и без модели.
        start_job(app, state, id, true, true)?;
    }
    Ok(Accepted {
        received,
        installing: !needs_consent,
    })
}

/// Тайный ключ; при первом обращении к каталогу он придумывается.
pub fn author_key(database: &Database) -> Result<String, StorageError> {
    if let Some(key) = known_key(database)? {
        return Ok(key);
    }
    let key = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    database.save_text(AUTHOR_KEY, &key)?;
    Ok(key)
}

/// `None`: пользователь ещё ни разу не обращался к каталогу.
pub fn known_key(database: &Database) -> Result<Option<String>, StorageError> {
    database.text(AUTHOR_KEY)
}

/// Имя файла без знаков, которые Windows не разрешает.
fn file_name(title: &str) -> String {
    let title: String = line_of(title)
        .unwrap_or_default()
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let title = title.trim_end_matches(['.', ' ']);
    let title = if title.is_empty() {
        "Перевод"
    } else {
        title
    };
    format!("{title}.{EXTENSION}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn author_key_is_long_and_does_not_change() {
        let database = Database::open_in_memory().expect("база создаётся");
        assert_eq!(known_key(&database).expect("ключа ещё нет"), None);
        let key = author_key(&database).expect("ключ создаётся");
        assert_eq!(key.len(), 64);
        assert_eq!(author_key(&database).expect("ключ читается"), key);
        let other = Database::open_in_memory().expect("база создаётся");
        assert_ne!(author_key(&other).expect("ключ создаётся"), key);
    }

    #[test]
    fn file_name_suits_windows() {
        assert_eq!(file_name("Quest: \"One\"/Two?"), "Quest_ _One__Two_.ugt");
        assert_eq!(file_name("Игра..."), "Игра.ugt");
        assert_eq!(file_name(" "), "Перевод.ugt");
    }
}
