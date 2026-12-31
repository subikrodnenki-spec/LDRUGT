// Подбирает шрифт для русских букв в играх на IL2CPP. Делает то же, что
// `mod/Fonts.cs`, но TextMesh Pro здесь виден только по именам.
//
// Бывает, что в шрифте игры есть лишь несколько русских букв. Остальные
// TextMesh Pro берёт из другого шрифта, и слово выходит то жирным, то обычным.
// Поэтому все русские буквы шрифта берутся из одного места.
using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using BepInEx.Logging;
using Object = UnityEngine.Object;

namespace Ugt
{
    internal class Fonts
    {
        private const string Russian =
            "абвгдеёжзийклмнопрстуфхцчшщъыьэюяАБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ";
        private const int HideAndDontSave = 61;

        private readonly ManualLogSource log;
        private readonly string folder;
        // Проверенные шрифты и изменён ли каждый из них.
        private readonly Dictionary<int, bool> known = new Dictionary<int, bool>();
        // С каждой сценой игра может загрузить тот же шрифт заново.
        private readonly Dictionary<string, object> created = new Dictionary<string, object>();

        public Fonts(ManualLogSource log)
        {
            this.log = log;
            folder = Path.Combine(Path.GetDirectoryName(typeof(Fonts).Assembly.Location), "fonts");
        }

        /// Чинит шрифт надписи, если нужно, и просит разложить её заново.
        public void Check(object text)
        {
            var font = Members.Get(text, "font") as Object;
            if (font == null) return;
            bool changed;
            var id = font.GetInstanceID();
            if (!known.TryGetValue(id, out changed))
            {
                known[id] = false;
                try
                {
                    known[id] = changed = Mend(font);
                }
                catch (Exception error)
                {
                    log.LogWarning("Похожий шрифт не создан: " + error);
                }
            }
            if (changed) text.GetType().GetMethod("SetAllDirty").Invoke(text, null);
        }

        private bool Mend(object font)
        {
            if (Letters.IsSpare(font)) return false;
            if (Narrow.Fix(font))
            {
                log.LogInfo("Русские буквы есть: " + Members.Get(font, "name"));
                return true;
            }
            var letters = new Letters(font);
            var own = Own(font);
            if (own.Count == Russian.Length && !letters.AreWide())
            {
                // Итог проверки читает UGT: см. ugt-font-engine.
                log.LogInfo("Русские буквы есть: " + Members.Get(font, "name"));
                return false;
            }
            var spare = Members.Get(font, "fallbackFontAssetTable");
            if (!GameHasLetters(font, spare))
            {
                var file = letters.Similar();
                var name = Members.Get(font, "name") as string ?? "";
                object added;
                if (!created.TryGetValue(name, out added) || (Object)added == null)
                    created[name] = added = Create(font, Path.Combine(folder, file), letters, false)
                        ?? Create(font, Path.Combine(folder, file), letters, true);
                if (spare == null)
                {
                    spare = Activator.CreateInstance(font.GetType().GetProperty("fallbackFontAssetTable").PropertyType);
                    Members.Set(font, "fallbackFontAssetTable", spare);
                }
                spare.GetType().GetMethod("Insert").Invoke(spare, new[] { 0, added });
                log.LogInfo("Русские буквы для " + name + ": " + file);
            }
            if (own.Count > 0) Strip(font, own);
            return true;
        }

        private static List<char> Own(object font)
        {
            var own = new List<char>();
            foreach (var letter in Russian)
                if (Letters.Has(font, letter)) own.Add(letter);
            return own;
        }

        /// Есть ли все русские буквы в запасном шрифте, который выбрали авторы игры.
        private static bool GameHasLetters(object font, object spare)
        {
            var settings = Members.Class("TMPro.TMP_Settings, Unity.TextMeshPro");
            var common = settings == null ? null : settings.GetProperty("fallbackFontAssets");
            foreach (var list in new[] { spare, common == null ? null : common.GetValue(null, null) })
            {
                var count = (int)Members.Number(list, "Count", 0);
                for (var index = 0; index < count; index++)
                {
                    var next = list.GetType().GetMethod("get_Item").Invoke(list, new object[] { index });
                    if (next == null || ((Object)next).GetInstanceID() == ((Object)font).GetInstanceID()) continue;
                    if (!Letters.IsSpare(next)) Narrow.Fix(next);
                    if (!Letters.IsSpare(next) && Own(next).Count == Russian.Length && !new Letters(next).AreWide())
                        return true;
                }
            }
            return false;
        }

