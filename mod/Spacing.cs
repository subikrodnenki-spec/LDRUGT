// Игра подбирает промежутки между буквами под свой шрифт. Если русские буквы
// взяты из другого, при тех же промежутках они слипаются или разъезжаются.
// Здесь промежутки пересчитываются, чтобы на вид остались прежними.
using System.Collections.Generic;
using TMPro;
using UnityEngine;

namespace Ugt
{
    internal class Spacing
    {
        private const float Smallest = 0.05f, Largest = 0.25f;
        private const int Limit = 2000;

        private struct Change
        {
            public float Letters, Words, NewLetters, NewWords;
        }

        private readonly Dictionary<TMP_Text, Change> changes = new Dictionary<TMP_Text, Change>();

        public bool IsAdjusted(TMP_Text text)
        {
            return changes.ContainsKey(text);
        }

        /// Возвращает true, если промежутки изменены.
        public bool Adjust(TMP_Text text, Replacement fonts)
        {
            if (fonts == null) return Restore(text);
            Change change;
            // Числа, которых здесь не ставили, задала игра.
            if (!changes.TryGetValue(text, out change) || !Same(text.characterSpacing, change.NewLetters))
                change.Letters = text.characterSpacing;
            if (!changes.ContainsKey(text) || !Same(text.wordSpacing, change.NewWords))
                change.Words = text.wordSpacing;

            // TextMesh Pro считает промежутки в сотых долях кегля.
            var gap = Mathf.Clamp(fonts.GameGap + change.Letters / 100, Smallest, Largest);
            change.NewLetters = (gap - fonts.Gap) * 100;
            change.NewWords = change.Words + (fonts.Space - fonts.GameSpace) * 100;
            if (changes.Count > Limit) changes.Clear();
            changes[text] = change;
            return Apply(text, change.NewLetters, change.NewWords);
        }

        /// Возвращает промежутки игры, когда надпись снова английская.
        public bool Restore(TMP_Text text)
        {
            Change change;
            if (!changes.TryGetValue(text, out change)) return false;
            changes.Remove(text);
            if (!Same(text.characterSpacing, change.NewLetters)) return false;
            return Apply(text, change.Letters, change.Words);
        }

        private static bool Apply(TMP_Text text, float letters, float words)
        {
            if (Same(text.characterSpacing, letters) && Same(text.wordSpacing, words)) return false;
            text.characterSpacing = letters;
            text.wordSpacing = words;
            return true;
        }

        private static bool Same(float a, float b)
        {
            return Mathf.Abs(a - b) < 0.05f;
        }
    }
}
