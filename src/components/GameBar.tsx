import type { ReactNode } from "react";

interface Props {
  title: string;
  status: ReactNode;
  /** Главные кнопки. */
  children?: ReactNode;
  /** Оценка справа. */
  aside?: ReactNode;
}

/** Полоса под картинкой игры: главная кнопка, название и что с переводом. */
export function GameBar({ title, status, children, aside }: Props) {
  return (
    <div className="game-bar">
      {children && <div className="actions">{children}</div>}
      <div className="game-name">
        <h1>{title}</h1>
        {status}
      </div>
      {aside}
    </div>
  );
}
