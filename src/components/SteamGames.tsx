import { getSteamGames, type SteamGame, steamCover } from "../covers";
import { useLoaded } from "../useLoaded";
import { useKept } from "../visits";
import { Cover } from "./Cover";
import { Icon } from "./Icon";
import { PickGame } from "./PickGame";
import { SearchField } from "./SearchField";

interface Props {
  onPick: (path: string) => void;
  onOpen: (id: string) => void;
}

/** С какого числа игр нужен поиск. */
const MANY = 12;

/** Что перевести: игры из Steam, а остальные можно указать самому. */
export function SteamGames({ onPick, onOpen }: Props) {
  const games = useLoaded(getSteamGames);
  const [search, setSearch] = useKept("steam-search", "");

  const all = games.state === "ready" ? games.value : [];
  const wanted = search.trim().toLowerCase();
  const shown = all.filter((game) => game.title.toLowerCase().includes(wanted));
  return (
    <section aria-labelledby="steam-title">
      <div className="section-head">
        <div>
          <h2 id="steam-title">
            {all.length > 0 ? "Игры из Steam" : "Какую игру перевести?"}
          </h2>
          <p>
            {all.length > 0 ? "Выберите игру" : "Укажите папку с игрой"}, и LDRUGT проверит, можно ли
            её перевести
          </p>
        </div>
        <div className="tools">
          {all.length > MANY && (
            <SearchField
              label="Поиск среди игр Steam"
              placeholder="Найти игру"
              value={search}
              onChange={setSearch}
            />
          )}
          <PickGame onPick={onPick} />
        </div>
      </div>
      {games.state === "failed" && (
        <p className="problem" role="alert">
          Игры из Steam не нашлись: {games.error}
        </p>
      )}
      {all.length > 0 && shown.length === 0 && <p>Такой игры среди установленных нет.</p>}
      <ul className="shelf shelf-small">
        {shown.map((game) => (
          <Tile key={game.appId} game={game} onPick={onPick} onOpen={onOpen} />
        ))}
      </ul>
    </section>
  );
}

function Tile({ game, onPick, onOpen }: Props & { game: SteamGame }) {
  const { translated } = game;
  return (
    <li>
      <button
        type="button"
        className="tile"
        onClick={() => (translated ? onOpen(translated) : onPick(game.path))}
      >
        <Cover src={steamCover(game.appId, "portrait")} title={game.title} />
        {translated && (
          <span className="tile-check">
            <Icon name="check" />
          </span>
        )}
        <span className="tile-title">{game.title}</span>
        {translated && <span className="sr-only">Переведена</span>}
      </button>
    </li>
  );
}
