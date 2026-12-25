// Дополнение UGT к XUnity.AutoTranslator для игр на IL2CPP.
//
// Русский текст длиннее английского и приходит, когда английский уже на
// экране. Дополнение следит, чтобы он был виден целиком: уменьшает буквы и
// открывает конец реплики, которую игра печатает по буквам, см. `Label.cs`.
// Если в шрифте игры нет русских букв, подбирает похожий, см. `Fonts.cs`.
//
// Файлы игры мод не меняет.
using BepInEx;
using BepInEx.Logging;
using BepInEx.Unity.IL2CPP;

namespace Ugt
{
    [BepInPlugin("ugt.text", "UGT Text", "1.0.0")]
    public class Plugin : BasePlugin
    {
        public override void Load()
        {
            Watcher.Log = Log;
            AddComponent<Watcher>();
        }
    }
}
