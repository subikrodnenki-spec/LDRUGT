//! Перевод строк прямо во время игры: сначала память переводов, потом модель.

use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};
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
static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<[^<>]*>").expect("выражение проверено тестами"));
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
    show_window: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl LiveTranslator {
    pub fn new(store: Arc<dyn LocalizationStore>, model: Arc<dyn LoadProvider>) -> Self {
        Self {
            store,
            model,
            used: Mutex::default(),
            history: Mutex::default(),
            ready: Mutex::default(),
            show_window: OnceLock::new(),
        }
    }

    /// Что сделать, если программу откроют второй раз.
    pub fn on_second_start(&self, show_window: impl Fn() + Send + Sync + 'static) {
        if self.show_window.set(Box::new(show_window)).is_err() {
            tracing::warn!("окно уже назначено");
        }
    }

    /// Загружает модель заранее, чтобы первая строка в игре не ждала.
    pub fn warm_up(&self) -> Result<(), LiveError> {
        self.load().map(|_| ())
    }

    pub fn translate(&self, game: GameId, text: &str) -> Result<String, LiveError> {
        let answers = self.translate_all(game, &[text])?;
        Ok(answers
            .into_iter()
            .next()
            .unwrap_or_else(|| text.to_owned()))
    }

    /// Переводит строки, которые мод прислал вместе. Ответов столько же, в том
    /// же порядке. Непереведённая строка возвращается как есть.
    pub fn translate_all(&self, game: GameId, texts: &[&str]) -> Result<Vec<String>, LiveError> {
        let Some(installation) = self.store.installation(game)? else {
            return Err(LiveError::NotInstalled);
        };
        // Игра могла уже обновиться, но переводы достались моду от этой сборки.
        let version = installation.version;
        let ready = self.ready(installation.id, &version)?;
        let mut answers: Vec<String> = texts.iter().map(|text| (*text).to_owned()).collect();
        let mut places = Vec::new();
        let mut strings = Vec::new();
        for (place, text) in texts.iter().enumerate() {
            let source = MOD_LABEL.replace_all(text, "{#$1}").into_owned();
            if !has_words(&source) || is_being_typed(&source) {
                continue;
            }
            if let Some(translation) = ready.find(&source) {
                answers[place] = with_mod_labels(&translation);
                continue;
            }
            places.push(place);
            strings.push(SourceString {
                id: StringId {
                    resource: LIVE_RESOURCE.to_owned(),
                    // Где игра взяла строку, мод не знает, поэтому номером
                    // служит сам текст.
                    key: format!("{:x}", Sha256::digest(&source)),
                },
                text: source,
                context: None,
            });
        }
        if strings.is_empty() {
            return Ok(answers);
        }

        let rules = self.store.rules(game)?;
        let cast = self.store.cast(game)?;
        let checker = Checker {
            cast: &cast,
            rules: &rules,
        };
        let best = self.model.best();
        let mut translations =
            checker.recall(&*self.store, game, &strings, &|_| None, best.as_deref())?;
        let unknown: Vec<usize> = (0..strings.len())
            .filter(|index| translations[*index].is_none())
            .collect();
        if !unknown.is_empty() {
            let model = self.load()?;
            let sources: Vec<&str> = unknown
                .iter()
                .map(|index| strings[*index].text.as_str())
                .collect();
            for (index, answer) in unknown.iter().zip(self.insist(&*model, game, &sources)?) {
                // Непереведённое в память не попадает.
                if answer.text != strings[*index].text {
                    translations[*index] = Some(answer.into_draft(model.version()));
                }
            }
        }
        for ((place, string), translation) in places.into_iter().zip(&strings).zip(translations) {
            if let Some(translation) = translation {
                answers[place] = with_mod_labels(&translation.text);
                self.store
                    .save_live_translation(game, &version, string, translation)?;
            }
        }
        Ok(answers)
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

    /// Мод запоминает ответ навсегда, поэтому строка, оставшаяся английской,
    /// переводится ещё раз отдельно от соседних, а потом по частям.
    fn insist(
        &self,
        model: &dyn TranslationProvider,
        game: GameId,
        texts: &[&str],
    ) -> Result<Vec<Translated>, LiveError> {
        let is_left =
            |text: &str, answer: &Translated| answer.issue.is_some() && answer.text == *text;
        let mut answers = self.ask(model, game, texts)?;
        for (text, answer) in texts.iter().zip(&mut answers) {
            if is_left(text, answer)
                && let Some(second) = self.ask(model, game, &[text])?.pop()
            {
                *answer = second;
            }
            if is_left(text, answer) && text.trim().contains('\n') {
                let parts: Vec<&str> = text.split('\n').collect();
                let parts = self.ask(model, game, &parts)?;
                answer.issue = parts.iter().find_map(|part| part.issue);
                let parts: Vec<_> = parts.into_iter().map(|part| part.text).collect();
                answer.text = parts.join("\n");
            }
        }
        Ok(answers)
    }

    /// Переводит строки, подсказывая модели, что уже переведено в этой игре.
    /// Пока модель думает, другие вопросы мода не ждут.
    fn ask(
        &self,
        model: &dyn TranslationProvider,
        game: GameId,
        texts: &[&str],
    ) -> Result<Vec<Translated>, LiveError> {
        let title = self.store.game(game)?.title;
        let mut translator = Translator::new(model)
            .in_game(&title, self.history(game)?)
            .with_cast(self.store.cast(game)?)
            .with_rules(self.store.rules(game)?);
        let answers = translator.translate(texts)?;
        let mut current = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((known, history)) = &mut *current
            && *known == game
        {
            for (source, answer) in texts.iter().zip(&answers) {
                if answer.issue.is_none() && answer.text != *source {
                    history.add(source, &answer.text);
                }
            }
        }
        Ok(answers)
    }

    /// Всё, что уже переведено в этой игре.
    fn history(&self, game: GameId) -> Result<History, LiveError> {
        let mut current = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((known, history)) = &*current
            && *known == game
        {
            return Ok(history.clone());
        }
        let mut history = History::default();
        let known = self
            .store
            .known_translations(game, self.model.best().as_deref(), HISTORY)?;
        for (source, translation) in known {
            history.add(&source, &translation);
        }
        *current = Some((game, history.clone()));
        Ok(history)
    }

    fn load(&self) -> Result<Arc<dyn TranslationProvider>, LiveError> {
        *self.used.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        self.model.load().map_err(LiveError::Model)
    }
}

impl Answer for LiveTranslator {
    fn answer(&self, game: GameId, texts: &[&str]) -> Vec<Option<String>> {
        let error = match self.translate_all(game, texts) {
            Ok(answers) => return answers.into_iter().map(Some).collect(),
            Err(error) => error,
        };
        tracing::warn!(%error, count = texts.len(), "строки из игры не переведены");
        // Из-за одной строки остальные не должны остаться без перевода.
        if texts.len() == 1 || matches!(error, LiveError::NotInstalled | LiveError::Model(_)) {
            return vec![None; texts.len()];
        }
        texts
            .iter()
            .map(|text| self.translate(game, text).ok())
            .collect()
    }

    fn idle(&self) {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        if used.is_some_and(|used| used.elapsed() > KEEP_MODEL) {
            *used = None;
            self.model.unload();
        }
    }

    fn show(&self) -> bool {
        let show_window = self.show_window.get();
        show_window.inspect(|show| show()).is_some()
    }
}

fn with_mod_labels(text: &str) -> String {
    OUR_LABEL.replace_all(text, "ZM${1}Z").into_owned()
}

/// Есть ли что переводить: «1920x1080» и «v0.1» остаются как есть.
fn has_words(text: &str) -> bool {
    let text = OUR_LABEL.replace_all(text, "0");
    text.split(|c: char| !c.is_alphabetic())
        .any(|word| word.chars().count() > 1)
        // «C L O S E» тоже слово.
        || button_word(&text).is_some()
}

/// Игрок печатает имя: в конце стоит мигающий курсор. Переводить это нельзя,
/// иначе «Test» превратится в «Тест» прямо под руками.
fn is_being_typed(text: &str) -> bool {
    let text = TAG.replace_all(text, "");
    text.trim_end().ends_with('|') && text.matches('|').count() == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_with_a_cursor_is_being_typed() {
        for text in ["Test|", "Test<color=#{#C}ff>|</color>", "My name |"] {
            assert!(is_being_typed(text), "{text}");
        }
        for text in ["Yes | No", "| Start |", "Test", ""] {
            assert!(!is_being_typed(text), "{text}");
        }
    }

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
