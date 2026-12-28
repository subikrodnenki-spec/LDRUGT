//! Перевод игр на Unity через мод: `BepInEx` запускает в игре плагин
//! `XUnity.AutoTranslator`, а тот спрашивает перевод у UGT на этом компьютере.
//!
//! Своего способа попасть в процесс игры у UGT нет: его загружает `BepInEx`.
//! Маленькое дополнение UGT (папка `mod`) тоже обычный плагин `BepInEx`. Оно
//! только следит, чтобы русские буквы показывались верно и помещались.

mod config;
mod live;
mod packages;
mod ready;
mod server;
mod unpack;
mod workspace;

use std::io;
use std::path::PathBuf;

use thiserror::Error;

pub use live::{LiveError, LiveTranslator, LoadProvider};
pub use packages::{OfficialReleases, Package, PackageSource, required};
pub use ready::ready_file;
pub use server::{Answer, Server, port, show_running};
pub use workspace::{Cleaned, Libraries, TextAddon, Workspace, assemble, clean_up};

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("не удалось определить, как собрана программа игры")]
    UnknownBuild,
    #[error("в игре уже стоит {0}. Чтобы ничего не сломать, LDRUGT не ставит перевод поверх")]
    OtherMod(&'static str),
    #[error(
        "не удалось скачать {name}: {reason}. Проверьте интернет и нажмите ещё раз: скачивание \
         продолжится с того же места. Если не помогает, сайт может быть закрыт у вашего \
         провайдера: попробуйте другой интернет или VPN"
    )]
    Download { name: &'static str, reason: String },
    #[error("скачанный файл {0} не совпал с официальным, LDRUGT его не использует")]
    WrongChecksum(&'static str),
    #[error("архив {name} не распаковался: {reason}")]
    Archive { name: &'static str, reason: String },
    #[error("скачивание отменено")]
    Cancelled,
    #[error("не удалось {action} «{}»: {source}", path.display())]
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
}

fn io_error(action: &'static str, path: &std::path::Path) -> impl FnOnce(io::Error) -> PluginError {
    let path = path.to_path_buf();
    move |source| PluginError::Io {
        action,
        path,
        source,
    }
}
