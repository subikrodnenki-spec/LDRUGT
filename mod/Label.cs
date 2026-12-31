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
        internal const float Loose = 1.2f;
        /// Тогда русскому можно занять столько места по сравнению с английским.
        internal const float Extra = 1.25f;
        /// Во столько раз можно опустить нижнюю границу размера, которую задала игра.
        internal const float Lower = 0.6f;
        /// Зазор до соседнего столбца, в долях ширины надписи.
        private const float Gap = 0.04f;
        /// Столько от ширины кнопки занимает надпись. Остальное скруглённые края
        /// рисунка и пустое место вокруг него: в 9th Dawn III это пятая часть.
        private const float Inside = 0.78f;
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
        // Самый мелкий размер, который задала игра. Ноль: ещё не известен.
        private float lowest;
        private bool isSpaced;
        // Место, которое можно занять. Ноль: ещё не измерено.
        private float maxWidth, maxHeight;
        // Английский вылезал из рамки вниз.
        private bool isLoose;
        // Сколько места на кнопке. Отрицательное: ещё не измерено, ноль: это не
        // кнопка или она ничего не ограничивает.
        private float button;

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
                isLoose = false;
                button = -1;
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
            // Измерения ниже портят строки, поэтому они проверяются первыми.
            var isTorn = !onlyWide && Wraps && IsTorn();
            if (Spread() || KeepGap())
            {
                looks = Looks;
                return true;
            }
            var fraction = Fraction(isTorn);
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
        private float Fraction(bool isTorn)
        {
            var wraps = Wraps;
            if (button < 0) button = Button();
            if (button > 0)
            {
                var line = Members.Number(text, "preferredWidth", 0);
                if (line > button * Spare && line <= Width * Spare) return button / line;
            }
            if (!wraps)
            {
                var width = Members.Number(text, "preferredWidth", 0);
                if (width <= Width * Spare || Grows()) return 1;
                if (maxWidth == 0) maxWidth = Room(Width, Original.Width(text, Original.Of(text), isMesh));
                return width <= maxWidth * Spare ? 1 : maxWidth / width;
            }
            if (onlyWide) return 1;
            var height = Members.Number(text, "preferredHeight", 0);
            var isHigh = Height >= 1 && height > Height * Spare && !Grows();
            if (isHigh && maxHeight == 0)
            {
                var english = IsSized
                    ? Original.SmallestHeight(text, Original.Of(text), Width, Members.Number(text, "fontSizeMin", 0))
                    : Original.Height(text, Original.Of(text), isMesh, Width);
                isLoose = english > Height * Loose;
                maxHeight = isLoose ? english * Extra : Math.Max(Height, english);
            }
            // Если и английский вылезал из рамки, обрезанный конец ничего не значит.
            var isCut = isMesh && !isLoose && Members.Is(text, "isTextTruncated");
            var fraction = isTorn || isCut ? Step : LongestWord();
            if (!isHigh) return fraction;
            if (isLoose && IsSized)
                height = Original.SmallestHeight(text, last, Width, Members.Number(text, "fontSizeMin", 0));
            // В строку из букв поменьше помещается больше слов, поэтому высота
            // меняется как квадрат их размера.
            return height <= maxHeight * Spare ? fraction : Math.Min(fraction, (float)Math.Sqrt(maxHeight / height));
        }

        // Надпись бывает намного шире кнопки, на которой лежит: английское слово
        // короткое, и авторы игры этого не замечали.
        private float Button()
        {
            var parent = box.parent;
            if (parent == null || !Members.Has(parent, "Image")) return 0;
#if IL2CPP
            var frame = Members.Wrap(parent, typeof(RectTransform)) as RectTransform;
#else
            var frame = parent as RectTransform;
#endif
            var scale = Members.Number(Members.Get(box, "localScale"), "x", 1);
            if (frame == null || scale <= 0) return 0;
            var shown = frame.rect.width / scale;
            if (shown < 1 || shown >= Width) return 0;
            var english = Original.Width(text, Original.Of(text), isMesh);
            // Английский шире рисунка: это не кнопка, а, например, значок рядом.
            return english <= 0 || english > shown ? 0 : Math.Max(english, shown * Inside);
        }

        // Английский помещался в одну строку, и промежуток между строками никто
        // не проверял. Если он отрицательный, русские строки налезают друг на друга.
        private bool Spread()
        {
            if (!isMesh || Members.Number(text, "lineSpacing", 0) >= 0 || !Wraps) return false;
            if (Members.Number(Members.Get(text, "textInfo"), "lineCount", 0) < 2) return false;
            var english = Original.Of(text);
            if (string.IsNullOrEmpty(english) || english.IndexOf('\n') >= 0) return false;
            return Original.Width(text, english, true) <= Width * Spare && Members.Set(text, "lineSpacing", 0f);
        }

        // Английский не доходил до края столбца, а русский, уменьшенный ровно по
        // ширине, слипается со следующим.
        private bool KeepGap()
        {
            if (isSpaced || !IsSized || box.parent == null || !Members.Has(box.parent, "GridLayoutGroup")) return false;
            // Последние четыре бита: по левому краю.
            var side = Convert.ToInt32(Members.Get(text, "alignment") ?? 0) & 15;
            if (side != 1 || Members.Number(text, "preferredWidth", 0) < Width * (1 - Gap)) return false;
            isSpaced = true;
            var margin = Members.Get(text, "margin");
            var right = margin == null ? null : margin.GetType().GetField("z");
            if (right == null || (float)right.GetValue(margin) != 0) return false;
            right.SetValue(margin, Width * Gap);
            return Members.Set(text, "margin", margin);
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
            var name = isMesh ? "fontSizeMin" : "resizeTextMinSize";
            var current = Members.Number(text, name, 0);
            if (lowest == 0) lowest = current;
            var limit = Math.Min(lowest * Lower, Members.Number(text, isMesh ? "fontSizeMax" : "resizeTextMaxSize", 0) * Smallest);
            if (limit < 1 || current <= limit * 1.01f) return false;
            return Members.Set(text, name, isMesh ? (object)limit : (int)limit);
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

        /// Размер букв подбирает TextMesh Pro.
        private bool IsSized { get { return isMesh && IsFitted; } }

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
