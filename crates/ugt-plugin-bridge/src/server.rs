//! Местный сервер перевода. Слушает только этот компьютер (127.0.0.1): из сети
//! и интернета к нему не подключиться.

use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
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
    /// Ответов столько же, сколько строк, в том же порядке. `None`: перевести
    /// сейчас нельзя, в игре останется оригинал.
    fn answer(&self, game: GameId, texts: &[&str]) -> Vec<Option<String>>;

    /// Вызывается после каждой минуты без вопросов.
    fn idle(&self);

    /// Программу открыли второй раз: нужно показать уже открытое окно.
    /// `false`, если показывать нечего.
    fn show(&self) -> bool {
        false
    }
}

/// Просит уже открытый LDRUGT показать своё окно. `false`: он не открыт, или
/// это старая версия, которая так не умеет.
#[must_use]
pub fn show_running(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    // Порт свободен, значит, спрашивать некого.
    if TcpListener::bind(address).is_ok() {
        return false;
    }
    let ask = || -> io::Result<String> {
        let mut stream = TcpStream::connect_timeout(&address, SHOW_LIMIT)?;
        stream.set_read_timeout(Some(SHOW_LIMIT))?;
        let request = format!(
            "POST {SHOW} HTTP/1.1\r\nHost: {address}\r\n{OWN_HEADER}: 1\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(request.as_bytes())?;
        let mut answer = String::new();
        stream.take(1024).read_to_string(&mut answer)?;
        Ok(answer)
    };
    match ask() {
        Ok(answer) => answer.starts_with("HTTP/1.1 200") && answer.ends_with(SHOWN),
        Err(error) => {
            tracing::debug!(%error, "другой LDRUGT не ответил");
            false
        }
    }
}

const SHOW: &str = "/show";
const SHOWN: &str = "LDRUGT";
/// Страница в браузере такой заголовок чужому адресу отправить не может.
const OWN_HEADER: &str = "X-LDRUGT";
const SHOW_LIMIT: Duration = Duration::from_secs(2);

pub struct Server {
    http: Arc<tiny_http::Server>,
    stopping: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
}

/// Столько вопросов мод (`mod/server/UgtServer.cs`) задаёт одновременно: пока
/// переводится одна пачка надписей, реплика на экране не ждёт её конца.
const WORKERS: usize = 4;
/// Стоит между строками, присланными вместе. В тексте игр не встречается.
const SEPARATOR: char = '\u{1e}';
/// Мод присылает до 10 строк, в каждой не больше 2500 букв.
const LONGEST_QUESTION: u64 = 256 * 1024;

impl Server {
    pub fn start(port: u16, answer: Arc<dyn Answer>) -> io::Result<Self> {
        let http = tiny_http::Server::http((Ipv4Addr::LOCALHOST, port))
            .map_err(|error| io::Error::other(error.to_string()))?;
        let http = Arc::new(http);
        let stopping = Arc::new(AtomicBool::new(false));
        let workers = (0..WORKERS)
            .map(|_| {
                let (listener, stop) = (Arc::clone(&http), Arc::clone(&stopping));
                let answer = Arc::clone(&answer);
                thread::Builder::new()
                    .name("ugt-server".to_owned())
                    .spawn(move || {
                        while !stop.load(Ordering::Relaxed) {
                            match listener.recv_timeout(Duration::from_secs(60)) {
                                Ok(Some(request)) => respond(request, &*answer),
                                Ok(None) => answer.idle(),
                                Err(error) => tracing::warn!(%error, "вопрос мода не прочитан"),
                            }
                        }
                    })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            http,
            stopping,
            workers,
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
        for _ in &self.workers {
            self.http.unblock();
        }
        for worker in self.workers.drain(..) {
            // Если поток упал, причина уже в журнале.
            let _ = worker.join();
        }
    }
}

fn respond(mut request: Request, answer: &dyn Answer) {
    let (status, text) = match request.method() {
        // Так спрашивает мод, поставленный LDRUGT до версии 0.1.6.
        Method::Get => match parse(request.url()) {
            Some((game, text)) => match answer.answer(game, &[&text]).pop().flatten() {
                Some(translation) => (200, translation),
                None => (503, String::new()),
            },
            None => (404, String::new()),
        },
        Method::Post if request.url() == SHOW => {
            let is_own = (request.headers().iter()).any(|header| header.field.equiv(OWN_HEADER));
            if is_own && answer.show() {
                (200, SHOWN.to_owned())
            } else {
                (404, String::new())
            }
        }
        Method::Post => match game(request.url()) {
            Some(game) => answer_together(game, &mut request, answer),
            None => (404, String::new()),
        },
        _ => (405, String::new()),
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

/// Несколько строк сразу. Перед каждым переводом стоит «+», а строка, которую
/// перевести не удалось, обозначена «-».
fn answer_together(game: GameId, request: &mut Request, answer: &dyn Answer) -> (u16, String) {
    let mut question = String::new();
    let mut body = request.as_reader().take(LONGEST_QUESTION);
    if let Err(error) = body.read_to_string(&mut question) {
        tracing::warn!(%error, "вопрос мода не прочитан");
        return (400, String::new());
    }
    let texts: Vec<_> = question.split(SEPARATOR).collect();
    let answers: Vec<_> = answer
        .answer(game, &texts)
        .into_iter()
        .map(|text| text.map_or_else(|| "-".to_owned(), |text| format!("+{text}")))
        .collect();
    (200, answers.join(&SEPARATOR.to_string()))
}

/// Номер игры из `/translate/<номер игры>`.
fn game(path: &str) -> Option<GameId> {
    GameId::parse(path.strip_prefix("/translate/")?)
}

/// Разбирает `/translate/<номер игры>?from=en&to=ru&text=…`. Номер случайный,
/// поэтому сайт, открытый в браузере, не сможет подсунуть серверу свой текст.
fn parse(url: &str) -> Option<(GameId, String)> {
    let (path, query) = url.split_once('?')?;
    let game = game(path)?;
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

    struct Window(AtomicBool);

    impl Answer for Window {
        fn answer(&self, _game: GameId, texts: &[&str]) -> Vec<Option<String>> {
            vec![None; texts.len()]
        }

        fn idle(&self) {}

        fn show(&self) -> bool {
            self.0.store(true, Ordering::Relaxed);
            true
        }
    }

    #[test]
    fn second_start_shows_the_open_window() {
        let window = Arc::new(Window(AtomicBool::new(false)));
        let server = Server::start(0, Arc::clone(&window) as _).expect("сервер запускается");
        let port = server.port().expect("порт известен");
        // Чужая страница открыть окно не может: своего заголовка у неё нет.
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("связь есть");
        let request = "POST /show HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
        stream.write_all(request.as_bytes()).expect("отправлено");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("ответ есть");
        assert!(answer.starts_with("HTTP/1.1 404"), "{answer}");
        assert!(!window.0.load(Ordering::Relaxed));

        assert!(show_running(port));
        assert!(window.0.load(Ordering::Relaxed));
        drop(server);
        assert!(!show_running(port));
    }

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
