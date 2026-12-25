//! Перевод строк прямо во время игры: сначала память переводов, потом модель.

use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use regex::Regex;
use sha2::{Digest, Sha256};
use thiserror::Error;
use ugt_core::{
    GameId, LIVE_RESOURCE, LocalizationStore, SourceString, StorageError, StringId, VersionId,
};
use ugt_translation::{
    Checker, HISTORY, History, Translated, TranslationError, TranslationProvider, Translator,
    button_word,
};

use crate::ready::Ready;
use crate::server::Answer;

/// Столько модель остаётся в памяти после последнего вопроса.
const KEEP_MODEL: Duration = Duration::from_secs(10 * 60);

/// Числа и теги мод заменяет словами `ZMCZ`, `ZMDZ` и так далее.
static MOD_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"ZM([C-\\])Z").expect("выражение проверено тестами"));
static OUR_LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{#([C-\\])\}").expect("выражение проверено тестами"));

#[derive(Debug, Error)]
pub enum LiveError {
    #[error("в этой игре перевод через мод не установлен")]
    NotInstalled,
    #[error("{0}")]
    Model(String),
    #[error(transparent)]
    Translation(#[from] TranslationError),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

/// Модель, общая с переводом файлов.
pub trait LoadProvider: Send + Sync + 'static {
    fn load(&self) -> Result<Arc<dyn TranslationProvider>, String>;
    fn unload(&self);

    /// Лучшая модель из имеющихся: черновики остальных пора перевести заново.
    fn best(&self) -> Option<String> {
        None
    }
}

pub struct LiveTranslator {
    store: Arc<dyn LocalizationStore>,
    model: Arc<dyn LoadProvider>,
    /// Когда модель понадобилась в последний раз.
    used: Mutex<Option<Instant>>,
    /// Что уже переведено в игре, в которую сейчас играют.
    history: Mutex<Option<(GameId, History)>>,
    /// Готовые переводы игры и установка, для которой они прочитаны.
    ready: Mutex<Option<(String, Arc<Ready>)>>,
}

impl LiveTranslator {
    pub fn new(store: Arc<dyn LocalizationStore>, model: Arc<dyn LoadProvider>) -> Self {
        Self {
            store,
            model,
            used: Mutex::default(),
            history: Mutex::default(),
            ready: Mutex::default(),
        }
    }

    /// Загружает модель заранее, чтобы первая строка в игре не ждала.
    pub fn warm_up(&self) -> Result<(), LiveError> {
        self.load().map(|_| ())
    }

    pub fn translate(&self, game: GameId, text: &str) -> Result<String, LiveError> {
        let Some(installation) = self.store.installation(game)? else {
            return Err(LiveError::NotInstalled);
        };
        let source = MOD_LABEL.replace_all(text, "{#$1}").into_owned();
        if !has_words(&source) {
            return Ok(text.to_owned());
        }
        // Игра могла уже обновиться, но переводы достались моду от этой сборки.
        let version = installation.version;
        if let Some(translation) = self.ready(installation.id, &version)?.find(&source) {
            return Ok(OUR_LABEL.replace_all(&translation, "ZM${1}Z").into_owned());
        }
        let string = SourceString {
            id: StringId {
                resource: LIVE_RESOURCE.to_owned(),
                // Где игра взяла строку, мод не знает, поэтому номером служит
                // сам текст.
                key: format!("{:x}", Sha256::digest(&source)),
            },
            text: source,
            context: None,
        };

        let rules = self.store.rules(game)?;
        let cast = self.store.cast(game)?;
        let checker = Checker {
            cast: &cast,
            rules: &rules,
        };
        let remembered = checker
            .recall(
                &*self.store,
                game,
                std::slice::from_ref(&string),
                &|_| None,
                self.model.best().as_deref(),
            )?
            .pop()
            .flatten();
        let translation = if let Some(known) = remembered {
            known
        } else {
            let model = self.load()?;
            let answer = self
                .ask(&*model, game, &string.text)?
                .filter(|answer| answer.text != string.text);
            let Some(answer) = answer else {
                // Непереведённое в память не попадает.
                return Ok(text.to_owned());
            };
            answer.into_draft(model.version())
        };
        let shown = OUR_LABEL
            .replace_all(&translation.text, "ZM${1}Z")
            .into_owned();
        self.store
            .save_live_translation(game, &version, &string, translation)?;
        Ok(shown)
    }

    /// Переводы, сделанные до запуска игры. Читаются один раз за установку.
    fn ready(&self, installation: String, version: &VersionId) -> Result<Arc<Ready>, LiveError> {
        let mut current = self.ready.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((known, ready)) = &*current
            && *known == installation
        {
            return Ok(Arc::clone(ready));
        }
        let ready = Arc::new(Ready::new(self.store.ready_translations(version)?));
        *current = Some((installation, Arc::clone(&ready)));
        Ok(ready)
    }

    /// Переводит строку, подсказывая модели, что уже переведено в этой игре.
    fn ask(
        &self,
        model: &dyn TranslationProvider,
        game: GameId,
        text: &str,
    ) -> Result<Option<Translated>, LiveError> {
        let mut current = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        let history = match current.take() {
            Some((known, history)) if known == game => history,
            _ => {
                let mut history = History::default();
                let known =
                    self.store
                        .known_translations(game, self.model.best().as_deref(), HISTORY)?;
                for (source, translation) in known {
                    history.add(&source, &translation);
                }
                history
            }
        };
        let title = self.store.game(game)?.title;
        let mut translator = Translator::new(model)
            .in_game(&title, history)
            .with_cast(self.store.cast(game)?)
            .with_rules(self.store.rules(game)?);
        let answer = translator.translate(&[text])?.pop();
        *current = Some((game, translator.into_history()));
        Ok(answer)
    }

    fn load(&self) -> Result<Arc<dyn TranslationProvider>, LiveError> {
        *self.used.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        self.model.load().map_err(LiveError::Model)
    }
}

impl Answer for LiveTranslator {
    fn answer(&self, game: GameId, text: &str) -> Option<String> {
        self.translate(game, text)
            .inspect_err(|error| tracing::warn!(%error, "строка из игры не переведена"))
            .ok()
    }

    fn idle(&self) {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        if used.is_some_and(|used| used.elapsed() > KEEP_MODEL) {
            *used = None;
            self.model.unload();
        }
    }
}

/// Есть ли что переводить: «1920x1080» и «v0.1» остаются как есть.
fn has_words(text: &str) -> bool {
    let text = OUR_LABEL.replace_all(text, "0");
    text.split(|c: char| !c.is_alphabetic())
        .any(|word| word.chars().count() > 1)
        // «C L O S E» тоже слово.
        || button_word(&text).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_sizes_are_not_words() {
        for text in ["{#C}x{#D}", "{#C}v", "100%", "", "A", "{#C}/{#D}"] {
            assert!(!has_words(text), "{text}");
        }
        assert!(has_words("C L O S E"));
        for text in ["OK", "Day {#C}", "Start"] {
            assert!(has_words(text), "{text}");
        }
    }
}