        private static object Create(object font, string path, Letters letters, bool isSmooth)
        {
            if (!File.Exists(path)) throw new FileNotFoundException(path);
            var mode = Members.Get(font, "atlasRenderMode");
            var smooth = isSmooth || mode == null || mode.ToString().Contains("SDF");
            var face = Members.Get(font, "faceInfo");
            foreach (var method in font.GetType().GetMethods())
            {
                var kinds = method.GetParameters();
                if (method.Name != "CreateFontAsset" || kinds.Length < 7 || kinds[0].ParameterType.Name != "Font")
                    continue;
                var values = new object[kinds.Length];
                values[0] = Load(kinds[0].ParameterType, path);
                values[1] = smooth ? 90 : (int)Members.Number(face, "pointSize", 16);
                values[2] = smooth ? 9 : Math.Max((int)Members.Number(font, "atlasPadding", 1), 1);
                values[3] = smooth ? Enum.Parse(kinds[3].ParameterType, "SDFAA") : mode;
                values[4] = values[5] = 1024;
                values[6] = Enum.Parse(kinds[6].ParameterType, "Dynamic");
                if (kinds.Length > 7) values[7] = true;
                object created;
                try
                {
                    created = method.Invoke(null, values);
                }
                catch (TargetInvocationException)
                {
                    // Для шрифта с резкими краями в игре нет подходящего рисования.
                    if (!smooth) return null;
                    throw;
                }
                if (created == null) break;
                Members.Set(created, "name", "UGT " + Path.GetFileNameWithoutExtension(path));
                var flags = created.GetType().GetProperty("hideFlags");
                if (flags != null) flags.SetValue(created, Enum.ToObject(flags.PropertyType, HideAndDontSave), null);
                Resize(created, letters);
                return created;
            }
            throw new NotSupportedException("эта версия TextMesh Pro не создаёт шрифты");
        }

        /// Открывает файл шрифта. Игра могла выбросить из Unity создание шрифта по
        /// имени файла, но сам движок это по-прежнему умеет.
        private static object Load(Type type, string path)
        {
            if (type.GetConstructor(new[] { typeof(string) }) != null) return Activator.CreateInstance(type, path);
            var open = type.GetMethod("Internal_CreateFontFromPath");
            if (open == null) throw new NotSupportedException("игра не умеет открывать файлы шрифтов");
            var font = Activator.CreateInstance(type);
            open.Invoke(null, new[] { font, path });
            return font;
        }

        /// Русские буквы должны быть той же высоты, что и английские.
        private static void Resize(object created, Letters letters)
        {
            var scale = letters.Height('H') / Math.Max(new Letters(created).Height('H'), 0.01f);
            if (scale <= 0.5f || scale >= 2) return;
            var face = Members.Get(created, "faceInfo");
            if (Members.Set(face, "scale", scale)) Members.Set(created, "faceInfo", face);
        }

        private void Strip(object font, List<char> own)
        {
            var known = Members.Get(font, "characterLookupTable");
            var table = Members.Get(font, "characterTable");
            // Буквы из этого списка TextMesh Pro не станет рисовать заново.
            var missing = Members.Get(font, "m_MissingUnicodesFromFontFile");
            foreach (var letter in own)
            {
                var key = new object[] { (uint)letter };
                var found = known.GetType().GetMethod("get_Item").Invoke(known, key);
                known.GetType().GetMethod("Remove", new[] { typeof(uint) }).Invoke(known, key);
                if (table != null) table.GetType().GetMethod("Remove").Invoke(table, new[] { found });
                if (missing != null) missing.GetType().GetMethod("Add").Invoke(missing, key);
            }
            log.LogInfo("Русские буквы убраны, их было " + own.Count + ": " + Members.Get(font, "name"));
        }
    }
}
