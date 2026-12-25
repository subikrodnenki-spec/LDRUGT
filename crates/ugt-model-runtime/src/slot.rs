use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use ugt_translation::TranslationProvider;

use crate::{LlamaModel, ModelError, ModelPackage, OpusModel, Pace, SMART};

/// Дольше одна строка не переводится.
const ONE_LINE: Duration = Duration::from_secs(10);

/// Держит модель в памяти только пока она нужна.
#[derive(Default)]
pub struct ModelSlot(Mutex<Option<Loaded>>);

struct Loaded {
    package: ModelPackage,
    pace: Pace,
    model: Arc<dyn TranslationProvider>,
}

impl Loaded {
    /// Модель, которая переводит целую игру, прерывать нельзя: строку из
    /// запущенной игры она переведёт заодно. А перевод целой игры подождёт,
    /// пока закончится одна строка.
    fn is_busy(&self, wanted: Pace) -> bool {
        let is_used = || Arc::strong_count(&self.model) > 1;
        if wanted == Pace::Live {
            return is_used();
        }
        let started = Instant::now();
        while is_used() && started.elapsed() < ONE_LINE {
            thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

impl ModelSlot {
    /// Загружает модель, если в памяти её ещё нет. Прежняя при этом уходит.
    /// Если та же модель занята другой работой, она останется с её настройками.
    pub fn get(
        &self,
        package: &ModelPackage,
        booster: Option<&ModelPackage>,
        pace: Pace,
    ) -> Result<Arc<dyn TranslationProvider>, ModelError> {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(loaded) = &*slot
            && loaded.package == *package
            && loaded.model.is_working()
            && (loaded.pace == pace || package.manifest.name != SMART.name || loaded.is_busy(pace))
        {
            return Ok(Arc::clone(&loaded.model));
        }
        // Две модели сразу могут не поместиться в видеокарту.
        *slot = None;
        let model: Arc<dyn TranslationProvider> = if package.manifest.name == SMART.name {
            Arc::new(LlamaModel::load(package, booster, pace)?)
        } else {
            Arc::new(OpusModel::load(package)?)
        };
        *slot = Some(Loaded {
            package: package.clone(),
            pace,
            model: Arc::clone(&model),
        });
        Ok(model)
    }

    pub fn unload(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}
