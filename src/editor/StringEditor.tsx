import { useState } from "react";

import { getSimilar, saveString, type StringRow } from "../editorApi";
import { useAction } from "../useAction";
import { useLoaded } from "../useLoaded";

/** Метки, на место которых игра подставляет имена и числа, и теги. */
const MARKS = /\{[^{}\s]*\}|<[^<>]+>|\\[A-Za-z]+\[[^\]]*\]|%\d+|%[sd]/g;

interface Props {
  gameId: string;
  row: StringRow;
  busy: boolean;
  onClose: () => void;
  onSaved: (count: number) => void;
}

/** Поле, где исправляют перевод одной строки. */
export function StringEditor({ gameId, row, busy, onClose, onSaved }: Props) {
  const [text, setText] = useState(row.translation ?? "");
  const [withSame, setWithSame] = useState(true);
  const { pending, error, run } = useAction();
  const similar = useLoaded(() => getSimilar(row.source, row.translation));
  const marks = [...new Set(row.source.match(MARKS))];

  const save = () => {
    if (!busy && !pending) run(() => saveString(gameId, row.id, text, withSame), onSaved);
  };

  return (
    <div
      className="string-editor"
      onKeyDown={(event) => {
        if (event.key === "Escape") onClose();
        if (event.key === "Enter" && event.ctrlKey) save();
      }}
    >
      <textarea
        autoFocus
        aria-label="Перевод"
        rows={Math.min(8, Math.max(2, Math.ceil(row.source.length / 45)))}
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
      <p>
        {text.length} знаков, в оригинале {row.source.length}.
        {marks.length > 0 && (
          <>
            {" "}
            Оставьте как есть: <code>{marks.join(" ")}</code>. На их место игра подставит имена,
            числа или оформление.
          </>
        )}
      </p>
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
      <label>
        <input
          type="checkbox"
          checked={withSame}
          onChange={(event) => setWithSame(event.target.checked)}
        />
        Исправить и другие такие же строки
      </label>
      <div className="actions">
        <button type="button" className="primary" disabled={busy || pending} onClick={save}>
          Сохранить
        </button>
        <button type="button" onClick={onClose}>
          Не менять
        </button>
      </div>
      {similar.state === "ready" && similar.value.length > 0 && (
        <div className="similar">
          <p>Похожие строки уже переведены. Нажмите, чтобы взять перевод:</p>
          <ul>
            {similar.value.map((found) => (
              <li key={`${found.source}\n${found.translation}`}>
                <button type="button" onClick={() => setText(found.translation)}>
                  <span>{found.translation}</span>
                  <small>
                    {found.source} ({found.likeness}%{found.reviewed && ", проверено"}
                    {found.game && `, ${found.game}`})
                  </small>
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
      <p className="path">
        {row.context && `${row.context}. `}
        {row.resource}
      </p>
    </div>
  );
}
