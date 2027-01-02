//! Перевод строк целиком, сразу многими просьбами. Строки делятся на куски
//! сцен. Внутри куска просьбы идут по порядку, и каждая видит, чем закончилась
//! прошлая: так «я» в разговоре остаётся того же рода. Сами куски переводятся
//! одновременно, и ни один не ждёт остальных.

use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock, PoisonError, RwLock};
use std::thread;
use std::time::Duration;

use ugt_core::layout::{self, Room};
use ugt_core::{Language, Term};

use crate::lines::{self, History, LineRequest, Previous};
use crate::shout::{self, Names};
use crate::{
    Checker, Issue, Line, LineProvider, Translated, TranslationError, Wish, gender, japanese,
    polish, rules, world,
};

/// Просьб в одном куске. Длинный кусок лучше держит нить разговора, но в конце
/// перевода остальным придётся дольше его ждать.
const REQUESTS_IN_LANE: usize = 4;
/// Куски делятся, только если на каждое место приходится столько просьб. В
/// начале нового куска модель видит прошлые строки без перевода, и в коротком
/// тексте таких начал стало бы слишком много.
const WORTH_SHARING: usize = 4;
/// Если модель не ответила ни на одну строку, столько строк ещё стоит спросить
/// двумя половинами, а не по одной.
const WORTH_SPLITTING: usize = 4;
/// Столько строк одной просьбы стоит переспросить из-за чужого слова.
const MAX_LEFTOVERS: usize = 2;
/// Столько прошлых строк видит модель.
const BEFORE: usize = 8;
const BEFORE_CHARS: usize = 900;
/// Как часто проверять, не передумал ли пользователь.
const PATIENCE: Duration = Duration::from_millis(200);

/// Как просить модель.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// С похожими строками и началом сцены.
    Full,
    /// Без примеров, но с началом сцены: род понятен из неё.
    Scene,
    /// То же самое, но короче: прежний перевод не поместится на экране.
    Shorter,
    /// Только сама строка: модель могли сбить соседние.
    Alone,
}

pub struct Work<'a> {
    pub provider: &'a dyn LineProvider,
    pub game: &'a str,
    pub checker: Checker<'a>,
    pub lines: &'a [Line<'a>],
    pub names: &'a Names,
    pub history: &'a RwLock<History>,
}

/// То, что видят все потоки.
struct Shared<'a> {
    work: &'a Work<'a>,
    lanes: Mutex<Lanes>,
    /// Готовые переводы этого раза: по ним видно начало сцены.
    done: Vec<OnceLock<String>>,
    /// Новых просьб не отправлять.
    finish: AtomicBool,
    /// Бросить и те, что уже отправлены.
    stop: AtomicBool,
    failed: Mutex<Vec<usize>>,
    error: Mutex<Option<TranslationError>>,
    /// Места, которым больше нечего делать.
    idle: AtomicUsize,
}

pub struct Outcome {
    pub wish: Wish,
    /// Строки, с которыми модель не справилась.
    pub failed: Vec<usize>,
}

