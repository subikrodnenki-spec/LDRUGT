import { useState } from "react";

import { Pager } from "./components/Pager";
import { SearchField } from "./components/SearchField";
import {
  deleteMemory,
  editMemory,
  exportMemory,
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
export function MemoryPage() {
  const [search, setSearch] = useKept("search", "");
  const [reviewedOnly, setReviewedOnly] = useKept("reviewed", false);
  const [offset, setOffset] = useKept("offset", 0);
  const [open, setOpen] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const { pending, error, run } = useAction();
  const settled = useDebounced(search);
  const memory = useQuery(JSON.stringify([settled, reviewedOnly, offset]), () =>
    searchMemory(settled, reviewedOnly, offset),
  );
  const page = memory.value;
  const changed = (message: string) => {
    setOpen(null);
    setNote(message);
    memory.reload();
  };

  return (
    <main className="page editor">
      <header className="editor-head">
        <div>
          <h1>Память переводов</h1>
          <p>
            Здесь переводы всех ваших игр. Одинаковые строки LDRUGT берёт отсюда и не переводит второй
            раз. Файлом памяти можно поделиться с другом: самих игр в нём нет.
          </p>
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
            Загрузить из файла
          </button>
        </div>
      </header>
      <div className="filters">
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
            {reviewed ? "Только проверенные" : "Все записи"}
          </button>
        ))}
        <SearchField
          label="Поиск в памяти"
          placeholder="Найти в тексте"
          value={search}
          onChange={(value) => {
            setSearch(value);
            setOffset(0);
          }}
        />
      </div>
      {note && <p role="status">{note}</p>}
      {(error ?? memory.error) && (
        <p className="problem" role="alert">
          {error ?? memory.error}
        </p>
      )}
      {!page && !memory.error && <p role="status">Читаю память…</p>}
      {page?.total === 0 && (
        <p>{settled || reviewedOnly ? "Ничего не нашлось." : "Пока пусто. Переводы появятся после первой русификации."}</p>
      )}
      {page && (
        <ul className="rows">
          {page.rows.map((row) => (
            <Entry
              key={row.id}
              row={row}
              open={open === row.id}
              pending={pending}
              onOpen={(value) => setOpen(value ? row.id : null)}
              onSave={(text) => run(() => editMemory(row.id, text), () => changed("Исправлено."))}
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
  open: boolean;
  pending: boolean;
  onOpen: (open: boolean) => void;
  onSave: (text: string) => void;
  onDelete: () => void;
}

function Entry({ row, open, pending, onOpen, onSave, onDelete }: EntryProps) {
  const [text, setText] = useState(row.translation);
  return (
    <li className={open ? "row row-memory row-open" : "row row-memory"}>
      <p className="row-text row-source">{row.source}</p>
      {open ? (
        <div className="string-editor">
          <textarea
            aria-label="Перевод"
            rows={3}
            value={text}
            onChange={(event) => setText(event.target.value)}
          />
          <p>
            Перевод изменится и в редакторе всех игр, которые взяли его отсюда. Удалённая запись
            при следующей русификации переведётся заново.
          </p>
          <div className="actions">
            <button type="button" className="primary" disabled={pending} onClick={() => onSave(text)}>
              Сохранить
            </button>
            <button type="button" disabled={pending} onClick={onDelete}>
              Удалить из памяти
            </button>
            <button type="button" onClick={() => onOpen(false)}>
              Не менять
            </button>
          </div>
        </div>
      ) : (
        <button
          type="button"
          className="row-text row-translation"
          title="Нажмите, чтобы исправить"
          onClick={() => {
            setText(row.translation);
            onOpen(true);
          }}
        >
          {row.translation}
        </button>
      )}
      <span className={row.status === "reviewed" ? "row-status working" : "row-status"}>
        {row.status === "reviewed" ? "Проверено" : "Не проверено"}
        <br />
        {row.game ?? "Из файла"}
      </span>
    </li>
  );
}
