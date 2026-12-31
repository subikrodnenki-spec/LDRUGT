import { type ReactNode, useEffect, useState } from "react";

import rabbit from "../assets/rabbit.png";
import { closeWindow, minimizeWindow, toggleMaximized, watchMaximized } from "../windowApi";

/** Верхняя полоса окна: за неё окно двигают, справа обычные кнопки Windows. */
export function TitleBar({ children }: { children?: ReactNode }) {
  const [isMaximized, setMaximized] = useState(false);
  useEffect(() => watchMaximized(setMaximized), []);

  return (
    <div className="title-bar">
      <span className="brand">
        <img src={rabbit} alt="" draggable={false} />
        <span>LDRUGT</span>
      </span>
      {children}
      <div className="window-buttons">
        <WindowButton title="Свернуть" shape="M0 5.5h10" action={minimizeWindow} />
        <WindowButton
          title={isMaximized ? "Свернуть в окно" : "Развернуть"}
          shape={isMaximized ? "M.5 2.5h7v7h-7zM2.5 2.5v-2h7v7h-2" : "M.5.5h9v9h-9z"}
          action={toggleMaximized}
        />
        <WindowButton title="Закрыть" shape="M.5.5l9 9M9.5.5l-9 9" action={closeWindow} />
      </div>
    </div>
  );
}

interface ButtonProps {
  title: string;
  shape: string;
  action: () => Promise<void>;
}

/** Как и в других окнах Windows, клавиша Tab эти кнопки пропускает. */
function WindowButton({ title, shape, action }: ButtonProps) {
  return (
    <button
      type="button"
      className={title === "Закрыть" ? "window-button window-close" : "window-button"}
      aria-label={title}
      title={title}
      tabIndex={-1}
      onClick={() => void action().catch(() => {})}
    >
      <svg viewBox="0 0 10 10" aria-hidden="true">
        <path d={shape} />
      </svg>
    </button>
  );
}
