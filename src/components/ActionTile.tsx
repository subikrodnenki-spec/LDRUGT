import { type ReactNode, useId } from "react";

import { Icon, type IconName } from "./Icon";

interface Props {
  icon: IconName;
  title: string;
  /** Когда это нужно или что произойдёт. Несколько слов. */
  children: ReactNode;
  disabled?: boolean;
  onClick: () => void;
}

/** Кнопка действия с игрой: значок, что сделать и короткое пояснение. */
export function ActionTile({ icon, title, children, disabled, onClick }: Props) {
  const id = useId();
  return (
    <button
      type="button"
      className="card action-tile"
      aria-labelledby={`${id}-title`}
      aria-describedby={`${id}-note`}
      disabled={disabled}
      onClick={onClick}
    >
      <span className={`badge badge-${icon}`}>
        <Icon name={icon} />
      </span>
      <span id={`${id}-title`} className="action-title">
        {title}
      </span>
      <span id={`${id}-note`} className="action-note">
        {children}
      </span>
      <Icon name="forward" />
    </button>
  );
}

/** Всё, что можно сделать с игрой, одной сеткой. */
export function ActionTiles({ children }: { children: ReactNode }) {
  return <div className="action-tiles">{children}</div>;
}
