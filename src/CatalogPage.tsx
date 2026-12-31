import { useState } from "react";

import { pickGameFolder } from "./api";
import { Cover } from "./components/Cover";
import { Pager } from "./components/Pager";
import { ClosedStars, Stars } from "./components/Rating";
import { Recommendations } from "./components/Recommendations";
import { ReportForm } from "./components/ReportForm";
import { SearchField } from "./components/SearchField";
import { catalogCover, gameCover } from "./covers";
import { ENGINE_NAMES } from "./engines";
import {
  type CatalogRow,
  findOrAddGame,
  searchCatalog,
  takeTranslation,
  unpublishTranslation,
} from "./sharingApi";
import { useAction } from "./useAction";
import { useDebounced } from "./useDebounced";
import { useQuery } from "./useQuery";
import { useKept } from "./visits";
import { count, day, lines } from "./words";

interface PageProps {
  onOpen: (id: string) => void;
  onInbox: () => void;
  onStatistics: () => void;
}

/** Переводы, которыми поделились игроки. */
export function CatalogPage({ onOpen, onInbox, onStatistics }: PageProps) {
  const [search, setSearch] = useKept("search", "");
  const [offset, setOffset] = useKept("offset", 0);
  /** Перевод, который сейчас скачивается. */
  const [taking, setTaking] = useState<string | null>(null);
  /** Перевод, на который сейчас жалуются. */
  const [blamed, setBlamed] = useState<string | null>(null);
  const { pending, error, run } = useAction();
  const settled = useDebounced(search);
  const catalog = useQuery(JSON.stringify([settled, offset]), () => searchCatalog(settled, offset));
  const page = catalog.error ? null : catalog.value;

  const take = (row: CatalogRow, findGame: () => Promise<string | null>) => {
    setTaking(row.id);
    run(
      async () => {
        try {
          const game = await findGame();
          if (game) await takeTranslation(game, row.id);
          return game;
        } finally {
          setTaking(null);
        }
      },
      (game) => game && onOpen(game),
    );
  };

  const actions = (row: CatalogRow) =>
    taking === row.id ? (
      <p role="status">Ищу игру, скачиваю и проверяю перевод…</p>
    ) : (
      <Buttons
        row={row}
        pending={pending}
        onOpen={onOpen}
        onTake={(findGame) => take(row, findGame)}
        onRemove={() => run(() => unpublishTranslation(row.id), catalog.reload)}
      />
    );

  return (
    <main className="page">
      <div className="section-head">
        <div>
          <h1>Каталог</h1>
          <p>
            Переводы, которыми поделились игроки. LDRUGT сама найдёт игру и проверит, что перевод от
            неё. Свой перевод можно выложить со страницы игры.
          </p>
        </div>
        <div className="tools">
          {typeof page?.reports === "number" && (
            <>
              <button type="button" onClick={onStatistics}>
                Статистика
              </button>
              <button type="button" onClick={onInbox}>
                Жалобы игроков: {page.reports.toLocaleString("ru")}
              </button>
            </>
          )}
          <SearchField
            label="Поиск игры"
            placeholder="Название игры"
            value={search}
            onChange={(value) => {
              setSearch(value);
              setOffset(0);
            }}
          />
        </div>
      </div>
      {search === "" && offset === 0 && <Recommendations cover={cover} actions={actions} />}
      <div className="catalog">
        {error && (
          <p className="problem" role="alert">
            {error}
          </p>
        )}
        {catalog.error && (
          <>
            <p className="problem" role="alert">
              {catalog.error}
            </p>
            <div className="actions">
              <button type="button" onClick={catalog.reload}>
                Попробовать ещё раз
              </button>
            </div>
          </>
        )}
        {!page && !catalog.error && <p role="status">Открываю каталог…</p>}
        {page?.total === 0 && (
          <p>
            {settled
              ? "Такой игры в каталоге нет. Попробуйте английское название или его часть."
              : "Пока пусто. Откройте свою переведённую игру и нажмите «Поделиться переводом»: она появится здесь."}
          </p>
        )}
        {page && (
          <ul className="offers">
            {page.rows.map((row) => (
              <li key={row.id}>
                <Cover src={cover(row)} title={row.title} shape="wide" />
                <Description row={row} />
                <div className="entry-rating">
                  {row.game?.installed && !row.mine ? (
                    <Stars entry={row} />
                  ) : (
                    <ClosedStars entry={row} />
                  )}
                </div>
                <div className="actions">
                  {actions(row)}
                  {!row.mine && blamed !== row.id && (
                    <button type="button" className="quiet" onClick={() => setBlamed(row.id)}>
                      Пожаловаться
                    </button>
                  )}
                </div>
                {blamed === row.id && (
                  <ReportForm subject={{ entry: row.id }} onClose={() => setBlamed(null)} />
                )}
              </li>
            ))}
          </ul>
        )}
        {page && (
          <Pager offset={offset} size={page.pageSize} total={page.total} onMove={setOffset} />
        )}
      </div>
    </main>
  );
}

