//! Во что пользователь играет чаще всего и на что это похоже: время в игре
//! Steam хранит на компьютере, а теги игр отдаёт его открытый сервер.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

const SERVER: &str = "https://api.steampowered.com";
const TIMEOUT: Duration = Duration::from_secs(15);
/// О стольких играх можно спросить за один раз.
const PORTION: usize = 50;
/// Любимых игр, по которым составляются вкусы.
const FAVOURITES: usize = 25;
/// Меньше этого пользователь игру только попробовал, минут.
const TRIED: u64 = 30;
/// Есть почти у всех игр и о вкусах почти ничего не говорят: «Для одного
/// игрока», «Инди», «Для нескольких игроков», «Бесплатная игра».
const COMMON: [u32; 4] = [4182, 492, 3859, 113];

/// Теги игры и то, насколько каждый ей подходит: от 0 до 1.
type GameTags = BTreeMap<u32, f64>;

/// Время в каждой игре в минутах, больше всего сверху. Берётся пользователь
/// Steam, который сейчас вошёл, а без него последний входивший.
#[must_use]
pub fn play_time(steam: &Path) -> Vec<(u32, u64)> {
    let users = steam.join("userdata");
    let config = |user: &Path| user.join("config").join("localconfig.vdf");
    let active = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam\ActiveProcess")
        .and_then(|key| key.get_value::<u32, _>("ActiveUser"))
        .ok()
        .map(|user| config(&users.join(user.to_string())))
        .filter(|path| path.is_file());
    let last = || {
        fs::read_dir(&users)
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(config(&entry.ok()?.path())))
            .filter_map(|path| Some((fs::metadata(&path).ok()?.modified().ok()?, path)))
            .max()
            .map(|(_, path)| path)
    };
    active
        .or_else(last)
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|text| read_play_time(&text))
        .unwrap_or_default()
}

fn read_play_time(text: &str) -> Vec<(u32, u64)> {
    let mut folders: Vec<&str> = Vec::new();
    let mut name = "";
    let mut found = Vec::new();
    for line in text.lines().map(str::trim) {
        match line {
            "{" => folders.push(name),
            "}" => {
                folders.pop();
            }
            _ => {
                let mut parts = line.split('"');
                name = parts.nth(1).unwrap_or_default();
                if let ("Playtime", [.., apps, game]) = (name, folders.as_slice())
                    && apps.eq_ignore_ascii_case("apps")
                    && let (Ok(id), Some(Ok(minutes))) =
                        (game.parse(), parts.nth(1).map(str::parse))
                {
                    found.push((id, minutes));
                }
            }
        }
    }
    found.sort_by_key(|(id, minutes)| (std::cmp::Reverse(*minutes), *id));
    found
}

/// Теги игр. Однажды узнанные хранятся в файле.
#[derive(Debug, Clone)]
pub struct Tags {
    file: PathBuf,
    server: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Known {
    games: BTreeMap<u32, GameTags>,
    names: BTreeMap<u32, String>,
}

/// Что нравится пользователю и теги нужных игр.
#[derive(Debug, Default)]
pub struct Tastes {
    likes: GameTags,
    known: Known,
}

impl Tags {
    #[must_use]
    pub fn new(file: PathBuf) -> Self {
        Self {
            file,
            server: SERVER.to_owned(),
        }
    }

