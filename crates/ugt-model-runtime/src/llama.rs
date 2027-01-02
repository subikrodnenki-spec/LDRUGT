//! Большая модель. Её запускает отдельная программа llama.cpp, которую UGT
//! открывает без окна и закрывает вместе с собой. Она слушает только этот
//! компьютер и отвечает только тому, кто знает случайный ключ.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::net::{Ipv4Addr, TcpListener};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use reqwest::blocking::Client;
use serde_json::{Value, json};
use ugt_core::layout::width;
use ugt_core::{Character, Language};
use ugt_translation::{LineProvider, LineRequest, TranslationError, TranslationProvider, is_fixed};
use uuid::Uuid;
use win32job::Job;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;

use crate::package::{ModelError, ModelPackage};
use crate::redist;

pub const SERVER: &str = "llama-server.exe";

/// Память на одну просьбу: указания, подсказки, до 1200 букв и перевод.
const CONTEXT: usize = 3072;
/// Просьб сразу, пока идёт игра, если памяти видеокарты мало: она нужна и ей.
const LIVE_SLOTS: usize = 2;
/// Просьб сразу, пока идёт игра: столько же вопросов одновременно задаёт мод.
const FREE_LIVE_SLOTS: usize = 4;
/// Просьб сразу, если неизвестно, сколько памяти у видеокарты, или её мало.
const MODEST_SLOTS: usize = 4;
/// Чтение нескольких гигабайтов с медленного диска занимает минуты.
const START_LIMIT: Duration = Duration::from_secs(240);
/// На медленном процессоре одна длинная просьба занимает несколько минут.
const ANSWER_LIMIT: Duration = Duration::from_secs(600);
/// Связь с упавшей программой пропадает раньше, чем Windows её закроет: сначала
/// записывается снимок её памяти.
const CLOSING_LIMIT: Duration = Duration::from_secs(5);
/// Столько последних сообщений программы попадает в журнал, если она упала.
const LAST_WORDS: usize = 12;
/// Снимков памяти на одну просьбу. Каждый занимает около 25 мегабайтов обычной
/// памяти, а по умолчанию их до 32. Один хранит прочитанные указания, второй
/// нужен самой программе: с одним указания читаются каждый раз заново, и
/// перевод на треть медленнее.
const SNAPSHOTS: usize = 2;
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const INSTRUCTIONS: &str = include_str!("instructions.txt");
const JAPANESE_INSTRUCTIONS: &str = include_str!("instructions_ja.txt");
/// Разметка разговора, которую программа добавляет к просьбе сама.
const WRAPPING: usize = 32;

/// Для чего загружается модель.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// Перевести игру целиком как можно быстрее.
    Bulk,
    /// Переводить по строке, пока человек играет.
    Live,
}

pub struct LlamaModel {
    server: Mutex<Child>,
    /// Закрывает программу, даже если UGT завершился аварийно.
    _job: Job,
    client: Client,
    address: String,
    key: String,
    version: String,
    slots: usize,
    /// Связь с программой пропала: эта модель больше не ответит.
    is_lost: AtomicBool,
    last_words: LastWords,
    /// Сколько памяти занимают указания для каждого языка.
    instructions_size: [OnceLock<usize>; 2],
}

/// Последние сообщения программы модели.
type LastWords = Arc<Mutex<VecDeque<String>>>;

/// Почему нет ответа.
enum Failure {
    /// Не подошла одна просьба, другие можно задавать.
    Refused(String),
    /// Программа упала или закрылась.
    Lost(String),
}

/// Как запустить программу модели.
struct Launch {
    program: PathBuf,
    slots: usize,
    /// Программа для NVIDIA. С ней общая память ускоряет работу, а с обычной
    /// замедляет: проверено измерением.
    for_nvidia: bool,
    /// Мегабайты, свободные в видеокарте. `None`, если программа её не нашла.
    free_memory: Option<u64>,
}

