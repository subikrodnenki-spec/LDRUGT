import { type ReactNode, useEffect, useRef } from "react";

interface Props {
  titleId: string;
  className?: string;
  /** Окно с вопросом, на который нужно ответить. */
  isAlert?: boolean;
  /** Клавиша Esc. */
  onCancel: () => void;
  children: ReactNode;
}

/** Окно поверх программы. Пока оно открыто, остальное недоступно. */
export function Dialog({ titleId, className = "", isAlert, onCancel, children }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => dialog.current?.showModal(), []);
  return (
    <dialog
      data-tauri-drag-region
      ref={dialog}
      role={isAlert ? "alertdialog" : undefined}
      className={`dialog ${className}`}
      aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        onCancel();
      }}
    >
      {children}
    </dialog>
  );
}
