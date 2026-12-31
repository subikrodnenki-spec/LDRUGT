import { useState } from "react";

import { Cover } from "./components/Cover";
import { Dialog } from "./components/Dialog";
import { Icon } from "./components/Icon";
import { Pager } from "./components/Pager";
import { SearchField } from "./components/SearchField";
import { gameCover } from "./covers";
import { EditsNotice } from "./editor/EditsNotice";
import {
  clearMemory,
  countMemory,
  deleteMemory,
  type Edited,
  editMemory,
  exportMemory,
  getMemoryGames,
  importMemory,
  type MemoryRow,
  searchMemory,
} from "./editorApi";
import { useAction } from "./useAction";
import { useDebounced } from "./useDebounced";
import { useQuery } from "./useQuery";
import { useKept } from "./visits";
import { count } from "./words";

const PAGE = 50;
const entries = (value: number) => count(value, "запись", "записи", "записей");

/** Все переводы всех игр: их можно найти, исправить и передать другу. */
export function MemoryPage({ onOpen }: { onOpen: (id: string) => void }) {
  const [search, setSearch] = useKept("search", "");
  const [reviewedOnly, setReviewedOnly] = useKept("reviewed", false);
  const [game, setGame] = useKept<string | null>("game", null);
  const [offset, setOffset] = useKept("offset", 0);
  const games = useQuery("games", getMemoryGames);
  const [clearing, setClearing] = useState<{ total: number; mine: number } | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  // Игра, перевод которой только что очистили.
  const [emptied, setEmptied] = useState<string | null>(null);
  const [edited, setEdited] = useKept<Edited | null>("edited", null);
  const { pending, error, run } = useAction();
  const settled = useDebounced(search);
  const memory = useQuery(JSON.stringify([settled, reviewedOnly, game, offset]), () =>
    searchMemory({ search: settled, reviewedOnly, game }, offset),
  );
  const page = memory.value;
  const title = games.value?.find(({ id }) => id === game)?.title;
  const whose = title === undefined ? "всех игр" : `игры «${title}»`;
  const changed = (message: string) => {
    setOpen(null);
    setNote(message);
    setEmptied(null);
    setEdited(null);
    memory.reload();
  };

  return (
    <main className="page editor">
      <header className="editor-head">
        <div>
          <h1>Память переводов</h1>
          <p>Исправьте фразу здесь, и она сама поменяется в игре</p>
        </div>
        <div className="actions">
          <button
            type="button"
            disabled={pending || page?.total === 0}
            onClick={() =>
              run(
                () => exportMemory(reviewedOnly),
                (saved) => saved !== null && setNote(`Сохранено в файл: ${entries(saved)}.`),
              )
            }
          >
            <Icon name="download" />
            Сохранить в файл
          </button>
          <button
            type="button"
            disabled={pending}
            onClick={() =>
              run(importMemory, (result) => {
                if (!result) return;
                changed(
                  `Добавлено: ${entries(result.added)} из ${result.total.toLocaleString("ru")}.` +
                    (result.damaged > 0 ? ` С ошибками и поэтому пропущено: ${result.damaged}.` : "") +
                    (result.added + result.damaged < result.total
                      ? " Остальные у вас уже есть."
                      : ""),
                );
              })
            }
          >
            <Icon name="folder" />
            Загрузить из файла
          </button>
          <button
            type="button"
            className="danger"
            disabled={pending || clearing !== null}
            onClick={() => run(() => countMemory(game), setClearing)}
          >
            <Icon name="trash" />
            Очистить перевод
          </button>
        </div>
      </header>
      <div className="filters">
        <label className={title === undefined ? "game-choice" : "game-choice game-chosen"}>
          {title !== undefined && game && <Cover src={gameCover(game, "portrait")} title={title} />}
          <select
            aria-label="Игра"
            value={game ?? ""}
            onChange={(event) => {
              setGame(event.target.value || null);
              setClearing(null);
              setOffset(0);
            }}
          >
            <option value="">Все игры</option>
            {games.value?.map(({ id, title }) => (
              <option key={id} value={id}>
                {title}
              </option>
            ))}
          </select>
        </label>
        <SearchField
          label="Поиск в памяти"
          placeholder="Найти фразу на русском или английском"
          value={search}
          onChange={(value) => {
            setSearch(value);
            setOffset(0);
          }}
        />
        <div className="switch">
          {[false, true].map((reviewed) => (
            <button
              key={String(reviewed)}
              type="button"
              aria-pressed={reviewedOnly === reviewed}
              onClick={() => {
                setReviewedOnly(reviewed);
                setOffset(0);
              }}
            >
              {reviewed ? "Проверенные" : "Все"}
            </button>
          ))}
        </div>
      </div>
      {clearing && (
        <Dialog
          titleId="clear-title"
          className="clear-memory"
          isAlert
          onCancel={() => !pending && setClearing(null)}
        >
          <span className="badge badge-trash">
            <Icon name="trash" />
          </span>
          <h2 id="clear-title">Удалить переводы {whose}?</h2>
          <p>
            Сотрётся {entries(clearing.total)}
            {clearing.mine > 0 && `, из них исправлено вами: ${clearing.mine.toLocaleString("ru")}`}.
            Вернуть их нельзя. {title === undefined ? "Все игры снова станут такими" : "Игра снова станет такой"},
            как до перевода.
          </p>
          <div className="actions">
            <button type="button" autoFocus disabled={pending} onClick={() => setClearing(null)}>
              Не удалять
            </button>
            <button
              type="button"
              className="danger"
              disabled={pending}
              onClick={() =>
                run(
                  () => clearMemory(game),
                  (left) => {
                    setClearing(null);
                    setGame(null);
                    setOffset(0);
                    changed(
                      left.length > 0
                        ? `Переводы ${whose} удалены из памяти, но не из всех файлов. Перевод остался здесь: ${left.join(", ")}.`
                        : `Переводы ${whose} удалены. Чтобы перевести заново, нажмите «Русифицировать» на странице игры.`,
                    );
                    setEmptied(game);
                    games.reload();
                  },
                )
              }
            >
              {pending ? "Удаляю…" : "Удалить"}
            </button>
          </div>
          {error && (
            <p className="problem" role="alert">
              {error}
            </p>
          )}
        </Dialog>
      )}
      {note && <p role="status">{note}</p>}
      {emptied && (
        <div className="actions">
          <button type="button" onClick={() => onOpen(emptied)}>
            Открыть страницу игры
          </button>
        </div>
      )}
      {edited && <EditsNotice edited={edited} />}
      {!clearing && (error ?? memory.error) && (
        <p className="problem" role="alert">
          {error ?? memory.error}
        </p>
      )}
      {!page && !memory.error && <p role="status">Читаю память…</p>}
      {page?.total === 0 && (
        <p>{settled || reviewedOnly || game ? "Ничего не нашлось." : "Пока пусто. Переводы появятся после первой русификации."}</p>
      )}
      {page && page.rows.length > 0 && (
        <ul className="card phrases">
          {page.rows.map((row) => (
            <Entry
              key={row.id}
              row={row}
              showGame={game === null}
              open={open === row.id}
              pending={pending}
              onOpen={(value) => setOpen(value ? row.id : null)}
              onSave={(text) =>
                run(
                  () => editMemory(row.id, text),
                  (result) => {
                    changed("Исправлено.");
                    setEdited(result);
                  },
                )
              }
              onDelete={() => run(() => deleteMemory(row.id), () => changed("Запись удалена."))}
            />
          ))}
        </ul>
      )}
      {page && <Pager offset={offset} size={PAGE} total={page.total} onMove={setOffset} />}
    </main>
  );
}