impl LlamaModel {
    /// Проверяет файлы и запускает модель: в видеокарте любой марки, а что туда
    /// не поместилось, в обычной памяти. `booster` это программа для карт
    /// NVIDIA: если она не запустится, модель заработает и без неё.
    pub fn load(
        package: &ModelPackage,
        booster: Option<&ModelPackage>,
        pace: Pace,
    ) -> Result<Self, ModelError> {
        package.verify()?;
        let is_server = |name: &str| name.ends_with(SERVER);
        if let Some(booster) = booster {
            let result = booster.verify().and_then(|()| {
                let program = booster
                    .file(is_server)
                    .ok_or_else(|| ModelError::Load("в ускорении нет программы".to_owned()))?;
                let launch = Launch::new(program, true, pace);
                // Без подходящей видеокарты она молча работала бы на процессоре,
                // а обычная программа умеет и старые карты.
                if launch.free_memory.is_none() {
                    return Err(ModelError::Load("видеокарта не подходит".to_owned()));
                }
                Self::launch(package, &launch)
            });
            match result {
                Ok(model) => return Ok(model),
                Err(error) => tracing::warn!(%error, "ускорение для NVIDIA не запустилось"),
            }
        }
        let program = package.file(is_server).ok_or_else(|| {
            ModelError::Load("в папке модели нет программы для запуска".to_owned())
        })?;
        Self::launch(package, &Launch::new(program, false, pace))
    }

    fn launch(package: &ModelPackage, launch: &Launch) -> Result<Self, ModelError> {
        Self::try_launch(package, launch, launch.slots).or_else(|error| {
            // Библиотеки в Windows бывают старше, чем нужно программе модели.
            let has_new_libraries = launch.add_libraries();
            // А свободную память могла только что занять другая программа.
            if !has_new_libraries && launch.slots <= LIVE_SLOTS {
                return Err(error);
            }
            let slots = if has_new_libraries {
                launch.slots
            } else {
                LIVE_SLOTS
            };
            tracing::warn!(%error, slots, "модель запускается ещё раз");
            Self::try_launch(package, launch, slots)
        })
    }

    fn try_launch(
        package: &ModelPackage,
        launch: &Launch,
        slots: usize,
    ) -> Result<Self, ModelError> {
        let started = Instant::now();
        let port = free_port().map_err(|error| ModelError::Load(error.to_string()))?;
        let key = Uuid::new_v4().to_string();
        let (mut server, job) =
            start(package, launch, slots, port, &key).map_err(ModelError::Load)?;
        let last_words = listen(&mut server);
        let client = Client::builder()
            .no_proxy()
            .timeout(ANSWER_LIMIT)
            .pool_max_idle_per_host(slots)
            .build()
            .map_err(|error| ModelError::Load(error.to_string()))?;
        let mut model = Self {
            server: Mutex::new(server),
            _job: job,
            client,
            address: format!("http://{}:{port}", Ipv4Addr::LOCALHOST),
            key,
            version: package.version(),
            slots,
            is_lost: AtomicBool::new(false),
            last_words,
            instructions_size: [const { OnceLock::new() }; 2],
        };
        model.wait_until_ready(started)?;
        // Первый ответ заодно запоминает указания, дальше они ничего не стоят.
        model
            .ask_lines(
                &LineRequest {
                    lines: vec!["Hello.".to_owned()],
                    ..LineRequest::default()
                },
                &AtomicBool::new(false),
            )
            .map_err(|failure| ModelError::Load(model.explain(failure).to_string()))?;
        if few_threads(launch.free_memory).is_some() {
            model.return_memory();
        }
        tracing::info!(
            model = model.version,
            slots,
            nvidia = launch.for_nvidia,
            time = ?started.elapsed(),
            "модель загружена"
        );
        Ok(model)
    }

    /// Отдаёт Windows страницы файла модели: она уже в видеокарте, а в обычной
    /// памяти осталось несколько лишних гигабайтов. Что ещё понадобится, Windows
    /// вернёт сама. Измерено: занято 1,6 ГБ вместо 6, скорость та же.
    #[allow(unsafe_code)]
    fn return_memory(&mut self) {
        let server = self
            .server
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        // SAFETY: это программа, которую запустил UGT, и `Child` держит её
        // открытой, поэтому указатель верен до конца вызова.
        let is_done = unsafe { K32EmptyWorkingSet(HANDLE(server.as_raw_handle())) };
        if let Err(error) = is_done.ok() {
            tracing::warn!(%error, "лишняя память модели не освобождена");
        }
    }

