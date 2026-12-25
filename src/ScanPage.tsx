import { useEffect, useRef } from "react";

import { findOrAddGame } from "./sharingApi";
import { useLoaded } from "./useLoaded";

interface Props {
  path: string;
  onBack: () => void;
  onFound: (id: string) => void;
}

/** Проверяет выбранную игру и сразу открывает её страницу. */
export function ScanPage({ path, onBack, onFound }: Props) {
  const game = useLoaded(() => findOrAddGame(path));
  const found = game.state === "ready" ? game.value.id : null;

  const latest = useRef(onFound);
  latest.current = onFound;

  useEffect(() => {
    if (found !== null) latest.current(found);
  }, [found]);

  if (game.state !== "failed") {
    return (
      <main className="page">
        <div role="status">
          <h1>Проверяю игру…</h1>
          <p className="path">{path}</p>
          <progress aria-label="Проверяю игру" />
        </div>
      </main>
    );
  }
  return (
    <main className="page">
      <div>
        <h1>Проверить игру не получилось</h1>
        <p className="problem" role="alert">
          {game.error}
        </p>
      </div>
      <div className="actions">
        <button type="button" onClick={onBack}>
          Вернуться
        </button>
      </div>
    </main>
  );
}
