import { useState } from "react";

import { type Affected, deleteTerm, getGlossary, saveTerm, type Term } from "../editorApi";
import { useAction } from "../useAction";
import { useQuery } from "../useQuery";
import { AffectedLines } from "./AffectedLines";

const NEW: Term = { id: "", source: "", translation: "", note: null, common: false };

interface Props {
  gameId: string;
  busy: boolean;
  onRetranslate: (strings: string[]) => void;
}

const status = (term: Term) => {
  if (term.found) return "Нашла программа";
  return term.common ? "Для всех игр" : "Для этой игры";
};

/** Слова, которые нужно всегда переводить одинаково. */
export function Glossary({ gameId, busy, onRetranslate }: Props) {
  const glossary = useQuery(gameId, () => getGlossary(gameId));
  const [editing, setEditing] = useState<Term>(NEW);
  const [affected, setAffected] = useState<Affected | null>(null);
  const { pending, error, run } = useAction();
  const terms = glossary.value?.terms ?? [];

  const save = () =>
    run(
      () => saveTerm(gameId, editing),
      (result) => {
        setAffected(result);
        setEditing(NEW);
        glossary.reload();
      },
    );
  const remove = (term: Term) =>
    run(
      () => deleteTerm(gameId, term.id),
      () => {
        setAffected(null);
        if (editing.id === term.id) setEditing(NEW);
        glossary.reload();
      },
    );

  return (
    <section className="words" aria-label="Словарь">
      <p>
        Названия и слова, которые нужно всегда переводить одинаково. Перевод пишите в начальной
        форме: «зелье». Падежи модель поставит сама, а строки, где слова нет, LDRUGT отметит. Слова с
        пометкой «Нашла программа» LDRUGT подобрал сам: если перевод не нравится, измените его.
      </p>
      <form
        className="word-form"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <label>
          На английском
          <input
            value={editing.source}
            onChange={(event) => setEditing({ ...editing, source: event.target.value })}
          />
        </label>
        <label>
          На русском
          <input
            value={editing.translation ?? ""}
            disabled={editing.translation === null}
            onChange={(event) => setEditing({ ...editing, translation: event.target.value })}
          />
        </label>
        <label className="word-check">
          <input
            type="checkbox"
            checked={editing.translation === null}
            onChange={(event) =>
              setEditing({ ...editing, translation: event.target.checked ? null : "" })
            }
          />
          Не переводить
        </label>
        <label className="word-check">
          <input
            type="checkbox"
            checked={editing.common}
            onChange={(event) => setEditing({ ...editing, common: event.target.checked })}
          />
          Для всех игр
        </label>
        <div className="actions">
          <button type="submit" className="primary" disabled={busy || pending}>
            {editing.id ? "Сохранить слово" : "Добавить слово"}
          </button>
          {editing.id && (
            <button type="button" onClick={() => setEditing(NEW)}>
              Не менять
            </button>
          )}
        </div>
      </form>
      {(error ?? glossary.error) && (
        <p className="problem" role="alert">
          {error ?? glossary.error}
        </p>
      )}
      {affected && (
        <AffectedLines affected={affected} busy={busy} onRetranslate={onRetranslate} />
      )}
      {glossary.value && terms.length === 0 && <p>Словарь пока пуст.</p>}
      <ul className="word-list">
        {terms.map((term) => (
          <li key={term.id}>
            <span>{term.source}</span>
            <span>{term.translation ?? <em>не переводится</em>}</span>
            <span className="row-status">{status(term)}</span>
            <button type="button" onClick={() => setEditing(term)} aria-label={`Изменить ${term.source}`}>
              Изменить
            </button>
            <button
              type="button"
              disabled={busy || pending}
              onClick={() => remove(term)}
              aria-label={`Удалить ${term.source}`}
            >
              Удалить
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
