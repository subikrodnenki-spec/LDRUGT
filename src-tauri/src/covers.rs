//! Обложки: окно просит их по адресу `http://cover.localhost/…`, а здесь
//! решается, откуда взять картинку.
//!
//! - `/game/<номер в UGT>/<вид>`: игра пользователя, без интернета;
//! - `/steam/<номер в Steam>/<вид>`: установленная игра, без интернета;
//! - `/catalog/<номер в Steam>/<вид>`: игра из каталога, недостающее
//!   скачивается со Steam;
//! - `/draft/<номер>/picture`: картинка к жалобе, которая ещё не отправлена;
//! - `/report/<номер жалобы>/<номер картинки>`: картинка к чужой жалобе, только
//!   для хозяина каталога.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::http::{Response, StatusCode, header};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use thiserror::Error;
use ugt_core::{GameId, GameRepository, LocalizationStore};
use ugt_steam::{Image, Installed, Kind, Pictures, Tags};

use crate::commands::{CommandError, in_background, into_path, with_database};
use crate::reports::inbox_picture;
use crate::state::AppState;

pub const SCHEME: &str = "cover";

#[derive(Debug, Error)]
pub enum CoverError {
    #[error("это не картинка JPG, PNG или WebP, или она больше 12 МБ")]
    NotAnImage,
    #[error("не получилось сохранить файл")]
    Io(#[from] std::io::Error),
}

/// Другая папка Steam: для проверок, чтобы не трогать настоящие игры.
const STEAM_VARIABLE: &str = "UGT_STEAM";

pub struct Covers {
    pub steam: Option<PathBuf>,
    /// Теги игр для рекомендаций.
    pub tags: Tags,
    pictures: Pictures,
    /// Обложки, которые выбрал пользователь.
    own: PathBuf,
}

impl Covers {
    pub fn new(folder: &Path) -> Self {
        let steam = std::env::var_os(STEAM_VARIABLE)
            .map(PathBuf::from)
            .or_else(ugt_steam::folder);
        Self {
            tags: Tags::new(folder.join("steam-tags.json")),
            pictures: Pictures::new(steam.clone(), folder.join("steam")),
            steam,
            own: folder.join("own"),
        }
    }

    fn own_path(&self, id: GameId) -> PathBuf {
        self.own.join(id.to_string())
    }

    pub fn has_own(&self, id: GameId) -> bool {
        self.own_path(id).is_file()
    }

    fn save_own(&self, id: GameId, chosen: &Path) -> Result<(), CoverError> {
        let image = Image::read(chosen).ok_or(CoverError::NotAnImage)?;
        fs::create_dir_all(&self.own)?;
        Ok(fs::write(self.own_path(id), image.bytes)?)
    }

