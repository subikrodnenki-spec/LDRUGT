import { useState } from "react";

/** Выполняет действия по одному и запоминает ошибку последнего. */
export function useAction() {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = <T,>(action: () => Promise<T>, done?: (result: T) => void) => {
    setPending(true);
    setError(null);
    action()
      .then(done)
      .catch((reason: unknown) => setError(String(reason)))
      .finally(() => setPending(false));
  };
  return { pending, error, run };
}