    fn wait_until_ready(&mut self, started: Instant) -> Result<(), ModelError> {
        let health = format!("{}/health", self.address);
        loop {
            let ready = self
                .client
                .get(&health)
                .timeout(Duration::from_secs(2))
                .send()
                .is_ok_and(|response| response.status().is_success());
            if ready {
                return Ok(());
            }
            let server = self
                .server
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner);
            if let Ok(Some(status)) = server.try_wait() {
                return Err(ModelError::Load(format!(
                    "программа модели закрылась ({status}), возможно, не хватило памяти"
                )));
            }
            if started.elapsed() > START_LIMIT {
                return Err(ModelError::Load("она загружалась слишком долго".to_owned()));
            }
            thread::sleep(Duration::from_millis(150));
        }
    }

    fn ask_lines(&self, request: &LineRequest, stop: &AtomicBool) -> Result<Vec<String>, Failure> {
        let letters: usize = request.lines.iter().map(|line| width(line)).sum();
        // Русский текст занимает около половины токена на букву оригинала.
        let length = letters * 7 / 10 + request.lines.len() * 12 + 32;
        let instructions = match request.language {
            Language::English => INSTRUCTIONS,
            Language::Japanese => JAPANESE_INSTRUCTIONS,
        };
        let size = self.instructions_size[request.language as usize]
            .get_or_init(|| self.size(instructions));
        let room = CONTEXT.saturating_sub(size + WRAPPING + length);
        let Some(question) = fit(request, &|text| {
            largest_size(text) <= room || self.size(text) <= room
        }) else {
            return Err(Failure::Refused(format!(
                "просьба не помещается в память: строк {}, букв {letters}",
                request.lines.len()
            )));
        };
        let answer = self.read_chat(instructions, &question, length, request.careful, stop)?;
        Ok(read_answer(&answer, request.lines.len()))
    }

    /// То же самое, но отказ модели касается только этих строк: их спросят
    /// иначе или отметят, а остальная игра переводится дальше.
    fn try_lines(
        &self,
        request: &LineRequest,
        stop: &AtomicBool,
    ) -> Result<Vec<String>, TranslationError> {
        match self.ask_lines(request, stop) {
            Err(Failure::Refused(error)) => {
                tracing::warn!(error, lines = request.lines.len(), "модель отказала");
                Ok(vec![String::new(); request.lines.len()])
            }
            result => result.map_err(|failure| self.explain(failure)),
        }
    }

    fn explain(&self, failure: Failure) -> TranslationError {
        let reason = match failure {
            Failure::Refused(error) => error,
            Failure::Lost(error) => {
                self.report_loss(&error);
                "программа модели закрылась, скорее всего ей не хватило памяти. Закройте \
                 другие игры и большие программы и начните ещё раз: готовые строки сохранены"
                    .to_owned()
            }
        };
        TranslationError::Provider(reason.into())
    }

    /// Сколько памяти займёт текст. Считает сама программа модели, а если она
    /// не ответила, берётся оценка с запасом.
    fn size(&self, text: &str) -> usize {
        let count = || -> Option<usize> {
            let answer: Value = self
                .client
                .post(format!("{}/tokenize", self.address))
                .bearer_auth(&self.key)
                .json(&json!({"content": text}))
                .send()
                .and_then(reqwest::blocking::Response::error_for_status)
                .and_then(reqwest::blocking::Response::json)
                .ok()?;
            Some(answer["tokens"].as_array()?.len())
        };
        count().unwrap_or_else(|| largest_size(text) / 2)
    }

    /// Запоминает, что модель больше не ответит, и пишет в журнал, почему.
    fn report_loss(&self, error: &str) {
        if self.is_lost.swap(true, Ordering::Relaxed) {
            return;
        }
        let started = Instant::now();
        let mut server = self.server.lock().unwrap_or_else(PoisonError::into_inner);
        let status = loop {
            match server.try_wait() {
                Ok(None) if started.elapsed() < CLOSING_LIMIT => {
                    thread::sleep(Duration::from_millis(50));
                }
                status => break status,
            }
        };
        let words = self
            .last_words
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let words: Vec<_> = words.iter().map(String::as_str).collect();
        tracing::warn!(error, ?status, words = words.join(" / "), "модель упала");
    }

    /// Читает ответ по мере того, как модель его пишет: так видно, что она
    /// зациклилась, и не нужно ждать, пока закончится место.
    fn read_chat(
        &self,
        instructions: &str,
        question: &str,
        length: usize,
        careful: bool,
        stop: &AtomicBool,
    ) -> Result<Answer, Failure> {
        let mut body = json!({
            "messages": [
                {"role": "system", "content": instructions},
                {"role": "user", "content": question},
            ],
            "temperature": 0,
            "max_tokens": length,
            "stream": true,
            "chat_template_kwargs": {"enable_thinking": false},
        });
        if careful {
            // Каждое повторение делает следующее менее вероятным. Видеокарта так
            // выбирать слова не умеет, поэтому это медленнее.
            body["backend_sampling"] = json!(false);
            body["samplers"] = json!(["penalties", "top_k"]);
            body["repeat_last_n"] = json!(48);
            body["frequency_penalty"] = json!(0.3);
        }
        let response = self
            .client
            .post(format!("{}/v1/chat/completions", self.address))
            .bearer_auth(&self.key)
            .json(&body)
            .send()
            .map_err(|error| Failure::Lost(error.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            let reason = response.json::<Value>().unwrap_or_default();
            let reason = reason["error"]["message"].as_str().unwrap_or_default();
            return Err(Failure::new(
                status.is_client_error(),
                format!("{status} {reason}"),
            ));
        }
        let limit = MAX_REPEATS.max(longest_run(question) + 6);
        let mut answer = Answer::default();
        for line in BufReader::new(response).lines() {
            let line = line.map_err(|error| Failure::Lost(error.to_string()))?;
            if stop.load(Ordering::Relaxed) {
                return Ok(Answer::default());
            }
            let Some(data) = line.strip_prefix("data: ") else {
                continue;
            };
            if data == "[DONE]" {
                return Ok(answer);
            }
            let event: Value =
                serde_json::from_str(data).map_err(|error| Failure::Refused(error.to_string()))?;
            if let Some(error) = event.get("error") {
                let is_refused = error["code"].as_u64().is_some_and(|code| code < 500);
                return Err(Failure::new(is_refused, error.to_string()));
            }
            let choice = &event["choices"][0];
            if let Some(piece) = choice["delta"]["content"].as_str() {
                answer.text.push_str(piece);
            }
            // Соединение закрывается, и программа бросает этот ответ.
            answer.is_cut = choice["finish_reason"] == "length" || is_looping(&answer.text, limit);
            if answer.is_cut {
                return Ok(answer);
            }
        }
        Err(Failure::Lost("модель прервала ответ".to_owned()))
    }

    fn ask_all(&self, requests: &[LineRequest]) -> Result<Vec<Vec<String>>, TranslationError> {
        let next = AtomicUsize::new(0);
        let never = AtomicBool::new(false);
        let answers: Vec<_> = requests.iter().map(|_| Mutex::new(None)).collect();
        thread::scope(|scope| {
            for _ in 0..self.slots.min(requests.len()) {
                scope.spawn(|| {
                    while let index = next.fetch_add(1, Ordering::Relaxed)
                        && let Some(request) = requests.get(index)
                    {
                        let answer = self.try_lines(request, &never);
                        *answers[index]
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner) = Some(answer);
                    }
                });
            }
        });
        answers
            .into_iter()
            .map(|answer| {
                answer
                    .into_inner()
                    .unwrap_or_else(PoisonError::into_inner)
                    .unwrap_or_else(|| Err(TranslationError::Provider("модель не ответила".into())))
            })
            .collect()
    }
}

