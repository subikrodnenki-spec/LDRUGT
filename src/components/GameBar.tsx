import type { ReactNode } from "react";

interface Props {
  title: string;
  status: ReactNode;
  /** Главные кнопки. */
  children?: ReactNode;
}

/** Низ картинки игры: название, что с переводом и главная кнопка. */
export function GameBar({ title, status, children }: Props) {
  return (
    <div className="game-bar">
      <div className="game-name">
        <h1>{title}</h1>
        {status}
      </div>
      {children && <div className="actions">{children}</div>}
    </div>
  );
}