interface EntryProps {
  row: MemoryRow;
  /** Когда игра не выбрана, видно, откуда фраза. */
  showGame: boolean;
  open: boolean;
  pending: boolean;
  onOpen: (open: boolean) => void;
  onSave: (text: string) => void;
  onDelete: () => void;
}

function Entry({ row, showGame, open, pending, onOpen, onSave, onDelete }: EntryProps) {
  const [text, setText] = useState(row.translation);
  if (open) {
    return (
      <li className="phrase phrase-open">
        <p className="phrase-source">{row.source}</p>
        <div className="string-editor">
          <textarea
            aria-label="Перевод"
            autoFocus
            rows={3}
            value={text}
            onChange={(event) => setText(event.target.value)}
          />
          <p>
            Фраза изменится во всей игре и сама встанет в неё, если перевод сейчас установлен.
            Удалённая запись при следующей русификации переведётся заново.
          </p>
          <div className="actions">
            <button type="button" className="primary" disabled={pending} onClick={() => onSave(text)}>
              Сохранить
            </button>
            <button type="button" onClick={() => onOpen(false)}>
              Не менять
            </button>
            <button type="button" className="danger" disabled={pending} onClick={onDelete}>
              Удалить из памяти
            </button>
          </div>
        </div>
      </li>
    );
  }
  return (
    <li className="phrase">
      <div>
        <p className="phrase-text">{row.translation}</p>
        <p className="phrase-source">{row.source}</p>
      </div>
      {showGame && <span className="phrase-game">{row.game ?? "Из файла"}</span>}
      {row.status === "reviewed" && (
        <span className="phrase-reviewed">
          <Icon name="check" />
          Проверено
        </span>
      )}
      <button
        type="button"
        aria-label={`Изменить: ${row.translation}`}
        onClick={() => {
          setText(row.translation);
          onOpen(true);
        }}
      >
        Изменить
      </button>
    </li>
  );
}
