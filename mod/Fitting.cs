// Русские слова длиннее английских. Если надпись порвалась посреди слова или не
// влезла целиком, её шрифт уменьшается, но не больше чем вдвое.
using System;
using System.Collections.Generic;
using TMPro;
using UnityEngine;

namespace Ugt
{
    internal static class Fitting
    {
        private const float Smallest = 0.5f;
        private const int Limit = 2000;
        // Насколько можно уменьшить надпись с таким текстом. Измерение заново
        // раскладывает её, поэтому ответ запоминается.
        private static readonly Dictionary<TMP_Text, KeyValuePair<string, float>> Known =
            new Dictionary<TMP_Text, KeyValuePair<string, float>>();
        // Самый мелкий размер букв, который задала игра. Ноль: размер подбирает мод.
        private static readonly Dictionary<TMP_Text, float> Lowest = new Dictionary<TMP_Text, float>();

        /// Возвращает true, если размер букв изменён.
        public static bool Shrink(TMP_Text text)
        {
            var box = text.rectTransform.rect;
            if (box.width < 1 || Original.IsSpoiled(text)) return false;
            var spills = IsCut(text) || IsTooTall(text, box.height);
            // Всё, что видно по строкам, нужно узнать до измерения английского.
            var isNarrow = IsTorn(text) || IsTooWide(text, box.width);
            if (!isNarrow && !spills) return false;
            var lowest = GameLowest(text);
            var smallest = isNarrow ? Limited(text, lowest) : Least(text, box.width, box.height, lowest);
            if (smallest > 0.97f) return false;
            if (!text.enableAutoSizing)
            {
                text.fontSizeMax = text.fontSize;
                text.fontSizeMin = text.fontSize * smallest;
                text.enableAutoSizing = true;
                return true;
            }
            if (text.fontSizeMin > text.fontSizeMax * smallest * 1.01f)
            {
                // Игра уже подбирает размер сама, но её нижней границы не хватило.
                text.fontSizeMin = text.fontSizeMax * smallest;
                return true;
            }
            return false;
        }

        // Строка кончилась буквой, и следующая с буквы начинается.
        private static bool IsTorn(TMP_Text text)
        {
            var info = text.textInfo;
            if (info == null) return false;
            for (var line = 0; line + 1 < info.lineCount; line++)
            {
                var last = info.lineInfo[line].lastCharacterIndex;
                if (last + 1 < info.characterCount
                    && char.IsLetter(info.characterInfo[last].character)
                    && char.IsLetter(info.characterInfo[last + 1].character)) return true;
            }
            return false;
        }

        // Если английский тоже вылезал из рамки, место игра отводит по-своему, и
        // русскому хватит места английского с запасом.
        private static float Least(TMP_Text text, float width, float height, float lowest)
        {
            var english = Original.Of(text);
            if (string.IsNullOrEmpty(english) || height < 1) return Limited(text, lowest);
            var key = english + "\0" + text.text;
            KeyValuePair<string, float> known;
            if (Known.TryGetValue(text, out known) && known.Key == key) return known.Value;
            var russian = text.preferredHeight;
            var shown = Original.SmallestHeight(text, english, width, lowest);
            var least = Limited(text, lowest);
            if (shown > height * Label.Loose)
            {
                if (lowest > 0) russian = Original.SmallestHeight(text, text.text, width, lowest);
                // Высота меняется как квадрат размера.
                least = Mathf.Clamp((float)Math.Sqrt(shown * Label.Extra / russian), Smallest, 1);
                if (lowest > 0) least *= lowest / text.fontSizeMax;
            }
            if (Known.Count > Limit) Known.Clear();
            Known[text] = new KeyValuePair<string, float>(key, least);
            return least;
        }

        private static float GameLowest(TMP_Text text)
        {
            float lowest;
            if (Lowest.TryGetValue(text, out lowest)) return lowest;
            if (Lowest.Count > Limit) Lowest.Clear();
            return Lowest[text] = text.enableAutoSizing ? text.fontSizeMin : 0;
        }

        /// До какой доли самого крупного размера уменьшать. Часто игра разрешает
        /// размеры от 18 до 72, и половины крупного мало: на экране буквы мелкие.
        private static float Limited(TMP_Text text, float lowest)
        {
            return lowest > 0 && text.fontSizeMax > 0
                ? Mathf.Clamp(lowest * Label.Lower / text.fontSizeMax, 0, Smallest)
                : Smallest;
        }

        // Конец надписи заменён многоточием или отброшен.
        private static bool IsCut(TMP_Text text)
        {
            var cut = Reflect.Member(text, "isTextTruncated");
            return cut is bool && (bool)cut;
        }

        // Длинная строка без переносов. Если размер букв игра подбирает сама,
        // значит, надпись должна помещаться в рамку.
        private static bool IsTooWide(TMP_Text text, float width)
        {
            return text.enableAutoSizing && text.textInfo != null && text.textInfo.lineCount == 1
                && text.preferredWidth > width * 1.05f && text.fontSize <= text.fontSizeMin * 1.01f;
        }

        private static bool IsTooTall(TMP_Text text, float height)
        {
            return text.textInfo != null && text.textInfo.lineCount > 1 && height >= 1
                && text.preferredHeight > height * 1.05f && !GrowsWithText(text);
        }

        // Высоту таких надписей игра подбирает под текст сама.
        private static bool GrowsWithText(TMP_Text text)
        {
            if (Members.Has(text, "ContentSizeFitter")) return true;
            var parent = text.transform.parent;
            return parent != null
                && (Members.Has(parent, "ContentSizeFitter")
                    || Members.Has(parent, "VerticalLayoutGroup"));
        }
    }
}
