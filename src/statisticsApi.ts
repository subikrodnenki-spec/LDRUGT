import { invoke } from "@tauri-apps/api/core";

import type { Engine } from "./api";

// Типы повторяют структуры Rust: команды в src-tauri/src/statistics.rs, остальное
// в crates/ugt-catalog/src/statistics.rs.

/** Время в ISO 8601. `from: null`: с самого начала. */
export interface Period {
  from: string | null;
  to: string;
}

/** Чему равен один столбик графика. */
export type Step = "hour" | "day" | "week" | "month";

export interface Bar {
  /** Местное время без часового пояса. */
  at: string;
  people: number;
  peak: number;
  games: number;
}

export interface Statistics {
  /** Когда программа впервые сообщила о себе. */
  since: string | null;
  online: number;
  peopleEver: number;
  people: number;
  newcomers: number;
  peak: { people: number; at: string } | null;
  translated: number;
  taken: number;
  bars: Bar[];
  versions: { version: string; people: number }[];
}

export type Happened = {
  at: string;
  kind: "translated" | "taken" | "updated" | "restored" | "joined" | "published" | "reported";
  engine: Engine | null;
  steamId: number | null;
  /** null, если игра не из Steam. */
  title: string | null;
  lines: number | null;
};

export interface Feed {
  total: number;
  rows: Happened[];
}

export type Group = "games" | "people" | "catalog";

/** Столько событий сервер отдаёт за один раз. */
export const FEED_PAGE = 30;

const zone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;

export const getStatistics = (period: Period, step: Step) =>
  invoke<Statistics>("get_statistics", { period, step, zone: zone() });
export const getFeed = (period: Period, group: Group | null, offset: number) =>
  invoke<Feed>("get_statistics_feed", { period, group, offset });