impl Work<'_> {
    /// Переводит строки, а те, что остались на английском, спрашивает ещё раз.
    /// Рядом с ними тогда стоят другие строки, и обычно этого хватает. Отметки
    /// ждать нельзя: `Crawling Man` не отличить от имени, которое так и пишут.
    pub fn run_twice(
        &self,
        wanted: &[usize],
        ready: &mut dyn FnMut(Vec<(usize, Translated)>) -> Wish,
    ) -> Result<Outcome, TranslationError> {
        let mut again = Vec::new();
        let first = self.run(wanted, &mut |mut batch| {
            batch.retain(|(index, translated)| {
                let is_left = translated.text == self.lines[*index].text;
                if is_left {
                    again.push(*index);
                }
                !is_left
            });
            ready(batch)
        })?;
        // Самая длинная строка и так была одна: ответ на ту же просьбу тот же.
        let (alone, others): (Vec<_>, Vec<_>) = (first.failed.iter().copied())
            .partition(|index| lines::is_alone(self.lines[*index].text));
        again.extend(others);
        if first.wish != Wish::Continue || again.is_empty() {
            return Ok(first);
        }
        again.sort_unstable();
        let mut second = self.run(&again, ready)?;
        second.failed.extend(alone);
        second.failed.sort_unstable();
        Ok(second)
    }

    /// Переводит строки с номерами `wanted`. `ready` получает переводы по мере
    /// готовности и говорит, продолжать ли.
    pub fn run(
        &self,
        wanted: &[usize],
        ready: &mut dyn FnMut(Vec<(usize, Translated)>) -> Wish,
    ) -> Result<Outcome, TranslationError> {
        let parallel = self.provider.parallel().max(1);
        let lanes = Lanes::new(self.lines, wanted, parallel);
        let places = lanes.taken.len();
        let shared = Shared {
            work: self,
            lanes: Mutex::new(lanes),
            done: self.lines.iter().map(|_| OnceLock::new()).collect(),
            finish: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            failed: Mutex::default(),
            error: Mutex::default(),
            idle: AtomicUsize::new(parallel - places),
        };
        let mut wish = Wish::Continue;
        thread::scope(|scope| {
            let (sender, receiver) = mpsc::channel();
            for place in 0..places {
                let sender = sender.clone();
                let shared = &shared;
                scope.spawn(move || {
                    shared.work_on_lanes(place, &sender);
                    shared.idle.fetch_add(1, Ordering::Relaxed);
                });
            }
            drop(sender);
            loop {
                let mut batch: Vec<(usize, Translated)> = match receiver.recv_timeout(PATIENCE) {
                    Ok(batch) => batch,
                    Err(RecvTimeoutError::Timeout) => Vec::new(),
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                batch.extend(receiver.try_iter().flatten());
                if wish == Wish::Cancel {
                    continue;
                }
                wish = ready(batch);
                if wish != Wish::Continue {
                    shared.finish.store(true, Ordering::Relaxed);
                }
                if wish == Wish::Cancel {
                    shared.stop.store(true, Ordering::Relaxed);
                }
            }
        });
        if let Some(error) = shared
            .error
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
        {
            return Err(error);
        }
        let mut failed = shared
            .failed
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        failed.sort_unstable();
        Ok(Outcome { wish, failed })
    }
}

