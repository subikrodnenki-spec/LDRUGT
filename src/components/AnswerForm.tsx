import { useState } from "react";

import { answerReport, LONGEST_ANSWER, type Report } from "../reportsApi";
import { useAction } from "../useAction";

/** Ответы, которые нужны чаще всего. Их можно дописать перед отправкой. */
const READY = [
  {
    title: "Исправлено",
    text: "Исправили. Обновите LDRUGT до последней версии и попробуйте ещё раз.",
  },
  {
    title: "Нужен другой интернет",
    text: "Похоже, ваш провайдер не открывает сайт, с которого скачивается мод. Включите VPN или подключитесь к другому интернету и нажмите «Русифицировать» ещё раз. Скачивание продолжится с того же места.",
  },
  {
    title: "Нужны подробности",
    text: "Повторить ошибку не получилось. Пришлите, пожалуйста, ещё одну жалобу со снимком экрана и напишите, что вы нажимали перед ошибкой.",
  },
];

/** Ответ игроку под его жалобой. */
export function AnswerForm({ report, onSent }: { report: Report; onSent: () => void }) {
  const [text, setText] = useState<string | null>(null);
  const { pending, error, run } = useAction();

  if (!report.canAnswer) {
    return (
      <p>
        Ответить на эту жалобу нельзя: она пришла раньше, чем в LDRUGT появились ответы, и сервер не
        знает, чья она.
      </p>
    );
  }
  if (text === null) {
    return (
      <>
        {report.answer && (
          <div className="given-answer">
            <p>{report.seen ? "Ваш ответ, игрок его прочитал:" : "Ваш ответ, игрок его ещё не видел:"}</p>
            <p className="author-note">{report.answer}</p>
          </div>
        )}
        <div className="actions">
          <button type="button" onClick={() => setText(report.answer ?? "")}>
            {report.answer ? "Изменить ответ" : "Ответить"}
          </button>
        </div>
      </>
    );
  }
  return (
    <form className="share-form" aria-label="Ответ" onSubmit={(event) => event.preventDefault()}>
      <label>
        Ответ игроку
        <textarea
          rows={4}
          autoFocus
          maxLength={LONGEST_ANSWER}
          value={text}
          onChange={(event) => setText(event.target.value)}
        />
      </label>
      <div className="actions" role="group" aria-label="Готовые ответы">
        {READY.map((ready) => (
          <button key={ready.title} type="button" onClick={() => setText(ready.text)}>
            {ready.title}
          </button>
        ))}
      </div>
      <p>Игрок увидит ответ в LDRUGT, когда откроет программу. Нужна версия 0.1.7 или новее.</p>
      <div className="actions">
        <button
          type="submit"
          className="primary"
          disabled={pending || text.trim() === ""}
          onClick={() =>
            run(
              () => answerReport(report.id, text),
              () => {
                setText(null);
                onSent();
              },
            )
          }
        >
          Отправить ответ
        </button>
        <button type="button" onClick={() => setText(null)}>
          Не отправлять
        </button>
      </div>
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}
