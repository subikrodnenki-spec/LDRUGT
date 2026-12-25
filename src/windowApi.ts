import { getCurrentWindow } from "@tauri-apps/api/window";

// Своя строка окна: рамку Windows программа не показывает.

export const minimizeWindow = async () => getCurrentWindow().minimize();
export const toggleMaximized = async () => getCurrentWindow().toggleMaximize();
export const closeWindow = async () => getCurrentWindow().close();

/** Сообщает, развёрнуто ли окно на весь экран, сейчас и после каждой перемены. */
export function watchMaximized(show: (isMaximized: boolean) => void): () => void {
  let active = true;
  const ask = async () => {
    const isMaximized = await getCurrentWindow().isMaximized();
    if (active) show(isMaximized);
  };
  const subscribe = async () => {
    await ask();
    return getCurrentWindow().onResized(() => void ask().catch(() => {}));
  };
  // Не вышло узнать: кнопка всё равно работает, неточным будет только её значок.
  const subscription = subscribe().catch(() => () => {});
  return () => {
    active = false;
    subscription.then((unsubscribe) => unsubscribe()).catch(() => {});
  };
}
