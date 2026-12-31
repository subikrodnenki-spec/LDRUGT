use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::Engine;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Architecture {
    X86,
    X64,
}

impl Architecture {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X86 => "x86",
            Self::X64 => "x64",
        }
    }
}

/// Как собран код Unity-игры.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptingBackend {
    Mono,
    Il2cpp,
}

impl ScriptingBackend {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mono => "mono",
            Self::Il2cpp => "il2cpp",
        }
    }
}

/// Формат файла, из которого UGT может взять текст.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextFormat {
    Json,
    Xml,
    Csv,
    UnityStringTable,
    /// Данные RPG Maker MV/MZ: JSON известной структуры.
    RpgMakerData,
    /// Таблица языков плагина `NekoGakuen_MulitLanguage`. Это не обычный CSV:
    /// плагин режет строки по каждой запятой, не обращая внимания на кавычки.
    RpgMakerLanguageTable,
    /// Таблица языков плагина `Hendrix_Localization`.
    RpgMakerMessageTable,
    /// Файл данных RPG Maker XP, VX или VX Ace.
    RpgMakerRuby,
    /// Архив, в котором лежат такие файлы.
    RpgMakerArchive,
    /// Шрифт игры без русских букв.
    RpgMakerFont,
    /// База данных или карта RPG Maker 2000.
    #[serde(rename = "rpg_maker_2000_data")]
    RpgMaker2000Data,
    /// Программа игры RPG Maker 2000: в ней лежит шрифт.
    #[serde(rename = "rpg_maker_2000_program")]
    RpgMaker2000Program,
    /// Архив Unreal Engine.
    UnrealArchive,
    /// Файл языка Unreal Engine 3.
    UnrealText,
    /// Архив Unreal Engine 3 со шрифтами.
    UnrealFonts,
    /// Таблица языка GameMaker: текст на двух языках через `|`.
    GameMakerTable,
    /// Файл языка игры GameMaker: `"ключ": "текст"`.
    GameMakerLanguage,
    /// Файл `data.win`: в нём и текст, и шрифты игры.
    GameMakerData,
    /// Архив Godot, отдельный или внутри программы.
    GodotArchive,
    /// Скомпилированный сценарий Ren'Py.
    RenpyScript,
    /// Архив Ren'Py, внутри которого лежат сценарии.
    RenpyArchive,
}

impl TextFormat {
    /// Имя, под которым формат хранится в базе.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Xml => "xml",
            Self::Csv => "csv",
            Self::UnityStringTable => "unity_string_table",
            Self::RpgMakerData => "rpg_maker_data",
            Self::RpgMakerLanguageTable => "rpg_maker_language_table",
            Self::RpgMakerMessageTable => "rpg_maker_message_table",
            Self::RpgMakerRuby => "rpg_maker_ruby",
            Self::RpgMakerArchive => "rpg_maker_archive",
            Self::RpgMakerFont => "rpg_maker_font",
            Self::RpgMaker2000Data => "rpg_maker_2000_data",
            Self::RpgMaker2000Program => "rpg_maker_2000_program",
            Self::UnrealArchive => "unreal_archive",
            Self::UnrealText => "unreal_text",
            Self::UnrealFonts => "unreal_fonts",
            Self::GameMakerTable => "game_maker_table",
            Self::GameMakerLanguage => "game_maker_language",
            Self::GameMakerData => "game_maker_data",
            Self::GodotArchive => "godot_archive",
            Self::RenpyScript => "renpy_script",
            Self::RenpyArchive => "renpy_archive",
        }
    }

    /// Бывает в несколько гигабайт, и целиком его лучше не читать. Сам такой
    /// файл UGT не меняет.
    #[must_use]
    pub const fn is_archive(self) -> bool {
        matches!(
            self,
            Self::RenpyArchive | Self::UnrealArchive | Self::GodotArchive
        )
    }

    /// Записывает ли UGT перевод прямо в такие файлы. Таблицы Unity лежат внутри
    /// бинарных бандлов: их UGT только читает, а перевод показывает мод.
    #[must_use]
    pub const fn is_translatable(self) -> bool {
        !matches!(self, Self::UnityStringTable)
    }
}

/// Файл с текстом. Путь указан относительно папки игры.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextResource {
    pub relative_path: String,
    pub format: TextFormat,
    pub sha256: String,
    pub size_bytes: u64,
}

/// Каким способом игру можно перевести.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Support {
    /// Режим A: текст лежит в файлах.
    Files,
    /// Режим B: перевод через плагин.
    Plugin,
    None {
        reason: String,
    },
}

/// Результат анализа папки с игрой.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub title: String,
    pub install_path: PathBuf,
    pub exe_path: PathBuf,
    pub engine: Engine,
    /// Название движка, для которого у UGT нет своей поддержки.
    #[serde(default)]
    pub engine_name: Option<String>,
    pub engine_version: Option<String>,
    pub scripting_backend: Option<ScriptingBackend>,
    pub architecture: Option<Architecture>,
    /// Найденные античиты.
    pub anticheat: Vec<String>,
    /// Защита от взлома, встроенная в саму одиночную игру. Мод ей не мешает, но
    /// она может принять его за взлом, поэтому пользователя предупреждают.
    /// `None`: игру проверяла версия UGT, которая этого ещё не искала.
    #[serde(default)]
    pub protection: Option<Vec<String>>,
    /// О чём предупредить перед переводом: он возможен, но может выйти неполным.
    #[serde(default)]
    pub caution: Option<String>,
    /// Найденные признаки сетевой игры.
    pub online: Vec<String>,
    pub languages: Vec<String>,
    pub has_russian: bool,
    pub text_resources: Vec<TextResource>,
    /// Сколько строк можно перевести; `None`, если это станет известно позже.
    pub text_lines: Option<usize>,
    /// Отпечаток сборки: меняется, когда игра обновилась.
    pub fingerprint: String,
    pub support: Support,
}

impl ScanReport {
    /// Нужно ли проверить игру заново. Раньше сканер не считал строки и не искал
    /// встроенную защиту. А игру, которой прежняя версия UGT отказала, новая,
    /// возможно, уже умеет переводить.
    #[must_use]
    pub fn is_outdated(&self) -> bool {
        matches!(self.support, Support::None { .. })
            || self.protection.is_none()
            || (self.text_lines.is_none() && !self.text_resources.is_empty())
    }
}
