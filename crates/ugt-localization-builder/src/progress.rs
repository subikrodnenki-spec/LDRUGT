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
            Ok(next) => self.state = next,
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
