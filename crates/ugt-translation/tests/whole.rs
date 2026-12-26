//! Перевод большими просьбами с ненастоящей моделью: порядок, повторы, отмена
//! и подсказки о роде.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ugt_core::{Cast, Character, Gender, Rules, Term};
use ugt_translation::{
    History, Issue, Line, LineProvider, LineRequest, Translated, TranslationError,
    TranslationProvider, Translator, Wish,
};

type Answer = Result<Vec<String>, TranslationError>;
type Reply = dyn Fn(&LineRequest, &AtomicBool) -> Answer + Send + Sync;

struct Model {
    reply: Box<Reply>,
    parallel: usize,
    requests: Mutex<Vec<LineRequest>>,
}

impl Model {
    fn new(
        parallel: usize,
        reply: impl Fn(&LineRequest, &AtomicBool) -> Answer + Send + Sync + 'static,
    ) -> Self {
        Self {
            reply: Box::new(reply),
            parallel,
            requests: Mutex::default(),
        }
    }

    fn requests(&self) -> Vec<LineRequest> {
        self.requests.lock().expect("никто не паниковал").clone()
    }
}

impl TranslationProvider for Model {
    fn version(&self) -> &str {
        "проверка"
    }

    fn translate(&self, phrases: &[String]) -> Answer {
        Ok(vec![String::new(); phrases.len()])
    }

    fn lines(&self) -> Option<&dyn LineProvider> {
        Some(self)
    }
}

impl LineProvider for Model {
    fn parallel(&self) -> usize {
        self.parallel
    }

    fn translate_lines(&self, request: &LineRequest, stop: &AtomicBool) -> Answer {
        self.requests
            .lock()
            .expect("никто не паниковал")
            .push(request.clone());
        (self.reply)(request, stop)
    }
}

/// «Line 5» превращается в «Строка 5».
fn plain(request: &LineRequest) -> Vec<String> {
    request
        .lines
        .iter()
        .map(|line| line.replace("Line", "Строка"))
        .collect()
}

fn numbered(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("Line {index}")).collect()
}

fn lines(texts: &[String]) -> Vec<Line<'_>> {
    texts.iter().map(|text| Line::new(text)).collect()
}

fn rin() -> Cast {
    Cast {
        hero: Some(Gender::Man),
        characters: vec![Character {
            name: "Rin".to_owned(),
            translation: Some("Рин".to_owned()),
            gender: Some(Gender::Woman),
            by_user: false,
        }],
    }
}

#[test]
fn every_line_gets_its_own_translation_once() {
    let mut texts: Vec<String> = (0..500).map(|i| format!("Line {}", i % 400)).collect();
    texts.push("Español".to_owned());
    texts.push("12".to_owned());
    let mut lines = lines(&texts);
    lines[450].known = Some("Готовая 50");
    let model = Model::new(6, |request, _| {
        // Ответы приходят не по порядку.
        let first = request.lines[0].len() as u64;
        std::thread::sleep(Duration::from_millis(first % 3));
        Ok(plain(request))
    });
    let mut results: Vec<Vec<Translated>> = vec![Vec::new(); lines.len()];
    Translator::new(&model)
        .translate_all(&lines, &mut |batch| {
            for (index, translated) in batch {
                results[index].push(translated);
            }
            Wish::Continue
        })
        .expect("перевод готов");
    for (index, result) in results.iter().enumerate() {
        match index {
            450 => assert!(result.is_empty(), "готовая строка не переводится"),
            0..500 => {
                let [only] = &result[..] else {
                    panic!("{index}: {result:?}")
                };
                assert_eq!(only.text, format!("Строка {}", index % 400));
            }
            _ => assert_eq!(result[0].text, texts[index]),
        }
    }
    let asked: usize = model.requests().iter().map(|r| r.lines.len()).sum();
    assert_eq!(asked, 400, "повторы не переводятся заново");
}

#[test]
fn request_shows_what_happened_before_in_the_same_scene() {
    let texts = numbered(30);
    let mut lines = lines(&texts);
    for line in &mut lines[24..] {
        line.scene = "другая";
    }
    let model = Model::new(1, |request, _| Ok(plain(request)));
    Translator::new(&model)
        .in_game("Игра", History::default())
        .translate_all(&lines, &mut |_| Wish::Continue)
        .expect("перевод готов");
    let requests = model.requests();
    assert_eq!(requests.len(), 3);
    assert!(requests[0].before.is_empty());
    let last = requests[1].before.last().expect("начало сцены видно");
    assert_eq!(last.source, "Line 11");
    assert_eq!(last.translation.as_deref(), Some("Строка 11"));
    assert!(
        requests[2].before.is_empty(),
        "другая сцена не подсказывает"
    );
}

