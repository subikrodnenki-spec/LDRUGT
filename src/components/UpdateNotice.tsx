import { useEffect, useRef, useState } from "react";

import {
  getUpdate,
  installUpdate,
  onUpdateProgress,
  postponeUpdate,
  type Update,
} from "../updateApi";

/** Как часто открытая программа проверяет, не вышла ли новая версия, мс. */
const PAUSE = 60 * 60 * 1000;

/** Сам находит новую версию при запуске и потом раз в час. */
export function UpdateNotice() {
  const [update, setUpdate] = useState<Update | null>(null);

  useEffect(() => {
    // Нет интернета или обновления не настроены: мешать этим не нужно.
    const check = () => getUpdate(false).then((found) => found && setUpdate(found)).catch(() => {});
    check();
    const timer = setInterval(check, PAUSE);
    return () => clearInterval(timer);
  }, []);

  return update && <UpdateDialog update={update} onClose={() => setUpdate(null)} />;
}

/** Окно «Вышло обновление». */
export function UpdateDialog({ update, onClose }: { update: Update; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [part, setPart] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const isInstalling = part !== null;

  useEffect(() => {
    dialog.current?.showModal();
    const subscription = onUpdateProgress(setPart);
    return () => {
      subscription.then((unsubscribe) => unsubscribe()).catch(() => {});
    };
  }, []);

  const later = () => {
    if (isInstalling) return;
    postponeUpdate(update.version).catch(() => {});
    onClose();
  };
  const install = () => {
    setError(null);
    setPart(0);
    installUpdate().catch((reason: unknown) => {
      setError(String(reason));
      setPart(null);
    });
  };

  return (
    <dialog
      data-tauri-drag-region
      ref={dialog}
      className="update"
      aria-labelledby="update-title"
      onCancel={(event) => {
        event.preventDefault();
        later();
      }}
    >
      <h2 id="update-title">Вышло обновление</h2>
      <p>
        LDRUGT {update.version}, скачать нужно {megabytes(update.sizeBytes)} МБ. Переводы и
        настройки останутся.
      </p>
      <p className="update-notes">{update.notes}</p>
      {isInstalling ? (
        <div role="status">
          <progress value={part} aria-label="Скачано" />
          <p>
            {part < 0.99
              ? "Скачиваю обновление…"
              : "Проверяю и ставлю. Программа сама откроется снова."}
          </p>
        </div>
      ) : (
        <div className="actions">
          <button type="button" className="primary" onClick={install}>
            Обновить
          </button>
          <button type="button" onClick={later}>
            Напомнить позже
          </button>
        </div>
      )}
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
    </dialog>
  );
}

const megabytes = (bytes: number) => Math.max(1, Math.round(bytes / 1_000_000));
