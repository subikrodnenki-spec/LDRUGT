use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::{Engine, Script, ScriptCounter, ScriptingBackend, TextFormat};

#[derive(Debug, Error)]
#[error("не удалось прочитать «{}»: {source}", path.display())]
pub struct InspectError {
    pub path: PathBuf,
    pub source: std::io::Error,
}

impl InspectError {
    /// Заготовка для `map_err`: добавляет к ошибке чтения путь.
    pub fn at(path: &Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.to_path_buf();
        move |source| Self { path, source }
    }
}

/// Поддержка одного семейства движков. Новый движок добавляется новым
/// адаптером, остальной код менять не нужно.
///
/// Адаптер только читает файлы игры и ничего из неё не запускает.
pub trait EngineAdapter: Send + Sync {
    /// Изучает папку игры. `None`: это не тот движок.
    fn inspect(&self, root: &Path) -> Result<Option<EngineFindings>, InspectError>;
}

/// Что адаптер узнал об игре. Все пути указаны относительно её папки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineFindings {
    pub engine: Engine,
    /// Название движка, для которого у UGT нет своей поддержки.
    pub engine_name: Option<String>,
    pub engine_version: Option<String>,
    pub scripting_backend: Option<ScriptingBackend>,
    pub title: Option<String>,
    /// Главный exe, если движок позволяет его назвать точно.
    pub exe_name: Option<String>,
    pub languages: Vec<String>,
    pub has_russian: bool,
    pub online: Vec<String>,
    /// Защита, которую разработчик встроил в саму игру.
    pub protection: Vec<String>,
    pub text_files: Vec<(PathBuf, TextFormat)>,
    pub text_lines: Option<usize>,
    /// Файлы с кодом игры: по ним видно, что она обновилась.
    pub code_files: Vec<PathBuf>,
    /// Можно ли перевести игру плагином, если текста в файлах нет.
    pub plugin_possible: bool,
    /// Перевести игру можно, но результат может оказаться неполным.
    pub caution: Option<String>,
    /// Причина, по которой перевести игру нельзя.
    pub blocker: Option<String>,
}

/// Отказы, после которых человек может кое-что сделать сам.
pub const ALREADY_RUSSIAN: &str =
    "текст игры уже на русском. Переводить нечего, просто запустите её";
pub const NO_ENGLISH: &str = "в игре нет английского текста, а LDRUGT переводит с английского \
     и, если игра сделана на RPG Maker MV, MZ, XP или VX, с японского. Включите английский в \
     свойствах игры в Steam (раздел «Общие», «Язык») или в настройках самой игры и добавьте её \
     снова";

impl EngineFindings {
    #[must_use]
    pub const fn new(engine: Engine) -> Self {
        Self {
            engine,
            engine_name: None,
            engine_version: None,
            scripting_backend: None,
            title: None,
            exe_name: None,
            languages: Vec::new(),
            has_russian: false,
            online: Vec::new(),
            protection: Vec::new(),
            text_files: Vec::new(),
            text_lines: None,
            code_files: Vec::new(),
            plugin_possible: false,
            caution: None,
            blocker: None,
        }
    }

    /// Решает по языку строк, можно ли их переводить.
    pub fn judge(&mut self, scripts: &ScriptCounter) {
        self.text_lines = Some(scripts.total());
        let reason = match scripts.main() {
            Some(Script::Latin) => {
                self.languages.insert(0, "en".to_owned());
                return;
            }
            Some(Script::Cyrillic) => {
                self.has_russian = true;
                ALREADY_RUSSIAN
            }
            Some(Script::Asian) => NO_ENGLISH,
            None => "в файлах игры не нашлось текста",
        };
        self.blocker = Some(reason.to_owned());
    }
}