    fn remove_own(&self, id: GameId) -> Result<(), CoverError> {
        match fs::remove_file(self.own_path(id)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    /// Обложку, выбранную пользователем, ничто не заменяет. Для остальных
    /// картинок она запасная.
    fn of_game(&self, id: GameId, install_path: &Path, kind: Kind) -> Option<Image> {
        let own = || Image::read(&self.own_path(id));
        let steam = || self.pictures.local(ugt_steam::app_id(install_path)?, kind);
        match kind {
            Kind::Portrait => own().or_else(steam),
            Kind::Wide => steam().or_else(own),
            Kind::Hero | Kind::Logo => steam(),
        }
    }
}

/// Ответ на просьбу окна о картинке.
pub fn answer(state: Option<&AppState>, path: &str) -> Response<Vec<u8>> {
    let mut response = match state.and_then(|state| find(state, path)) {
        Some(image) => {
            let mut response = Response::new(image.bytes);
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static(image.mime),
            );
            response
        }
        None => {
            let mut response = Response::new(Vec::new());
            *response.status_mut() = StatusCode::NOT_FOUND;
            response
        }
    };
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-cache"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    response
}

fn find(state: &AppState, path: &str) -> Option<Image> {
    let mut parts = path.trim_start_matches('/').split('/');
    let (group, id, kind) = (parts.next()?, parts.next()?, parts.next()?);
    match group {
        "draft" => return Image::new(state.drafts.get(id.parse().ok()?)?.to_vec()),
        "report" => return Image::new(inbox_picture(state, id, kind.parse().ok()?)?),
        _ => {}
    }
    let kind = Kind::parse(kind)?;
    let covers = &state.covers;
    match group {
        "game" => {
            let id = GameId::parse(id)?;
            let game = state.database.as_ref().ok()?.game(id).ok()?;
            covers.of_game(id, &game.install_path, kind)
        }
        "steam" => covers.pictures.local(id.parse().ok()?, kind),
        "catalog" => covers.pictures.local_or_online(id.parse().ok()?, kind),
        _ => None,
    }
}

/// Игра из Steam на этом компьютере.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamGame {
    #[serde(flatten)]
    game: Installed,
    /// Номер в UGT, если перевод уже стоит.
    translated: Option<GameId>,
}

#[tauri::command]
pub async fn get_steam_games(state: State<'_, AppState>) -> Result<Vec<SteamGame>, CommandError> {
    let Some(steam) = state.covers.steam.clone() else {
        return Ok(Vec::new());
    };
    let known = with_database(&state, |database| database.list_games()).await?;
    in_background(move || {
        let translated: Vec<_> = known
            .iter()
            .filter(|game| game.translated_at.is_some())
            .filter_map(|game| Some((ugt_steam::app_id(&game.install_path)?, game.id)))
            .collect();
        ugt_steam::installed(&steam)
            .into_iter()
            .map(|game| SteamGame {
                translated: translated
                    .iter()
                    .find(|(app_id, _)| *app_id == game.app_id)
                    .map(|(_, id)| *id),
                game,
            })
            .collect()
    })
    .await
}

/// Ставит обложкой картинку с компьютера. `false`: пользователь передумал.
#[tauri::command]
pub async fn choose_cover(
    id: GameId,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<bool, CommandError> {
    let dialog = app
        .dialog()
        .file()
        .set_title("Выберите обложку, лучше высокую: 600 на 900")
        .add_filter("Картинки", &["jpg", "jpeg", "png", "webp"]);
    let Some(chosen) = in_background(move || into_path(dialog.blocking_pick_file())).await? else {
        return Ok(false);
    };
    // Игра должна быть в базе: иначе файл останется навсегда.
    with_database(&state, move |database| database.game(id)).await?;
    state.covers.save_own(id, &chosen)?;
    Ok(true)
}

/// Возвращает обычную обложку.
#[tauri::command]
pub fn reset_cover(id: GameId, state: State<'_, AppState>) -> Result<(), CommandError> {
    Ok(state.covers.remove_own(id)?)
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 1];

    #[test]
    fn own_cover_is_used_until_it_is_removed() {
        let dir = tempfile::tempdir().expect("временная папка");
        let covers = Covers::new(&dir.path().join("covers"));
        let id = GameId::random();
        let cover = |kind| covers.of_game(id, dir.path(), kind).map(|image| image.mime);
        assert_eq!(cover(Kind::Portrait), None);

        let (picture, text) = (dir.path().join("a.png"), dir.path().join("b.png"));
        fs::write(&picture, PNG).expect("файл записан");
        fs::write(&text, "<svg onload=…>").expect("файл записан");
        assert!(matches!(
            covers.save_own(id, &text),
            Err(CoverError::NotAnImage)
        ));
        assert!(!covers.has_own(id));

        covers.save_own(id, &picture).expect("обложка сохранена");
        assert_eq!(cover(Kind::Portrait), Some("image/png"));
        assert_eq!(cover(Kind::Wide), Some("image/png"));
        assert_eq!(cover(Kind::Hero), None);
        covers.remove_own(id).expect("обложка убрана");
        covers.remove_own(id).expect("второй раз тоже не ошибка");
        assert_eq!(cover(Kind::Portrait), None);
    }

    #[test]
    fn strange_addresses_get_nothing() {
        let dir = tempfile::tempdir().expect("временная папка");
        let state = AppState::start(dir.path(), |_| Ok::<_, Infallible>(()));
        for path in [
            "",
            "/",
            "/game",
            "/game/../../ugt.db/portrait",
            "/game/5b0f3c1e-0000-4000-8000-000000000000/portrait",
            "/steam/..%2f..%2f/portrait",
            "/steam/1/secret",
            "/other/1/portrait",
            "/draft/0/picture",
            "/draft/-1/picture",
            "/report/../0",
            "/report/5b0f3c1e-0000-4000-8000-000000000000/x",
        ] {
            assert_eq!(
                answer(Some(&state), path).status(),
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
        assert_eq!(
            answer(None, "/steam/1/logo").status(),
            StatusCode::NOT_FOUND
        );
    }
}
