//! Перевод строк игры. Модель заменяема: она скрыта за [`TranslationProvider`].

mod braces;
mod cast;
mod check;
mod colors;
mod gender;
mod japanese;
mod lines;
mod markup;
mod pauses;
mod phrase;
mod polish;
mod rules;
mod shout;
mod speaker;
mod whole;
mod world;

use std::collections::HashMap;
use std::error::Error;
use std::sync::atomic::AtomicBool;
use std::sync::{PoisonError, RwLock};

use thiserror::Error;
use ugt_core::layout::Room;
use ugt_core::{Cast, NameTag, Origin, ReviewStatus, Rules, StoredTranslation};

pub use cast::find_characters;
pub use check::{Issue, check, check_human};
pub use gender::is_fixed;
pub use lines::{HISTORY, History, LineRequest, Previous};
use phrase::Part;
pub use polish::common as button_word;
pub use rules::{Checker, fits, has_term};
use shout::Names;
pub use shout::loud;
use speaker::Speakers;
use whole::Work;
pub use world::find_terms;

#[derive(Debug, Error)]
pub enum TranslationError {
    #[error("модель перевода остановилась с ошибкой: {0}")]
    Provider(Box<dyn Error + Send + Sync>),
    #[error("модель вернула {received} фраз вместо {expected}")]
    WrongCount { expected: usize, received: usize },
}

/// Переводчик на русский. С английского переводят все модели, а с японского
/// только те, что понимают строки целиком.
pub trait TranslationProvider: Send + Sync {
    /// Название и версия: записываются рядом с каждым переводом.
    fn version(&self) -> &str;

    /// `false`, если модель сломалась и её нужно загрузить заново.
    fn is_working(&self) -> bool {
        true
    }

    /// Сколько строк переводить по фразам за один раз. После каждой порции
    /// перевод сохраняется и его можно отменить, поэтому это секунды работы.
    fn portion(&self) -> usize {
        128
    }

    /// Переводит фразы. Ответов столько же, сколько вопросов, в том же порядке.
    fn translate(&self, phrases: &[String]) -> Result<Vec<String>, TranslationError>;

    /// Умеет ли модель переводить строки целиком. Тогда по фразам переводится
    /// только то, с чем она не справилась.
    fn lines(&self) -> Option<&dyn LineProvider> {
        None
    }
}

/// Большая модель, которая понимает теги и соседние строки.
///
/// `stop` просит бросить работу: ответ после этого уже никому не нужен.
pub trait LineProvider: Sync {
    /// Сколько просьб выгодно держать в работе одновременно.
    fn parallel(&self) -> usize {
        1
    }

    /// Столько ответов, сколько в просьбе строк. Если модель ответила не так,
    /// как её просили, ответы пустые.
    fn translate_lines(
        &self,
        request: &LineRequest,
        stop: &AtomicBool,
    ) -> Result<Vec<String>, TranslationError>;

    /// Отвечает на любой вопрос об игре. `length` ограничивает длину ответа.
    /// Пустой ответ означает, что модель так не умеет.
    fn ask(
        &self,
        _instructions: &str,
        _question: &str,
        _length: usize,
        _stop: &AtomicBool,
    ) -> Result<String, TranslationError> {
        Ok(String::new())
    }
}

/// Строка игры вместе с тем, что о ней известно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line<'a> {
    pub text: &'a str,
    /// Строки одной сцены стоят рядом и помогают понять друг друга.
    pub scene: &'a str,
    /// Имя того, кто это говорит.
    pub speaker: Option<&'a str>,
    /// Готовый перевод. Такая строка нужна только как подсказка для соседних.
    pub known: Option<&'a str>,
    /// Прежний перевод, который не понравился пользователю.
    pub rejected: Option<&'a str>,
    /// Место строки на экране, если оно известно.
    pub room: Option<Room>,
}

impl<'a> Line<'a> {
    #[must_use]
    pub const fn new(text: &'a str) -> Self {
        Self {
            text,
            scene: "",
            speaker: None,
            known: None,
            rejected: None,
            room: None,
        }
    }
}

/// Чего хочет пользователь, пока идёт перевод.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Continue,
    /// Закончить начатое и больше ничего не переводить.
    Finish,
    /// Бросить сразу.
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Translated {
    pub text: String,
    pub issue: Option<Issue>,
}

