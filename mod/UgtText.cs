// Дополнение UGT к XUnity.AutoTranslator для игр с TextMesh Pro.
//
// 1. Если в шрифте игры нет русских букв или они шириной с иероглиф, подбирается
//    похожий шрифт из папки `fonts`, см. `Fonts.cs` и `Spacing.cs`.
// 2. Русские слова длиннее английских. Если надпись порвалась посреди слова
//    или не влезла целиком, её шрифт уменьшается, но не больше чем вдвое.
// 3. Часть надписей игра меняет так, что XUnity.AutoTranslator этого не видит.
//    Если надпись долго остаётся английской, ему сообщается о ней ещё раз.
// 4. Если перевод пришёл, когда английский текст уже на экране, анимация
//    Text Animator уже остановилась и показывает старые буквы. Ей сообщается,
//    что текст другой, и она дорисовывает его.
// 5. Реплику, которую игра печатает по буквам, нужно открыть до конца русского
//    текста, а не английского. Это и надписи без TextMesh Pro: см. `Label.cs`.
//
// Файлы игры мод не меняет.
using System;
using System.Collections.Generic;
using BepInEx;
using BepInEx.Logging;
using TMPro;
using UnityEngine;

namespace Ugt
{
    [BepInPlugin("ugt.text", "UGT Text", "1.0.0")]
    public class Plugin : BaseUnityPlugin
    {
        private void Awake()
        {
            try
            {
                Launch(Logger);
            }
            catch (Exception error)
            {
                Logger.LogWarning("TextMesh Pro в игре не найден или устарел: " + error.Message);
            }
            var host = new GameObject("UGT Labels") { hideFlags = HideFlags.HideAndDontSave };
            UnityEngine.Object.DontDestroyOnLoad(host);
            Watcher.Log = Logger;
            host.AddComponent<Watcher>();
        }

        // Отдельно от Awake: если TextMesh Pro нет, ошибка возникнет при входе
        // сюда, а не при загрузке мода.
        private static void Launch(ManualLogSource log)
        {
            var host = new GameObject("UGT Text") { hideFlags = HideFlags.HideAndDontSave };
            UnityEngine.Object.DontDestroyOnLoad(host);
            host.AddComponent<Worker>().Begin(log);
        }
    }

    public class Worker : MonoBehaviour
    {
        private readonly List<TMP_Text> changed = new List<TMP_Text>();
        private readonly List<TMP_Text> ready = new List<TMP_Text>();
        // Английские надписи, где нужно проверить шрифт или вернуть интервалы.
        private readonly List<TMP_Text> fresh = new List<TMP_Text>();
        private Fonts fonts;
        private readonly Spacing spacing = new Spacing();
        private readonly Reminder reminder = new Reminder();
        private readonly Swaps swaps = new Swaps();
        private ManualLogSource log;
        private bool failed;

        public void Begin(ManualLogSource logger)
        {
            log = logger;
            fonts = new Fonts(logger);
            TMPro_EventManager.TEXT_CHANGED_EVENT.Add(OnTextChanged);
        }

        // Вызывается, когда TextMesh Pro заново разложил надпись.
        private void OnTextChanged(UnityEngine.Object source)
        {
            var text = source as TMP_Text;
            if (failed || (object)text == null) return;
            if (!Cyrillic.IsIn(text.text))
            {
                reminder.Watch(text);
                swaps.OriginalShown(text);
                if ((!fonts.IsPrepared(text.font) || spacing.IsAdjusted(text)) && !fresh.Contains(text)) fresh.Add(text);
                return;
            }
            swaps.TranslationShown(text);
            if (!changed.Contains(text)) changed.Add(text);
        }

        // Размер окон игра уточняет в конце кадра, поэтому надпись, изменённая
        // в этом кадре, проверяется в следующем.
        private void LateUpdate()
        {
            if (failed) return;
            try
            {
                swaps.Refresh();
                foreach (var text in fresh)
                {
                    if (text == null) continue;
                    fonts.Prepare(text.font);
                    if (!Cyrillic.IsIn(text.text)) spacing.Restore(text);
                }
                foreach (var text in ready)
                {
                    if (text == null) continue;
                    if (fonts.Repair(text) || spacing.Adjust(text, fonts.ReplacementFor(text.font))
                        || Fitting.Shrink(text)) Swaps.Redraw(text);
                }
                reminder.Check();
            }
            catch (Exception error)
            {
                failed = true;
                log.LogWarning("Подгонка текста выключена: " + error);
            }
            fresh.Clear();
            ready.Clear();
            ready.AddRange(changed);
            changed.Clear();
        }
    }

    internal class Reminder
    {
        // Мод ждёт, пока надпись перестанет меняться, и ещё нужно время на перевод.
        private const float Delay = 2;
        private const int Limit = 2000;
        private readonly Dictionary<TMP_Text, float> waiting = new Dictionary<TMP_Text, float>();
        // О чём уже напоминали: каждый текст в надписи только один раз.
        private readonly Dictionary<TMP_Text, string> reminded = new Dictionary<TMP_Text, string>();
        private readonly List<TMP_Text> due = new List<TMP_Text>();

        public void Watch(TMP_Text text)
        {
            string last;
            if (!HasWord(text.text) || (reminded.TryGetValue(text, out last) && last == text.text)) return;
            waiting[text] = Time.unscaledTime + Delay;
        }

        public void Check()
        {
            if (waiting.Count == 0) return;
            foreach (var item in waiting)
                if (item.Value <= Time.unscaledTime) due.Add(item.Key);
            foreach (var text in due)
            {
                waiting.Remove(text);
                if (text == null || Cyrillic.IsIn(text.text)) continue;
                if (reminded.Count > Limit) reminded.Clear();
                var current = text.text;
                reminded[text] = current;
                text.text = current;
            }
            due.Clear();
        }

        private static bool HasWord(string text)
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

}
