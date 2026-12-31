// Подбирает шрифт для русских букв, если в шрифте игры их нет.
//
// Шрифт, который для этого выбрали сами авторы игры, остаётся. Иначе по виду
// английских букв (пиксельные, жирные, с засечками) берётся похожий из папки
// `fonts`, и его буквы подгоняются по высоте. Меняется только память игры.
using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using BepInEx.Logging;
using TMPro;
using UnityEngine;

namespace Ugt
{
    /// Шрифт игры и тот, что показывает вместо него русские буквы.
    internal class Replacement
    {
        /// Промежуток между буквами и ширина пробела, в долях кегля.
        public float GameGap, GameSpace, Gap, Space;
    }

    internal class Fonts
    {
        private const string Sample = "ожщыЯ";
        // Некоторые шрифты сами возвращают убранные буквы. Бороться с ними
        // бесконечно нельзя.
        private const int Attempts = 3;

        private readonly ManualLogSource log;
        private readonly string folder;
        private readonly Dictionary<TMP_FontAsset, int> stripped = new Dictionary<TMP_FontAsset, int>();
        private readonly Dictionary<TMP_FontAsset, Replacement> prepared = new Dictionary<TMP_FontAsset, Replacement>();

        public Fonts(ManualLogSource log)
        {
            this.log = log;
            folder = Path.Combine(Path.GetDirectoryName(typeof(Fonts).Assembly.Location), "fonts");
        }

        public bool IsPrepared(TMP_FontAsset font)
        {
            return (object)font == null || prepared.ContainsKey(font);
        }

        /// Ничего не возвращает, если русские буквы берутся из шрифта игры.
        public Replacement ReplacementFor(TMP_FontAsset font)
        {
            Replacement found;
            return (object)font != null && prepared.TryGetValue(font, out found) ? found : null;
        }

        /// Чинит шрифт заранее, чтобы первая же русская надпись легла правильно.
        /// Возвращает true, если шрифт изменился.
        public bool Prepare(TMP_FontAsset font)
        {
            if (font == null || IsPrepared(font)) return false;
            prepared[font] = null;
            if (Letters.IsSpare(font)) return false;
            if (Narrow.Fix(font))
            {
                log.LogInfo("Русские буквы есть: " + font.name);
                return true;
            }
            var hasLetters = HasLetters(font);
            if (hasLetters && !IsWide(font))
            {
                // Итог проверки читает UGT: см. ugt-font-engine.
                log.LogInfo("Русские буквы есть: " + font.name);
                return false;
            }
            if (!GameHasLetters(font))
            {
                try
                {
                    prepared[font] = Add(font);
                }
                catch (Exception error)
                {
                    // Останется запасной шрифт из настроек XUnity.AutoTranslator.
                    log.LogWarning("Похожий шрифт не создан: " + error);
                }
            }
            if (hasLetters) Strip(font);
            return hasLetters || prepared[font] != null;
        }

        /// Возвращает true, если надпись нужно разложить заново.
        public bool Repair(TMP_Text text)
        {
            var font = text.font;
            if (font == null) return false;
            var changed = Prepare(font);
            if (!changed && stripped.ContainsKey(font) && IsWide(font)) changed = Strip(font);
            foreach (var next in List(Reflect.Member(font, "fallbackFontAssetTable")))
                if (next != font && IsWide(next)) changed |= Narrow.Fix(next) || Strip(next);
            if (changed) text.SetAllDirty();
            return changed;
        }

        private Replacement Add(TMP_FontAsset font)
        {
            var letters = new Letters(font);
            var file = letters.Similar();
            var created = Create(font, Path.Combine(folder, file), false) ?? Create(font, Path.Combine(folder, file), true);
            var scale = letters.Height('H') / Math.Max(new Letters(created).Height('H'), 0.01f);
            if (scale > 0.5f && scale < 2)
            {
                var face = Reflect.Member(created, "faceInfo");
                Reflect.Set(face, "scale", "m_Scale", scale);
                Reflect.Set(created, "faceInfo", "m_FaceInfo", face);
            }
            var table = Reflect.Member(font, "fallbackFontAssetTable") as List<TMP_FontAsset>;
            if (table == null)
            {
                table = new List<TMP_FontAsset>();
                Reflect.Set(font, "fallbackFontAssetTable", "m_FallbackFontAssetTable", table);
            }
            table.Insert(0, created);
            log.LogInfo("Русские буквы для " + font.name + ": " + file);
            var added = new Letters(created);
            return new Replacement
            {
                GameGap = letters.LatinGap(),
                GameSpace = letters.Advance(' '),
                Gap = added.RussianGap(),
                Space = added.Advance(' '),
            };
        }

