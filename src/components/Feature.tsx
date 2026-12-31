import { useState } from "react";

import { type Game, getGames, getUpdatedGames, launchGame, startLocalization } from "../api";
import { gameCover } from "../covers";
import { useAction } from "../useAction";
import { useLoaded } from "../useLoaded";
import { day } from "../words";
import { tint } from "./Cover";
import { PlayIcon } from "./Icon";

/** Большая картинка на главной: игра с обновлением или последняя переведённая. */
export function Feature({ onOpen }: { onOpen: (id: string) => void }) {
  const games = useLoaded(getGames);
  // Проверка читает файлы игр, поэтому картинка её не ждёт.
  const updated = useLoaded(getUpdatedGames);
  if (games.state !== "ready") return null;

  const translated = games.value
    .filter((game) => game.translatedAt)
    .sort((left, right) => (right.translatedAt ?? "").localeCompare(left.translatedAt ?? ""));
  const news = updated.state === "ready" ? updated.value : [];
  const fresh = translated.find((game) => news.includes(game.id));
  const game = fresh ?? translated[0];
  if (!game) return null;
  return <Shown key={game.id} game={game} isUpdated={fresh !== undefined} onOpen={onOpen} />;
}

interface ShownProps {
  game: Game;
  isUpdated: boolean;
  onOpen: (id: string) => void;
}

function Shown({ game, isUpdated, onOpen }: ShownProps) {
  const [hasHero, setHasHero] = useState(true);
  const [hasLogo, setHasLogo] = useState(true);
  const { pending, error, run } = useAction();
  return (
    <section className="feature" style={tint(game.title)} aria-label={game.title}>
      {hasHero && (
        <img
          className="feature-art"
          src={gameCover(game.id, "hero")}
          alt=""
          draggable={false}
          onError={() => setHasHero(false)}
        />
      )}
      <div className="feature-text">
        {hasLogo ? (
          <img
            className="feature-logo"
            src={gameCover(game.id, "logo")}
            alt={game.title}
            draggable={false}
            onError={() => setHasLogo(false)}
          />
        ) : (
          <h2>{game.title}</h2>
        )}
        <p className={isUpdated ? undefined : "ready"}>
          {isUpdated
            ? "Вышло обновление игры, и новых строк в переводе ещё нет."
            : `На русском с ${game.translatedAt && day(game.translatedAt)}`}
        </p>
        <div className="actions">
          {isUpdated && (
            <button
              type="button"
              className="primary"
              disabled={pending}
              onClick={() =>
                run(
                  () => startLocalization(game.id, true),
                  () => onOpen(game.id),
                )
              }
            >
              Перевести новое
            </button>
          )}
          <button
            type="button"
            className={isUpdated ? undefined : "play"}
            aria-label={`Играть в ${game.title}`}
            disabled={pending}
            onClick={() => run(() => launchGame(game.id))}
          >
            <PlayIcon />
            Играть
          </button>
          <button type="button" className="glass" onClick={() => onOpen(game.id)}>
            Открыть
          </button>
        </div>
        {error && (
          <p className="problem" role="alert">
            {error}
          </p>
        )}
      </div>
    </section>
  );
}