impl Failure {
    fn new(is_refused: bool, error: String) -> Self {
        if is_refused {
            Self::Refused(error)
        } else {
            Self::Lost(error)
        }
    }
}

impl Drop for LlamaModel {
    fn drop(&mut self) {
        let server = self
            .server
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if let Err(error) = server.kill().and_then(|()| server.wait().map(|_| ())) {
            tracing::warn!(%error, "программа модели не закрылась сразу");
        }
    }
}

impl TranslationProvider for LlamaModel {
    fn version(&self) -> &str {
        &self.version
    }

    /// Программу модели мог закрыть драйвер видеокарты, если кончилась память.
    fn is_working(&self) -> bool {
        if self.is_lost.load(Ordering::Relaxed) {
            return false;
        }
        let mut server = self.server.lock().unwrap_or_else(PoisonError::into_inner);
        matches!(server.try_wait(), Ok(None))
    }

    fn portion(&self) -> usize {
        self.slots * 8
    }

    fn translate(&self, phrases: &[String]) -> Result<Vec<String>, TranslationError> {
        let requests: Vec<_> = phrases
            .iter()
            .map(|phrase| LineRequest {
                language: Language::of(phrase),
                lines: vec![phrase.clone()],
                careful: true,
                ..LineRequest::default()
            })
            .collect();
        Ok(self.ask_all(&requests)?.into_iter().flatten().collect())
    }

    fn lines(&self) -> Option<&dyn LineProvider> {
        Some(self)
    }
}

impl LineProvider for LlamaModel {
    /// Одно место остаётся свободным: строка из запущенной игры не должна
    /// ждать, пока переводится другая игра.
    fn parallel(&self) -> usize {
        self.slots.saturating_sub(1).max(1)
    }

    fn translate_lines(
        &self,
        request: &LineRequest,
        stop: &AtomicBool,
    ) -> Result<Vec<String>, TranslationError> {
        self.try_lines(request, stop)
    }

