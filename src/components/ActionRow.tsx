import { type ReactNode, useId } from "react";

import { Icon, type IconName } from "./Icon";

interface Props {
  icon: IconName;
  title: string;
  /** Что произойдёт, если нажать. */
  children: ReactNode;
  disabled?: boolean;
  onClick: () => void;
}

/** Действие с игрой: значок, название и пояснение одной строкой списка. */
export function ActionRow({ icon, title, children, disabled, onClick }: Props) {
  const id = useId();
  return (
    <button
      type="button"
      className="action-row"
      aria-labelledby={`${id}-title`}
      aria-describedby={`${id}-note`}
      disabled={disabled}
      onClick={onClick}
    >
      <Icon name={icon} />
      <span id={`${id}-title`} className="action-title">
        {title}
      </span>
      <span id={`${id}-note`} className="action-note">
        {children}
      </span>
    </button>
  );
}
