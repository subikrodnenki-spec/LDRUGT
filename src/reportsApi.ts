import { invoke } from "@tauri-apps/api/core";

import type { Engine } from "./api";
import type { CatalogEntry } from "./sharingApi";

// Типы повторяют структуры Rust: команды в src-tauri/src/reports.rs, остальное
// в crates/ugt-catalog/src/reports.rs.

/** На что жалуются: игра пользователя или перевод в каталоге. */
export type Subject = { game: string } | { entry: string };

/** Что уйдёт вместе с описанием. */
export interface Facts {
  title: string;
  engine: Engine;
  engineVersion: string | null;
  steamId: number | null;
  fingerprint: string | null;
  translation: string;
  catalogId: string | null;
  ugtVersion: string;
}

export interface Report extends Omit<Facts, "catalogId"> {
  id: string;
  message: string;
  createdAt: string;
  /** Номер перевода в каталоге. */
  entry: string | null;
  hidden: boolean;
  pictures: number;
  /** Старым жалобам ответить нельзя: сервер не знает, чьи они. */
  canAnswer: boolean;
  answer: string | null;
  /** Игрок прочитал ответ. */
  seen: boolean;
}

/** Ответ разработчика на жалобу этого пользователя. */
export interface Answer {
  id: string;
  title: string;
  message: string;
  answer: string;
  answeredAt: string;
}

export interface Inbox {
  total: number;
  rows: Report[];
}

export const MOST_PICTURES = 3;
export const SHORTEST_MESSAGE = 10;
export const LONGEST_MESSAGE = 2000;
export const LONGEST_ANSWER = 1000;
/** Столько жалоб сервер отдаёт за один раз. */
export const INBOX_PAGE = 20;

/** Картинки отдаёт src-tauri/src/covers.rs. */
export const draftPicture = (id: number) => `http://cover.localhost/draft/${id}/picture`;
export const reportPicture = (report: string, number: number) =>
  `http://cover.localhost/report/${report}/${number}`;

export const getReportFacts = (subject: Subject) => invoke<Facts>("get_report_facts", { subject });
/** Номер картинки; null, если пользователь передумал. */
export const pickReportPicture = () => invoke<number | null>("pick_report_picture");
export const pasteReportPicture = () => invoke<number>("paste_report_picture");
export const dropReportPictures = (ids: number[]) => invoke<void>("drop_report_pictures", { ids });
export const sendReport = (subject: Subject, message: string, pictures: number[]) =>
  invoke<void>("send_report", { subject, message, pictures });

export const getInbox = (offset: number) => invoke<Inbox>("get_inbox", { offset });
export const closeReport = (id: string) => invoke<void>("close_report", { id });
export const answerReport = (id: string, answer: string) =>
  invoke<void>("answer_report", { id, answer });

export const getAnswers = () => invoke<Answer[]>("get_answers");
export const markAnswerSeen = (answer: Answer) =>
  invoke<void>("mark_answer_seen", { id: answer.id, answeredAt: answer.answeredAt });

export const hideTranslation = (entry: string, hidden: boolean) =>
  invoke<void>("hide_translation", { entry, hidden });

export const getCatalogEntry = (entry: string) =>
  invoke<CatalogEntry>("get_catalog_entry", { entry });
export const rateTranslation = (entry: string, stars: number) =>
  invoke<CatalogEntry>("rate_translation", { entry, stars });
