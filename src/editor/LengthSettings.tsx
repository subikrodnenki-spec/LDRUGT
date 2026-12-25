import { useState } from "react";

import { getLengthLimits, type LengthLimits, saveLengthLimits } from "../editorApi";
import { useAction } from "../useAction";
import { useLoaded } from "../useLoaded";

interface Props {
  gameId: string;
  onSaved: () => void;
}

/** Когда перевод считается слишком длинным. */
export function LengthSettings({ gameId, onSaved }: Props) {
  const limits = useLoaded(getLengthLimits);
  return (
    <details className="settings">
      <summary>Какой перевод считать слишком длинным</summary>
      {limits.state === "ready" && (
        <Form gameId={gameId} initial={limits.value} onSaved={onSaved} />
      )}
      {limits.state === "failed" && (
        <p className="problem" role="alert">
          {limits.error}
        </p>
      )}
    </details>
  );
}

function Form({ gameId, initial, onSaved }: Props & { initial: LengthLimits }) {
  const [limits, setLimits] = useState(initial);
  const { pending, error, run } = useAction();
  const field = (name: keyof LengthLimits, label: string, max: number) => (
    <label>
      {label}
      <input
        type="number"
        min={name === "shortUpTo" ? 0 : 100}
        max={max}
        value={limits[name]}
        onChange={(event) => setLimits({ ...limits, [name]: Number(event.target.value) })}
      />
    </label>
  );
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        run(() => saveLengthLimits(gameId, limits), onSaved);
      }}
    >
      <p>
        Такие строки LDRUGT просит модель сказать короче, а если не вышло, отмечает. Сам он ничего не
        обрезает. Настройка общая для всех игр.
      </p>
      {field("shortUpTo", "Короткая строка: до скольких знаков", 200)}
      {field("shortPercent", "Перевод короткой строки, не больше процентов от оригинала", 500)}
      {field("longPercent", "Перевод длинной строки, не больше процентов от оригинала", 500)}
      <button type="submit" disabled={pending}>
        Сохранить настройку
      </button>
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}