    fn ask(
        &self,
        instructions: &str,
        question: &str,
        length: usize,
        stop: &AtomicBool,
    ) -> Result<String, TranslationError> {
        self.read_chat(instructions, question, length, false, stop)
            .map(|answer| answer.text)
            .map_err(|failure| self.explain(failure))
    }
}

impl Launch {
    fn new(program: PathBuf, for_nvidia: bool, pace: Pace) -> Self {
        let mut launch = Self {
            program,
            slots: LIVE_SLOTS,
            for_nvidia,
            free_memory: None,
        };
        if !redist::are_in_windows() {
            launch.add_libraries();
        }
        launch.free_memory = free_memory(&launch.program);
        launch.slots = match pace {
            Pace::Bulk => bulk_slots(launch.free_memory, for_nvidia),
            Pace::Live => live_slots(launch.free_memory),
        };
        launch
    }

    /// Кладёт рядом библиотеки, которые нужны программе. `false`, если они уже
    /// там или положить их не удалось.
    fn add_libraries(&self) -> bool {
        let Some(folder) = self.program.parent() else {
            return false;
        };
        redist::put_beside(folder).unwrap_or_else(|error| {
            tracing::error!(%error, "библиотеки для модели не записаны");
            false
        })
    }
}

/// Больше просьб сразу значит быстрее, но если память видеокарты кончится,
/// часть модели уйдёт в обычную, и станет в несколько раз медленнее.
const fn bulk_slots(free_megabytes: Option<u64>, for_nvidia: bool) -> usize {
    match free_megabytes {
        Some(6500..) if for_nvidia => 24,
        Some(5800..) => 16,
        Some(5200..) => 8,
        _ => MODEST_SLOTS,
    }
}

/// Каждая просьба занимает около 60 мегабайтов.
const fn live_slots(free_megabytes: Option<u64>) -> usize {
    match free_megabytes {
        Some(5800..) => FREE_LIVE_SLOTS,
        _ => LIVE_SLOTS,
    }
}

/// Когда вся модель в видеокарте, остальные потоки процессора только ждут её и
/// занимают его зря: с двумя скорость та же, а нагрузка втрое меньше. Если
/// модель поместилась не вся, потоки нужны, и число выбирает сама программа.
const fn few_threads(free_megabytes: Option<u64>) -> Option<usize> {
    match free_megabytes {
        Some(5200..) => Some(2),
        _ => None,
    }
}

/// Сколько мегабайтов свободно в самой просторной видеокарте.
fn free_memory(program: &Path) -> Option<u64> {
    let output = Command::new(program)
        .current_dir(program.parent()?)
        .arg("--list-devices")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    read_free_memory(&String::from_utf8_lossy(&output.stdout))
}

/// Строки вида `CUDA0: NVIDIA GeForce RTX 3060 Ti (8191 MiB, 7140 MiB free)`.
fn read_free_memory(devices: &str) -> Option<u64> {
    devices
        .lines()
        .filter_map(|line| {
            let (rest, _) = line.rsplit_once(" MiB free")?;
            rest.rsplit(' ').next()?.parse().ok()
        })
        .max()
}