impl Translated {
    /// Черновик этой модели для базы.
    #[must_use]
    pub fn into_draft(self, model: &str) -> StoredTranslation {
        StoredTranslation {
            text: self.text,
            issue: self.issue.map(|issue| issue.describe().to_owned()),
            model: Some(model.to_owned()),
            origin: Origin::Model,
            status: ReviewStatus::Draft,
        }
    }
}

/// Переводит строки, помня уже переведённые фразы: в играх они часто повторяются.
pub struct Translator<'a> {
    provider: &'a dyn TranslationProvider,
    known: HashMap<String, String>,
    game: String,
    history: History,
    cast: Cast,
    rules: Rules,
    names: Names,
}

impl<'a> Translator<'a> {
    #[must_use]
    pub fn new(provider: &'a dyn TranslationProvider) -> Self {
        Self {
            provider,
            known: HashMap::new(),
            game: String::new(),
            history: History::default(),
            cast: Cast::default(),
            rules: Rules::default(),
            names: Names::default(),
        }
    }

    /// Подсказывает модели, что это за игра и что в ней уже переведено.
    #[must_use]
    pub fn in_game(mut self, title: &str, history: History) -> Self {
        title.clone_into(&mut self.game);
        self.history = history;
        self
    }

    /// Подсказывает, кто есть в игре: по этому выбирается род.
    #[must_use]
    pub fn with_cast(mut self, cast: Cast) -> Self {
        self.cast = cast;
        self
    }

    /// Словарь и допустимая длина строк.
    #[must_use]
    pub fn with_rules(mut self, rules: Rules) -> Self {
        self.rules = rules;
        self
    }

    /// Всё, что переведено в этой игре, вместе с новыми строками.
    #[must_use]
    pub fn into_history(self) -> History {
        self.history
    }

    /// Переводит строки. Ответов столько же, сколько строк, в том же порядке.
    /// Если перевести строку не удалось, возвращается оригинал с отметкой.
    pub fn translate(&mut self, sources: &[&str]) -> Result<Vec<Translated>, TranslationError> {
        let lines: Vec<_> = sources.iter().map(|text| Line::new(text)).collect();
        let mut results = vec![None; sources.len()];
        self.translate_all(&lines, &mut |ready| {
            for (index, translated) in ready {
                results[index] = Some(translated);
            }
            Wish::Continue
        })?;
        Ok(results.into_iter().flatten().collect())
    }

