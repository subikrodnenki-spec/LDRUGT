//! Местный сервер перевода. Слушает только этот компьютер (127.0.0.1): из сети
//! и интернета к нему не подключиться.

use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tiny_http::{Header, Method, Request, Response};
use ugt_core::GameId;

/// Записан в настройках мода в папке игры, поэтому всегда один и тот же.
const PORT: u16 = 47_823;

/// Порт сервера. Для разработки его меняет `UGT_PORT`, чтобы проверяемая копия
/// UGT не мешала обычной.
#[must_use]
pub fn port() -> u16 {
    std::env::var("UGT_PORT")
        .ok()
        .and_then(|port| port.parse().ok())
        .unwrap_or(PORT)
}

/// Отвечает на вопросы мода.
pub trait Answer: Send + Sync + 'static {
    /// `None`: перевести сейчас нельзя, в игре останется оригинал.
    fn answer(&self, game: GameId, text: &str) -> Option<String>;

    /// Вызывается после каждой минуты без вопросов.
    fn idle(&self);
}

pub struct Server {
    http: Arc<tiny_http::Server>,
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(port: u16, answer: Arc<dyn Answer>) -> io::Result<Self> {
        let http = tiny_http::Server::http((Ipv4Addr::LOCALHOST, port))
            .map_err(|error| io::Error::other(error.to_string()))?;
        let http = Arc::new(http);
        let stopping = Arc::new(AtomicBool::new(false));
        let (listener, stop) = (Arc::clone(&http), Arc::clone(&stopping));
        // Мод присылает вопросы по одному, так что хватает одного потока.
        let worker = thread::Builder::new()
            .name("ugt-server".to_owned())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match listener.recv_timeout(Duration::from_secs(60)) {
                        Ok(Some(request)) => respond(request, &*answer),
                        Ok(None) => answer.idle(),
                        Err(error) => tracing::warn!(%error, "вопрос мода не прочитан"),
                    }
                }
            })?;
        Ok(Self {
            http,
            stopping,
            worker: Some(worker),
        })
    }

    /// Порт, на котором сервер работает на самом деле.
    #[must_use]
    pub fn port(&self) -> Option<u16> {
        self.http
            .server_addr()
            .to_ip()
            .map(|address| address.port())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Relaxed);
        self.http.unblock();
        if let Some(worker) = self.worker.take() {
            // Если поток упал, причина уже в журнале.
            let _ = worker.join();
        }
    }
}

fn respond(request: Request, answer: &dyn Answer) {
    let (status, text) = if *request.method() == Method::Get {
        match parse(request.url()) {
            Some((game, text)) => match answer.answer(game, &text) {
                Some(translation) => (200, translation),
                None => (503, String::new()),
            },
            None => (404, String::new()),
        }
    } else {
        (405, String::new())
    };
    let mut response = Response::from_string(text).with_status_code(status);
    if let Ok(header) = Header::from_bytes("Content-Type", "text/plain; charset=utf-8") {
        response.add_header(header);
    }
    if let Err(error) = request.respond(response) {
        // Обычное дело: игру закрыли, не дождавшись ответа.
        tracing::debug!(%error, "мод не дождался ответа");
    }
}

/// Разбирает `/translate/<номер игры>?from=en&to=ru&text=…`. Номер случайный,
/// поэтому сайт, открытый в браузере, не сможет подсунуть серверу свой текст.
fn parse(url: &str) -> Option<(GameId, String)> {
    let (path, query) = url.split_once('?')?;
    let game = GameId::parse(path.strip_prefix("/translate/")?)?;
    let mut text = None;
    for (name, value) in form_urlencoded::parse(query.as_bytes()) {
        match &*name {
            "text" => text = Some(value.into_owned()),
            "from" if value != "en" => return None,
            "to" if value != "ru" => return None,
            _ => {}
        }
    }
    text.map(|text| (game, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn question_is_parsed_and_foreign_requests_are_not() {
        let game = GameId::random();
        let url = format!("/translate/{game}?from=en&to=ru&text=New%20Game%20%26%20%2B1");
        assert_eq!(parse(&url), Some((game, "New Game & +1".to_owned())));
        for url in [
            "/".to_owned(),
            "/translate/1?text=a".to_owned(),
            format!("/translate/{game}?from=en&to=ru"),
            format!("/translate/{game}?from=ja&to=ru&text=a"),
            format!("/other/{game}?text=a"),
        ] {
            assert_eq!(parse(&url), None, "{url}");
        }
    }
}
