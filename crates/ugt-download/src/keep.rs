//! Скачивание, которое переживает обрывы связи и закрытые сайты.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use ugt_core::CancelToken;

use crate::{DownloadError, Source, download};

/// Попытка, которая принесла меньше, считается бесполезной. Некоторые сайты
/// провайдер обрывает после первых десятков килобайт, и так файл не скачать.
const ENOUGH: u64 = 64 * 1024;
const USELESS_ATTEMPTS: usize = 5;
const RETRY_PAUSE: Duration = Duration::from_secs(3);

/// Файл, размер и сумма которого известны.
#[derive(Debug, Clone, Copy)]
pub struct Wanted<'a> {
    /// Откуда его можно взять. Следующий адрес пробуется, если с предыдущего
    /// не скачивается. Файл везде один и тот же, это проверяет сумма.
    pub addresses: &'a [&'a str],
    pub sha256: &'a str,
    pub size_bytes: u64,
}

/// Скачивает файл в `path` и сверяет его сумму. Начатое раньше продолжается.
/// `advance` получает число готовых байтов.
pub fn fetch(
    wanted: Wanted<'_>,
    path: &Path,
    cancel: &CancelToken,
    advance: &mut dyn FnMut(u64),
) -> Result<(), DownloadError> {
    fetch_with(wanted, path, cancel, RETRY_PAUSE, advance)
}

fn fetch_with(
    wanted: Wanted<'_>,
    path: &Path,
    cancel: &CancelToken,
    pause: Duration,
    advance: &mut dyn FnMut(u64),
) -> Result<(), DownloadError> {
    let started = fs::metadata(path)
        .map(|meta| meta.len())
        .ok()
        .filter(|done| *done <= wanted.size_bytes);
    let mut file = match started {
        Some(_) => OpenOptions::new().append(true).open(path),
        None => File::create(path),
    }
    .map_err(DownloadError::Write)?;
    let done = started.unwrap_or(0);
    advance(done);
    keep_trying(done, cancel, pause, &mut |attempt, done| {
        let source = Source {
            url: wanted.addresses[attempt % wanted.addresses.len()],
            size_bytes: wanted.size_bytes,
            done,
        };
        let mut got = 0;
        let result = download(source, &mut file, cancel, &mut |count| {
            got += count;
            advance(count);
        });
        // По другому адресу может лежать то, что нужно.
        let result = match result {
            Err(DownloadError::WrongSize) if got == 0 && attempt + 1 < wanted.addresses.len() => {
                Err(DownloadError::Network("сайт отдал не тот файл".to_owned()))
            }
            result => result,
        };
        (got, result)
    })?;
    file.flush().map_err(DownloadError::Write)?;
    drop(file);
    if sum(path).map_err(DownloadError::Write)? != wanted.sha256 {
        // Продолжать испорченный файл бессмысленно.
        fs::remove_file(path).map_err(DownloadError::Write)?;
        return Err(DownloadError::WrongSum);
    }
    Ok(())
}