    /// Переводит все строки, у которых ещё нет перевода. `ready` получает номера
    /// и переводы по мере готовности, порядок может быть любым. Пока готовых
    /// нет, он тоже вызывается, чтобы вовремя заметить отмену.
    pub fn translate_all(
        &mut self,
        lines: &[Line<'_>],
        ready: &mut dyn FnMut(Vec<(usize, Translated)>) -> Wish,
    ) -> Result<(), TranslationError> {
        // Быстрая модель имён не понимает, у неё они остаются как были.
        let has_names = lines.iter().any(|line| NameTag::find(line.text).is_some());
        if self.provider.lines().is_none() || !has_names {
            return self.translate_bare(lines, ready);
        }
        let mut speakers = Speakers::find(lines, &self.cast, &self.rules);
        let unknown = std::mem::take(&mut speakers.unknown);
        let names: Vec<_> = unknown.iter().map(|name| Line::new(name)).collect();
        let mut wish = Wish::Continue;
        self.translate_bare(&names, &mut |batch| {
            for (index, translated) in batch {
                speakers.add(unknown[index], translated);
            }
            wish = ready(Vec::new());
            wish
        })?;
        if wish != Wish::Continue {
            return Ok(());
        }
        let bare: Vec<_> = lines.iter().map(speaker::bare).collect();
        self.translate_bare(&bare, &mut |batch| {
            let restored = batch.into_iter().map(|(index, translated)| {
                (index, speakers.restore(lines[index].text, translated))
            });
            ready(restored.collect())
        })
    }

    /// То же для реплик, в которых имён говорящих уже нет.
    fn translate_bare(
        &mut self,
        lines: &[Line<'_>],
        ready: &mut dyn FnMut(Vec<(usize, Translated)>) -> Wish,
    ) -> Result<(), TranslationError> {
        if lines.iter().any(|line| shout::is_shout(line.text)) {
            self.names = Names::find(lines, &self.cast);
        }
        let (mut wanted, repeats) = whole::distinct(lines);
        let keys: Vec<_> = wanted
            .extract_if(.., |index| lines::is_key(lines[*index].text))
            .collect();
        let mut ready = |mut batch: Vec<(usize, Translated)>| {
            let copies: Vec<_> = batch
                .iter()
                .filter_map(|(index, translated)| Some((repeats.get(index)?, translated)))
                .flat_map(|(copies, text)| copies.iter().map(|copy| (*copy, text.clone())))
                .collect();
            batch.extend(copies);
            ready(batch)
        };
        if !keys.is_empty() {
            let same = |index: usize| Translated {
                text: lines[index].text.to_owned(),
                issue: None,
            };
            let batch = keys.into_iter().map(|index| (index, same(index))).collect();
            if ready(batch) != Wish::Continue {
                return Ok(());
            }
        }
        let can_read_japanese = self.provider.lines().is_some();
        let foreign: Vec<_> = wanted
            .extract_if(.., |index| {
                !can_read_japanese && japanese::is_japanese(lines[*index].text)
            })
            .map(|index| {
                let left = Translated {
                    text: lines[index].text.to_owned(),
                    issue: Some(Issue::LeftoverJapanese),
                };
                (index, left)
            })
            .collect();
        if !foreign.is_empty() && ready(foreign) != Wish::Continue {
            return Ok(());
        }
        if let Some(provider) = self.provider.lines() {
            let mut simple = Vec::new();
            let mut left = Vec::new();
            // Одни числа и знаки: просить модель не о чем.
            let mut empty = Vec::new();
            for index in wanted {
                let source = lines[index].text;
                let known = if lines::is_foreign(source) {
                    Some(source.to_owned())
                } else {
                    rules::whole_term(&self.rules.terms, source)
                        .or_else(|| self.short(&lines[index]))
                        .or_else(|| polish::common(source))
                        .or_else(|| japanese::common(source))
                        .or_else(|| rules::whole_term(&self.rules.found, source))
                };
                match known {
                    Some(text) => simple.push((index, Translated { text, issue: None })),
                    None if phrase::split(source).iter().any(Part::is_phrase) => left.push(index),
                    None => empty.push(index),
                }
            }
            if !simple.is_empty() && ready(simple) != Wish::Continue {
                return Ok(());
            }
            let history = RwLock::new(std::mem::take(&mut self.history));
            let work = Work {
                provider,
                game: &self.game,
                checker: Checker {
                    cast: &self.cast,
                    rules: &self.rules,
                },
                lines,
                names: &self.names,
                history: &history,
            };
            let outcome = work.run_twice(&left, &mut ready);
            self.history = history.into_inner().unwrap_or_else(PoisonError::into_inner);
            let outcome = outcome?;
            if outcome.wish != Wish::Continue {
                return Ok(());
            }
            wanted = outcome.failed;
            wanted.extend(empty);
        }
        for portion in wanted.chunks(self.provider.portion().max(1)) {
            let sources: Vec<_> = portion.iter().map(|index| lines[*index].text).collect();
            let mut translated = self.translate_phrases(&sources)?;
            let checker = Checker {
                cast: &self.cast,
                rules: &self.rules,
            };
            for (index, translated) in portion.iter().zip(&mut translated) {
                let line = &lines[*index];
                if translated.issue.is_none() && translated.text != line.text {
                    translated.issue =
                        checker.issue(line.text, line.speaker, line.room, &translated.text);
                }
            }
            if ready(portion.iter().copied().zip(translated).collect()) != Wish::Continue {
                break;
            }
        }
        Ok(())
    }

    /// Короткий перевод надписи, если места мало и пользователь не записал в
    /// словарь своего слова.
    fn short(&self, line: &Line<'_>) -> Option<String> {
        line.room.filter(|room| room.rows == 1)?;
        let translation = polish::short(line.text)?;
        let has_own_word =
            (self.rules.terms.iter()).any(|term| rules::has_term(line.text, &term.source));
        (!has_own_word).then_some(translation)
    }

    fn translate_phrases(&mut self, sources: &[&str]) -> Result<Vec<Translated>, TranslationError> {
        let mut lines: Vec<Vec<Part>> = sources.iter().map(|text| phrase::split(text)).collect();
        self.learn(&lines)?;

        // Фразы, где модель потеряла переменную, переводятся ещё раз по частям.
        for parts in &mut lines {
            let pieces = std::mem::take(parts)
                .into_iter()
                .flat_map(|part| match part {
                    Part::Phrase(phrase) if self.assemble(&phrase).is_none() => {
                        phrase.into_pieces()
                    }
                    other => vec![other],
                });
            *parts = pieces.collect();
        }
        self.learn(&lines)?;

        Ok(sources
            .iter()
            .zip(lines)
            .map(|(source, parts)| self.finish(source, parts))
            .collect())
    }

    /// Переводит все ещё не известные фразы.
    fn learn(&mut self, lines: &[Vec<Part>]) -> Result<(), TranslationError> {
        let mut unknown = Vec::new();
        for part in lines.iter().flatten() {
            if let Part::Phrase(phrase) = part
                && !self.known.contains_key(&phrase.text)
            {
                let ready = polish::common(&phrase.text);
                if ready.is_none() {
                    unknown.push(phrase.text.clone());
                }
                self.known
                    .insert(phrase.text.clone(), ready.unwrap_or_default());
            }
        }
        if unknown.is_empty() {
            return Ok(());
        }
        let prepared: Vec<_> = unknown
            .iter()
            .map(|text| polish::prepare(&self.names.quiet(text)))
            .collect();
        let answers = self.provider.translate(&prepared)?;
        if answers.len() != unknown.len() {
            return Err(TranslationError::WrongCount {
                expected: unknown.len(),
                received: answers.len(),
            });
        }
        for (source, answer) in unknown.into_iter().zip(answers) {
            let mut translation = polish::match_source(&source, &answer);
            if check::stutters(&source, &translation) {
                translation.clear();
            }
            self.known.insert(source, translation);
        }
        Ok(())
    }

    /// Перевод фразы с возвращёнными на место переменными.
    fn assemble(&self, phrase: &phrase::Phrase) -> Option<String> {
        let translation = self
            .known
            .get(&phrase.text)
            .filter(|text| !text.is_empty())?;
        phrase.restore(translation)
    }

    fn finish(&self, source: &str, parts: Vec<Part>) -> Translated {
        let mut text = String::new();
        let mut complete = true;
        for part in parts {
            match part {
                Part::Keep(kept) | Part::Code(kept) => text.push_str(&kept),
                Part::Phrase(phrase) => match self.assemble(&phrase) {
                    Some(translation) => {
                        // Между японскими предложениями пробела нет.
                        if text.ends_with(['.', '!', '?', '…', ','])
                            && japanese::is_japanese(source)
                        {
                            text.push(' ');
                        }
                        text.push_str(&shout::raise(source, translation));
                    }
                    None => {
                        complete = false;
                        text.push_str(&phrase.restore(&phrase.text).unwrap_or_default());
                    }
                },
            }
        }
        let issue = check(source, &text).or((!complete).then_some(Issue::left_from(source)));
        if issue.is_some_and(Issue::is_fatal) {
            text = source.to_owned();
        }
        Translated { text, issue }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// Отвечает по таблице и запоминает, о чём спрашивали.
    struct Fake {
        answers: HashMap<&'static str, &'static str>,
        asked: Mutex<Vec<String>>,
    }

    impl Fake {
        fn new(answers: &[(&'static str, &'static str)]) -> Self {
            Self {
                answers: answers.iter().copied().collect(),
                asked: Mutex::default(),
            }
        }
    }

    impl TranslationProvider for Fake {
        fn version(&self) -> &str {
            "проверка"
        }

        fn translate(&self, phrases: &[String]) -> Result<Vec<String>, TranslationError> {
            self.asked
                .lock()
                .expect("никто не паниковал")
                .extend_from_slice(phrases);
            Ok(phrases
                .iter()
                .map(|text| (*self.answers.get(text.as_str()).unwrap_or(&"")).to_owned())
                .collect())
        }
    }

    #[test]
    fn line_is_translated_by_sentences_and_repeats_are_asked_once() {
        let fake = Fake::new(&[
            ("Hello, [1]!", "Привет, [1]!"),
            ("How are you?", "Как дела?"),
        ]);
        let mut translator = Translator::new(&fake);
        let result = translator
            .translate(&[
                "\\c[2]Hello, \\N[1]! How are you?\\c[0]",
                "How are you?",
                "Yes.",
            ])
            .expect("перевод готов");
        assert_eq!(result[0].text, "\\c[2]Привет, \\N[1]! Как дела?\\c[0]");
        assert_eq!(result[1].text, "Как дела?");
        assert_eq!(result[2].text, "Да.");
        assert!(result.iter().all(|line| line.issue.is_none()));
        assert_eq!(fake.asked.lock().expect("никто не паниковал").len(), 2);
    }

    #[test]
    fn lost_variable_is_saved_by_translating_in_pieces() {
        let fake = Fake::new(&[
            ("Give [1] to Bob", "Отдай Бобу"),
            ("Give", "Отдай"),
            ("to Bob", "Бобу"),
        ]);
        let result = Translator::new(&fake)
            .translate(&["Give {item} to Bob"])
            .expect("перевод готов");
        assert_eq!(result[0].text, "Отдай {item} бобу");
        assert_eq!(result[0].issue, None);
    }

    #[test]
    fn untranslated_sentence_does_not_disappear() {
        let fake = Fake::new(&[
            ("Hello.", "Привет."),
            ("It is a play.", "Нет-бла-бла-бла-бла-бла."),
        ]);
        let result = Translator::new(&fake)
            .translate(&["Hello. It is a play. (Unknown) Hello."])
            .expect("перевод готов");
        assert_eq!(result[0].text, "Привет. It is a play. (Unknown) Привет.");
        assert_eq!(result[0].issue, Some(Issue::LeftoverEnglish));
    }

    /// Понимает строки целиком, но теряет теги, если строк несколько.
    struct Whole(Fake);

    impl TranslationProvider for Whole {
        fn version(&self) -> &str {
            "проверка"
        }

        fn translate(&self, phrases: &[String]) -> Result<Vec<String>, TranslationError> {
            self.0.translate(phrases)
        }

        fn lines(&self) -> Option<&dyn LineProvider> {
            Some(self)
        }
    }

    impl LineProvider for Whole {
        fn translate_lines(
            &self,
            request: &LineRequest,
            _stop: &AtomicBool,
        ) -> Result<Vec<String>, TranslationError> {
            let mut answers = self.0.translate(&request.lines)?;
            if request.lines.len() > 1 || !request.examples.is_empty() {
                for answer in &mut answers {
                    *answer = answer.replace("<b>", "");
                }
            }
            Ok(answers)
        }
    }

    #[test]
    fn line_spoiled_by_examples_is_asked_without_them() {
        let whole = Whole(Fake::new(&[(
            "Deal <b>5 Damage</b>",
            "Нанесите <b>5 урона</b>",
        )]));
        let mut history = History::default();
        history.add("Deal Damage", "Нанесите урон");
        let result = Translator::new(&whole)
            .in_game("Игра", history)
            .translate(&["Deal <b>5 Damage</b>"])
            .expect("перевод готов");
        assert_eq!(result[0].text, "Нанесите <b>5 урона</b>");
        assert_eq!(result[0].issue, None);
    }

    /// Обе модели видят обычные буквы, а игра получает снова заглавные.
    #[test]
    fn shout_is_translated_as_an_ordinary_line() {
        let answers = [
            ("Do not open <b>the door</b>!", "Не открывай <b>дверь</b>!"),
            ("Do not open", "Не открывай"),
            ("The door", "дверь"),
        ];
        let source = "DO NOT OPEN <b>THE DOOR</b>!";
        let whole = Whole(Fake::new(&answers));
        let fast = Fake::new(&answers[1..]);
        let providers: [&dyn TranslationProvider; 2] = [&whole, &fast];
        for provider in providers {
            let result = Translator::new(provider)
                .translate(&[source])
                .expect("перевод готов");
            assert_eq!(result[0].text, "НЕ ОТКРЫВАЙ <b>ДВЕРЬ</b>!");
            assert_eq!(result[0].issue, None);
        }
    }

    /// Рядом с другими строками модель иногда просто повторяет имя.
    #[test]
    fn line_left_in_english_is_asked_once_more() {
        struct Copies(Mutex<usize>);
        impl TranslationProvider for Copies {
            fn version(&self) -> &str {
                "проверка"
            }
            fn translate(&self, phrases: &[String]) -> Result<Vec<String>, TranslationError> {
                Ok(phrases.to_vec())
            }
            fn lines(&self) -> Option<&dyn LineProvider> {
                Some(self)
            }
        }
        impl LineProvider for Copies {
            fn translate_lines(
                &self,
                request: &LineRequest,
                _: &AtomicBool,
            ) -> Result<Vec<String>, TranslationError> {
                let mut asked = self.0.lock().expect("никто не паниковал");
                *asked += 1;
                let answer = if *asked > 1 {
                    "Ползучий человек"
                } else {
                    "Crawling Man"
                };
                Ok(vec![answer.to_owned(); request.lines.len()])
            }
        }
        let result = Translator::new(&Copies(Mutex::default()))
            .translate(&["Crawling Man", "Crawling Man"])
            .expect("перевод готов");
        for line in result {
            assert_eq!(line.text, "Ползучий человек");
            assert_eq!(line.issue, None);
        }
    }

    #[test]
    fn whole_lines_get_a_second_chance_and_then_go_by_phrases() {
        let whole = Whole(Fake::new(&[
            ("Deal <b>5 Damage</b>", "Нанесите <b>5 урона</b>"),
            ("Swipe", "Взмах"),
            ("<b>Hard</b> line", "Без тегов"),
            ("Hard[1] line", "Трудная[1] строка"),
        ]));
        let mut translator = Translator::new(&whole).in_game("Игра", History::default());
        let result = translator
            .translate(&[
                "Deal <b>5 Damage</b>",
                "Swipe",
                "<b>Hard</b> line",
                "Español",
                "Swipe",
                "Yes",
            ])
            .expect("перевод готов");
        let texts: Vec<_> = result.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Нанесите <b>5 урона</b>",
                "Взмах",
                "<b>Трудная</b> строка",
                "Español",
                "Взмах",
                "Да"
            ]
        );
    }

    /// Быстрая модель японского не знает и ответила бы выдумкой.
    #[test]
    fn japanese_goes_only_to_the_model_that_reads_lines() {
        let answers = [("勇者よ、行け！", "Ступай, герой!")];
        let fast = Fake::new(&answers);
        let result = Translator::new(&fast)
            .translate(&["勇者よ、行け！"])
            .expect("перевод готов");
        assert_eq!(result[0].text, "勇者よ、行け！");
        assert_eq!(result[0].issue, Some(Issue::LeftoverJapanese));
        assert!(fast.asked.lock().expect("никто не паниковал").is_empty());

        let whole = Whole(Fake::new(&answers));
        let result = Translator::new(&whole)
            .translate(&["勇者よ、行け！", "セーブ"])
            .expect("перевод готов");
        let texts: Vec<_> = result.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["Ступай, герой!", "Сохранить"]);
        assert!(result.iter().all(|line| line.issue.is_none()));
    }