impl Shared<'_> {
    fn work_on_lanes(&self, place: usize, sender: &Sender<Vec<(usize, Translated)>>) {
        let next = || {
            let mut lanes = self.lanes.lock().unwrap_or_else(PoisonError::into_inner);
            lanes.next(place)
        };
        while !self.finish.load(Ordering::Relaxed)
            && let Some(group) = next()
        {
            match self.translate(&group) {
                // Получатель исчезает, только если задача уже бросила работу.
                Ok(ready) => drop(sender.send(ready)),
                Err(error) => {
                    self.finish.store(true, Ordering::Relaxed);
                    self.stop.store(true, Ordering::Relaxed);
                    self.error
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get_or_insert(error);
                }
            }
        }
    }

    fn translate(&self, group: &[usize]) -> Result<Vec<(usize, Translated)>, TranslationError> {
        let answers = self.ask(&self.request(group, Way::Full))?;
        if group.len() >= WORTH_SPLITTING
            && answers.iter().all(String::is_empty)
            && !self.stop.load(Ordering::Relaxed)
        {
            let (first, second) = group.split_at(group.len() / 2);
            let mut ready = self.translate(first)?;
            ready.extend(self.translate(second)?);
            return Ok(ready);
        }
        let mut ready = Vec::with_capacity(group.len());
        let mut doubtful = Vec::new();
        let judged: Vec<_> = group
            .iter()
            .zip(answers)
            .map(|(index, answer)| (index, self.judge(*index, &answer, false)))
            .collect();
        let is_leftover = |line: &Translated| line.issue.is_some_and(Issue::is_leftover);
        let leftovers = judged
            .iter()
            .filter(|(_, line)| line.as_ref().is_some_and(is_leftover));
        // Одно слово модель забыла, а если так везде, она и снова ответит так же.
        let is_rare = leftovers.count() <= MAX_LEFTOVERS;
        for (index, line) in judged {
            match line {
                Some(good)
                    if !good.issue.is_some_and(|issue| issue.is_worth_asking())
                        || (is_leftover(&good) && !is_rare) =>
                {
                    ready.push((*index, good));
                }
                other => doubtful.push((*index, other)),
            }
        }
        self.remember(&ready);
        ready.extend(self.ask_again(doubtful)?);
        Ok(ready)
    }

    /// Переспрашивает сомнительные строки по одной. Если есть свободные места,
    /// то сразу несколько: в конце перевода иначе ждали бы именно их.
    fn ask_again(
        &self,
        doubtful: Vec<(usize, Option<Translated>)>,
    ) -> Result<Vec<(usize, Translated)>, TranslationError> {
        let helpers = self.borrow_idle(doubtful.len().saturating_sub(1));
        let doubtful = Mutex::new(doubtful.into_iter());
        let next = || {
            let mut left = doubtful.lock().unwrap_or_else(PoisonError::into_inner);
            left.next().filter(|_| !self.stop.load(Ordering::Relaxed))
        };
        let work = || {
            let mut ready = Vec::new();
            while let Some((index, first)) = next() {
                ready.extend(self.repair(index, first)?);
            }
            Ok(ready)
        };
        thread::scope(|scope| {
            let others: Vec<_> = (0..helpers).map(|_| scope.spawn(work)).collect();
            let mut all = work();
            for other in others {
                let ready = other
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
                self.idle.fetch_add(1, Ordering::Relaxed);
                all = all.and_then(|mut all| {
                    all.extend(ready?);
                    Ok(all)
                });
            }
            all
        })
    }

    /// Занимает свободные места, но не больше, чем нужно.
    fn borrow_idle(&self, wanted: usize) -> usize {
        let mut taken = 0;
        while taken < wanted
            && self
                .idle
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |idle| {
                    idle.checked_sub(1)
                })
                .is_ok()
        {
            taken += 1;
        }
        taken
    }

    /// Ещё одна попытка перевести строку. `None`, если модель не справилась или
    /// ответ уже не нужен.
    fn repair(
        &self,
        index: usize,
        first: Option<Translated>,
    ) -> Result<Option<(usize, Translated)>, TranslationError> {
        let way = match &first {
            Some(first) if first.issue == Some(Issue::Length) => Way::Shorter,
            Some(_) => Way::Scene,
            None => Way::Alone,
        };
        let mut request = self.request(&[index], way);
        if let Some(long) = first.as_ref().filter(|_| way == Way::Shorter) {
            let source = self.work.lines[index].text;
            let limits = &self.work.checker.rules.length;
            let room = self.work.lines[index].room;
            request.rejected = vec![Some(self.show_translation(source, &long.text))];
            request.at_most =
                Some(room.map_or_else(|| rules::longest_allowed(limits, source), Room::about));
        }
        // Если место известно, важны все строки, иначе самая длинная.
        let length = |text: &str| match self.work.lines[index].room {
            Some(_) => rules::visible(text),
            None => rules::widest_line(text),
        };
        let answer = self.ask(&request)?.pop().unwrap_or_default();
        if self.stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let second = self.judge(index, &answer, true);
        let best = match (first, second) {
            (Some(_), Some(second)) if second.issue.is_none() => Some(second),
            // Всё ещё длинно, но уже лучше.
            (Some(first), Some(second))
                if first.issue == Some(Issue::Length)
                    && second.issue == first.issue
                    && length(&second.text) < length(&first.text) =>
            {
                Some(second)
            }
            (Some(first), _) => Some(first),
            (None, second) => second,
        };
        let Some(best) = best else {
            self.failed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(index);
            return Ok(None);
        };
        let best = (index, best);
        self.remember(std::slice::from_ref(&best));
        Ok(Some(best))
    }

    fn ask(&self, request: &LineRequest) -> Result<Vec<String>, TranslationError> {
        let answers = self.work.provider.translate_lines(request, &self.stop)?;
        if answers.len() != request.lines.len() {
            return Err(TranslationError::WrongCount {
                expected: request.lines.len(),
                received: answers.len(),
            });
        }
        Ok(answers)
    }

    /// Готовый перевод строки или `None`, если ставить ответ нельзя.
    fn judge(&self, index: usize, answer: &str, repair: bool) -> Option<Translated> {
        let line = &self.work.lines[index];
        let text = lines::accept(line.text, answer).or_else(|| {
            let repaired = lines::repair_breaks(line.text, answer).filter(|_| repair)?;
            lines::accept(line.text, &repaired)
        })?;
        // Проверки понимают только обычные буквы, поэтому заглавные в конце.
        let source = self.work.names.quiet(line.text);
        let text = gender::fix_names(&source, &text, self.work.checker.cast);
        let text = if japanese::is_japanese(line.text) {
            japanese::russian_signs(&text)
        } else {
            polish::keep_letters_at_numbers(&source, text)
        };
        let issue = self
            .work
            .checker
            .issue(&source, line.speaker, line.room, &text);
        let text = shout::raise(line.text, text);
        Some(Translated { text, issue })
    }

    fn show_translation(&self, source: &str, translation: &str) -> String {
        lines::show_translation(source, translation, self.work.names)
    }

    fn remember(&self, ready: &[(usize, Translated)]) {
        let mut history = self
            .work
            .history
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        for (index, translated) in ready {
            let source = self.work.lines[*index].text;
            if translated.issue.is_none() && translated.text != source {
                history.add(source, &translated.text);
            }
            // Иначе следующие строки повторили бы то же английское слово.
            if !translated.issue.is_some_and(Issue::is_leftover) {
                let _ = self.done[*index].set(translated.text.clone());
            }
        }
    }

    fn request(&self, group: &[usize], way: Way) -> LineRequest {
        let all = self.work.lines;
        let shown: Vec<String> = group
            .iter()
            .map(|index| lines::show(&self.work.names.quiet(all[*index].text)))
            .collect();
        let before = match group.first() {
            Some(first) if way != Way::Alone => self.before(*first),
            _ => Vec::new(),
        };
        let examples = if way == Way::Full {
            self.work
                .history
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .relevant(&shown, before.is_empty(), self.work.names)
                .into_iter()
                .filter(|(source, _)| before.iter().all(|known| known.source != *source))
                .collect()
        } else {
            Vec::new()
        };
        let speakers: Vec<_> = group
            .iter()
            .map(|index| all[*index].speaker.map(str::to_owned))
            .collect();
        let is_near = |name: &str| {
            shown.iter().any(|text| gender::mentions(text, name))
                || before
                    .iter()
                    .any(|line| gender::mentions(&line.source, name))
                || speakers.iter().flatten().any(|speaker| speaker == name)
        };
        LineRequest {
            language: group
                .first()
                .map_or_else(Language::default, |first| Language::of(all[*first].text)),
            game: self.work.game.to_owned(),
            hero: self.work.checker.cast.hero,
            characters: self
                .work
                .checker
                .cast
                .characters
                .iter()
                .filter(|character| is_near(&character.name))
                .cloned()
                .collect(),
            terms: self.terms(&shown.join("\n")),
            rejected: group
                .iter()
                .map(|index| {
                    let line = &all[*index];
                    line.rejected
                        .map(|text| self.show_translation(line.text, text))
                })
                .collect(),
            at_most: None,
            examples,
            before,
            speakers,
            lines: shown,
            careful: way != Way::Full,
        }
    }

    /// Слова пользователя, а за ними найденные программой.
    fn terms(&self, text: &str) -> Vec<Term> {
        let rules = self.work.checker.rules;
        let own = rules::terms_in(&rules.terms, text);
        let found = world::hints(&rules.found, &own, text);
        own.into_iter().chain(found).cloned().collect()
    }

    /// Несколько строк той же сцены перед этой, с переводом, если он уже есть.
    fn before(&self, first: usize) -> Vec<Previous> {
        let all = self.work.lines;
        let mut left = BEFORE_CHARS;
        let mut before: Vec<_> = all[..first]
            .iter()
            .enumerate()
            .rev()
            .take(BEFORE)
            .take_while(|(_, line)| line.scene == all[first].scene)
            .take_while(|(_, line)| {
                let length = layout::width(line.text);
                let fits = length <= left;
                left = left.saturating_sub(length);
                fits
            })
            .map(|(index, line)| {
                let translation = line.known.or(self.done[index].get().map(String::as_str));
                lines::show_pair(line.text, translation, self.work.names)
            })
            .collect();
        before.reverse();
        before
    }
}

