// Одна надпись на экране: TextMesh Pro или обычный текст Unity.
//
// Размер букв меняется, только если перевод занимает больше места, чем рамка
// и английский текст, и не больше чем вдвое. С новым текстом размер подбирается
// заново от того, что был в игре.
using System;
using UnityEngine;

namespace Ugt
{
    internal class Label
    {
        private const float Smallest = 0.5f, Step = 0.94f, Spare = 1.03f;
        /// Если английский вылезал из рамки настолько, рамка ничего не значит.
        private const float Loose = 1.2f;
        /// Столько раз после замены текста игра может передвинуть надпись.
        private const int Looks = 4;
        /// Если буквы не появляются дольше, печать по буквам закончилась.
        private const float Quiet = 0.4f;

        private readonly object text;
        private readonly RectTransform box;
        private readonly bool isMesh, isRevealed;
        // Перенесённые строки TextMesh Pro подгоняет кто-то другой.
        private readonly bool onlyWide;
        private string last;
        private int looks;
        private bool open;
        private float progress, since;
        // Каким размер букв был в игре и каким стал. Ноль: он не менялся.
        private float size, given;
        // Место, которое можно занять. Ноль: ещё не измерено.
        private float maxWidth, maxHeight;

        /// Русский текст появился при последнем взгляде.
        public bool IsNew { get; private set; }

        public object Text { get { return text; } }

        public Label(object text, RectTransform box, bool isMesh, bool onlyWide)
        {
            this.text = text;
            this.box = box;
            this.isMesh = isMesh;
            this.onlyWide = onlyWide;
            isRevealed = Members.Get(text, "RevealProgress") is float;
        }

        /// Возвращает true, если размер букв изменился.
        public bool Look(float now)
        {
            var current = Members.Get(text, "text") as string;
            if (string.IsNullOrEmpty(current)) return false;
            IsNew = current != last && Cyrillic.IsIn(current);
            if (current != last)
            {
                // Текст, который игра печатает по буквам, растёт. Он всё тот же.
                if (last == null || !current.StartsWith(last, StringComparison.Ordinal)) Restore();
                last = current;
                looks = Looks;
                open = false;
                since = now;
                maxWidth = maxHeight = 0;
                return false;
            }
            if (!Cyrillic.IsIn(current)) return false;
            if (!open) Reveal(now);
            if (looks == 0) return false;
            looks--;
            return Shrink();
        }

        // Игра показывает текст по буквам и остановилась там, где кончался
        // английский: конец русского текста не виден.
        private void Reveal(float now)
        {
            var name = isRevealed ? "RevealProgress" : "maxVisibleCharacters";
            if (!isRevealed && !isMesh)
            {
                open = true;
                return;
            }
            var shown = Members.Number(text, name, 0);
            if (shown != progress || Members.Is(text, "Revealing"))
            {
                progress = shown;
                since = now;
            }
            if (shown <= 0 || now - since < Quiet) return;
            open = true;
            // Даже когда показано всё, видимый край мог остаться от английского.
            if (isRevealed) Members.Set(text, name, 1f);
            else if (shown < Letters() && shown >= EnglishLetters()) Members.Set(text, name, 99999);
        }

        private int Letters()
        {
            return (int)Members.Number(Members.Get(text, "textInfo"), "characterCount", last.Length);
        }

        private int EnglishLetters()
        {
            var english = Original.Of(text);
            if (english == null) return int.MaxValue;
            // Теги TextMesh Pro не показывает и не считает.
            int count = 0, tag = 0;
            foreach (var letter in english)
            {
                if (letter == '<') tag++;
                else if (letter == '>' && tag > 0) tag--;
                else if (tag == 0) count++;
            }
            return count;
        }

        private bool Shrink()
        {
            if (Width < 1) return false;
            var fraction = Fraction();
            if (fraction >= 1) return false;
            if (IsFitted) return !onlyWide && LowerLimit();
            var current = Members.Number(text, "fontSize", 0);
            if (current <= 0) return false;
            if (size == 0 || Math.Abs(current - given) > 0.6f) size = current;
            // Размер подбирается за несколько взглядов: TextMesh Pro
            // раскладывает текст только в конце кадра.
            var next = Math.Max(size * Smallest, current * Math.Min(Step, Math.Max(fraction, 0.6f)));
            if (!isMesh) next = (int)next;
            if (next > current * 0.995f) return false;
            looks = Looks;
            given = next;
            return SetSize(next);
        }

