use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Состояние задачи русификации.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Idle,
    Scanning,
    Analyzing,
    Extracting,
    Translating,
    AnalyzingFonts,
    Building,
    Validating,
    BackingUp,
    Installing,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("задача не может перейти из состояния {from:?} в {to:?}")]
pub struct InvalidTransition {
    pub from: JobState,
    pub to: JobState,
}

impl JobState {
    pub const ALL: [Self; 13] = [
        Self::Idle,
        Self::Scanning,
        Self::Analyzing,
        Self::Extracting,
        Self::Translating,
        Self::AnalyzingFonts,
        Self::Building,
        Self::Validating,
        Self::BackingUp,
        Self::Installing,
        Self::Completed,
        Self::Failed,
        Self::Cancelled,
    ];

    /// Имя, под которым состояние хранится в базе.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Scanning => "scanning",
            Self::Analyzing => "analyzing",
            Self::Extracting => "extracting",
            Self::Translating => "translating",
            Self::AnalyzingFonts => "analyzing_fonts",
            Self::Building => "building",
            Self::Validating => "validating",
            Self::BackingUp => "backing_up",
            Self::Installing => "installing",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    #[must_use]
    pub const fn is_finished(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    /// Порядковый номер рабочего шага. У завершённых состояний его нет.
    const fn step(self) -> Option<u8> {
        match self {
            Self::Idle => Some(0),
            Self::Scanning => Some(1),
            Self::Analyzing => Some(2),
            Self::Extracting => Some(3),
            Self::Translating => Some(4),
            Self::AnalyzingFonts => Some(5),
            Self::Building => Some(6),
            Self::Validating => Some(7),
            Self::BackingUp => Some(8),
            Self::Installing => Some(9),
            Self::Completed | Self::Failed | Self::Cancelled => None,
        }
    }

    /// Проверяет переход к следующему состоянию.
    ///
    /// Шаги идут только вперёд, но их можно пропускать: режиму плагина не нужны
    /// извлечение и сборка файлов. Установка невозможна без резервной копии,
    /// а успех возможен только сразу после установки.
    pub fn transition_to(self, to: Self) -> Result<Self, InvalidTransition> {
        let allowed = match (self.step(), to) {
            (None, _) => false,
            (Some(_), Self::Failed | Self::Cancelled) => true,
            (Some(_), Self::Completed) => matches!(self, Self::Installing),
            (Some(_), Self::Installing) => matches!(self, Self::BackingUp),
            (Some(from), _) => to.step().is_some_and(|next| next > from),
        };
        if allowed {
            Ok(to)
        } else {
            Err(InvalidTransition { from: self, to })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_cycle_is_allowed() {
        let last = JobState::ALL[1..=10]
            .iter()
            .try_fold(JobState::Idle, |state, next| state.transition_to(*next));
        assert_eq!(last, Ok(JobState::Completed));
    }

    #[test]
    fn success_requires_installation_and_installation_requires_backup() {
        for state in JobState::ALL {
            assert_eq!(
                state.transition_to(JobState::Completed).is_ok(),
                state == JobState::Installing,
                "{state:?} -> Completed"
            );
            assert_eq!(
                state.transition_to(JobState::Installing).is_ok(),
                state == JobState::BackingUp,
                "{state:?} -> Installing"
            );
        }
    }

    #[test]
    fn any_unfinished_job_can_be_cancelled_and_finished_one_never_restarts() {
        for state in JobState::ALL {
            assert_eq!(
                state.transition_to(JobState::Cancelled).is_ok(),
                !state.is_finished()
            );
            if state.is_finished() {
                for next in JobState::ALL {
                    assert!(state.transition_to(next).is_err());
                }
            }
        }
    }

    #[test]
    fn steps_never_go_back() {
        assert!(
            JobState::Translating
                .transition_to(JobState::Scanning)
                .is_err()
        );
        assert!(
            JobState::Translating
                .transition_to(JobState::Translating)
                .is_err()
        );
    }

    #[test]
    fn database_and_interface_names_match() {
        for state in JobState::ALL {
            let json = serde_json::to_string(&state).expect("состояние сериализуется");
            assert_eq!(json, format!("\"{}\"", state.as_str()));
        }
    }
}
