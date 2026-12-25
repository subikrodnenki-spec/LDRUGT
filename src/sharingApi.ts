import { invoke } from "@tauri-apps/api/core";

import type { Engine, Game } from "./api";

// Типы повторяют структуры Rust: команды в src-tauri/src/sharing.rs, остальное
// в crates/ugt-sharing/src и crates/ugt-catalog/src.

/** Загруженный чужой перевод. */
export interface Shared {
  title: string;
  author: string | null;
  note: string | null;
  lines: number;
  reviewed: number;
  /** null, если строки игры станут известны только во время игры. */
  matched: number | null;
  total: number | null;
  sameVersion: boolean;
  catalogId: string | null;
  sha256: string;
  importedAt: string;
}

/** Свой перевод, выложенный в каталог. */
export interface Publication {
  catalogId: string;
  title: string;
  note: string | null;
  sha256: string;
  publishedAt: string;
}

export interface Sharing {
  /** В игре есть переведённые строки, ими можно поделиться. */
  canShare: boolean;
  shared: Shared | null;
  publication: Publication | null;
  /** Прежняя подпись пользователя. */
  author: string | null;
}

/** Что автор пишет о своём переводе сам. */
export interface Details {
  title: string;
  author: string | null;
  note: string | null;
}

export interface Received {
  title: string;
  author: string | null;
  lines: number;
  damaged: number;
  terms: number;
}

/** Чужой перевод принят. */
export interface Accepted extends Received {
  /** Уже ставится. false: в игру нужен мод, и на него должен согласиться пользователь. */
  installing: boolean;
}

/** Перевод в каталоге. */
export interface CatalogEntry {
  id: string;
  title: string;
  author: string | null;
  note: string | null;
  basedOn: string | null;
  engine: Engine;
  steamId: number | null;
  lines: number;
  reviewed: number;
  sizeBytes: number;
  sha256: string;
  downloads: number;
  updatedAt: string;
  mine: boolean;
  /** Сколько человек оценили перевод. */
  votes: number;
  /** Средняя оценка от 1 до 5; null, если оценок нет. */
  rating: number | null;
  myStars: number | null;
}

export interface CatalogRow extends CatalogEntry {
  /** Такая же игра, добавленная в LDRUGT. */
  game: {
    id: string;
    title: string;
    taken: "no" | "yes" | "outdated";
    /** Перевод уже стоит в игре: можно оценить. */
    installed: boolean;
  } | null;
  /** Где лежит эта игра, если в LDRUGT её ещё не добавляли. */
  place: { title: string; path: string } | null;
}

export interface CatalogPage {
  total: number;
  pageSize: number;
  rows: CatalogRow[];
  /** Сколько жалоб ждут ответа; null для всех, кроме хозяина каталога. */
  reports: number | null;
}

export interface Recommendations {
  /** Любимые теги пользователя. Пусто, если Steam о нём ничего не знает. */
  likes: string[];
  /** `tags`: чем игра похожа на любимые. */
  rows: (CatalogRow & { tags: string[] })[];
}

/** Число строк в файле; null, если пользователь передумал. */
export const exportTranslation = (id: string, details: Details) =>
  invoke<number | null>("export_translation", { id, details });
export const importTranslation = (id: string) =>
  invoke<Accepted | null>("import_translation", { id });
export const forgetTranslation = (id: string) => invoke<void>("forget_translation", { id });
export const publishTranslation = (id: string, details: Details) =>
  invoke<Publication>("publish_translation", { id, details });
export const unpublishTranslation = (entry: string) =>
  invoke<void>("unpublish_translation", { entry });
export const searchCatalog = (search: string, offset: number) =>
  invoke<CatalogPage>("search_catalog", { search, offset });
export const getRecommendations = () => invoke<Recommendations>("get_recommendations");
export const takeTranslation = (id: string, entry: string) =>
  invoke<Accepted>("take_translation", { id, entry });
export const findOrAddGame = (path: string) => invoke<Game>("find_or_add_game", { path });