function cover(row: CatalogRow): string | null {
  if (row.steamId !== null) return catalogCover(row.steamId, "wide");
  return row.game && gameCover(row.game.id, "wide");
}

function Description({ row }: { row: CatalogRow }) {
  return (
    <div className="catalog-entry">
      <h2>{row.title}</h2>
      <p>
        {ENGINE_NAMES[row.engine]}, {row.author ? `перевёл ${row.author}` : "автор не подписался"}
        {row.basedOn && `, за основу взят перевод: ${row.basedOn}`}
      </p>
      <p>
        {lines(row.lines)}, проверено человеком {row.reviewed.toLocaleString("ru")}. Обновлён{" "}
        {day(row.updatedAt)}, скачан {count(row.downloads, "раз", "раза", "раз")}.
      </p>
      {row.note && <p className="author-note">{row.note}</p>}
      {row.game?.taken === "yes" && <p className="working">Этот перевод у вас уже загружен.</p>}
      {row.game?.taken === "outdated" && (
        <p className="working">Автор выложил новую версию перевода.</p>
      )}
      {row.mine && <p className="working">Это ваш перевод.</p>}
      {row.place && !row.mine && <p className="working path">Игра найдена: {row.place.path}</p>}
      {!row.game && !row.place && !row.mine && (
        <p>Эта игра на компьютере не нашлась. Если она у вас есть, укажите её папку.</p>
      )}
    </div>
  );
}

interface ButtonsProps {
  row: CatalogRow;
  pending: boolean;
  onOpen: (id: string) => void;
  onTake: (findGame: () => Promise<string | null>) => void;
  onRemove: () => void;
}

function Buttons({ row, pending, onOpen, onTake, onRemove }: ButtonsProps) {
  const { game, place } = row;
  const pick = async () => {
    const path = await pickGameFolder();
    return path && (await findOrAddGame(path)).id;
  };
  if (row.mine) {
    return (
      <>
        {game && (
          <button type="button" onClick={() => onOpen(game.id)}>
            Открыть игру
          </button>
        )}
        <button type="button" disabled={pending} onClick={onRemove}>
          Убрать из каталога
        </button>
      </>
    );
  }
  if (!game && !place) {
    return (
      <button type="button" disabled={pending} onClick={() => onTake(pick)}>
        Указать папку с игрой
      </button>
    );
  }
  if (game?.taken === "yes" && game.installed) {
    return (
      <button type="button" onClick={() => onOpen(game.id)}>
        Открыть игру
      </button>
    );
  }
  const find = async () => game?.id ?? (place && (await findOrAddGame(place.path)).id);
  return (
    <>
      <button
        type="button"
        className="primary"
        disabled={pending}
        onClick={() => onTake(find)}
      >
        {game?.taken === "outdated" ? "Поставить новую версию" : "Установить перевод"}
      </button>
      {!game && (
        <button type="button" className="quiet" disabled={pending} onClick={() => onTake(pick)}>
          Игра в другой папке
        </button>
      )}
    </>
  );
}
