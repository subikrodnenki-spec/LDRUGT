import { type ClipboardEvent, useEffect, useRef, useState } from "react";

import { ENGINE_NAMES } from "../engines";
import {
  draftPicture,
  dropReportPictures,
  type Facts,
  getReportFacts,
  LONGEST_MESSAGE,
  MOST_PICTURES,
  pasteReportPicture,
  pickReportPicture,
  sendReport,
  SHORTEST_MESSAGE,
  type Subject,
} from "../reportsApi";
import { useAction } from "../useAction";
import { useLoaded } from "../useLoaded";

interface Props {
  subject: Subject;
  onClose: () => void;
}

/** Жалоба на перевод: описание, снимки и всё, что уйдёт вместе с ними. */
export function ReportForm({ subject, onClose }: Props) {
  const facts = useLoaded(() => getReportFacts(subject));
  const [message, setMessage] = useState("");
  const [pictures, setPictures] = useState<number[]>([]);
  const [sent, setSent] = useState(false);
  const { pending, error, run } = useAction();

  // Картинки неотправленной жалобы программе больше не нужны.
  const waiting = useRef(pictures);
  waiting.current = pictures;
  useEffect(
    () => () => {
      if (waiting.current.length > 0) void dropReportPictures(waiting.current).catch(() => {});
    },
    [],
  );

  const isFull = pictures.length >= MOST_PICTURES;
  const add = (from: () => Promise<number | null>) =>
    run(from, (id) => id !== null && setPictures((all) => [...all, id]));
  const remove = (id: number) => {
    setPictures((all) => all.filter((other) => other !== id));
    void dropReportPictures([id]).catch(() => {});
  };
  /** Ctrl+V: текст вставляется как обычно, а картинка прикладывается. */
  const onPaste = (event: ClipboardEvent) => {
    if (event.clipboardData.types.includes("text/plain")) return;
    event.preventDefault();
    if (!isFull && !pending) add(pasteReportPicture);
  };

  if (sent) {
    return (
      <div className="share-form">
        <p role="status">
          Жалоба отправлена. Спасибо, что помогаете исправить перевод. Когда на неё ответят, вы
          увидите это вверху окна LDRUGT.
        </p>
        <div className="actions">
          <button type="button" onClick={onClose}>
            Закрыть
          </button>
        </div>
      </div>
    );
  }
  return (
    <form
      className="share-form"
      aria-label="Жалоба"
      onSubmit={(event) => event.preventDefault()}
      onPaste={onPaste}
    >
      <label>
        Что сломано и в каком месте игры?
        <textarea
          rows={5}
          maxLength={LONGEST_MESSAGE}
          value={message}
          onChange={(event) => setMessage(event.target.value)}
        />
      </label>
      <div className="pictures">
        {pictures.map((id, index) => (
          <figure key={id}>
            <img src={draftPicture(id)} alt={`Снимок ${index + 1}`} />
            <button type="button" onClick={() => remove(id)}>
              Убрать снимок
            </button>
          </figure>
        ))}
      </div>
      {isFull ? (
        <p>Больше трёх снимков приложить нельзя.</p>
      ) : (
        <>
          <div className="actions">
            <button type="button" disabled={pending} onClick={() => add(pickReportPicture)}>
              Выбрать снимок
            </button>
            <button type="button" disabled={pending} onClick={() => add(pasteReportPicture)}>
              Вставить из буфера
            </button>
          </div>
          <p>
            Снимок можно не прикладывать. Чтобы сделать его, нажмите Win + Shift + S, а здесь Ctrl +
            V.
          </p>
        </>
      )}
      {facts.state === "ready" && <Sent facts={facts.value} />}
      {facts.state === "failed" && (
        <p className="problem" role="alert">
          {facts.error}
        </p>
      )}
      <div className="actions">
        <button
          type="submit"
          className="primary"
          disabled={
            pending || facts.state !== "ready" || message.trim().length < SHORTEST_MESSAGE
          }
          onClick={() =>
            run(
              () => sendReport(subject, message, pictures),
              () => {
                setPictures([]);
                setSent(true);
              },
            )
          }
        >
          Отправить жалобу
        </button>
        <button type="button" onClick={onClose}>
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

function Sent({ facts }: { facts: Facts }) {
  return (
    <div>
      <p>
        Вместе с описанием и снимками разработчик LDRUGT получит только это. Имени, папок и других
        данных о вас там нет. Ответ появится здесь же, в LDRUGT.
      </p>
      <FactList facts={facts} />
    </div>
  );
}

/** Сведения об игре и переводе из жалобы. */
export function FactList({ facts }: { facts: Omit<Facts, "catalogId"> }) {
  const { engine, engineVersion } = facts;
  // У неподдержанных движков название записано вместе с версией.
  const name = engine === "other" && engineVersion ? "" : ENGINE_NAMES[engine];
  const rows = [
    ["Игра", facts.title],
    ["Движок", [name, engineVersion].filter(Boolean).join(" ")],
    ["Номер в Steam", facts.steamId],
    ["Сборка игры", facts.fingerprint?.slice(0, 12)],
    ["Перевод", facts.translation],
    ["Версия LDRUGT", facts.ugtVersion],
  ].filter(([, value]) => value);
  return (
    <dl className="report-facts">
      {rows.map(([title, value]) => (
        <div key={title}>
          <dt>{title}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}
