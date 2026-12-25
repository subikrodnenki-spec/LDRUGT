import { useCallback, useEffect, useState } from "react";

import { getModels, type ModelChoice, onModelDownload } from "./api";

/** Все места в окне, где сейчас видны модели: сменили в одном, меняется везде. */
const shown = new Set<() => Promise<void>>();
const reloadAll = () => Promise.all([...shown].map((reload) => reload())).then(() => {});

/** Модели на этом компьютере и ход их скачивания. */
export function useModels() {
  const [models, setModels] = useState<ModelChoice | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);

  const load = useCallback(
    () => getModels().then(setModels, (reason: unknown) => setError(String(reason))),
    [],
  );

  useEffect(() => {
    const subscription = onModelDownload((download) => {
      if (download.kind === "idle") load();
      else setModels((known) => known && { ...known, download });
    });
    shown.add(load);
    subscription.then(load).catch((reason: unknown) => setError(String(reason)));
    return () => {
      shown.delete(load);
      subscription.then((unsubscribe) => unsubscribe()).catch(() => {});
    };
  }, [load]);

  const run = (action: () => Promise<void>) => {
    setPending(true);
    setError(null);
    action()
      .then(reloadAll, (reason: unknown) => setError(String(reason)))
      .finally(() => setPending(false));
  };

  return { models, error, pending, run };
}
