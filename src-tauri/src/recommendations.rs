//! Рекомендации в каталоге: переводы игр, похожих на те, в которые
//! пользователь играет чаще всего.

use std::collections::HashSet;

use serde::Serialize;
use tauri::State;
use ugt_catalog::{Catalog, CatalogError, Entry};
use ugt_core::GameRepository;
use ugt_steam::Tastes;

use crate::commands::{CommandError, database, in_background};
use crate::sharing::{CatalogRow, Games, author_key};
use crate::state::AppState;

/// Сколько последних переводов каталога просматривается.
const LOOKED: usize = 200;
/// Больше за один раз сервер не отдаёт.
const PORTION: usize = 50;
const SHOWN: usize = 6;
/// Игры с меньшим сходством не показываются: это уже не «похожие».
const ENOUGH: f64 = 0.25;
/// Каждый третий перевод ещё никто не оценил: иначе новые не заметят.
const PROVEN_IN_A_ROW: usize = 2;

#[derive(Debug, Serialize)]
pub struct Recommendations {
    /// Любимые теги пользователя. Пусто, если Steam о нём ничего не знает.
    likes: Vec<String>,
    rows: Vec<Recommendation>,
}

#[derive(Debug, Serialize)]
pub struct Recommendation {
    #[serde(flatten)]
    row: CatalogRow,
    /// Чем игра похожа на любимые.
    tags: Vec<String>,
}

#[tauri::command]
pub async fn get_recommendations(
    state: State<'_, AppState>,
) -> Result<Recommendations, CommandError> {
    let database = database(&state)?;
    let catalog = state.catalog.clone();
    let (steam, tags) = (state.covers.steam.clone(), state.covers.tags.clone());
    in_background(move || {
        let played = steam.as_deref().map(ugt_steam::play_time);
        let Some(played) = played.filter(|played| !played.is_empty()) else {
            return Ok(Recommendations {
                likes: Vec::new(),
                rows: Vec::new(),
            });
        };
        let translated: HashSet<_> = database
            .list_games()?
            .iter()
            .filter(|game| game.translated_at.is_some())
            .filter_map(|game| ugt_steam::app_id(&game.install_path))
            .collect();
        let entries = latest(&catalog, &author_key(&database)?)?;
        let candidates: Vec<_> = entries.iter().filter_map(|entry| entry.steam_id).collect();
        let tastes = tags.tastes(&played, &candidates);
        let games = Games::read(&database, steam.as_deref())?;
        let rows = choose(entries, &translated, &tastes)
            .into_iter()
            .map(|(entry, tags)| {
                Ok(Recommendation {
                    row: games.row(entry),
                    tags,
                })
            })
            .collect::<Result<_, CommandError>>()?;
        Ok(Recommendations {
            likes: tastes.favourite(5),
            rows,
        })
    })
    .await?
}

fn latest(catalog: &Catalog, key: &str) -> Result<Vec<Entry>, CatalogError> {
    let mut entries = Vec::new();
    while entries.len() < LOOKED {
        let found = catalog.search(key, "", entries.len(), PORTION)?;
        let is_last = found.rows.is_empty() || entries.len() + found.rows.len() >= found.total;
        entries.extend(found.rows);
        if is_last {
            break;
        }
    }
    Ok(entries)
}

/// Похожие игры без своих переводов и без тех, что уже переведены. На каждую
/// игру по одному переводу.
fn choose(
    entries: Vec<Entry>,
    translated: &HashSet<u32>,
    tastes: &Tastes,
) -> Vec<(Entry, Vec<String>)> {
    // Игра, перевод которой выложил сам пользователь, у него тоже переведена.
    let mine: HashSet<_> = entries
        .iter()
        .filter(|entry| entry.mine)
        .filter_map(|entry| entry.steam_id)
        .collect();
    let mut similar: Vec<_> = entries
        .into_iter()
        .filter_map(|entry| {
            let game = entry.steam_id?;
            let is_done = translated.contains(&game) || mine.contains(&game);
            let similarity = tastes.similarity(game).filter(|value| *value >= ENOUGH)?;
            (!is_done).then_some((similarity, game, entry))
        })
        .collect();
    similar.sort_by(|left, right| {
        right
            .0
            .total_cmp(&left.0)
            .then(right.2.downloads.cmp(&left.2.downloads))
    });
    let mut seen = HashSet::new();
    similar.retain(|(_, game, _)| seen.insert(*game));

    let (mut new, proven): (Vec<_>, Vec<_>) = similar
        .into_iter()
        .map(|(_, game, entry)| (entry, tastes.reasons(game, 3)))
        .partition(|(entry, _)| entry.votes == 0);
    // Сначала те, которые ещё никто не скачивал: так их тоже смогут оценить.
    new.sort_by_key(|(entry, _)| entry.downloads > 0);
    let (mut new, mut proven) = (new.into_iter(), proven.into_iter());
    let mut chosen = Vec::new();
    while chosen.len() < SHOWN {
        let before = chosen.len();
        chosen.extend(proven.by_ref().take(PROVEN_IN_A_ROW));
        chosen.extend(new.next());
        if chosen.len() == before {
            break;
        }
    }
    chosen.truncate(SHOWN);
    chosen
}

#[cfg(test)]
mod tests {
    use ugt_core::Engine;
    use ugt_steam::Tags;

    use super::*;

    fn entry(id: &str, steam_id: u32, downloads: u64) -> Entry {
        Entry {
            id: id.to_owned(),
            title: id.to_owned(),
            author: None,
            note: None,
            based_on: None,
            engine: Engine::Unity,
            steam_id: Some(steam_id),
            lines: 1,
            reviewed: 0,
            size_bytes: 1,
            sha256: String::new(),
            downloads,
            updated_at: String::new(),
            mine: false,
            votes: downloads / 5,
            rating: None,
            my_stars: None,
        }
    }

    #[test]
    fn translated_games_are_not_recommended_and_new_ones_get_a_chance() {
        let dir = tempfile::tempdir().expect("временная папка");
        let file = dir.path().join("tags.json");
        let games: Vec<_> = (1..=9)
            .map(|id| format!("\"{id}\":{{\"7\":1.0}}"))
            .collect();
        let known = format!(
            "{{\"games\":{{{},\"50\":{{\"8\":1.0}}}},\"names\":{{\"7\":\"Хоррор\"}}}}",
            games.join(",")
        );
        std::fs::write(&file, known).expect("файл пишется");
        let tastes = Tags::new(file).tastes(&[(1, 600)], &[2, 3, 4, 5, 6, 7, 8, 50]);

        let mine = Entry {
            mine: true,
            ..entry("свой", 8, 1)
        };
        let entries = vec![
            entry("переведена", 2, 99),
            entry("не похожа", 50, 99),
            entry("новый", 3, 0),
            entry("второй для той же игры", 4, 5),
            entry("лучший", 4, 50),
            entry("хороший", 5, 40),
            entry("средний", 6, 30),
            entry("ещё новый", 7, 0),
            mine,
            entry("к своей", 8, 70),
        ];
        let chosen = choose(entries, &HashSet::from([2]), &tastes);
        let ids: Vec<_> = chosen.iter().map(|(entry, _)| entry.id.as_str()).collect();
        assert_eq!(ids, ["лучший", "хороший", "новый", "средний", "ещё новый"]);
        assert_eq!(chosen[0].1, ["Хоррор"]);
    }
}