fn start(
    package: &ModelPackage,
    launch: &Launch,
    slots: usize,
    port: u16,
    key: &str,
) -> Result<(Child, Job), String> {
    let program = &launch.program;
    let weights = package
        .file(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("gguf"))
        })
        .ok_or("в папке модели нет самой модели")?;
    let mut limits = win32job::ExtendedLimitInfo::new();
    limits.limit_kill_on_job_close();
    let job = Job::create_with_limit_info(&limits).map_err(|error| error.to_string())?;
    let mut command = Command::new(program);
    command
        .current_dir(program.parent().unwrap_or(&package.directory))
        .env("LLAMA_API_KEY", key)
        .arg("--model")
        .arg(&weights)
        .args(["--host", &Ipv4Addr::LOCALHOST.to_string()])
        .args(["--port", &port.to_string()])
        .args(["--parallel", &slots.to_string()])
        .args(["--ctx-size", &(slots * CONTEXT).to_string()])
        .args(["--offline", "--no-ui", "--no-slots", "--reasoning", "off"])
        // Только предупреждения и ошибки: их видно в журнале, если модель упала.
        .args(["--log-verbosity", "2", "--log-colors", "off"])
        // Самое вероятное слово выбирает сама видеокарта: процессор за ней не
        // успевает.
        .args(["--backend-sampling", "--samplers", "top_k", "--top-k", "1"])
        // Прошлые просьбы не повторяются. Копировать их из видеокарты незачем.
        .args(["--cache-ram", "0"])
        .args(["--ctx-checkpoints", &SNAPSHOTS.to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if launch.for_nvidia {
        command.arg("--kv-unified");
    }
    if let Some(threads) = few_threads(launch.free_memory) {
        command.args(["--threads", &threads.to_string()]);
    }
    let mut server = command.spawn().map_err(|error| error.to_string())?;
    if let Err(error) = job.assign_process(server.as_raw_handle() as isize) {
        let _ = server.kill();
        return Err(error.to_string());
    }
    Ok((server, job))
}

/// Читает сообщения программы, пока она работает: если их не читать, она
/// остановится.
fn listen(server: &mut Child) -> LastWords {
    let last_words = LastWords::default();
    if let Some(messages) = server.stderr.take() {
        let last_words = Arc::clone(&last_words);
        thread::spawn(move || keep_last(messages, &last_words));
    }
    last_words
}

fn keep_last(messages: impl Read, last_words: &Mutex<VecDeque<String>>) {
    for line in BufReader::new(messages).split(b'\n') {
        let Ok(line) = line else { return };
        let line = String::from_utf8_lossy(&line).trim().to_owned();
        if line.is_empty() {
            continue;
        }
        let mut words = last_words.lock().unwrap_or_else(PoisonError::into_inner);
        if words.len() == LAST_WORDS {
            words.pop_front();
        }
        words.push_back(line);
    }
}

/// Свободный порт выбирает Windows.
fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port())
}

/// Больше этого текст занять не может: обычно токен это несколько букв.
fn largest_size(text: &str) -> usize {
    text.chars()
        .map(|c| if c < '\u{0800}' { 1 } else { 3 })
        .sum()
}

/// Вопрос, который помещается в память. Сначала убираются подсказки, от менее
/// важных к более важным. `None`, если не помещаются и сами строки.
fn fit(request: &LineRequest, fits: &dyn Fn(&str) -> bool) -> Option<String> {
    let mut text = question(request);
    if fits(&text) {
        return Some(text);
    }
    let mut request = request.clone();
    // Убирает первую половину: в разговоре важнее то, что ближе к концу.
    fn halve<T>(list: &mut Vec<T>) -> bool {
        list.drain(..list.len().div_ceil(2)).count() > 0
    }
    while halve(&mut request.examples)
        || halve(&mut request.before)
        || halve(&mut request.characters)
        || halve(&mut request.terms)
    {
        text = question(&request);
        if fits(&text) {
            return Some(text);
        }
    }
    None
}

fn question(request: &LineRequest) -> String {
    let mut text = String::new();
    if !request.game.is_empty() {
        text.push_str(&format!("Game: {}\n", request.game));
    }
    if !request.examples.is_empty() {
        text.push_str("Already translated in this game (keep the same terms):\n");
        for (source, translation) in &request.examples {
            text.push_str(&format!("{source} => {translation}\n"));
        }
    }
    if !request.terms.is_empty() {
        text.push_str("Dictionary (always use these words, in the right grammatical form):\n");
        for term in &request.terms {
            match &term.translation {
                Some(translation) => {
                    text.push_str(&format!("{} => {translation}\n", term.source));
                }
                None => text.push_str(&format!("{} is never translated\n", term.source)),
            }
        }
    }
    if !request.characters.is_empty() {
        text.push_str("Characters:\n");
        for character in &request.characters {
            text.push_str(&describe(character));
        }
    }
    if let Some(hero) = request.hero {
        text.push_str(&format!("Main character: {}\n", hero.as_str()));
    }
    if !request.before.is_empty() {
        text.push_str("Before these lines:\n");
        for line in &request.before {
            match &line.translation {
                Some(translation) => {
                    text.push_str(&format!("{} => {translation}\n", line.source));
                }
                None => text.push_str(&format!("{}\n", line.source)),
            }
        }
    }
    let speakers: Vec<_> = request
        .speakers
        .iter()
        .enumerate()
        .filter_map(|(index, name)| Some(format!("{} {}", index + 1, name.as_ref()?)))
        .collect();
    if !speakers.is_empty() {
        text.push_str(&format!("Who speaks: {}\n", speakers.join(", ")));
    }
    if request.rejected.iter().any(Option::is_some) {
        text.push_str(match request.at_most {
            Some(_) => "Too long to fit on the screen:\n",
            None => "Rejected translations (the reader did not like them, write differently):\n",
        });
        for (index, translation) in request.rejected.iter().enumerate() {
            if let Some(translation) = translation {
                text.push_str(&format!("{}| {translation}\n", index + 1));
            }
        }
    }
    if let Some(at_most) = request.at_most {
        text.push_str(&format!(
            "Say the same in fewer words, at most {at_most} characters. \
             Do not cut words or use abbreviations with dots.\n"
        ));
    }
    text.push_str("Translate:\n");
    for (index, line) in request.lines.iter().enumerate() {
        text.push_str(&format!("{}| {line}\n", index + 1));
    }
    text
}