    /// Имя говорящего модель видит отдельно, и оно везде одинаковое.
    #[test]
    fn names_inside_lines_are_translated_apart() {
        let whole = Whole(Fake::new(&[
            ("Cook", "Повар"),
            ("Hello there!", "Привет!"),
            ("Go away.", "Уходи."),
        ]));
        let lines = [
            Line::new("\\n<Cook>Hello there!"),
            Line::new("\\n<Cook>Go away."),
            Line::new("\\n<\\N[1]>Go away."),
            Line {
                known: Some("\\n<Энн>Да."),
                ..Line::new("\\n<Ann>Yes.")
            },
            Line::new("\\n<Ann>Go away."),
        ];
        let mut texts = vec![String::new(); lines.len()];
        Translator::new(&whole)
            .translate_all(&lines, &mut |batch| {
                for (index, translated) in batch {
                    assert_eq!(translated.issue, None);
                    texts[index] = translated.text;
                }
                Wish::Continue
            })
            .expect("перевод готов");
        assert_eq!(
            texts,
            [
                "\\n<Повар>Привет!",
                "\\n<Повар>Уходи.",
                "\\n<\\N[1]>Уходи.",
                "",
                "\\n<Энн>Уходи."
            ]
        );
    }

    #[test]
    fn japanese_line_is_saved_by_translating_its_sentences() {
        let whole = Whole(Fake::new(&[
            ("王様が来た！", "Пришёл король!"),
            ("逃げろ。", "Беги."),
        ]));
        let result = Translator::new(&whole)
            .translate(&["\\c[2]王様が来た！逃げろ。"])
            .expect("перевод готов");
        assert_eq!(result[0].text, "\\c[2]Пришёл король! Беги.");
        assert_eq!(result[0].issue, None);
    }

    #[test]
    fn untranslated_line_stays_original_and_is_marked() {
        let fake = Fake::new(&[]);
        let result = Translator::new(&fake)
            .translate(&["Hello, %1!"])
            .expect("перевод готов");
        assert_eq!(result[0].text, "Hello, %1!");
        assert!(result[0].issue.is_some());
    }
}
