//! Быстрая модель OPUS-MT: переводит по одной фразе, зато сотни строк в
//! секунду и работает на любом компьютере.

use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};
use std::thread::available_parallelism;
use std::time::Instant;

use ct2rs::tokenizers::sentencepiece::Tokenizer;
use ct2rs::{Config, Device, TranslationOptions, Translator};
use ugt_translation::{TranslationError, TranslationProvider};

use crate::gpu;
use crate::package::{ModelError, ModelPackage};

/// Длиннее фраз в играх не бывает, а зациклившаяся модель остановится.
const MAX_TOKENS: usize = 200;

/// Модель семейства OPUS-MT в формате `CTranslate2`, загруженная в память.
pub struct OpusModel {
    engine: RwLock<Engine>,
    directory: PathBuf,
    version: String,
}

impl OpusModel {
    /// Проверяет файлы и загружает модель: в видеокарту, а если нельзя, то в
    /// обычную память. Занимает около секунды.
    pub fn load(package: &ModelPackage) -> Result<Self, ModelError> {
        package.verify()?;
        let on_gpu = uses_gpu(package).then(|| {
            gpu::load_libraries(&gpu_folder(package))
                .and_then(|()| Engine::load(&package.directory, Device::CUDA))
                .inspect_err(|error| {
                    tracing::warn!(error, "видеокарта не подошла, перевожу на процессоре");
                })
        });
        let engine = match on_gpu {
            Some(Ok(engine)) => Ok(engine),
            _ => Engine::load(&package.directory, Device::CPU),
        };
        Ok(Self {
            engine: RwLock::new(engine.map_err(ModelError::Load)?),
            directory: package.directory.clone(),
            version: package.version(),
        })
    }

    pub fn on_gpu(&self) -> bool {
        self.engine
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .device
            == Device::CUDA
    }
}

/// Должна ли эта модель работать на видеокарте. Если карта всё же не подойдёт,
/// модель загрузится в обычную память.
pub fn uses_gpu(package: &ModelPackage) -> bool {
    gpu::is_present(&gpu_folder(package))
}

/// Папка `gpu` с библиотеками видеокарты лежит рядом с папкой `models`.
fn gpu_folder(package: &ModelPackage) -> PathBuf {
    package.directory.join("../../gpu")
}

impl TranslationProvider for OpusModel {
    fn version(&self) -> &str {
        &self.version
    }

    fn portion(&self) -> usize {
        // Видеокарте выгодны большие порции: похожие по длине фразы идут вместе.
        if self.on_gpu() { 512 } else { 128 }
    }

    fn translate(&self, phrases: &[String]) -> Result<Vec<String>, TranslationError> {
        let provider = |error: String| TranslationError::Provider(error.into());
        let error = {
            let engine = self.engine.read().unwrap_or_else(PoisonError::into_inner);
            match engine.translate(phrases) {
                Err(error) if engine.device == Device::CUDA => error,
                result => return result.map_err(provider),
            }
        };
        // Например, игра или браузер заняли всю память видеокарты.
        tracing::warn!(error, "сбой видеокарты, продолжаю на процессоре");
        let mut engine = self.engine.write().unwrap_or_else(PoisonError::into_inner);
        if engine.device == Device::CUDA {
            *engine = Engine::load(&self.directory, Device::CPU).map_err(provider)?;
        }
        engine.translate(phrases).map_err(provider)
    }
}

struct Engine {
    translator: Translator<Tokenizer>,
    device: Device,
}

impl Engine {
    fn load(directory: &Path, device: Device) -> Result<Self, String> {
        let started = Instant::now();
        let tokenizer = Tokenizer::new(directory).map_err(|error| error.to_string())?;
        let copies = if device == Device::CUDA { 1 } else { workers() };
        let config = Config {
            device,
            num_threads_per_replica: 1,
            device_indices: vec![0; copies],
            ..Config::default()
        };
        let translator = Translator::with_tokenizer(directory, tokenizer, &config)
            .map_err(|error| error.to_string())?;
        let engine = Self { translator, device };
        // Часть ошибок видеокарты видна только при первом переводе.
        engine.translate(&["Hello.".to_owned()])?;
        tracing::info!(%device, copies, time = ?started.elapsed(), "модель загружена");
        Ok(engine)
    }

    fn translate(&self, phrases: &[String]) -> Result<Vec<String>, String> {
        // beam_size: сколько вариантов перевода модель сравнивает. На процессоре
        // два вместо четырёх: почти вдвое быстрее, а разница в тексте мала.
        let (beam_size, max_batch_size) = if self.device == Device::CUDA {
            (4, 128)
        } else {
            (2, 32)
        };
        let options = TranslationOptions::<String, String> {
            beam_size,
            max_batch_size,
            max_decoding_length: MAX_TOKENS,
            ..TranslationOptions::default()
        };
        self.translator
            .translate_batch(phrases, &options, None)
            .map(|answers| answers.into_iter().map(|(text, _)| text).collect())
            .map_err(|error| error.to_string())
    }
}

/// Половина потоков процессора: окно и другие программы не должны тормозить.
fn workers() -> usize {
    available_parallelism().map_or(1, NonZero::get).div_ceil(2)
}