/// Например: `Rin — Рин, woman, the name never changes its form`.
fn describe(character: &Character) -> String {
    let mut text = character.name.clone();
    if let Some(translation) = &character.translation {
        text.push_str(&format!(" — {translation}"));
    }
    if let Some(gender) = character.gender {
        text.push_str(&format!(", {}", gender.as_str()));
    }
    if is_fixed(character) {
        text.push_str(", the name never changes its form");
    }
    text.push('\n');
    text
}

#[derive(Debug, Default)]
struct Answer {
    text: String,
    /// Ответ оборван: модель зациклилась или кончилось место.
    is_cut: bool,
}

/// Разбирает строки вида `1| перевод`. Если номера не те, верить ответу
/// нельзя: переводы могли сдвинуться. В оборванном ответе верны все строки,
/// кроме последней.
fn read_answer(answer: &Answer, expected: usize) -> Vec<String> {
    let mut lines: Vec<_> = answer
        .text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    if answer.is_cut {
        lines.pop();
    }
    let parsed: Option<Vec<_>> = lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let (number, text) = line.split_once('|')?;
            (number.trim().parse() == Ok(index + 1)).then(|| text.trim().to_owned())
        })
        .collect();
    let mut parsed = parsed
        .filter(|parsed| parsed.len() == expected || (answer.is_cut && parsed.len() < expected))
        .unwrap_or_default();
    parsed.resize(expected, String::new());
    parsed
}

/// Столько одинаковых кусков подряд в настоящем тексте не бывает.
const MAX_REPEATS: usize = 12;
const MAX_PERIOD: usize = 12;

/// Заканчивается ли текст многократным повтором: «Уууууууууууу», «о-о-о-о-о-».
fn is_looping(text: &str, limit: usize) -> bool {
    let tail: Vec<char> = text.chars().rev().take(MAX_PERIOD * limit).collect();
    (1..=MAX_PERIOD).any(|period| {
        tail.len() >= period * limit
            && tail[..period * limit]
                .windows(period + 1)
                .all(|window| window[0] == window[period])
    })
}

