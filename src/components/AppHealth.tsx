import { useState } from "react";

import { type AppStatus, openLogsFolder } from "../api";
import type { Loaded } from "../useLoaded";
import { getUpdate, type Update } from "../updateApi";
import { useAction } from "../useAction";
import { UpdateDialog } from "./UpdateNotice";

export function AppHealth({ status }: { status: Loaded<AppStatus> }) {
  return (
    <details className="health" open={troubled(status)}>
      <summary>Состояние приложения</summary>
      {status.state === "loading" && <p>Проверяю…</p>}
      {status.state === "failed" && (
        <p className="problem" role="alert">
          Состояние узнать не удалось: {status.error}
        </p>
      )}
      {status.state === "ready" && <HealthDetails status={status.value} />}
    </details>
  );
}

/** Пока всё работает, подробности свёрнуты. */
function troubled(status: Loaded<AppStatus>): boolean {
  if (status.state !== "ready") return status.state === "failed";
  const { databaseError, loggingError, liveError } = status.value;
  return [databaseError, loggingError, liveError].some((error) => error !== null);
}

function HealthDetails({ status }: { status: AppStatus }) {
  const [openError, setOpenError] = useState<string | null>(null);

  const openLogs = () => {
    setOpenError(null);
    openLogsFolder().catch((error: unknown) => setOpenError(String(error)));
  };

  return (
    <>
      <dl className="facts">
        <dt>База данных</dt>
        <Check error={status.databaseError} working="Работает" />
        <dt>Журнал событий</dt>
        <Check error={status.loggingError} working="Записывается" />
        <dt>Перевод во время игры</dt>
        <Check error={status.liveError} working="Готов" />
        <dt>Папка данных</dt>
        <dd className="path">{status.dataDir}</dd>
        <dt>Версия</dt>
        <dd>{status.version}</dd>
      </dl>
      <div className="actions">
        <UpdateCheck />
        {status.loggingError === null && (
          <button type="button" onClick={openLogs}>
            Открыть папку журнала
          </button>
        )}
      </div>
      {openError && (
        <p className="problem" role="alert">
          {openError}
        </p>
      )}
    </>
  );
}

/** Проверка по просьбе пользователя: показывает и отложенное обновление. */
function UpdateCheck() {
  const [found, setFound] = useState<Update | null | undefined>(undefined);
  const { pending, error, run } = useAction();
  return (
    <>
      <button type="button" disabled={pending} onClick={() => run(() => getUpdate(true), setFound)}>
        Проверить обновления
      </button>
      {found === null && !pending && !error && <p role="status">У вас последняя версия.</p>}
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
      {found && <UpdateDialog update={found} onClose={() => setFound(undefined)} />}
    </>
  );
}

function Check({ error, working }: { error: string | null; working: string }) {
  return error === null ? (
    <dd className="working">{working}</dd>
  ) : (
    <dd className="problem" role="alert">
      Не работает: {error}
    </dd>
  );
}
