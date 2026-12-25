import { useEffect, useState } from "react";

import { type Game, getGames, getUpdatedGames, launchGame } from "./api";
import { Cover } from "./components/Cover";
import { Icon, PlayIcon } from "./components/Icon";
import { SearchField } from "./components/SearchField";
import { gameCover } from "./covers";
import { useLoaded } from "./useLoaded";
import { useKept } from "./visits";
import { count, day } from "./words";

interface Props {
  onOpen: (id: string) => void;
  /** Перейти к выбору игры. */
  onAdd: () => void;
}

/** Игры, в которые установлен перевод. */
export function LibraryPage(props: Props) {
  const games = useLoaded(getGames);
  // Игру могли удалить, пока окно LDRUGT было в стороне.
  const [fresh, setFresh] = useState<Game[] | null>(null);
  useEffect(() => {
    const refresh = () => void getGames().then(setFresh, () => {});
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, []);

  return (
    <main className="page">
      {games.state === "loading" && <p role="status">Читаю список игр…</p>}
      {games.state === "failed" && (
        <p className="problem" role="alert">
          Библиотека не загрузилась: {games.error}
        </p>
      )}
      {games.state === "ready" && (
        <Translated
          {...props}
          games={(fresh ?? games.value).filter((game) => game.translatedAt).sort(newer)}
        />
      )}
    </main>
  );
}

/** Последние переведённые игры сверху. */
const newer = (left: Game, right: Game) =>
  (right.translatedAt ?? "").localeCompare(left.translatedAt ?? "");

function Translated({ games, onOpen, onAdd }: Props & { games: Game[] }) {
  const [error, setError] = useState<string | null>(null);
  // Проверка читает файлы игр, поэтому полка её не ждёт.
  const updated = useLoaded(getUpdatedGames);
  const [search, setSearch] = useKept("library-search", "");
  const wanted = search.trim().toLowerCase();
  const shown = games.filter((game) => game.title.toLowerCase().includes(wanted));
  const launch = (id: string) => {
    setError(null);
    launchGame(id).catch((reason: unknown) => setError(String(reason)));
  };

  if (games.length === 0) {
    return (
      <div className="empty">
        <h1>Здесь будут ваши игры на русском</h1>
        <p>Пока ни одной нет. Выберите игру и нажмите «Русифицировать», и она появится тут.</p>
        <div className="actions">
          <button type="button" className="primary" onClick={onAdd}>
            Выбрать игру
          </button>
        </div>
      </div>
    );
  }
  return (
    <>
      <div className="section-head">
        <div>
          <h1>Библиотека</h1>
          <p>{count(games.length, "игра", "игры", "игр")} на русском языке</p>
        </div>
        <SearchField
          label="Поиск в библиотеке"
          placeholder="Найти в библиотеке"
          value={search}
          onChange={setSearch}
        />
      </div>
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
      {shown.length === 0 && <p>Такой игры в библиотеке нет.</p>}
      <ul className="shelf">
        {shown.map((game) => (
          <li key={game.id}>
            <button type="button" className="tile" onClick={() => onOpen(game.id)}>
              <Cover src={gameCover(game.id, "portrait")} title={game.title} />
              <h2 className="tile-title">{game.title}</h2>
              {updated.state === "ready" && updated.value.includes(game.id) ? (
                <span className="tile-note tile-news">Вышло обновление игры</span>
              ) : (
                <span className="tile-note">
                  Переведена {game.translatedAt && day(game.translatedAt)}
                </span>
              )}
            </button>
            <button
              type="button"
              className="play"
              aria-label={`Играть в ${game.title}`}
              onClick={() => launch(game.id)}
            >
              <PlayIcon />
              Играть
            </button>
          </li>
        ))}
        {wanted === "" && (
          <li>
            <button type="button" className="add-tile" onClick={onAdd}>
              <Icon name="plus" />
              Перевести ещё одну
            </button>
          </li>
        )}
      </ul>
    </>
  );
}