    /// Узнаёт теги любимых игр и игр, среди которых нужно выбрать. Если Steam
    /// не ответил, остаётся то, что известно.
    #[must_use]
    pub fn tastes(&self, play_time: &[(u32, u64)], candidates: &[u32]) -> Tastes {
        let mut known: Known = fs::read(&self.file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let favourites: Vec<_> = play_time
            .iter()
            .filter(|(_, minutes)| *minutes >= TRIED)
            .take(FAVOURITES)
            .collect();
        let mut unknown: Vec<_> = favourites
            .iter()
            .map(|(id, _)| *id)
            .chain(candidates.iter().copied())
            .filter(|id| !known.games.contains_key(id))
            .collect();
        unknown.sort_unstable();
        unknown.dedup();
        if !favourites.is_empty() && (!unknown.is_empty() || known.names.is_empty()) {
            match self.ask(&unknown, &mut known) {
                Ok(()) => self.save(&known),
                Err(error) => {
                    tracing::warn!(error = %error.without_url(), "теги игр не узнались");
                }
            }
        }

        let mut likes = GameTags::new();
        for (id, minutes) in favourites {
            // Сто часов в одной игре не должны заслонить все остальные.
            let minutes = f64::from(u32::try_from(*minutes).unwrap_or(u32::MAX));
            let love = (minutes / 60.0).sqrt();
            for (tag, weight) in known.games.get(id).into_iter().flatten() {
                *likes.entry(*tag).or_default() += love * weight * significance(*tag);
            }
        }
        Tastes { likes, known }
    }

    fn ask(&self, games: &[u32], known: &mut Known) -> Result<(), reqwest::Error> {
        let client = Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(self.server.starts_with("https://"))
            .build()?;
        let get = |path: &str, query: &[(&str, String)]| -> Result<Value, reqwest::Error> {
            client
                .get(format!("{}/{path}/v1/", self.server))
                .query(query)
                .send()?
                .error_for_status()?
                .json()
        };
        if known.names.is_empty() {
            let answer = get(
                "IStoreService/GetTagList",
                &[("language", "russian".to_owned())],
            )?;
            for tag in answer["response"]["tags"].as_array().into_iter().flatten() {
                if let (Some(id), Some(name)) = (number(&tag["tagid"]), tag["name"].as_str()) {
                    known.names.insert(id, name.to_owned());
                }
            }
        }
        for portion in games.chunks(PORTION) {
            let ids: Vec<_> = portion.iter().map(|id| json!({"appid": id})).collect();
            let question = json!({
                "ids": ids,
                "context": {"language": "russian", "country_code": "US"},
                "data_request": {"include_tag_count": 20},
            });
            let answer = get(
                "IStoreBrowseService/GetItems",
                &[("input_json", question.to_string())],
            )?;
            for game in answer["response"]["store_items"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let Some(id) = number(&game["appid"]) else {
                    continue;
                };
                let tags: Vec<_> = game["tags"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|tag| {
                        Some((number(&tag["tagid"])?, f64::from(number(&tag["weight"])?)))
                    })
                    .collect();
                let most = tags.iter().map(|(_, weight)| *weight).fold(1.0, f64::max);
                let tags = tags
                    .into_iter()
                    .map(|(tag, weight)| (tag, weight / most))
                    .collect();
                known.games.insert(id, tags);
            }
        }
        Ok(())
    }

    fn save(&self, known: &Known) {
        let saved = serde_json::to_vec(known)
            .map_err(std::io::Error::other)
            .and_then(|bytes| {
                if let Some(folder) = self.file.parent() {
                    fs::create_dir_all(folder)?;
                }
                let part = self.file.with_extension("part");
                fs::write(&part, bytes)?;
                fs::rename(part, &self.file)
            });
        if let Err(error) = saved {
            tracing::warn!(%error, "теги игр не сохранились");
        }
    }
}

fn number(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|value| value.try_into().ok())
}

fn significance(tag: u32) -> f64 {
    if COMMON.contains(&tag) { 0.2 } else { 1.0 }
}

impl Tastes {
    /// Любимые теги пользователя, самые важные сверху.
    #[must_use]
    pub fn favourite(&self, count: usize) -> Vec<String> {
        self.names(&self.likes, count)
    }

    /// Насколько игра похожа на любимые: от 0 до 1. `None`, если ничего
    /// общего нет или о ней ничего не известно.
    #[must_use]
    pub fn similarity(&self, game: u32) -> Option<f64> {
        let tags = self.known.games.get(&game)?;
        let length = |tags: &mut dyn Iterator<Item = f64>| tags.map(|x| x * x).sum::<f64>().sqrt();
        let own = length(&mut tags.iter().map(|(tag, weight)| weight * significance(*tag)));
        let common: f64 = self.common(tags).values().sum();
        let similarity = common / (own * length(&mut self.likes.values().copied()));
        (similarity > 0.0).then_some(similarity)
    }

