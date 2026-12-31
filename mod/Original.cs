// Английский текст, вместо которого на экране стоит русский, и сколько места он
// занимал бы. Текст помнит XUnity.AutoTranslator. Если спросить не вышло, ответа
// нет, и размер сравнивается только с рамкой надписи.
using System;
using System.Collections.Generic;
using System.Reflection;
using UnityEngine;

namespace Ugt
{
    internal static class Original
    {
        private const string Info =
            "XUnity.AutoTranslator.Plugin.Core.TextTranslationInfo, XUnity.AutoTranslator.Plugin.Core";
        private static readonly object Missing = new object();
        private static readonly Dictionary<string, object> Methods = new Dictionary<string, object>();
        private static MethodInfo ask;
        private static bool looked;
        // Чьи строки испорчены измерением в этом кадре.
        private static readonly List<object> Spoiled = new List<object>();
        private static int frame = -1;

        public static string Of(object text)
        {
            if (!looked)
            {
                looked = true;
                var info = Members.Class(Info);
                var store = Members.Class("XUnity.Common.Utilities.ExtensionDataHelper, XUnity.Common");
                var method = store == null ? null : store.GetMethod("GetExtensionData", new[] { typeof(object) });
                if (method != null && info != null) ask = method.MakeGenericMethod(info);
            }
            return ask == null ? null : Members.Get(ask.Invoke(null, new[] { text }), "OriginalText") as string;
        }

        /// Ширина строк без переносов или 0, если измерить нельзя.
        public static float Width(object text, string words, bool isMesh)
        {
            return Measure(text, words, isMesh, "GetPreferredWidth", 0);
        }

        /// Высота текста в рамке такой ширины или 0, если измерить нельзя.
        public static float Height(object text, string words, bool isMesh, float width)
        {
            return Measure(text, words, isMesh, "GetPreferredHeight", width);
        }

        /// То же, но самыми мелкими буквами, до которых игра уменьшает надпись
        /// сама. Без этого TextMesh Pro измеряет самыми крупными, и кажется, что
        /// английский вылезал из рамки, хотя на экране он помещался.
        public static float SmallestHeight(object text, string words, float width, float least)
        {
            var most = Members.Number(text, "fontSizeMax", 0);
            if (least <= 0 || most <= least) return Height(text, words, true, width);
            Members.Set(text, "fontSizeMax", least);
            try
            {
                return Height(text, words, true, width);
            }
            finally
            {
                Members.Set(text, "fontSizeMax", most);
            }
        }

        /// После измерения надпись помнит строки чужого текста. Судить по ним
        /// можно только в следующем кадре, когда она разложится заново.
        public static bool IsSpoiled(object text)
        {
            return frame == Time.frameCount && Spoiled.Contains(text);
        }

        private static void Spoil(object text)
        {
            if (frame != Time.frameCount) Spoiled.Clear();
            frame = Time.frameCount;
            if (!Spoiled.Contains(text)) Spoiled.Add(text);
        }

        private static float Measure(object text, string words, bool isMesh, string what, float width)
        {
            if (string.IsNullOrEmpty(words)) return 0;
            if (isMesh)
            {
                var values = Method(text.GetType(), "GetPreferredValues", typeof(string), typeof(float), typeof(float));
                if (values == null) return 0;
                var any = float.PositiveInfinity;
                var size = (Vector2)values.Invoke(text, new object[] { words, width > 0 ? width : any, any });
                // Измерение портит уже разложенный текст: его нужно разложить заново.
                var again = Method(text.GetType(), "SetAllDirty");
                if (again != null) again.Invoke(text, null);
                Spoil(text);
                return width > 0 ? size.y : size.x;
            }
            var generator = Members.Get(text, "cachedTextGeneratorForLayout");
            var settings = Method(text.GetType(), "GetGenerationSettings", typeof(Vector2));
            if (generator == null || settings == null) return 0;
            var asked = settings.Invoke(text, new object[] { new Vector2(width, 0) });
            var measure = Method(generator.GetType(), what, typeof(string), asked.GetType());
            if (measure == null) return 0;
            var scale = Members.Number(text, "pixelsPerUnit", 1);
            return (float)measure.Invoke(generator, new[] { words, asked }) / (scale > 0 ? scale : 1);
        }

        private static MethodInfo Method(Type type, string name, params Type[] takes)
        {
            object found;
            var key = type.FullName + "." + name;
            if (!Methods.TryGetValue(key, out found))
                Methods[key] = found = (object)type.GetMethod(name, takes) ?? Missing;
            return found as MethodInfo;
        }
    }
}
