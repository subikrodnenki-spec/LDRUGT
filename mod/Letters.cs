// Размеры букв шрифта в долях его кегля: так сравниваются разные шрифты.
using System;
using System.Collections.Generic;

namespace Ugt
{
    internal class Letters
    {
        // Во сколько раз русская «о» шире английской, если она шириной с иероглиф.
        private const float Wide = 1.5f;
        // Эти шрифты есть почти везде, и авторы их не выбирали.
        private static readonly string[] Spare = { "Liberation Sans", "Tahoma" };
        private static readonly string[] Serif = { "serif", "times", "garamond", "georgia", "playfair", "roman" };
        private const string Latin = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        private const string Russian = "абвгдежзиклмнопрстуцчшыьэюя";

        private readonly object font;
        private readonly float size;

        public Letters(object font)
        {
            this.font = font;
            var face = Members.Get(font, "faceInfo");
            var points = Members.Number(face, "pointSize", 0);
            var scale = Members.Number(face, "scale", 1);
            size = points > 0 ? (scale > 0 ? scale : 1) / points : 0;
        }

        public float Advance(char letter)
        {
            return Metric(letter, "horizontalAdvance");
        }

        public float Height(char letter)
        {
            return Metric(letter, "height");
        }

        public float Width(char letter)
        {
            return Metric(letter, "width");
        }

        /// Рисунок буквы, каким его хранит шрифт.
        public object Glyph(char letter)
        {
            return Members.Get(Find(font, letter), "glyph");
        }

        /// Переводит доли кегля обратно в единицы шрифта.
        public float ToFont(float part)
        {
            return size > 0 ? part / size : 0;
        }

        /// Средняя ширина буквы вместе с промежутком после неё.
        public float LatinAdvance()
        {
            return Average(Latin, letter => Advance(letter));
        }

        /// Средний промежуток между буквами.
        public float LatinGap()
        {
            return Average(Latin, Gap);
        }

        /// Какая часть промежутка стоит слева от буквы.
        public float LatinLeft()
        {
            return Average(Latin, letter => Metric(letter, "horizontalBearingX"));
        }

        public float RussianGap()
        {
            return Average(Russian, Gap);
        }

        /// Буквы пиксельного шрифта складываются из одинаковых клеток, поэтому
        /// все их размеры кратны одному числу.
        public bool ArePixels()
        {
            var sizes = new List<float>();
            foreach (var letter in Latin)
                foreach (var metric in new[] { "width", "height", "horizontalAdvance" })
                {
                    var value = Metric(letter, metric);
                    if (value > 0) sizes.Add(value);
                }
            if (sizes.Count < 30) return false;
            for (var cell = 0.05f; cell < 0.2f; cell += 0.0005f)
            {
                var misses = 0;
                foreach (var value in sizes)
                    if (Math.Abs(value / cell - Math.Round(value / cell)) > 0.08f) misses++;
                if (misses * 20 <= sizes.Count) return true;
            }
            return false;
        }

        /// Есть ли буква в шрифте. Шрифт, который рисует буквы по ходу игры,
        /// попробует её добавить.
        public static bool Has(object font, char letter)
        {
            var check = font.GetType().GetMethod(
                "HasCharacter", new[] { typeof(char), typeof(bool), typeof(bool) });
            if (check != null) return (bool)check.Invoke(font, new object[] { letter, false, true });
            return Find(font, letter) != null;
        }

        /// Русская буква шириной с иероглиф.
        public bool AreWide()
        {
            return Advance('о') > Advance('o') * Wide && Advance('o') > 0;
        }

        public static bool IsSpare(object font)
        {
            return Array.IndexOf(Spare, Members.Get(Members.Get(font, "faceInfo"), "familyName") as string) >= 0;
        }

        /// Файл из папки `fonts`, больше всего похожий на этот шрифт.
        public string Similar()
        {
            if (ArePixels()) return LatinAdvance() > 0.75f ? "PressStart2P.ttf" : "Tiny5.ttf";
            var face = Members.Get(font, "faceInfo");
            var name = (Members.Get(font, "name") + " " + Members.Get(face, "familyName") + " "
                + Members.Get(face, "styleName")).ToLowerInvariant();
            foreach (var word in Serif)
                if (name.Contains(word) && !name.Contains("sans")) return "PTSerif.ttf";
            foreach (var word in new[] { "bold", "black", "heavy" })
                if (name.Contains(word)) return "PTSans-Bold.ttf";
            return "PTSans.ttf";
        }

        private static object Find(object font, char letter)
        {
            var known = Members.Get(font, "characterLookupTable");
            if (known == null) return null;
            var key = new object[] { (uint)letter };
            var type = known.GetType();
            return (bool)type.GetMethod("ContainsKey").Invoke(known, key)
                ? type.GetMethod("get_Item").Invoke(known, key)
                : null;
        }

        private float Gap(char letter)
        {
            return Advance(letter) - Width(letter);
        }

        private float Average(string letters, Func<char, float> measure)
        {
            float sum = 0;
            var count = 0;
            foreach (var letter in letters)
            {
                if (Advance(letter) <= 0) continue;
                sum += measure(letter);
                count++;
            }
            return count == 0 ? 0 : sum / count;
        }

        private float Metric(char letter, string name)
        {
            var found = Has(font, letter) ? Find(font, letter) : null;
            return Members.Number(Members.Get(Members.Get(found, "glyph"), "metrics"), name, 0) * size;
        }
    }
}
