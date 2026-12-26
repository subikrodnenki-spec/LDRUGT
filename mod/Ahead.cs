// Переводит надписи заранее и не даёт XUnity.AutoTranslator отключиться.
//
// Окна настроек, паузы и инвентаря игра держит готовыми, но скрытыми. Пока
// игрок их не открыл, их надписи переводятся по нескольку штук, и потом
// перевод появляется сразу, а не через секунду после английского.
using System;
using System.Collections.Generic;
using System.Reflection;
using UnityEngine;
using XUnity.AutoTranslator.Plugin.Core;
#if IL2CPP
using Il2CppInterop.Runtime;
#endif

namespace Ugt
{
    internal static class Ahead
    {
        /// Надписи на экране важнее, поэтому заранее переводится понемногу.
        private const int Together = 20;
        private const float Pause = 4;
        private const int Longest = 1500, Limit = 20000;

        private static readonly Dictionary<string, bool> Seen = new Dictionary<string, bool>();
        private static readonly List<string> Waiting = new List<string>();
        /// Сколько из `Waiting` уже спрошено и сколько ответов ещё не пришло.
        private static int taken, asked;
        private static float next = Pause / 2;
        private static bool failed;

        public static void Look(float now, params string[] kinds)
        {
            if (failed || !Limits.Ready) return;
            try
            {
                if (now >= next)
                {
                    next = now + Pause;
                    if (Seen.Count > Limit) Seen.Clear();
                    foreach (var kind in kinds) Find(kind);
                }
                while (asked < Together && taken < Waiting.Count) Ask(Waiting[taken++]);
                if (taken == 0 || taken < Waiting.Count) return;
                Waiting.Clear();
                taken = 0;
            }
            catch (Exception error)
            {
                failed = true;
                Watcher.Log.LogWarning("Заранее надписи не переводятся: " + error.Message);
            }
        }

        private static void Ask(string text)
        {
            asked++;
            Limits.Announce(text);
            // Перевод остаётся в памяти мода, поэтому сам ответ здесь не нужен.
            AutoTranslator.Default.TranslateAsync(text, result => asked--);
        }

        private static void Find(string kind)
        {
            var type = Members.Class(kind);
            if (type == null) return;
#if IL2CPP
            var found = Resources.FindObjectsOfTypeAll(Il2CppType.From(type));
#else
            var found = Resources.FindObjectsOfTypeAll(type);
#endif
            for (var index = 0; index < found.Length; index++)
            {
#if IL2CPP
                var text = Members.Get(Members.Wrap(found[index], type), "text") as string;
#else
                var text = Members.Get(found[index], "text") as string;
#endif
                if (text != null && text.Length <= Longest && English.IsIn(text) && !Cyrillic.IsIn(text) && !Seen.ContainsKey(text))
                {
                    Seen[text] = true;
                    Waiting.Add(text);
                }
            }
        }
    }

    internal static class English
    {
        public static bool IsIn(string text)
        {
            if (text == null) return false;
            var letters = 0;
            foreach (var letter in text)
            {
                letters = (letter >= 'a' && letter <= 'z') || (letter >= 'A' && letter <= 'Z') ? letters + 1 : 0;
                if (letters == 2) return true;
            }
            return false;
        }
    }

    /// Ограничения мода берегут чужие сайты: если игра печатает текст по буквам
    /// или меняет его без остановки, мод отключается до перезапуска. LDRUGT
    /// работает на этом же компьютере, поэтому счётчики просто обнуляются.
    internal static class Limits
    {
        private const string Core = ", XUnity.AutoTranslator.Plugin.Core", Space = "XUnity.AutoTranslator.Plugin.Core.";
        private const BindingFlags Any = BindingFlags.Instance | BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic;

        private static object checker, translators;
        private static FieldInfo repeats, frames, total;
        private static PropertyInfo endpoint, errors;
        private static object server;
        private static MethodInfo announce;
        private static bool failed;

        /// XUnity.AutoTranslator запустился и готов отвечать.
        public static bool Ready { get; private set; }

        public static void Reset()
        {
            if (failed) return;
            try
            {
                if (!Ready && !Prepare()) return;
                repeats.SetValue(checker, 0);
                frames.SetValue(checker, 0);
                total.SetValue(null, 0);
                var current = endpoint.GetValue(translators, null);
                if (current == null) return;
                errors = errors ?? current.GetType().GetProperty("ConsecutiveErrors", Any);
                errors.SetValue(current, 0, null);
            }
            catch (Exception error)
            {
                failed = true;
                Watcher.Log.LogWarning("Счётчики XUnity.AutoTranslator не найдены: " + error.Message);
            }
        }

        /// Предупреждает `UgtServer.cs`, что эта надпись пока не на экране.
        public static void Announce(string text)
        {
            if (failed) return;
            if (announce == null)
            {
                var current = endpoint.GetValue(translators, null);
                server = current == null ? null : current.GetType().GetProperty("Endpoint", Any).GetValue(current, null);
                announce = server == null ? null : server.GetType().GetMethod("Announce");
            }
            if (announce != null) announce.Invoke(server, new object[] { text });
        }

        private static bool Prepare()
        {
            var plugin = AutoTranslator.Default;
            if (plugin == null) return false;
            checker = plugin.GetType().GetField("SpamChecker", Any).GetValue(plugin);
            translators = plugin.GetType().GetField("TranslationManager", Any).GetValue(plugin);
            if (checker == null || translators == null) return false;
            repeats = checker.GetType().GetField("_concurrentStaggers", Any);
            frames = checker.GetType().GetField("_consecutiveFramesTranslated", Any);
            total = Type.GetType(Space + "Configuration.Settings" + Core, true).GetField("TranslationCount", Any);
            endpoint = translators.GetType().GetProperty("CurrentEndpoint", Any);
            Ready = true;
            return true;
        }
    }
}
