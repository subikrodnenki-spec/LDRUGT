import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

// Команды в src-tauri/src/updates.rs.

/** Новая версия LDRUGT. */
export interface Update {
  version: string;
  notes: string;
  sizeBytes: number;
}

/** `asked`: пользователь спросил сам, поэтому отложенное тоже показывается. */
export const getUpdate = (asked: boolean) => invoke<Update | null>("get_update", { asked });
export const postponeUpdate = (version: string) => invoke<void>("postpone_update", { version });
/** После удачной установки программа закроется и откроется снова. */
export const installUpdate = () => invoke<void>("install_update");
/** Доля скачанного от 0 до 1. */
export const onUpdateProgress = (show: (part: number) => void) =>
  listen<number>("update-progress", (event) => show(event.payload));