        /// Во сколько раз уменьшить буквы, чтобы всё поместилось.
        private float Fraction()
        {
            var wraps = Wraps;
            if (!wraps)
            {
                var width = Members.Number(text, "preferredWidth", 0);
                if (width <= Width * Spare || Grows()) return 1;
                if (maxWidth == 0) maxWidth = Room(Width, Original.Width(text, Original.Of(text), isMesh));
                return width <= maxWidth * Spare ? 1 : maxWidth / width;
            }
            if (onlyWide) return 1;
            var fraction = IsTorn() || (isMesh && Members.Is(text, "isTextTruncated")) ? Step : LongestWord();
            var height = Members.Number(text, "preferredHeight", 0);
            if (Height < 1 || height <= Height * Spare || Grows()) return fraction;
            if (maxHeight == 0) maxHeight = Room(Height, Original.Height(text, Original.Of(text), isMesh, Width));
            // В строку из букв поменьше помещается больше слов, поэтому высота
            // меняется как квадрат их размера.
            return height <= maxHeight * Spare ? fraction : Math.Min(fraction, (float)Math.Sqrt(maxHeight / height));
        }

        private static float Room(float box, float english)
        {
            return english > box * Loose ? float.MaxValue : Math.Max(box, english);
        }

        // Слово длиннее строки обычный текст Unity рвёт посередине.
        private float LongestWord()
        {
            if (isMesh) return 1;
            var longest = "";
            foreach (var word in last.Split(' ', '\n', '\t', '<', '>', '-'))
                if (word.Length > longest.Length) longest = word;
            var width = Original.Width(text, longest, false);
            return width <= Width ? 1 : Width / width;
        }

        // Размер букв игра подбирает сама, но её нижней границы не хватило.
        private bool LowerLimit()
        {
            var lowest = isMesh ? "fontSizeMin" : "resizeTextMinSize";
            var limit = Members.Number(text, isMesh ? "fontSizeMax" : "resizeTextMaxSize", 0) * Smallest;
            if (limit < 1 || Members.Number(text, lowest, 0) <= limit) return false;
            return Members.Set(text, lowest, isMesh ? (object)limit : (int)limit);
        }

        private void Restore()
        {
            // Размер, который игра успела поменять сама, остаётся.
            if (size != 0 && Math.Abs(Members.Number(text, "fontSize", 0) - given) < 0.6f) SetSize(size);
            size = given = 0;
        }

        private bool SetSize(float value)
        {
            return Members.Set(text, "fontSize", isMesh ? (object)value : (int)Math.Round(value));
        }

        private float Width { get { return box == null ? 0 : box.rect.width; } }

        private float Height { get { return box == null ? 0 : box.rect.height; } }

        private bool IsFitted
        {
            get { return Members.Is(text, isMesh ? "enableAutoSizing" : "resizeTextForBestFit"); }
        }

        private bool Wraps
        {
            get
            {
                if (!isMesh) return Convert.ToInt32(Members.Get(text, "horizontalOverflow") ?? 1) == 0;
                var wraps = Members.Get(text, "enableWordWrapping");
                // В новых версиях это не «да или нет», а способ переноса.
                return wraps is bool
                    ? (bool)wraps
                    : Convert.ToInt32(Members.Get(text, "textWrappingMode") ?? 1) % 3 == 1;
            }
        }

        // Строка кончилась буквой, и следующая с буквы начинается.
        private bool IsTorn()
        {
            if (!isMesh) return false;
            var info = Members.Get(text, "textInfo");
            var lines = (int)Members.Number(info, "lineCount", 0);
            var letters = Members.Get(info, "characterInfo");
            var rows = Members.Get(info, "lineInfo");
            if (lines < 2 || letters == null || rows == null) return false;
            var count = (int)Members.Number(info, "characterCount", 0);
            for (var line = 0; line + 1 < lines; line++)
            {
                var end = (int)Members.Number(Item(rows, line), "lastCharacterIndex", count);
                if (end + 1 < count && IsLetter(Item(letters, end)) && IsLetter(Item(letters, end + 1))) return true;
            }
            return false;
        }

        private static bool IsLetter(object info)
        {
            var letter = Members.Get(info, "character");
            return letter is char && char.IsLetter((char)letter);
        }

        private static object Item(object array, int index)
        {
            var list = array as Array;
            if (list != null) return list.GetValue(index);
            var item = array.GetType().GetProperty("Item");
            return item == null ? null : item.GetValue(array, new object[] { index });
        }

        // Место под такую надпись игра подбирает по тексту сама.
        private bool Grows()
        {
            if (Members.Has(box, "ContentSizeFitter")) return true;
            var parent = box.parent;
            return parent != null && (Members.Has(parent, "ContentSizeFitter")
                || (Wraps && Members.Has(parent, "VerticalLayoutGroup")));
        }
    }
}
