import { useState } from "react";

import { type ModelChoice, pickGameFolder } from "../api";
import { useModels } from "../useModels";
import { type RunningJob, useRunningJob } from "../useRunningJob";
import { Icon } from "./Icon";

interface Props {
  onPick: (path: string) => void;
  onOpen: (id: string) => void;
  onModels: () => void;
}

/** Нижняя полоса окна: добавить игру, ход перевода и чем переводим. */
export function StatusBar({ onPick, onOpen, onModels }: Props) {
  const [error, setError] = useState<string | null>(null);
  const { models } = useModels();
  const job = useRunningJob();

  const add = () => {
    setError(null);
    pickGameFolder().then(
      (path) => path !== null && onPick(path),
      (reason: unknown) => setError(String(reason)),
    );
  };

  return (
    <footer className="status-bar">
      <div>
        <button type="button" onClick={add}>
          <Icon name="plus" />
          Добавить игру
        </button>
        {error && <span role="alert">Окно выбора не открылось: {error}</span>}
      </div>
      {job && <JobLine job={job} onOpen={() => onOpen(job.gameId)} />}
      <div>
        {models && (
          <button
            type="button"
            className={models.usesSmart || models.fast.error === null ? "plain ready" : "plain"}
            onClick={onModels}
          >
            {describe(models)}
          </button>
        )}
      </div>
    </footer>
  );
}

function JobLine({ job, onOpen }: { job: RunningJob; onOpen: () => void }) {
  const { title, progress } = job;
  const translating = progress?.state === "translating" && progress.total > 0;
  return (
    <button type="button" className="plain job-line" title="Открыть игру" onClick={onOpen}>
      <span className="job-title">
        {translating ? "Перевожу" : "Готовлю перевод"}
        {title && `: ${title}`}
      </span>
      {translating && (
        <span>
          {progress.done.toLocaleString("ru")} / {progress.total.toLocaleString("ru")}
        </span>
      )}
      <progress
        aria-hidden="true"
        max={translating ? progress.total : undefined}
        value={translating ? progress.done : undefined}
      />
    </button>
  );
}

function describe(models: ModelChoice): string {
  const { download, usesSmart, booster, fast } = models;
  if (download.kind === "running" && download.total > 0) {
    return `Скачиваю модель, ${Math.floor((download.done / download.total) * 100)} %`;
  }
  if (usesSmart) return booster.ready ? "Умная модель, с ускорением" : "Умная модель";
  return fast.error === null ? "Быстрая модель" : "Модель не скачана";
}
