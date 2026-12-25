import { useState } from "react";

import {
  type Affected,
  type Character,
  deleteCharacter,
  getGlossary,
  saveCharacter,
} from "../editorApi";
import { useAction } from "../useAction";
import { useQuery } from "../useQuery";
import { AffectedLines } from "./AffectedLines";

const NEW: Character = { name: "", translation: null, gender: null, byUser: true };
const GENDERS = { woman: "женщина", man: "мужчина" } as const;

interface Props {
  gameId: string;
  busy: boolean;
  onRetranslate: (strings: string[]) => void;
}

/** Кто есть в игре: от этого зависят «пришёл» и «пришла». */
export function Characters({ gameId, busy, onRetranslate }: Props) {
  const glossary = useQuery(gameId, () => getGlossary(gameId));
  const [editing, setEditing] = useState<Character>(NEW);
  /** Прежнее имя; null, если персонаж новый. */
  const [before, setBefore] = useState<string | null>(null);
  const [affected, setAffected] = useState<Affected | null>(null);
  const { pending, error, run } = useAction();
  const characters = glossary.value?.characters ?? [];

  const edit = (character: Character | null) => {
    setEditing(character ?? NEW);
    setBefore(character?.name ?? null);
  };
  const save = () =>
    run(
      () => saveCharacter(gameId, before, editing),
      (result) => {
        setAffected(result);
        edit(null);
        glossary.reload();
      },
    );
  const remove = (name: string) =>
    run(
      () => deleteCharacter(gameId, name),
      () => {
        setAffected(null);
        if (before === name) edit(null);
        glossary.reload();
      },
    );

  return (
    <section className="words" aria-label="Персонажи">
      <p>
        Этот список LDRUGT составил по тексту игры и мог ошибиться. От пола зависит, будет в переводе
        «она пришла» или «он пришёл». Ваши исправления LDRUGT больше не меняет.
      </p>
      <form
        className="word-form"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <label>
          Имя в игре
          <input
            value={editing.name}
            onChange={(event) => setEditing({ ...editing, name: event.target.value })}
          />
        </label>
        <label>
          По-русски
          <input
            value={editing.translation ?? ""}
            onChange={(event) => setEditing({ ...editing, translation: event.target.value || null })}
          />
        </label>
        <label>
          Пол
          <select
            value={editing.gender ?? ""}
            onChange={(event) =>
              setEditing({
                ...editing,
                gender: (event.target.value || null) as Character["gender"],
              })
            }
          >
            <option value="">не знаю</option>
            <option value="woman">женщина</option>
            <option value="man">мужчина</option>
          </select>
        </label>
        <div className="actions">
          <button type="submit" className="primary" disabled={busy || pending}>
            {before === null ? "Добавить персонажа" : "Сохранить персонажа"}
          </button>
          {before !== null && (
            <button type="button" onClick={() => edit(null)}>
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
      {glossary.value && characters.length === 0 && <p>Персонажей в списке пока нет.</p>}
      <ul className="word-list">
        {characters.map((character) => (
          <li key={character.name}>
            <span>{character.name}</span>
            <span>
              {character.translation ?? <em>имя не переведено</em>}
              {character.gender ? `, ${GENDERS[character.gender]}` : ", пол неизвестен"}
            </span>
            <span className="row-status">{character.byUser ? "Исправлено вами" : ""}</span>
            <button
              type="button"
              onClick={() => edit(character)}
              aria-label={`Изменить ${character.name}`}
            >
              Изменить
            </button>
            <button
              type="button"
              disabled={busy || pending}
              onClick={() => remove(character.name)}
              aria-label={`Удалить ${character.name}`}
            >
              Удалить
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