/// Продолжает скачивание после обрывов связи. Сдаётся, если несколько попыток
/// подряд почти ничего не принесли. `attempt` получает, сколько таких попыток
/// уже было, и сколько байтов есть, а возвращает, сколько добавилось.
fn keep_trying(
    mut done: u64,
    cancel: &CancelToken,
    pause: Duration,
    attempt: &mut dyn FnMut(usize, u64) -> (u64, Result<(), DownloadError>),
) -> Result<(), DownloadError> {
    let (mut useless, mut failed) = (0, 0);
    loop {
        let (got, result) = attempt(failed, done);
        done += got;
        if got >= ENOUGH {
            useless = 0;
        } else {
            useless += 1;
            failed += 1;
        }
        match result {
            Err(DownloadError::Network(reason)) if useless < USELESS_ATTEMPTS => {
                tracing::warn!(reason, done, "скачивание продолжится");
            }
            other => return other,
        }
        let resume = Instant::now() + pause;
        while Instant::now() < resume {
            if cancel.is_cancelled() {
                return Err(DownloadError::Cancelled);
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn sum(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0; 1 << 20];
    loop {
        match file.read(&mut chunk)? {
            0 => return Ok(format!("{:x}", hasher.finalize())),
            count => hasher.update(&chunk[..count]),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const BIG: u64 = ENOUGH;

    fn lost() -> DownloadError {
        DownloadError::Network("связь оборвалась".to_owned())
    }

    #[test]
    fn download_continues_after_lost_connections() {
        let mut starts = Vec::new();
        let result = keep_trying(
            10,
            &CancelToken::default(),
            Duration::ZERO,
            &mut |_, done| {
                starts.push(done);
                (
                    BIG,
                    if starts.len() < 8 {
                        Err(lost())
                    } else {
                        Ok(())
                    },
                )
            },
        );
        assert!(result.is_ok());
        assert_eq!(starts, (0..8).map(|n| 10 + n * BIG).collect::<Vec<_>>());
    }

    #[test]
    fn download_stops_when_there_is_no_connection_or_no_sense() {
        // Шестнадцать килобайт за попытку: так режут закрытые сайты.
        for got in [0, 16 * 1024] {
            let mut attempts = 0;
            let result = keep_trying(0, &CancelToken::default(), Duration::ZERO, &mut |_, _| {
                attempts += 1;
                (got, Err(lost()))
            });
            assert!(matches!(result, Err(DownloadError::Network(_))));
            assert_eq!(attempts, USELESS_ATTEMPTS);
        }

        let mut attempts = 0;
        let result = keep_trying(0, &CancelToken::default(), Duration::ZERO, &mut |_, _| {
            attempts += 1;
            (5, Err(DownloadError::WrongSize))
        });
        assert!(matches!(result, Err(DownloadError::WrongSize)));
        assert_eq!(attempts, 1);
    }

    #[test]
    fn waiting_for_the_connection_can_be_cancelled() {
        let cancel = CancelToken::default();
        let result = keep_trying(0, &cancel, Duration::from_secs(60), &mut |_, _| {
            cancel.cancel();
            (1, Err(lost()))
        });
        assert!(matches!(result, Err(DownloadError::Cancelled)));
    }

    /// Сайт, который за одно соединение отдаёт не больше `portion` байтов и
    /// умеет продолжать. Возвращает адрес и число соединений.
    fn site(content: Vec<u8>, portion: usize) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("порт есть");
        let address = format!("http://{}/file", listener.local_addr().expect("адрес есть"));
        let visits = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&visits);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.expect("соединение есть");
                count.fetch_add(1, Ordering::SeqCst);
                let mut from = None;
                for line in BufReader::new(&stream).lines() {
                    let line = line.expect("строка читается").to_lowercase();
                    if let Some(range) = line.strip_prefix("range: bytes=") {
                        from = range.trim_end_matches('-').parse::<usize>().ok();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let status = if from.is_some() {
                    "206 Partial"
                } else {
                    "200 OK"
                };
                let rest = &content[from.unwrap_or(0)..];
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n",
                    rest.len()
                );
                // Получатель мог уже уйти.
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&rest[..portion.min(rest.len())]);
            }
        });
        (address, visits)
    }

    fn content() -> Vec<u8> {
        (0..400_000_u32).flat_map(u32::to_le_bytes).collect()
    }

    fn take(addresses: &[&str], sha256: &str) -> (Result<(), DownloadError>, Option<Vec<u8>>, u64) {
        let dir = tempfile::tempdir().expect("временная папка");
        let path = dir.path().join("file.part");
        let wanted = Wanted {
            addresses,
            sha256,
            size_bytes: content().len() as u64,
        };
        let mut seen = 0;
        let cancel = CancelToken::default();
        let result = fetch_with(wanted, &path, &cancel, Duration::ZERO, &mut |count| {
            seen += count;
        });
        (result, fs::read(&path).ok(), seen)
    }

    #[test]
    fn file_is_put_together_from_broken_connections() {
        let (address, visits) = site(content(), 500_000);
        let sha256 = format!("{:x}", Sha256::digest(content()));
        let (result, file, seen) = take(&[&address], &sha256);
        result.expect("файл собран");
        assert!(file.expect("файл есть") == content());
        assert_eq!(seen, content().len() as u64);
        assert_eq!(visits.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn closed_site_is_replaced_by_the_spare_one() {
        let (closed, _) = site(content(), 16 * 1024);
        let (spare, visits) = site(content(), usize::MAX);
        let sha256 = format!("{:x}", Sha256::digest(content()));
        let (result, file, _) = take(&[&closed, &spare], &sha256);
        result.expect("файл взят с запасного адреса");
        assert!(file.expect("файл есть") == content());
        assert_eq!(visits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn page_instead_of_the_file_does_not_spoil_it() {
        let (stub, _) = site(b"<html>closed</html>".to_vec(), usize::MAX);
        let (spare, _) = site(content(), usize::MAX);
        let sha256 = format!("{:x}", Sha256::digest(content()));
        let (result, file, _) = take(&[&stub, &spare], &sha256);
        result.expect("файл взят с запасного адреса");
        assert!(file.expect("файл есть") == content());
        let (result, _, _) = take(&[&stub], &sha256);
        assert!(matches!(result, Err(DownloadError::WrongSize)));
    }

    #[test]
    fn replaced_file_is_refused_and_removed() {
        let (address, _) = site(content(), usize::MAX);
        let (result, file, _) = take(&[&address], &"0".repeat(64));
        assert!(matches!(result, Err(DownloadError::WrongSum)));
        assert_eq!(file, None);
    }
}
