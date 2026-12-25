import { useState } from "react";

import type { Game } from "../api";
import {
  type Details,
  exportTranslation,
  forgetTranslation,
  importTranslation,
  publishTranslation,
  type Shared,
  type Sharing as State,
  unpublishTranslation,
} from "../sharingApi";
import { useAction } from "../useAction";
import { day, lines } from "../words";
import { ActionRow } from "./ActionRow";

interface Props {
  game: Game;
  sharing: State;
  onChanged: () => void;
}

/** Обмен переводом: загрузить чужой, отдать свой файлом или через каталог. */
export function Sharing({ game, sharing, onChanged }: Props) {
  const { canShare, shared, publication } = sharing;
  const [open, setOpen] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const { pending, error, run } = useAction();

  return (
    <section aria-label="Обмен переводом">
      {shared && <SharedInfo shared={shared} />}
      {publication && (
        <p>
          Ваш перевод лежит в каталоге с {day(publication.publishedAt)} под названием «
          {publication.title}».
        </p>
      )}
      {!open && (
        <>
          {canShare && (
            <ActionRow
              icon="share"
              title="Поделиться переводом"
              onClick={() => {
                setOpen(true);
                setNote(null);
              }}
            >
              Файлом другу или в каталог для всех. Без вашего нажатия ничего не отправляется
            </ActionRow>
          )}
          <ActionRow
            icon="download"
            title="Загрузить из файла"
            disabled={pending}
            onClick={() => run(() => importTranslation(game.id), (got) => got && onChanged())}
          >
            Если друг прислал вам файл перевода этой игры
          </ActionRow>
          {shared && (
            <ActionRow
              icon="undo"
              title="Убрать загруженный перевод"
              disabled={pending}
              onClick={() => run(() => forgetTranslation(game.id), onChanged)}
            >
              Перевод другого игрока больше не будет использоваться
            </ActionRow>
          )}
          {publication && (
            <ActionRow
              icon="undo"
              title="Убрать из каталога"
              disabled={pending}
              onClick={() => run(() => unpublishTranslation(publication.catalogId), onChanged)}
            >
              Другие игроки перестанут видеть ваш перевод
            </ActionRow>
          )}
        </>
      )}
      {open && (
        <ShareForm
          game={game}
          sharing={sharing}
          pending={pending}
          onPublish={(details) => run(() => publishTranslation(game.id, details), onChanged)}
          onSave={(details) =>
            run(
              () => exportTranslation(game.id, details),
              (saved) => {
                if (saved === null) return;
                setOpen(false);
                setNote(`Сохранено в файл: ${lines(saved)}. Отправьте этот файл другу.`);
              },
            )
          }
          onClose={() => setOpen(false)}
        />
      )}
      {note && <p role="status">{note}</p>}
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

function SharedInfo({ shared }: { shared: Shared }) {
  return (
    <>
      <p>
        Загружен перевод другого игрока{shared.author && `, его автор ${shared.author}`}:{" "}
        {lines(shared.lines)}, из них проверено человеком {shared.reviewed.toLocaleString("ru")}.{" "}
        {shared.sameVersion
          ? "Он сделан для такой же версии игры, как у вас."
          : "Он сделан для другой версии игры, поэтому часть строк может не подойти."}
      </p>
      {shared.note && <p className="author-note">{shared.note}</p>}
    </>
  );
}

interface FormProps {
  game: Game;
  sharing: State;
  pending: boolean;
  onPublish: (details: Details) => void;
  onSave: (details: Details) => void;
  onClose: () => void;
}

function ShareForm({ game, sharing, pending, onPublish, onSave, onClose }: FormProps) {
  const { publication } = sharing;
  const [title, setTitle] = useState(publication?.title ?? game.title);
  const [author, setAuthor] = useState(sharing.author ?? "");
  const [note, setNote] = useState(publication?.note ?? "");
  const details: Details = { title, author: author || null, note: note || null };
  const unnamed = title.trim() === "";

  return (
    <form className="share-form" onSubmit={(event) => event.preventDefault()}>
      <label>
        Название игры
        <input value={title} maxLength={100} onChange={(event) => setTitle(event.target.value)} />
      </label>
      <label>
        Ваше имя или ник, можно не указывать
        <input value={author} maxLength={100} onChange={(event) => setAuthor(event.target.value)} />
      </label>
      <label>
        Пояснение для других игроков, можно не писать
        <textarea
          rows={3}
          maxLength={500}
          value={note}
          onChange={(event) => setNote(event.target.value)}
        />
      </label>
      <p>
        Передаются только эти поля, русские строки, словарь игры с именами персонажей, движок,
        номер игры в Steam и версия LDRUGT. Самой игры, её английского текста и ваших папок там нет.
        В каталоге перевод увидят все.
      </p>
      <div className="actions">
        <button
          type="submit"
          className="primary"
          disabled={pending || unnamed}
          onClick={() => onPublish(details)}
        >
          {publication ? "Обновить в каталоге" : "Выложить в каталог"}
        </button>
        <button type="button" disabled={pending || unnamed} onClick={() => onSave(details)}>
          Сохранить в файл
        </button>
        <button type="button" onClick={onClose}>
          Не делиться
        </button>
      </div>
      {pending && <p role="status">Готовлю перевод…</p>}
    </form>
  );
}
