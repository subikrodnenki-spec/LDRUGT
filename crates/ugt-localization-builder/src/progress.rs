use std::time::{Duration, Instant};

use serde::Serialize;
use ugt_core::{CancelToken, JobState, Origin};

use crate::{BuildError, Changes};

/// Раньше скорость ещё не видна: первые ответы приходят не сразу, а потом много
/// вместе.
const ENOUGH_TO_GUESS: usize = 100;
const LONG_ENOUGH: Duration = Duration::from_secs(5);

/// Что происходит сейчас. Отправляется в окно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub state: JobState,
    /// Переведено строк или скачано байтов мода; ноль на остальных шагах.
    pub done: usize,
    pub total: usize,
    /// Сколько секунд осталось переводить, если это уже понятно.
    pub seconds_left: Option<u64>,
}

/// Итог русификации.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub total: usize,
    /// Строки, взятые из памяти переводов.
    pub from_memory: usize,
    /// Сколько из них перевёл другой игрок.
    pub from_shared: usize,
    /// Строки, которые стоит проверить человеку.
    pub with_issues: usize,
    /// Строки, оставшиеся на английском. Если стоит мод, он переведёт их уже
    /// во время игры.
    pub left: usize,
    /// Изменённые файлы игры.
    pub files: usize,
    /// Что изменило обновление игры, если перевод ставился на прежнюю сборку.
    pub changes: Option<Changes>,
}

impl Summary {
    /// Строка взята готовой.
    pub(crate) fn recalled(&mut self, origin: Origin) {
        self.from_memory += 1;
        self.from_shared += usize::from(origin == Origin::Import);
    }

    pub(crate) fn count(&mut self, has_issue: bool) {
        self.with_issues += usize::from(has_issue);
    }
}

/// Сколько раз подряд упавшую модель можно запустить заново.
const RESTARTS: usize = 3;
/// Столько новых строк значит, что работа идёт и попытки считаются сначала:
/// большая игра переводится часами, и за это время модели могут помешать не раз.
const GOOD_PROGRESS: usize = 300;

/// Считает, сколько раз ещё можно запустить упавшую модель.
pub(crate) struct Restarts {
    left: usize,
    ready: usize,
}

impl Restarts {
    pub(crate) const fn new(ready: usize) -> Self {
        Self {
            left: RESTARTS,
            ready,
        }
    }

    /// Можно ли попробовать ещё раз, если готово `ready` строк.
    pub(crate) const fn is_allowed(&mut self, ready: usize) -> bool {
        if ready >= self.ready + GOOD_PROGRESS {
            *self = Self::new(ready);
        }
        let is_allowed = self.left > 0;
        self.left = self.left.saturating_sub(1);
        is_allowed
    }
}

/// Следит за порядком шагов, отменой и временем.
pub struct Tracker<'a> {
    cancel: CancelToken,
    report: &'a mut dyn FnMut(Progress),
    state: JobState,
    done: usize,
    /// Когда закончилась первая часть перевода и сколько было готово: по ней
    /// ещё видно только время загрузки модели.
    measured_from: Option<(Instant, usize)>,
}

impl<'a> Tracker<'a> {
    pub fn new(cancel: &CancelToken, report: &'a mut dyn FnMut(Progress)) -> Self {
        Self {
            cancel: cancel.clone(),
            report,
            state: JobState::Idle,
            done: 0,
            measured_from: None,
        }
    }

    pub fn check(&self) -> Result<(), BuildError> {
        if self.cancel.is_cancelled() {
            return Err(BuildError::Cancelled);
        }
        Ok(())
    }

    /// После начала установки отмена уже не действует.
    pub fn enter(&mut self, state: JobState) -> Result<(), BuildError> {
        self.check()?;
        match self.state.transition_to(state) {
            Ok(next) => {
                self.state = next;
                self.done = 0;
                self.measured_from = None;
            }
            // Порядок шагов задан в этом же модуле, поэтому это ошибка в коде.
            Err(error) => unreachable!("{error}"),
        }
        tracing::info!(?state, "шаг русификации");
        (self.report)(Progress {
            state,
            done: 0,
            total: 0,
            seconds_left: None,
        });
        Ok(())
    }

    /// Тот же шаг, но считать теперь другое.
    pub fn restart(&mut self) -> Result<(), BuildError> {
        self.check()?;
        self.done = 0;
        self.measured_from = None;
        self.show(0, 0);
        Ok(())
    }

    pub fn cancel_token(&self) -> &CancelToken {
        &self.cancel
    }

    /// Дальше останавливаться нельзя: игра осталась бы без перевода.
    pub fn commit(&mut self) {
        self.cancel = CancelToken::default();
    }

    /// Пользователь решил не ждать перевода остальных строк.
    pub fn is_enough(&self) -> bool {
        self.cancel.is_enough()
    }

    pub fn advance(&mut self, count: usize, total: usize) -> Result<(), BuildError> {
        self.show(count, total);
        self.check()
    }

    pub fn show(&mut self, count: usize, total: usize) {
        self.done += count;
        let seconds_left = match self.measured_from {
            Some((start, before))
                if self.done >= before + ENOUGH_TO_GUESS && start.elapsed() >= LONG_ENOUGH =>
            {
                let left = total.saturating_sub(self.done) as f64;
                let speed = (self.done - before) as f64 / start.elapsed().as_secs_f64();
                Some((left / speed).ceil() as u64)
            }
            _ => None,
        };
        if count > 0 && self.measured_from.is_none() {
            self.measured_from = Some((Instant::now(), self.done));
        }
        (self.report)(Progress {
            state: self.state,
            done: self.done,
            total,
            seconds_left,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_are_forgiven_while_the_work_goes_on() {
        let mut restarts = Restarts::new(0);
        for part in 1..=10 {
            assert!(restarts.is_allowed(part * GOOD_PROGRESS), "{part}");
        }
        let stuck = 10 * GOOD_PROGRESS + 1;
        assert!((1..RESTARTS).all(|_| restarts.is_allowed(stuck)));
        assert!(
            !restarts.is_allowed(stuck),
            "на одном месте она падает всегда"
        );
    }
}
