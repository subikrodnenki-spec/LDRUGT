import { useEffect, useRef, useState } from "react";

/**
 * Данные, которые зависят от фильтра или страницы. Пока загружаются новые,
 * остаются прежние, чтобы экран не мигал. `query` описывает, что загружено.
 */
export function useQuery<T>(query: string, load: () => Promise<T>) {
  const [value, setValue] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const latest = useRef(load);
  latest.current = load;

  useEffect(() => {
    let active = true;
    latest.current().then(
      (loaded) => {
        if (!active) return;
        setValue(loaded);
        setError(null);
      },
      (reason: unknown) => active && setError(String(reason)),
    );
    return () => {
      active = false;
    };
  }, [query, revision]);

  return { value, error, reload: () => setRevision((count) => count + 1) };
}
