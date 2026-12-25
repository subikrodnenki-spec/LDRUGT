// Русские слова длиннее английских. Если надпись порвалась посреди слова или не
// влезла целиком, её шрифт уменьшается, но не больше чем вдвое.
using TMPro;

namespace Ugt
{
    internal static class Fitting
    {
        private const float Smallest = 0.5f;

        /// Возвращает true, если размер букв изменён.
        public static bool Shrink(TMP_Text text)
        {
            var box = text.rectTransform.rect;
            if (box.width < 1) return false;
            if (!IsTorn(text) && !IsCut(text) && !IsTooTall(text, box.height) && !IsTooWide(text, box.width))
                return false;
            if (!text.enableAutoSizing)
            {
                text.fontSizeMax = text.fontSize;
                text.fontSizeMin = text.fontSize * Smallest;
                text.enableAutoSizing = true;
                return true;
            }
            if (text.fontSizeMin > text.fontSizeMax * Smallest)
            {
                // Игра уже подбирает размер сама, но её нижней границы не хватило.
                text.fontSizeMin = text.fontSizeMax * Smallest;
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
