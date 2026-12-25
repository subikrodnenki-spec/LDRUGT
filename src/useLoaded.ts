import { useEffect, useState } from "react";

export type Loaded<T> =
  | { state: "loading" }
  | { state: "ready"; value: T }
  | { state: "failed"; error: string };

/**
 * Загружает данные при появлении экрана. Чтобы загрузить другие данные,
 * экран нужно показать заново (в React: сменить `key`).
 */
export function useLoaded<T>(load: () => Promise<T>): Loaded<T> {
  const [initialLoad] = useState(() => load);
  const [result, setResult] = useState<Loaded<T>>({ state: "loading" });

  useEffect(() => {
    let active = true;
    initialLoad().then(
      (value) => active && setResult({ state: "ready", value }),
      (error: unknown) => active && setResult({ state: "failed", error: String(error) }),
    );
    return () => {
      active = false;
    };
  }, [initialLoad]);

  return result;
}
