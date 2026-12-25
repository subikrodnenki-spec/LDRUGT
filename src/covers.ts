import { invoke } from "@tauri-apps/api/core";

// Картинки отдаёт src-tauri/src/covers.rs.

export type CoverKind = "portrait" | "wide" | "hero" | "logo";

/** Игра из Steam, установленная на этом компьютере. */
export interface SteamGame {
  appId: number;
  title: string;
  path: string;
  /** Номер игры в LDRUGT, если перевод уже стоит. */
  translated: string | null;
}

const address = (path: string) => `http://cover.localhost/${path}`;

/** Сколько раз обложки меняли: иначе окно показало бы старую картинку. */
let version = 0;

export const gameCover = (id: string, kind: CoverKind) =>
  address(`game/${id}/${kind}?v=${version}`);
export const steamCover = (appId: number, kind: CoverKind) => address(`steam/${appId}/${kind}`);
/** Обложка игры, которой на компьютере может не быть. */
export const catalogCover = (appId: number, kind: CoverKind) =>
  address(`catalog/${appId}/${kind}`);

export const getSteamGames = () => invoke<SteamGame[]>("get_steam_games");
/** false, если пользователь передумал. */
export const chooseCover = (id: string) =>
  invoke<boolean>("choose_cover", { id }).then((changed) => {
    version += 1;
    return changed;
  });
export const resetCover = (id: string) =>
  invoke<void>("reset_cover", { id }).then(() => {
    version += 1;
  });