    /// Теги, из-за которых игра похожа на любимые.
    #[must_use]
    pub fn reasons(&self, game: u32, count: usize) -> Vec<String> {
        self.known
            .games
            .get(&game)
            .map(|tags| self.names(&self.common(tags), count))
            .unwrap_or_default()
    }

    fn common(&self, tags: &GameTags) -> GameTags {
        tags.iter()
            .filter_map(|(tag, weight)| {
                Some((*tag, self.likes.get(tag)? * weight * significance(*tag)))
            })
            .collect()
    }

    fn names(&self, tags: &GameTags, count: usize) -> Vec<String> {
        let mut tags: Vec<_> = tags
            .iter()
            .filter(|(tag, _)| !COMMON.contains(tag))
            .collect();
        tags.sort_by(|left, right| right.1.total_cmp(left.1));
        let names: HashMap<_, _> = self.known.names.iter().collect();
        tags.into_iter()
            .filter_map(|(tag, _)| names.get(tag))
            .take(count)
            .map(|name| (*name).clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use tiny_http::{Response, Server};

    use super::*;

    #[test]
    fn play_time_is_read_only_from_the_list_of_games() {
        let text = r#""UserLocalConfigStore"
{
    "Software"
    {
        "apps"
        {
            "10"
            {
                "LastPlayed"  "5"
                "Playtime"    "90"
                "Playtime2wks"  "7"
            }
            "20"
            {
                "Playtime"  "300"
            }
            "x"
            {
                "Playtime"  "1"
            }
        }
        "other"
        {
            "30"
            {
                "Playtime"  "999"
            }
        }
    }
}"#;
        assert_eq!(read_play_time(text), [(20, 300), (10, 90)]);
        assert_eq!(read_play_time("}}\n\"Playtime\""), []);
        assert_eq!(play_time(Path::new("Z:\\нет такой папки")), []);
    }

    #[test]
    fn similar_games_are_better_and_tags_are_asked_once() {
        let dir = tempfile::tempdir().expect("временная папка");
        let server = Server::http("127.0.0.1:0").expect("сервер запущен");
        let tags = Tags {
            server: format!("http://{}", server.server_addr()),
            ..Tags::new(dir.path().join("tags.json"))
        };
        let steam = thread::spawn(move || {
            for answer in [
                r#"{"response":{"tags":[{"tagid":1,"name":"Хоррор"},{"tagid":2,"name":"Гонки"},{"tagid":3,"name":"Детектив"},{"tagid":4182,"name":"Для одного игрока"}]}}"#,
                r#"{"response":{"store_items":[
                    {"appid":10,"tags":[{"tagid":1,"weight":500},{"tagid":3,"weight":100},{"tagid":4182,"weight":500}]},
                    {"appid":20,"tags":[{"tagid":1,"weight":300},{"tagid":3,"weight":200}]},
                    {"appid":30,"tags":[{"tagid":2,"weight":300},{"tagid":4182,"weight":300}]},
                    {"appid":40,"tags":[{"tagid":2,"weight":300}]},
                    {"appid":50}]}}"#,
            ] {
                let request = server.recv().expect("запрос пришёл");
                request
                    .respond(Response::from_string(answer))
                    .expect("ответ отправлен");
            }
        });
        // В игре 40 пользователь провёл всего пять минут.
        let played = [(10, 6000), (40, 5)];
        let candidates = [20, 30, 40, 50];
        let first = tags.tastes(&played, &candidates);
        steam.join().expect("сервер отработал");

        assert_eq!(first.favourite(5), ["Хоррор", "Детектив"]);
        assert_eq!(first.reasons(20, 1), ["Хоррор"]);
        let similarity = |game| first.similarity(game).unwrap_or_default();
        assert!(similarity(20) > 0.8 && similarity(20) <= 1.0);
        assert!(
            similarity(30) < 0.1,
            "«Для одного игрока» почти не считается"
        );
        for unlike in [40, 50, 60] {
            assert_eq!(first.similarity(unlike), None);
        }
        // Сервера больше нет, но всё уже известно.
        let second = tags.tastes(&played, &[20]);
        assert_eq!(second.similarity(20), first.similarity(20));
        assert_eq!(tags.tastes(&[], &[20]).similarity(20), None);
    }
}
