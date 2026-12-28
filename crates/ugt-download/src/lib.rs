//! Скачивание файлов. Оборванное скачивание продолжается с того же места.

mod keep;

use std::io::{self, Read, Write};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::RANGE;
use thiserror::Error;
use ugt_core::CancelToken;

pub use keep::{Wanted, fetch};

/// Столько связь может молчать, прежде чем она считается оборванной.
const SILENCE: Duration = Duration::from_secs(20);

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("скачивание отменено")]
    Cancelled,
    #[error("{0}")]
    Network(String),
    #[error("файл на сайте другого размера")]
    WrongSize,
    #[error("сумма файла не совпала")]
    WrongSum,
    #[error("не удалось записать на диск: {0}")]
    Write(io::Error),
}

/// Файл, который нужно получить.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub url: &'a str,
    pub size_bytes: u64,
    /// Сколько байтов уже есть: скачивание продолжится с этого места.
    pub done: u64,
}

/// Скачивает файл в `sink` за одну попытку. `advance` получает число новых байтов.
pub fn download(
    source: Source<'_>,
    sink: &mut dyn Write,
    cancel: &CancelToken,
    advance: &mut dyn FnMut(u64),
) -> Result<(), DownloadError> {
    let mut done = source.done;
    if done == source.size_bytes {
        return Ok(());
    }
    let mut response = request(source)?;
    // Вместо файла может прийти страница провайдера «доступ закрыт». Писать её
    // в начатый файл нельзя.
    if response
        .content_length()
        .is_some_and(|length| length != source.size_bytes - done)
    {
        return Err(DownloadError::WrongSize);
    }
    let mut chunk = vec![0; 256 * 1024];
    loop {
        if cancel.is_cancelled() {
            return Err(DownloadError::Cancelled);
        }
        let count = response.read(&mut chunk).map_err(|error| lost(&error))?;
        if count == 0 {
            break;
        }
        done += count as u64;
        // Файл больше обещанного точно не тот, дочитывать его незачем.
        if done > source.size_bytes {
            return Err(DownloadError::WrongSize);
        }
        sink.write_all(&chunk[..count])
            .map_err(DownloadError::Write)?;
        advance(count as u64);
    }
    if done == source.size_bytes {
        Ok(())
    } else {
        Err(DownloadError::Network("связь оборвалась".to_owned()))
    }
}

/// Скачивает небольшой файл, размер которого заранее неизвестен.
pub fn download_small(url: &str, limit: u64) -> Result<Vec<u8>, DownloadError> {
    let response = request(Source {
        url,
        size_bytes: limit,
        done: 0,
    })?;
    let mut bytes = Vec::new();
    response
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| lost(&error))?;
    if bytes.len() as u64 > limit {
        return Err(DownloadError::WrongSize);
    }
    Ok(bytes)
}

fn lost(error: &io::Error) -> DownloadError {
    tracing::warn!(?error, "связь оборвалась");
    DownloadError::Network("связь оборвалась".to_owned())
}

fn request(source: Source<'_>) -> Result<Response, DownloadError> {
    let client = Client::builder()
        .user_agent(concat!("ugt/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        // Это ограничение не на весь файл, а на ожидание следующей его части:
        // медленный интернет не мешает.
        .timeout(SILENCE)
        .tcp_keepalive(Duration::from_secs(15))
        // Исключение только для проверок на своём компьютере.
        .https_only(!source.url.starts_with("http://127.0.0.1:"))
        .build()
        .map_err(|error| explain(&error))?;
    let mut request = client.get(source.url);
    if source.done > 0 {
        request = request.header(RANGE, format!("bytes={}-", source.done));
    }
    let response = request
        .send()
        .and_then(Response::error_for_status)
        .map_err(|error| explain(&error))?;
    if source.done > 0 && response.status() != StatusCode::PARTIAL_CONTENT {
        return Err(DownloadError::Network(
            "сайт не умеет продолжать скачивание".to_owned(),
        ));
    }
    Ok(response)
}

/// Коротко и без адреса: подробности остаются в журнале.
fn explain(error: &reqwest::Error) -> DownloadError {
    tracing::warn!(?error, "файл не скачался");
    DownloadError::Network(match error.status() {
        Some(status) => format!("сайт ответил ошибкой {}", status.as_u16()),
        None if error.is_timeout() => "сайт не ответил вовремя".to_owned(),
        None => "нет связи с сайтом".to_owned(),
    })
}