/// Самый длинный ряд одинаковых знаков: в игре бывает и «!!!!!!!!!!!!!!!!».
fn longest_run(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunk_by(|left, right| left == right)
        .map(<[_]>::len)
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use ugt_core::{Gender, Term};
    use ugt_translation::Previous;

    use super::*;

    fn answer(text: &str, is_cut: bool) -> Answer {
        Answer {
            text: text.to_owned(),
            is_cut,
        }
    }

    #[test]
    fn only_a_complete_answer_in_the_right_order_is_used() {
        assert_eq!(
            read_answer(&answer("1| Удар\n\n2| Щит | броня\n", false), 2),
            ["Удар", "Щит | броня"]
        );
        for wrong in [
            "1| Удар",
            "2| Щит\n1| Удар",
            "Удар\nЩит",
            "1| А\n2| Б\n3| В",
        ] {
            assert_eq!(read_answer(&answer(wrong, false), 2), ["", ""], "{wrong}");
        }
    }

    #[test]
    fn finished_lines_of_an_interrupted_answer_are_kept() {
        assert_eq!(
            read_answer(&answer("1| Удар\n2| Щит\n3| Уууууу", true), 4),
            ["Удар", "Щит", "", ""]
        );
        assert_eq!(read_answer(&answer("1| Ууу", true), 1), [""]);
        assert_eq!(read_answer(&answer("2| Щит\n3| У", true), 2), ["", ""]);
    }

    #[test]
    fn endless_repeats_are_noticed() {
        assert!(is_looping(&format!("1| {}", "у".repeat(12)), 12));
        assert!(is_looping(&format!("1| О{}", "-о".repeat(12)), 12));
        assert!(is_looping(&"да, нет, ".repeat(12), 12));
        assert!(!is_looping(&format!("{} конец", "у".repeat(30)), 12));
        assert!(!is_looping(&"у".repeat(12), 20), "в оригинале так же");
        assert!(!is_looping("1| Нанесите 5 урона", 12));
        assert_eq!(longest_run("Wow!!!!"), 4);
    }

    #[test]
    fn last_messages_of_the_program_are_kept() {
        let words = Mutex::default();
        let messages: String = (0..40).map(|number| format!("{number}\r\n\r\n")).collect();
        keep_last(messages.as_bytes(), &words);
        let words = words.into_inner().expect("замок цел");
        assert_eq!(words.len(), LAST_WORDS);
        assert_eq!(words.back().map(String::as_str), Some("39"));
    }

    #[test]
    fn number_of_requests_depends_on_free_memory() {
        let devices = "Available devices:\n  CUDA0: NVIDIA GeForce RTX 3060 Ti (8191 MiB, 7140 MiB free)\n  Vulkan1: AMD (512 MiB, 400 MiB free)\n";
        assert_eq!(read_free_memory(devices), Some(7140));
        assert_eq!(read_free_memory("Available devices:\n"), None);
        assert_eq!(bulk_slots(Some(7140), true), 24);
        assert_eq!(bulk_slots(Some(7140), false), 16);
        assert_eq!(bulk_slots(Some(3000), true), MODEST_SLOTS);
        assert_eq!(bulk_slots(None, false), MODEST_SLOTS);
        assert_eq!(live_slots(Some(7140)), FREE_LIVE_SLOTS);
        assert_eq!(live_slots(Some(5300)), LIVE_SLOTS);
        assert_eq!(live_slots(None), LIVE_SLOTS);
        assert_eq!(few_threads(Some(7140)), Some(2));
        assert_eq!(few_threads(Some(3000)), None);
        assert_eq!(few_threads(None), None);
    }

    /// Раньше из-за одной такой просьбы останавливался весь перевод.
    #[test]
    fn hints_are_dropped_until_the_question_fits() {
        let long = |name: &str| name.repeat(100);
        let request = LineRequest {
            examples: vec![(long("a"), long("б")); 8],
            before: (0..4)
                .map(|number| Previous {
                    source: format!("{number}{}", long("c")),
                    translation: None,
                })
                .collect(),
            lines: vec![long("d")],
            ..LineRequest::default()
        };
        let fit = |room| fit(&request, &|text| largest_size(text) <= room);
        assert_eq!(fit(5000), Some(question(&request)));
        let no_examples = fit(700).expect("помещается");
        assert!(!no_examples.contains("aaa") && no_examples.contains("0ccc"));
        let bare = fit(300).expect("помещается");
        assert!(!bare.contains("0ccc") && bare.contains("3ccc") && bare.contains("ddd"));
        assert_eq!(fit(50), None);
        assert_eq!(largest_size("aяあ"), 5);
    }

    #[test]
    fn question_shows_everything_that_is_known() {
        let text = question(&LineRequest {
            language: Language::English,
            game: "Tamer Vale".to_owned(),
            hero: Some(Gender::Man),
            characters: vec![Character {
                name: "Rin".to_owned(),
                translation: Some("Рин".to_owned()),
                gender: Some(Gender::Woman),
                by_user: false,
            }],
            terms: vec![
                Term {
                    source: "Shield".to_owned(),
                    translation: Some("Щит".to_owned()),
                },
                Term {
                    source: "HP".to_owned(),
                    translation: None,
                },
            ],
            rejected: vec![None, Some("Свайп".to_owned())],
            at_most: None,
            examples: vec![("Shield".to_owned(), "Щит".to_owned())],
            before: vec![
                Previous {
                    source: "Hi".to_owned(),
                    translation: Some("Привет".to_owned()),
                },
                Previous {
                    source: "Bye".to_owned(),
                    translation: None,
                },
            ],
            speakers: vec![None, Some("Rin".to_owned())],
            lines: vec!["Gain Shield".to_owned(), "Swipe".to_owned()],
            careful: false,
        });
        assert_eq!(
            text,
            "Game: Tamer Vale\nAlready translated in this game (keep the same terms):\n\
             Shield => Щит\n\
             Dictionary (always use these words, in the right grammatical form):\n\
             Shield => Щит\nHP is never translated\nCharacters:\nRin — Рин, woman, the name never changes its form\n\
             Main character: man\nBefore these lines:\nHi => Привет\nBye\n\
             Who speaks: 2 Rin\n\
             Rejected translations (the reader did not like them, write differently):\n\
             2| Свайп\nTranslate:\n1| Gain Shield\n2| Swipe\n"
        );
    }
}
