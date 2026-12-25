// Анимация Text Animator и перевод, который пришёл, когда английский текст уже
// показан: анимация остановилась, и новые буквы нужно дорисовать.
using System;
using System.Collections.Generic;
using System.Reflection;
using TMPro;
using UnityEngine;

namespace Ugt
{
    internal class Swaps
    {
        private const int Limit = 2000;
        // За столько секунд заканчивается любое появление букв.
        private const float Appeared = 10;
        private readonly Dictionary<TMP_Text, bool> original = new Dictionary<TMP_Text, bool>();
        private readonly List<TMP_Text> replaced = new List<TMP_Text>();

        public void OriginalShown(TMP_Text text)
        {
            if (original.Count > Limit) original.Clear();
            original[text] = true;
        }

        public void TranslationShown(TMP_Text text)
        {
            if (original.Remove(text)) replaced.Add(text);
        }

        public void Refresh()
        {
            if (replaced.Count == 0) return;
            var texts = replaced.ToArray();
            replaced.Clear();
            foreach (var text in texts)
                if (text != null) Reread(text);
        }

        /// Изменились буквы или их размер, а сам текст прежний.
        public static void Redraw(TMP_Text text)
        {
            foreach (var part in text.GetComponents<Component>())
            {
                if ((object)part == null || !IsFebucci(part.GetType())) continue;
                var redraw = part.GetType().GetMethod("ScheduleMeshRefresh", Type.EmptyTypes);
                if (redraw == null) continue;
                redraw.Invoke(part, null);
                Draw(part, 0);
            }
        }

        // Игра может двигать анимацию сама и только пока печатается реплика.
        // Первый проход замечает новые буквы, второй их рисует.
        private static void Draw(object animator, float seconds)
        {
            var animate = animator.GetType().GetMethod("Animate", new[] { typeof(float) });
            if (animate == null) return;
            animate.Invoke(animator, new object[] { seconds });
            animate.Invoke(animator, new object[] { seconds });
        }

        // Text Animator есть не в каждой игре, поэтому он ищется по имени.
        private static void Reread(TMP_Text text)
        {
            object animator = null;
            MethodInfo setText = null;
            foreach (var part in text.GetComponents<Component>())
            {
                if ((object)part == null || !IsFebucci(part.GetType())) continue;
                // Печать по буквам рассчитана на длину английского текста.
                var skip = part.GetType().GetMethod("SkipTypewriter", Type.EmptyTypes);
                if (skip != null) skip.Invoke(part, null);
                var set = part.GetType().GetMethod("SetText", new[] { typeof(string), typeof(bool) });
                if (set == null) continue;
                animator = part;
                setText = set;
            }
            if (animator == null) return;
            setText.Invoke(animator, new object[] { text.text, false });
            Draw(animator, Appeared);
        }

        private static bool IsFebucci(Type type)
        {
            return type.Namespace != null && type.Namespace.StartsWith("Febucci.UI", StringComparison.Ordinal);
        }
    }
}
