import { useState } from "react";

import { Pager } from "../components/Pager";
import { SearchField } from "../components/SearchField";
import {
  type Filter,
  getStrings,
  reviewStrings,
  type Show,
  type StringRow,
  type StringsPage,
  undoEdit,
} from "../editorApi";
import { useAction } from "../useAction";
import { useDebounced } from "../useDebounced";
import { useQuery } from "../useQuery";
import { useKept } from "../visits";
import { lines } from "../words";
import { LengthSettings } from "./LengthSettings";
import { StringEditor } from "./StringEditor";

const FILTERS: { show: Show; title: string; count: keyof StringsPage["counts"] }[] = [
  { show: "all", title: "Все", count: "total" },
  { show: "issues", title: "С замечаниями", count: "issues" },
  { show: "missing", title: "Без перевода", count: "missing" },
  { show: "draft", title: "Не проверены", count: "draft" },
  { show: "reviewed", title: "Проверены", count: "reviewed" },
  { show: "mine", title: "Мои правки", count: "mine" },
];

interface Props {
  gameId: string;
  revision: number;
  busy: boolean;
  onRetranslate: (strings: string[]) => void;
  onEdited: () => void;
}

/** Таблица строк игры с переводом. */
export function Strings({ gameId, revision, busy, onRetranslate, onEdited }: Props) {
  const [show, setShow] = useKept<Show>("show", "all");
  const [search, setSearch] = useKept("strings-search", "");
  const [offset, setOffset] = useKept("strings-offset", 0);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [open, setOpen] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const { pending, error, run } = useAction();

  const filter: Filter = { show, search: useDebounced(search) };
  const query = JSON.stringify([gameId, filter, offset, revision]);
  const data = useQuery(query, () => getStrings(gameId, filter, offset));

  const leave = () => {
    setSelected(new Set());
    setOpen(null);
    setNote(null);
  };
  const move = (next: number) => {
    leave();
    setOffset(next);
  };
  const changed = (message: string | null) => {
    setSelected(new Set());
    setNote(message);
    data.reload();
    onEdited();
  };

  if (data.error) {
    return (
      <p className="problem" role="alert">
        Строки не загрузились: {data.error}
      </p>
    );
  }
  if (!data.value) return <p role="status">Читаю строки…</p>;
  const { page, pageSize, counts, lastStep } = data.value;
  if (counts.total === 0) {
    return (
      <p>
        Строк пока нет. Они появятся после русификации, а если игру переводит мод, то по мере того,
        как вы играете.
      </p>
    );
  }

  const ids = page.rows.map((row) => row.id);
  const allSelected = ids.length > 0 && ids.every((id) => selected.has(id));
  const toggle = (id: string) => {
    const next = new Set(selected);
    if (!next.delete(id)) next.add(id);
    setSelected(next);
  };
  const review = (reviewed: boolean) =>
    run(
      () => reviewStrings(gameId, [...selected], reviewed),
      (count) =>
        changed(
          count < selected.size
            ? `Изменено: ${lines(count)} из ${selected.size}. Остальные без перевода, со сломанными переменными или уже отмечены.`
            : null,
        ),
    );

  return (
    <section className="strings" aria-label="Строки">
      <div className="filters">
        <div className="switch">
          {FILTERS.map(({ show: name, title, count }) => (
            <button
              key={name}
              type="button"
              aria-pressed={show === name}
              onClick={() => {
                move(0);
                setShow(name);
              }}
            >
              {title} <span>{counts[count].toLocaleString("ru")}</span>
            </button>
          ))}
        </div>
        <SearchField
          label="Поиск по оригиналу и переводу"
          placeholder="Найти в тексте"
          value={search}
          onChange={(value) => {
            move(0);
            setSearch(value);
          }}
        />
      </div>

      <div className="bulk">
        <label>
          <input
            type="checkbox"
            checked={allSelected}
            disabled={ids.length === 0}
            onChange={() => setSelected(new Set(allSelected ? [] : ids))}
          />
          {selected.size > 0 ? `Выбрано: ${selected.size}` : "Выбрать страницу"}
        </label>
        <button
          type="button"
          disabled={busy || pending || selected.size === 0}
          onClick={() => review(show !== "reviewed")}
        >
          {show === "reviewed" ? "Снять отметку «проверено»" : "Отметить проверенными"}
        </button>
        <button
          type="button"
          disabled={busy || pending || selected.size === 0}
          onClick={() => {
            onRetranslate([...selected]);
            leave();
          }}
        >
          Перевести заново
        </button>
        <button
          type="button"
          disabled={busy || pending || !lastStep}
          onClick={() =>
            run(
              () => undoEdit(gameId),
              (step) => {
                setOpen(null);
                changed(step && `Отменено: ${step.label}, ${lines(step.strings)}.`);
              },
            )
          }
        >
          {lastStep ? `Отменить: ${lastStep.label}, ${lines(lastStep.strings)}` : "Отменять нечего"}
        </button>
      </div>
      {note && <p role="status">{note}</p>}
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}

      {page.rows.length === 0 ? (
        <p>Таких строк нет.</p>
      ) : (
        <ul className="rows">
          {page.rows.map((row) => (
            <li key={row.id} className={open === row.id ? "row row-open" : "row"}>
              <input
                type="checkbox"
                aria-label={`Выбрать: ${row.source}`}
                checked={selected.has(row.id)}
                onChange={() => toggle(row.id)}
              />
              <p className="row-text row-source">{row.source.trim()}</p>
              {open === row.id ? (
                <StringEditor
                  gameId={gameId}
                  row={row}
                  busy={busy}
                  onClose={() => setOpen(null)}
                  onSaved={(count) => {
                    setOpen(null);
                    changed(count > 1 ? `Исправлено: ${lines(count)}.` : null);
                  }}
                />
              ) : (
                <button
                  type="button"
                  className="row-text row-translation"
                  title="Нажмите, чтобы исправить"
                  onClick={() => setOpen(row.id)}
                >
                  {row.translation?.trim() ?? <em>Перевода нет</em>}
                </button>
              )}
              <Status row={row} />
            </li>
          ))}
        </ul>
      )}
      <Pager offset={offset} size={pageSize} total={page.total} onMove={move} />
      <LengthSettings gameId={gameId} onSaved={() => changed(null)} />
    </section>
  );
}

function Status({ row }: { row: StringRow }) {
  if (row.issue) return <span className="row-status problem">{row.issue}</span>;
  if (row.status === "reviewed") {
    return (
      <span className="row-status working">
        {row.origin === "user" ? "Ваш перевод" : "Проверено"}
      </span>
    );
  }
  return <span className="row-status">{row.translation === null ? "" : "Не проверено"}</span>;
}
