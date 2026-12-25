import { useState } from "react";

import { pickGameExe, pickGameFolder } from "../api";
import { Icon } from "./Icon";

export function PickGame({ onPick }: { onPick: (path: string) => void }) {
  const [error, setError] = useState<string | null>(null);

  const pick = (dialog: () => Promise<string | null>) => () => {
    setError(null);
    dialog().then(
      (path) => path !== null && onPick(path),
      (reason: unknown) => setError(String(reason)),
    );
  };

  return (
    <>
      <button type="button" onClick={pick(pickGameFolder)}>
        <Icon name="folder" />
        Выбрать папку
      </button>
      <button type="button" onClick={pick(pickGameExe)}>
        <Icon name="file" />
        Выбрать .exe
      </button>
      {error && (
        <p className="problem" role="alert">
          Окно выбора не открылось: {error}
        </p>
      )}
    </>
  );
}
