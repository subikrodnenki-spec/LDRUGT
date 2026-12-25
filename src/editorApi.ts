import { invoke } from "@tauri-apps/api/core";

import type { Gender } from "./api";

// Типы повторяют структуры Rust: команды в src-tauri/src/editor.rs, остальное
// в crates/ugt-database/src и crates/ugt-editor/src.

export type Show = "all" | "issues" | "missing" | "draft" | "reviewed" | "mine";

export interface Filter {
  show: Show;
  search: string;
}

export type Origin = "model" | "user" | "import";
export type ReviewStatus = "draft" | "reviewed" | "rejected";

export interface StringRow {
  id: string;
  source: string;
  resource: string;
  key: string;
  context: string | null;
  translation: string | null;
  origin: Origin | null;
  status: ReviewStatus | null;
  issue: string | null;
}

export interface Page<T> {
  total: number;
  rows: T[];
}

/** Действие, которое можно отменить. */
export interface Step {
  label: string;
  strings: number;
}

export interface StringsPage {
  page: Page<StringRow>;
  pageSize: number;
  counts: Record<"total" | "issues" | "missing" | "draft" | "reviewed" | "mine", number>;
  lastStep: Step | null;
}

export interface Similar {
  source: string;
  translation: string;
  game: string | null;
  reviewed: boolean;
  /** Насколько похож оригинал, в процентах. */
  likeness: number;
}

export interface Term {
  /** Пустой у нового слова. */
  id: string;
  source: string;
  /** null: слово остаётся английским. */
  translation: string | null;
  note: string | null;
  /** Для всех игр, а не только для этой. */
  common: boolean;
  /** Перевод выбрала программа. После правки слово становится словом пользователя. */
  found?: boolean;
}

export interface Character {
  name: string;
  /** null: имя остаётся английским. */
  translation: string | null;
  gender: Gender | null;
  byUser: boolean;
}

/** Строки, которые теперь переведены не по словарю. */
export interface Affected {
  drafts: string[];
  /** Проверенные человеком: сами они не изменятся. */
  reviewed: number;
}

export interface LengthLimits {
  shortUpTo: number;
  shortPercent: number;
  longPercent: number;
}

export interface MemoryRow {
  id: string;
  source: string;
  translation: string;
  context: string | null;
  game: string | null;
  origin: Origin | null;
  status: ReviewStatus | null;
}

export interface Imported {
  total: number;
  added: number;
  damaged: number;
}

export const getStrings = (id: string, filter: Filter, offset: number) =>
  invoke<StringsPage>("get_strings", { id, filter, offset });
export const checkStrings = (id: string) => invoke<void>("check_strings", { id });
/** `withSame`: поправить и остальные такие же строки. */
export const saveString = (id: string, string: string, text: string, withSame: boolean) =>
  invoke<number>("save_string", { id, string, text, withSame });
export const reviewStrings = (id: string, strings: string[], reviewed: boolean) =>
  invoke<number>("review_strings", { id, strings, reviewed });
export const retranslateStrings = (id: string, strings: string[]) =>
  invoke<void>("retranslate_strings", { id, strings });
export const undoEdit = (id: string) => invoke<Step | null>("undo_edit", { id });
export const getSimilar = (source: string, current: string | null) =>
  invoke<Similar[]>("get_similar", { source, current });

export const getGlossary = (id: string) =>
  invoke<{ terms: Term[]; characters: Character[] }>("get_glossary", { id });
export const saveTerm = (id: string, term: Term) => invoke<Affected>("save_term", { id, term });
export const deleteTerm = (id: string, term: string) => invoke<void>("delete_term", { id, term });
/** `before`: прежнее имя, если персонаж уже был в списке. */
export const saveCharacter = (id: string, before: string | null, character: Character) =>
  invoke<Affected>("save_character", { id, before, character });
export const deleteCharacter = (id: string, name: string) =>
  invoke<void>("delete_character", { id, name });

export const getLengthLimits = () => invoke<LengthLimits>("get_length_limits");
export const saveLengthLimits = (id: string, limits: LengthLimits) =>
  invoke<void>("save_length_limits", { id, limits });

export const searchMemory = (search: string, reviewedOnly: boolean, offset: number) =>
  invoke<Page<MemoryRow>>("search_memory", { search, reviewedOnly, offset });
export const editMemory = (entry: string, text: string) =>
  invoke<void>("edit_memory", { entry, text });
export const deleteMemory = (entry: string) => invoke<void>("delete_memory", { entry });
/** Число записей в файле; null, если пользователь передумал. */
export const exportMemory = (reviewedOnly: boolean) =>
  invoke<number | null>("export_memory", { reviewedOnly });
export const importMemory = () => invoke<Imported | null>("import_memory");
