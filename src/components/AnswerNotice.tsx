import { useEffect, useState } from "react";

import { type Answer, getAnswers, markAnswerSeen } from "../reportsApi";

/** Как часто открытая программа спрашивает, не ответили ли на жалобу, мс. */
const PAUSE = 60 * 60 * 1000;

/** Ответ разработчика на жалобу. Показывается, пока его не прочитали. */
export function AnswerNotice() {
  const [answers, setAnswers] = useState<Answer[]>([]);

  useEffect(() => {
    // Нет интернета: спросим в следующий раз.
    const check = () => getAnswers().then(setAnswers).catch(() => {});
    check();
    const timer = setInterval(check, PAUSE);
    return () => clearInterval(timer);
  }, []);

  const [answer, ...rest] = answers;
  if (!answer) return null;
  return (
    <section className="answer" aria-label="Ответ на вашу жалобу">
      <div>
        <h2>Ответ на вашу жалобу: {answer.title}</h2>
        <p className="answer-text">{answer.answer}</p>
        <p className="asked">Вы писали: «{shorten(answer.message)}»</p>
      </div>
      <button
        type="button"
        onClick={() => {
          setAnswers(rest);
          // Не дошло до сервера: ответ просто покажется ещё раз.
          markAnswerSeen(answer).catch(() => {});
        }}
      >
        {rest.length > 0 ? "Понятно, дальше" : "Понятно"}
      </button>
    </section>
  );
}

const shorten = (text: string) => (text.length > 140 ? `${text.slice(0, 140).trimEnd()}…` : text);
