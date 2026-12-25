import { useState } from "react";

import { chooseHero, type Gender } from "../api";

interface Props {
  gameId: string;
  hero: Gender | null;
}

/** Вопрос о главном герое: из текста игры это видно не всегда. */
export function Hero({ gameId, hero }: Props) {
  const [chosen, setChosen] = useState(hero);
  const [error, setError] = useState<string | null>(null);

  const choose = (value: string) => {
    const next = value === "woman" || value === "man" ? value : null;
    setError(null);
    chooseHero(gameId, next).then(
      () => setChosen(next),
      (reason: unknown) => setError(String(reason)),
    );
  };

  return (
    <div>
      <label>
        Главный герой{" "}
        <select value={chosen ?? ""} onChange={(event) => choose(event.target.value)}>
          <option value="">не знаю или можно выбрать</option>
          <option value="man">мужчина</option>
          <option value="woman">женщина</option>
        </select>
      </label>
      <p>
        От этого зависит, как к герою обращаются: «ты пришёл» или «ты пришла». Лучше выбрать до
        перевода: уже переведённые строки не изменятся.
      </p>
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
