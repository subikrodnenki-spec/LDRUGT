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
        // Сколько места занимал английский, если он вылезал из рамки, иначе ноль.
        // Измерение заново раскладывает надпись, поэтому ответ запоминается.
        private static readonly Dictionary<TMP_Text, KeyValuePair<string, float>> Loose =
            new Dictionary<TMP_Text, KeyValuePair<string, float>>();

        /// Возвращает true, если размер букв изменён.
        public static bool Shrink(TMP_Text text)
        {
            var box = text.rectTransform.rect;
            if (box.width < 1 || Original.IsSpoiled(text)) return false;
            var spills = IsCut(text) || IsTooTall(text, box.height);
            // Всё, что видно по строкам, нужно узнать до измерения английского.
            var isNarrow = IsTorn(text) || IsTooWide(text, box.width);
            if (!isNarrow && !spills) return false;
            var smallest = Smallest;
            if (!isNarrow)
            {
                var height = text.preferredHeight;
                var room = LooseHeight(text, box.width, box.height) * Label.Extra;
                // Размер, при котором русский займёт не больше места, чем
                // английский с запасом. Высота меняется как квадрат размера.
                if (room > 0) smallest = Mathf.Clamp((float)Math.Sqrt(room / height), Smallest, 1);
                if (smallest > 0.97f) return false;
            }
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

        // Английский тоже вылезал из рамки: место игра отводит по-своему.
        private static float LooseHeight(TMP_Text text, float width, float height)
        {
            var english = Original.Of(text);
            if (string.IsNullOrEmpty(english) || height < 1) return 0;
            KeyValuePair<string, float> known;
            if (Loose.TryGetValue(text, out known) && known.Key == english) return known.Value;
            if (Loose.Count > Limit) Loose.Clear();
            var shown = Original.Height(text, english, true, width);
            if (shown <= height * Label.Loose) shown = 0;
            Loose[text] = new KeyValuePair<string, float>(english, shown);
            return shown;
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