/// Мелкие куски заняли бы все места и ускорили бы короткий текст, но модель
/// чаще начинала бы без уже готового перевода предыдущих строк.
#[test]
fn short_text_is_not_cut_into_smaller_pieces() {
    let texts = numbered(120);
    let model = Model::new(8, |request, _| {
        std::thread::sleep(Duration::from_millis(60));
        Ok(plain(request))
    });
    Translator::new(&model)
        .translate_all(&lines(&texts), &mut |_| Wish::Continue)
        .expect("перевод готов");
    let requests = model.requests();
    let starts = requests.iter().filter(|request| {
        let mut before = request.before.iter();
        before.all(|line| line.translation.is_none())
    });
    assert_eq!(starts.count(), requests.len().div_ceil(4));
}

#[test]
fn unreadable_answer_is_asked_in_halves_before_single_lines() {
    let texts = numbered(12);
    let model = Model::new(1, |request, _| {
        Ok(if request.lines.len() > 6 {
            vec![String::new(); request.lines.len()]
        } else {
            plain(request)
        })
    });
    let mut got = 0;
    Translator::new(&model)
        .translate_all(&lines(&texts), &mut |batch| {
            got += batch.len();
            Wish::Continue
        })
        .expect("перевод готов");
    assert_eq!(got, 12);
    let sizes: Vec<_> = model.requests().iter().map(|r| r.lines.len()).collect();
    assert_eq!(sizes, [12, 6, 6]);
}

#[test]
fn doubtful_lines_are_asked_together_when_places_are_free() {
    let texts = numbered(6);
    let model = Model::new(4, |request, _| {
        if request.lines.len() == 1 {
            std::thread::sleep(Duration::from_millis(100));
            return Ok(plain(request));
        }
        // Модель оставила все строки, кроме первой, без перевода.
        let mut answer = vec!["Строка 0".to_owned()];
        answer.resize(request.lines.len(), String::new());
        Ok(answer)
    });
    let started = std::time::Instant::now();
    let mut got = 0;
    Translator::new(&model)
        .translate_all(&lines(&texts), &mut |batch| {
            got += batch.len();
            Wish::Continue
        })
        .expect("перевод готов");
    assert_eq!((got, model.requests().len()), (6, 6));
    assert!(started.elapsed() < Duration::from_millis(400), "по очереди");
}

#[test]
fn wrong_gender_is_asked_again_and_names_are_repaired() {
    let model = Model::new(1, |request, _| {
        let is_alone = request.lines.len() == 1;
        Ok(request
            .lines
            .iter()
            .map(|line| match line.as_str() {
                "Rin came home." if is_alone => "Рин пришла домой.",
                "Rin came home." => "Рин пришёл домой.",
                "Rin's room" => "Комната Рина",
                _ => "Открыть дверь",
            })
            .map(str::to_owned)
            .collect())
    });
    let result = Translator::new(&model)
        .with_cast(rin())
        .translate(&["Rin came home.", "Rin's room", "Open the door"])
        .expect("перевод готов");
    let texts: Vec<_> = result.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts, ["Рин пришла домой.", "Комната Рин", "Открыть дверь"]);
    assert!(result.iter().all(|line| line.issue.is_none()));
    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].characters.len(), 1);
    assert_eq!(requests[0].hero, Some(Gender::Man));
}

#[test]
fn stubborn_wrong_gender_is_marked_for_a_human() {
    let model = Model::new(1, |_, _| Ok(vec!["Рин пришёл домой.".to_owned()]));
    let result = Translator::new(&model)
        .with_cast(rin())
        .translate(&["Rin came home."])
        .expect("перевод готов");
    assert_eq!(result[0].text, "Рин пришёл домой.");
    assert_eq!(result[0].issue, Some(Issue::Gender));
}

#[test]
fn cancelling_does_not_wait_for_the_model() {
    let texts = numbered(200);
    let model = Model::new(4, |request, stop| {
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(vec![String::new(); request.lines.len()])
    });
    let mut got = 0;
    Translator::new(&model)
        .translate_all(&lines(&texts), &mut |batch| {
            got += batch.len();
            Wish::Cancel
        })
        .expect("отмена это не ошибка");
    assert_eq!(got, 0);
    assert!(model.requests().len() <= 4, "новых просьб нет");
}

#[test]
fn finishing_early_keeps_what_is_already_asked() {
    let texts = numbered(600);
    let model = Model::new(2, |request, _| {
        std::thread::sleep(Duration::from_millis(20));
        Ok(plain(request))
    });
    let mut got = 0;
    Translator::new(&model)
        .translate_all(&lines(&texts), &mut |batch| {
            got += batch.len();
            if got > 0 {
                Wish::Finish
            } else {
                Wish::Continue
            }
        })
        .expect("перевод готов");
    let asked: usize = model.requests().iter().map(|r| r.lines.len()).sum();
    assert!(got >= 12 && asked < 300, "{got} из {asked}");
}

