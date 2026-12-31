import { useEffect, useState } from "react";

import { type Edited, getWaitingEdits, installEdits, onWaitingEdits, type WaitingEdit } from "../editorApi";
import { useAction } from "../useAction";

/** Что стало с правкой: она уже в игре, ставится или чего-то ждёт. */
export function EditsNotice({ edited }: { edited: Edited }) {
  const [waiting, setWaiting] = useState(edited.waiting);
  const { pending, error, run } = useAction();

  useEffect(() => {
    let active = true;
    const show = (list: WaitingEdit[]) => active && setWaiting(list);
    const subscription = onWaitingEdits(show);
    // Сначала подписка, потом вопрос: так ничего не потеряется между ними.
    subscription
      .then(getWaitingEdits)
      .then(show)
      .catch(() => {});
    return () => {
      active = false;
      subscription.then((unsubscribe) => unsubscribe()).catch(() => {});
    };
  }, [edited]);

  return (
    <>
      {edited.games.map(({ id, title, translated }) => {
        const stage = waiting.find((game) => game.gameId === id)?.stage;
        if (stage?.kind === "failed") {
          return (
            <div key={id} className="edit-failed">
              <p className="problem" role="alert">
                Правка сохранена, но в «{title}» не попала: {stage.reason}
              </p>
              <button type="button" disabled={pending} onClick={() => run(() => installEdits(id))}>
                Попробовать ещё раз
              </button>
            </div>
          );
        }
        return (
          <p key={id} role="status" className={!stage && translated ? "working" : undefined}>
            {describe(title, translated, stage)}
          </p>
        );
      })}
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
    </>
  );
}

function describe(title: string, translated: boolean, stage?: WaitingEdit["stage"]): string {
  if (!translated) {
    return `В «${title}» сейчас стоит оригинал. Правка попадёт в неё, когда вы её русифицируете.`;
  }
  switch (stage?.kind) {
    case "installing":
      return `Ставлю правку в «${title}»…`;
    case "gameRunning":
      return `«${title}» сейчас запущена. Правка встанет сама, когда вы закроете игру. LDRUGT при этом не закрывайте.`;
    case "gameChanged":
      return `Файлы «${title}» изменились. Откройте её страницу в библиотеке: там написано, что нажать. Правка встанет вместе с переводом.`;
    case "cleared":
      return `Перевод «${title}» очищен. Правка встанет, когда вы переведёте игру заново: на её странице нажмите «Русифицировать».`;
    default:
      return `Правка уже в «${title}», можно запускать игру.`;
  }
}
