//! Настройки модов. Имена параметров сверены с кодом `XUnity.AutoTranslator`
//! 5.6.4 (`Settings.cs`) и `mod/server/UgtServer.cs`.

use ugt_core::GameId;

use crate::server::port;

pub const TRANSLATOR_CONFIG: &str = "BepInEx/config/AutoTranslatorConfig.ini";
pub const LOADER_CONFIG: &str = "BepInEx/config/BepInEx.cfg";

/// Единственный переводчик: UGT на этом компьютере. Запасного нет, поэтому
/// текст игры не уходит в интернет. Tahoma есть в каждой Windows: ею мод
/// покажет русские буквы, если в шрифте игры их нет.
///
/// `HandleRichText` выключен, иначе мод режет строку по тегам и переводит
/// обрывки: «Gain <b>2 Strength</b>» пришло бы как «Gain» и «2 Strength». Теги
/// сохраняет сам UGT.
///
/// `IgnoreWhitespaceInDialogue` выключен, иначе мод склеивает строки списков и
/// меню в одну.
pub fn translator(game: GameId) -> String {
    format!(
        "[Service]\n\
         Endpoint=LDRUGT\n\
         FallbackEndpoint=\n\
         \n\
         [General]\n\
         Language=ru\n\
         FromLanguage=en\n\
         \n\
         [Behaviour]\n\
         MaxCharactersPerTranslation=2500\n\
         UseStaticTranslations=False\n\
         TemplateAllNumberAway=True\n\
         HandleRichText=False\n\
         IgnoreWhitespaceInDialogue=False\n\
         FallbackFontTextMeshPro=Tahoma\n\
         \n\
         [Custom]\n\
         Url=http://127.0.0.1:{}/translate/{game}\n",
        port()
    )
}

/// Без этого вместе с игрой открывалось бы чёрное окно консоли.
pub const LOADER: &str = "[Logging.Console]\nEnabled = false\n";

/// С пустым адресом `BepInEx` не ходит за библиотеками Unity в интернет, а
/// обходится без них. Иначе без связи с его сайтом не запустился бы и мод.
pub const NO_LIBRARIES: &str = "\n[IL2CPP]\nUnityBaseLibrariesSource = \n";
