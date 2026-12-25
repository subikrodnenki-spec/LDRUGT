//! Скачивание файлов известного размера. Сумму проверяет тот, кто скачивает.

use std::io::{self, Read, Write};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::RANGE;
use thiserror::Error;
use ugt_core::CancelToken;

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("скачивание отменено")]
    Cancelled,
    #[error("{0}")]
    Network(String),
    #[error("файл на сайте другого размера")]
    WrongSize,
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

/// Скачивает файл в `sink`. `advance` получает число новых байтов.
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
    let mut chunk = vec![0; 256 * 1024];
    loop {
        if cancel.is_cancelled() {
            return Err(DownloadError::Cancelled);
        }
        let count = response
            .read(&mut chunk)
            .map_err(|error| DownloadError::Network(format!("связь оборвалась ({error})")))?;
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

fn request(source: Source<'_>) -> Result<Response, DownloadError> {
    let client = Client::builder()
        .user_agent(concat!("ugt/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        // Общего ограничения нет: у кого-то медленный интернет. Оборванная
        // связь заметна по отсутствию данных.
        .timeout(None)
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
