// Переводчик для XUnity.AutoTranslator: все вопросы идут только к LDRUGT на
// этом же компьютере.
//
// Обычный переводчик мода спрашивает строки по одной и ждёт каждый ответ. На
// экране настроек их десятки, поэтому здесь все ждущие строки отправляются
// вместе: модель переводит их за одну просьбу, это в несколько раз быстрее.
using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Net;
using System.Text;
using System.Threading;
using XUnity.AutoTranslator.Plugin.Core.Endpoints;

namespace Ugt
{
    public sealed class ServerEndpoint : ITranslateEndpoint
    {
        /// Столько просьб одновременно выполняет LDRUGT.
        private const int Threads = 4;
        /// Больше в одну просьбу не берётся: первой строке пришлось бы ждать
        /// перевода последней. Скрытые надписи подождать могут.
        private const int MostLines = 6, MostHidden = 10, MostLetters = 700;
        /// Остальные потоки всегда свободны для того, что видно на экране.
        private const int HiddenThreads = 2;
        /// LDRUGT могли ещё не открыть или закрыть посреди игры.
        private const int Pause = 2000;
        private const char Separator = '\u001e';

        private sealed class Question
        {
            public string Text, Answer;
            public bool Hidden;
            public volatile bool Done;
        }

        private readonly Queue<Question> waiting = new Queue<Question>();
        /// Надписи, которых на экране ещё нет: см. `mod/Ahead.cs`.
        private readonly Queue<Question> hidden = new Queue<Question>();
        private readonly Dictionary<string, bool> announced = new Dictionary<string, bool>();
        private int busyWithHidden;
        private string address;

        public string Id { get { return "LDRUGT"; } }
        public string FriendlyName { get { return "LDRUGT"; } }
        public int MaxConcurrency { get { return 64; } }
        public int MaxTranslationsPerRequest { get { return 1; } }

        public void Initialize(IInitializationContext context)
        {
            address = context.GetOrCreateSetting("Custom", "Url", "");
            context.SetTranslationDelay(0.1f);
            context.DisableSpamChecks();
            for (var number = 0; number < Threads; number++)
                new Thread(Work) { IsBackground = true, Name = "LDRUGT" }.Start();
        }

        /// Эту надпись мод сейчас спросит заранее. Вызывает `mod/Ahead.cs`.
        public void Announce(string text)
        {
            lock (waiting) announced[Letters(text)] = true;
        }

        /// Числа в строке мод заменяет метками `ZMCZ`, поэтому узнать её можно
        /// только по остальным буквам.
        private static string Letters(string text)
        {
            var letters = new StringBuilder(text.Length);
            for (var index = 0; index < text.Length; index++)
            {
                var isMark = index + 3 < text.Length && text[index] == 'Z' && text[index + 1] == 'M' && text[index + 3] == 'Z';
                if (isMark) index += 3;
                else if (char.IsLetter(text[index])) letters.Append(text[index]);
            }
            return letters.ToString();
        }

        public IEnumerator Translate(ITranslationContext context)
        {
            var question = new Question { Text = context.UntranslatedText };
            lock (waiting)
            {
                question.Hidden = announced.Remove(Letters(question.Text));
                (question.Hidden ? hidden : waiting).Enqueue(question);
                Monitor.Pulse(waiting);
            }
            while (!question.Done) yield return null;
            if (question.Answer == null) context.Fail("LDRUGT не перевёл строку");
            else context.Complete(question.Answer);
        }

        private void Work()
        {
            var batch = new List<Question>();
            while (true)
            {
                Take(batch);
                string[] answers = null;
                try
                {
                    answers = Ask(batch);
                }
                catch (WebException error)
                {
                    // Нет соединения: спросим те же строки ещё раз.
                    if (error.Response == null)
                    {
                        Thread.Sleep(Pause);
                        Finish(batch, true);
                        continue;
                    }
                    ((IDisposable)error.Response).Dispose();
                }
                catch (Exception)
                {
                    // Поток должен жить: без него игра останется без перевода.
                }
                for (var index = 0; index < batch.Count; index++)
                {
                    if (answers != null && answers.Length == batch.Count && answers[index].StartsWith("+", StringComparison.Ordinal))
                        batch[index].Answer = answers[index].Substring(1);
                    batch[index].Done = true;
                }
                Finish(batch, false);
            }
        }

        private void Take(List<Question> batch)
        {
            batch.Clear();
            lock (waiting)
            {
                while (waiting.Count == 0 && (hidden.Count == 0 || busyWithHidden >= HiddenThreads)) Monitor.Wait(waiting);
                var isHidden = waiting.Count == 0;
                var queue = isHidden ? hidden : waiting;
                if (isHidden) busyWithHidden++;
                var letters = 0;
                while (queue.Count > 0 && batch.Count < (isHidden ? MostHidden : MostLines)
                    && (batch.Count == 0 || letters + queue.Peek().Text.Length <= MostLetters))
                {
                    var question = queue.Dequeue();
                    letters += question.Text.Length;
                    batch.Add(question);
                }
                // Остальное возьмёт следующий поток.
                if (waiting.Count + hidden.Count > 0) Monitor.Pulse(waiting);
            }
        }

        private void Finish(List<Question> batch, bool again)
        {
            lock (waiting)
            {
                if (batch[0].Hidden) busyWithHidden--;
                if (again)
                    foreach (var question in batch) (question.Hidden ? hidden : waiting).Enqueue(question);
                Monitor.Pulse(waiting);
            }
        }

        private string[] Ask(List<Question> batch)
        {
            var text = new StringBuilder();
            foreach (var question in batch)
            {
                if (text.Length > 0) text.Append(Separator);
                text.Append(question.Text);
            }
            var bytes = Encoding.UTF8.GetBytes(text.ToString());
            var request = (HttpWebRequest)WebRequest.Create(address);
            request.Method = "POST";
            request.ContentType = "text/plain; charset=utf-8";
            // Поиск прокси занимает секунды, а LDRUGT на этом же компьютере.
            request.Proxy = null;
            request.ServicePoint.Expect100Continue = false;
            request.ServicePoint.ConnectionLimit = Threads;
            request.ContentLength = bytes.Length;
            using (var stream = request.GetRequestStream()) stream.Write(bytes, 0, bytes.Length);
            using (var response = request.GetResponse())
            using (var reader = new StreamReader(response.GetResponseStream(), Encoding.UTF8))
                return reader.ReadToEnd().Split(Separator);
        }
    }
}