        // Набор параметров `CreateFontAsset` в разных версиях одинаковый, но
        // часть его типов переезжала из библиотеки в библиотеку.
        private static TMP_FontAsset Create(TMP_FontAsset original, string path, bool isSmooth)
        {
            if (!File.Exists(path)) throw new FileNotFoundException(path);
            var mode = Reflect.Member(original, "atlasRenderMode");
            var smooth = isSmooth || mode == null || mode.ToString().Contains("SDF");
            var points = smooth ? 90 : (int)Reflect.Number(Reflect.Member(original, "faceInfo"), "pointSize");
            var padding = smooth ? 9 : Math.Max((int)Reflect.Number(original, "atlasPadding"), 1);
            foreach (var method in typeof(TMP_FontAsset).GetMethods(BindingFlags.Public | BindingFlags.Static))
            {
                var kinds = method.GetParameters();
                if (method.Name != "CreateFontAsset" || kinds.Length < 7 || kinds[0].ParameterType != typeof(Font))
                    continue;
                var values = new object[kinds.Length];
                values[0] = new Font(path);
                values[1] = points;
                values[2] = padding;
                values[3] = smooth ? Enum.Parse(kinds[3].ParameterType, "SDFAA") : mode;
                values[4] = values[5] = 1024;
                values[6] = Enum.Parse(kinds[6].ParameterType, "Dynamic");
                if (kinds.Length > 7) values[7] = true;
                TMP_FontAsset created;
                try
                {
                    created = method.Invoke(null, values) as TMP_FontAsset;
                }
                catch (TargetInvocationException)
                {
                    // Для шрифта с резкими краями в игре нет подходящего рисования.
                    if (!smooth) return null;
                    throw;
                }
                if (created == null) break;
                created.name = "UGT " + Path.GetFileNameWithoutExtension(path);
                created.hideFlags = HideFlags.HideAndDontSave;
                return created;
            }
            throw new NotSupportedException("эта версия TextMesh Pro не создаёт шрифты");
        }

        /// Есть ли русские буквы в запасном шрифте, который выбрали авторы игры.
        private static bool GameHasLetters(TMP_FontAsset font)
        {
            var settings = typeof(TMP_FontAsset).Assembly.GetType("TMPro.TMP_Settings");
            var common = settings == null ? null : settings.GetProperty("fallbackFontAssets");
            var candidates = List(Reflect.Member(font, "fallbackFontAssetTable"));
            if (common != null) candidates.AddRange(List(common.GetValue(null, null)));
            foreach (var next in candidates)
            {
                if (next == font || Letters.IsSpare(next) || !HasLetters(next)) continue;
                if (!IsWide(next) || Narrow.Fix(next)) return true;
            }
            return false;
        }

        private bool Strip(TMP_FontAsset font)
        {
            int count;
            stripped.TryGetValue(font, out count);
            var letters = font.characterLookupTable;
            if (count >= Attempts || letters == null) return false;
            // Из таблицы `characterTable` TextMesh Pro может собрать словарь
            // заново, поэтому буквы убираются и из неё.
            var table = Reflect.Member(font, "characterTable") as List<TMP_Character>;
            // А буквы из этого списка он не станет рисовать заново.
            var missing = Reflect.Hidden(font, "m_MissingUnicodesFromFontFile") as ICollection<uint>;
            for (var code = Cyrillic.First; code <= Cyrillic.Last; code++)
            {
                TMP_Character letter;
                if (letters.TryGetValue(code, out letter))
                {
                    letters.Remove(code);
                    if (table != null) table.Remove(letter);
                }
                if (missing != null && !missing.Contains(code)) missing.Add(code);
            }
            stripped[font] = count + 1;
            log.LogInfo("Широкие русские буквы убраны: " + font.name);
            return true;
        }

        private static bool HasLetters(TMP_FontAsset font)
        {
            foreach (var letter in Sample)
                if (!Letters.Has(font, letter)) return false;
            return true;
        }

        private static bool IsWide(TMP_FontAsset font)
        {
            var known = font.characterLookupTable;
            if (known == null || !known.ContainsKey('о') || !known.ContainsKey('o')) return false;
            return new Letters(font).AreWide();
        }

        private static List<TMP_FontAsset> List(object fonts)
        {
            var found = new List<TMP_FontAsset>();
            var items = fonts as IEnumerable;
            if (items == null) return found;
            foreach (var item in items)
            {
                var font = item as TMP_FontAsset;
                if (font != null) found.Add(font);
            }
            return found;
        }
    }
}