/// Строки одной просьбы.
type Group = Vec<usize>;

/// Кто какие просьбы отправляет.
struct Lanes {
    /// Куски, за которые ещё никто не взялся.
    waiting: VecDeque<VecDeque<Group>>,
    /// Что осталось от куска у каждого места.
    taken: Vec<VecDeque<Group>>,
    /// Можно ли забирать конец чужого куска.
    can_share: bool,
}

impl Lanes {
    /// Делит строки на просьбы, а просьбы на куски. Порядок сохраняется, только
    /// последние куски идут от длинных к коротким: тогда все места
    /// освобождаются почти одновременно.
    fn new(all: &[Line<'_>], wanted: &[usize], parallel: usize) -> Self {
        let mut lanes: Vec<VecDeque<Group>> = Vec::new();
        for group in lines::groups(all, wanted) {
            let scene = all[group[0]].scene;
            match lanes.last_mut() {
                Some(lane) if lane.len() < REQUESTS_IN_LANE && all[lane[0][0]].scene == scene => {
                    lane.push_back(group);
                }
                _ => lanes.push(VecDeque::from([group])),
            }
        }
        let last = lanes.len().saturating_sub(parallel * 2);
        lanes[last..].sort_by_cached_key(|lane| {
            let letters = lane.iter().flatten().map(|index| all[*index].text.len());
            Reverse(letters.sum::<usize>())
        });
        let requests = lanes.iter().map(VecDeque::len).sum::<usize>();
        Self {
            taken: vec![VecDeque::new(); parallel.min(lanes.len())],
            can_share: requests >= parallel * WORTH_SHARING,
            waiting: lanes.into(),
        }
    }

    /// Следующая просьба этого места: из своего куска, потом из нового. Когда
    /// новых нет, место забирает конец самого длинного чужого куска: иначе под
    /// конец перевода почти все ждали бы нескольких последних.
    fn next(&mut self, place: usize) -> Option<Group> {
        if self.taken[place].is_empty() {
            self.taken[place] = match self.waiting.pop_front() {
                Some(lane) => lane,
                None if !self.can_share => return None,
                None => {
                    let longest = self.taken.iter_mut().max_by_key(|lane| lane.len())?;
                    longest.split_off(longest.len() / 2)
                }
            };
        }
        self.taken[place].pop_front()
    }
}

/// Одинаковые строки переводятся один раз. Возвращает номера первых и для
/// каждого из них номера повторов.
pub fn distinct(lines: &[Line<'_>]) -> (Vec<usize>, HashMap<usize, Vec<usize>>) {
    let mut first: HashMap<&str, usize> = HashMap::new();
    let mut wanted = Vec::new();
    let mut repeats: HashMap<usize, Vec<usize>> = HashMap::new();
    for (index, line) in lines.iter().enumerate() {
        if line.known.is_some() {
            continue;
        }
        match first.get(line.text) {
            Some(known) => repeats.entry(*known).or_default().push(index),
            None => {
                first.insert(line.text, index);
                wanted.push(index);
            }
        }
    }
    (wanted, repeats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_place_takes_the_end_of_the_longest_lane() {
        let texts: Vec<_> = (0..12 * 9).map(|i| format!("Line {i:03}")).collect();
        let all: Vec<_> = texts.iter().map(|text| Line::new(text)).collect();
        let wanted: Vec<_> = (0..all.len()).collect();
        // Девять просьб: два куска по четыре и один из одной.
        let mut lanes = Lanes::new(&all, &wanted, 2);
        assert_eq!((lanes.waiting.len(), lanes.taken.len()), (3, 2));
        let mut next = |place| lanes.next(place).map(|group| group[0] / 12);
        assert_eq!([next(0), next(1), next(1)], [Some(0), Some(4), Some(5)]);
        assert_eq!([next(1), next(1), next(1)], [Some(6), Some(7), Some(8)]);
        // Новых кусков нет, а у первого места остались просьбы 1, 2 и 3.
        assert_eq!([next(1), next(1)], [Some(2), Some(3)]);
        assert_eq!([next(1), next(0), next(1)], [Some(1), None, None]);
    }

    #[test]
    fn short_text_is_not_shared() {
        let texts: Vec<_> = (0..12 * 5).map(|i| format!("Line {i:03}")).collect();
        let all: Vec<_> = texts.iter().map(|text| Line::new(text)).collect();
        let wanted: Vec<_> = (0..all.len()).collect();
        let mut lanes = Lanes::new(&all, &wanted, 2);
        let mut next = |place| lanes.next(place).map(|group| group[0] / 12);
        assert_eq!([next(0), next(1), next(1)], [Some(0), Some(4), None]);
        assert_eq!(next(0), Some(1));
    }
}
