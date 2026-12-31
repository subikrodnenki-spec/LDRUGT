// Убирает пустоты вокруг русских букв.
//
// В китайских и японских шрифтах каждой русской букве отведено место целого
// иероглифа, и слово выглядит «р а з р я ж е н н ы м». Часто сами буквы при этом
// обычные, а лишние только пустоты по бокам. Тогда другой шрифт не нужен: буквы
// игры подходят к ней лучше любых чужих. Меняется только память игры.
using System.Collections.Generic;

namespace Ugt
{
    internal static class Narrow
    {
        private const string Russian =
            "абвгдеёжзийклмнопрстуфхцчшщъыьэюяАБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ";
        // Если без пустот строка почти не короче, широкие сами буквы.
        private const float Enough = 0.8f;

        /// Возвращает true, если буквы игры теперь стоят как надо.
        public static bool Fix(object font)
        {
            var letters = new Letters(font);
            if (!letters.AreWide()) return false;
            foreach (var letter in Russian)
                if (!Letters.Has(font, letter)) return false;

            float was = 0, will = 0;
            var gap = letters.LatinGap();
            foreach (var letter in Russian)
            {
                was += letters.Advance(letter);
                will += letters.Width(letter) + gap;
            }
            if (gap <= 0 || will > was * Enough) return false;

            // Промежуток делится между краями буквы так же, как у английских.
            var left = letters.LatinLeft();
            var done = new Dictionary<object, bool>();
            foreach (var letter in Russian)
            {
                var glyph = letters.Glyph(letter);
                // Одинаковые на вид буквы могут быть одним рисунком.
                var index = Members.Get(glyph, "index") ?? letter;
                if (done.ContainsKey(index)) continue;
                done[index] = true;
                var metrics = Members.Get(glyph, "metrics");
                var width = Members.Number(metrics, "width", 0);
                if (!Members.Set(metrics, "horizontalBearingX", letters.ToFont(left))
                    || !Members.Set(metrics, "horizontalAdvance", width + letters.ToFont(gap))
                    || !Members.Set(glyph, "metrics", metrics))
                    return false;
            }
            return true;
        }
    }
}