#[test]
fn broken_model_stops_the_work_with_an_error() {
    let texts = numbered(200);
    let model = Model::new(3, |_, _| {
        Err(TranslationError::Provider("сломалась".into()))
    });
    let result = Translator::new(&model).translate_all(&lines(&texts), &mut |_| Wish::Continue);
    assert!(matches!(result, Err(TranslationError::Provider(_))));
    assert!(model.requests().len() <= 3);
}

#[test]
fn dictionary_is_told_to_the_model_and_checked_afterwards() {
    let model = Model::new(1, |request, _| {
        let is_alone = request.lines.len() == 1;
        Ok(request
            .lines
            .iter()
            .map(|line| match line.as_str() {
                "Drink a potion" if is_alone => "Выпейте зелье",
                "Drink a potion" => "Выпейте отвар",
                "Two potions left" => "Осталось две микстуры",
                _ => "Открыть дверь",
            })
            .map(str::to_owned)
            .collect())
    });
    let rules = Rules {
        terms: vec![
            Term {
                source: "Potion".to_owned(),
                translation: Some("Зелье".to_owned()),
            },
            Term {
                source: "Sword".to_owned(),
                translation: Some("Меч".to_owned()),
            },
        ],
        ..Rules::default()
    };
    let result = Translator::new(&model)
        .with_rules(rules)
        .translate(&[
            "Drink a potion",
            "Two potions left",
            "Open the door",
            "SWORD",
        ])
        .expect("перевод готов");
    let shown: Vec<_> = result
        .iter()
        .map(|line| (line.text.as_str(), line.issue))
        .collect();
    assert_eq!(
        shown,
        [
            ("Выпейте зелье", None),
            ("Осталось две микстуры", Some(Issue::Term)),
            ("Открыть дверь", None),
            ("МЕЧ", None),
        ]
    );
    let first = &model.requests()[0];
    assert_eq!(first.terms.len(), 1, "лишние слова модели не показываются");
    assert!(!first.lines.contains(&"SWORD".to_owned()));
}

#[test]
fn rejected_translation_is_shown_to_the_model() {
    let model = Model::new(1, |request, _| Ok(plain(request)));
    let mut line = Line::new("Line 1");
    line.rejected = Some("Линия 1");
    Translator::new(&model)
        .translate_all(&[line], &mut |_| Wish::Continue)
        .expect("перевод готов");
    let requests = model.requests();
    assert_eq!(requests[0].rejected, [Some("Линия 1".to_owned())]);
}

#[test]
fn long_translation_is_asked_to_be_shorter() {
    for (answer, expected, issue) in [
        ("Открыть карту", "Открыть карту", None),
        (
            "Показать всю карту",
            "Показать всю карту",
            Some(Issue::Length),
        ),
        (
            "Открыть карту всего мира сразу",
            "Открыть полную карту мира",
            Some(Issue::Length),
        ),
    ] {
        let model = Model::new(1, move |request, _| {
            Ok(vec![match request.at_most {
                Some(_) => answer.to_owned(),
                None => "Открыть полную карту мира".to_owned(),
            }])
        });
        let result = Translator::new(&model)
            .translate(&["Open map"])
            .expect("перевод готов");
        assert_eq!(
            (result[0].text.as_str(), result[0].issue),
            (expected, issue)
        );
        let second = &model.requests()[1];
        assert_eq!(second.at_most, Some(16));
        assert_eq!(
            second.rejected,
            [Some("Открыть полную карту мира".to_owned())]
        );
    }
}

#[test]
fn forgotten_english_word_is_asked_again_only_when_it_is_rare() {
    let requests = |bad: usize| {
        let texts = numbered(24);
        let model = Model::new(1, move |request, _| {
            let is_first = request.lines.len() > 1;
            let forget = |(index, line): (usize, String)| {
                let is_bad = is_first && index < bad;
                line + if is_bad { " number" } else { "" }
            };
            Ok(plain(request).into_iter().enumerate().map(forget).collect())
        });
        let mut marked = 0;
        Translator::new(&model)
            .translate_all(&lines(&texts), &mut |batch| {
                marked += batch
                    .iter()
                    .filter(|(_, line)| line.issue.is_some())
                    .count();
                Wish::Continue
            })
            .expect("перевод готов");
        (model.requests(), marked)
    };
    let (rare, marked) = requests(2);
    assert_eq!((rare.len(), marked), (2 + 4, 0));

    let (common, marked) = requests(8);
    assert_eq!((common.len(), marked), (2, 16));
    // Модель повторила бы английское слово и в следующих строках.
    let before = &common[1].before;
    assert!(
        before
            .iter()
            .filter_map(|line| line.translation.as_ref())
            .all(|text| !text.contains("number")),
        "{before:?}"
    );
}
