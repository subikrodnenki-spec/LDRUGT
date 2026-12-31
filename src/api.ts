import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import type { Sharing } from "./sharingApi";

// Типы повторяют структуры Rust: AppStatus и GameDetails
// (src-tauri/src/commands.rs), ModelChoice (src-tauri/src/setup.rs), ModelDownload (src-tauri/src/models.rs), Job (src-tauri/src/jobs.rs), Game и ScanReport
// (crates/ugt-core/src), Progress и Summary (crates/ugt-localization-builder).
// Редактор и память переводов описаны в editorApi.ts, обмен переводами в
// sharingApi.ts.

export interface AppStatus {
  version: string;
  dataDir: string;
  /** null, если всё в порядке, иначе причина сбоя. */
  databaseError: string | null;
  loggingError: string | null;
  /** Почему не переводятся игры с модом. */
  liveError: string | null;
}

export type Engine =
  | "unity"
  | "rpg_maker_mv"
  | "rpg_maker_mz"
  | "rpg_maker_vx_ace"
  | "rpg_maker_vx"
  | "rpg_maker_xp"
  | "rpg_maker_2000"
  | "ren_py"
  | "game_maker"
  | "godot"
  | "unreal"
  | "unreal_3"
  | "other"
  | "unknown";

export interface Game {
  id: string;
  title: string;
  installPath: string;
  exePath: string;
  engine: Engine;
  createdAt: string;
  /** Когда установлен перевод; null, если в игре стоит оригинал. */
  translatedAt: string | null;
}

export type Support = { mode: "files" } | { mode: "plugin" } | { mode: "none"; reason: string };

export interface ScanReport {
  title: string;
  installPath: string;
  exePath: string;
  engine: Engine;
  /** Название движка, для которого у LDRUGT нет своей поддержки. */
  engineName: string | null;
  engineVersion: string | null;
  scriptingBackend: "mono" | "il2cpp" | null;
  architecture: "x86" | "x64" | null;
  anticheat: string[];
  /** Защита от взлома, встроенная в саму игру. */
  protection: string[] | null;
  /** О чём предупредить: перевод возможен, но может выйти неполным. */
  caution?: string | null;
  online: string[];
  languages: string[];
  hasRussian: boolean;
  textResources: { relativePath: string; format: string; sha256: string; sizeBytes: number }[];
  /** null, если число строк станет известно позже. */
  textLines: number | null;
  fingerprint: string;
  support: Support;
}

export type Gender = "woman" | "man";

export interface GameDetails {
  game: Game;
  report: ScanReport;
  /** Главный герой; null, если пользователь его не указал. */
  hero: Gender | null;
  sharing: Sharing;
  /** Обложку выбрал сам пользователь. */
  ownCover: boolean;
  /** Сколько строк игры осталось без перевода. */
  untranslated: number;
  /** Переводы игры стёрты из памяти, и заново её ещё не переводили. */
  cleared?: boolean;
}

export interface GameFont {
  name: string;
  /** null, если проверить шрифт не удалось. */
  hasRussian: boolean | null;
  /** Откуда берутся недостающие русские буквы. */
  replacement: string | null;
}

/** Fonts из crates/ugt-font-engine. */
export type Fonts =
  | { kind: "checked"; fonts: GameFont[] }
  | { kind: "on_install" }
  | { kind: "system" }
  | { kind: "after_launch" }
  | { kind: "unknown" };

export interface ModelStatus {
  /** null, если модель на месте, иначе что с ней не так. */
  error: string | null;
  name: string | null;
  license: string | null;
  sizeBytes: number | null;
  /** Перевод пойдёт на видеокарте, а не на процессоре. */
  onGpu: boolean;
}

/** Что можно скачать: одну из моделей или ускорение умной для NVIDIA. */
export type ModelItem = "smart" | "booster" | "fast";

export type ModelDownload =
  | { kind: "idle" }
  | { kind: "running"; item: ModelItem; done: number; total: number; next: ModelItem[] }
  | { kind: "failed"; item: ModelItem; reason: string; next: ModelItem[] };

export interface Offer {
  name: string;
  license: string;
  source: string;
  sizeBytes: number;
  files: { url: string; sha256: string }[];
}

/** Что программа узнала о компьютере. Память в байтах. */
export interface Computer {
  card: string | null;
  cardMemory: number;
  memory: number;
  suitsSmart: boolean;
  /** Видеокарта подходит для ускорения, но драйвер NVIDIA старый. */
  driverIsOld: boolean;
}

export interface ModelChoice {
  fast: ModelStatus;
  fastOffer: Offer;
  /** Умная модель скачана. */
  smartReady: boolean;
  usesSmart: boolean;
  offer: Offer;
  /** Ускорение умной модели. */
  booster: {
    /** Заработает на этой видеокарте. */
    suits: boolean;
    ready: boolean;
    offer: Offer;
  };
  download: ModelDownload;
  computer: Computer;
  /** Моделей ещё нет, переводить нечем. */
  isNew: boolean;
  /** Чего не хватает для лучшего перевода на этом компьютере. */
  advised: ModelItem[];
}

/** Мод, который LDRUGT скачает и поставит в игру. */
export interface Package {
  name: string;
  version: string;
  purpose: string;
  license: string;
  url: string;
  /** Точная копия на GitHub LDRUGT. Если она есть, скачивается первой. */
  mirror: string | null;
  sha256: string;
  sizeBytes: number;
}

export interface PluginPlan {
  packages: Package[];
  /** Нужны ли ещё файлы для версии Unity, на которой сделана игра. */
  unityLibraries: boolean;
  /** Что умеет дополнение LDRUGT в этой игре. */
  textAddon: "fit" | "fit_and_fonts" | null;
}

/** Что обновление игры изменило в её тексте. */
export interface Changes {
  same: number;
  added: number;
  changed: number;
  removed: number;
  /** Изменённые строки, которые раньше перевёл или проверил человек. */
  edited: number;
}

/** Обновилась ли игра после установки перевода. */
export interface GameUpdate {
  updated: boolean;
  /** Почему новую версию переводить нельзя. */
  blocked: string | null;
  /** Чего больше нет в папке: всей игры или только перевода. */
  lost: "game" | "translation" | null;
}

export interface Restored {
  /** Файлы, которые изменил кто-то другой: они остались как есть. */
  leftAlone: string[];
  /** Загрузчик модов оставлен: им пользуются другие моды. */
  keptLoader: boolean;
}

export type JobState =
  | "idle"
  | "scanning"
  | "analyzing"
  | "extracting"
  | "translating"
  | "analyzing_fonts"
  | "building"
  | "validating"
  | "backing_up"
  | "installing"
  | "completed"
  | "failed"
  | "cancelled";

export interface Progress {
  state: JobState;
  done: number;
  total: number;
  secondsLeft: number | null;
}

export interface Summary {
  total: number;
  fromMemory: number;
  /** Сколько из них перевёл другой игрок. */
  fromShared: number;
  withIssues: number;
  /** Строки, которые мод переведёт уже во время игры. */
  left: number;
  files: number;
  /** null, если перевод ставился на ту же версию игры. */
  changes: Changes | null;
}

/** Что вышло из повторного перевода выбранных строк. */
export interface Retranslated {
  total: number;
  changed: number;
  /** Проверенные строки: они не переводились. */
  reviewed: number;
}

export type JobStatus =
  | { kind: "running"; progress: Progress | null }
  | { kind: "completed"; summary: Summary }
  | { kind: "retranslated"; result: Retranslated }
  | { kind: "cancelled" }
  | { kind: "failed"; reason: string };

/** Русификация и установка правок или повторный перевод выбранных строк. */
export type Task = "install" | "retranslate";

export interface Job {
  gameId: string;
  task: Task;
  status: JobStatus;
}

/** Ответ приходит, когда программа готова к работе. */
export const waitForStart = () => invoke<void>("wait_for_start");
export const getAppStatus = () => invoke<AppStatus>("get_app_status");
/** Что повреждено в базе, null, если ничего. Проверка идёт в фоне, ответ приходит не сразу. */
export const getDatabaseDamage = () => invoke<string | null>("get_database_damage");
export const getGames = () => invoke<Game[]>("get_games");
export const getGameDetails = (id: string) => invoke<GameDetails>("get_game_details", { id });
export const pickGameFolder = () => invoke<string | null>("pick_game_folder");
export const pickGameExe = () => invoke<string | null>("pick_game_exe");
export const getModelStatus = () => invoke<ModelStatus>("get_model_status");
export const getGameFonts = (id: string) => invoke<Fonts>("get_game_fonts", { id });
export const getGameUpdate = (id: string) => invoke<GameUpdate>("get_game_update", { id });
/** Номера переведённых игр, которые с тех пор обновились. */
export const getUpdatedGames = () => invoke<string[]>("get_updated_games");
export const getModels = () => invoke<ModelChoice>("get_models");
export const downloadModels = (items: ModelItem[]) => invoke<void>("download_models", { items });
export const openDriverPage = () => invoke<void>("open_driver_page");
export const cancelModelDownload = () => invoke<void>("cancel_model_download");
export const chooseModel = (smart: boolean) => invoke<void>("choose_model", { smart });
export const removeModel = (item: ModelItem) => invoke<void>("remove_model", { item });
export const onModelDownload = (handle: (download: ModelDownload) => void) =>
  listen<ModelDownload>("model-download", (event) => handle(event.payload));
export const getPluginPlan = (id: string) => invoke<PluginPlan>("get_plugin_plan", { id });
export const chooseHero = (id: string, hero: Gender | null) =>
  invoke<void>("choose_hero", { id, hero });
/**
 * `modAccepted`: пользователь согласился добавить в игру мод.
 * `knownOnly`: поставить готовые переводы, ничего не переводя.
 */
export const startLocalization = (id: string, modAccepted: boolean, knownOnly = false) =>
  invoke<void>("start_localization", { id, modAccepted, knownOnly });
export const cancelLocalization = () => invoke<void>("cancel_localization");
/** Поставить то, что уже переведено, не дожидаясь остальных строк. */
export const finishEarly = () => invoke<void>("finish_early");
export const getJobProgress = () => invoke<Job | null>("get_job_progress");
export const uninstallTranslation = (id: string) =>
  invoke<Restored>("uninstall_translation", { id });
export const launchGame = (id: string) => invoke<void>("launch_game", { id });
export const onJobChange = (handle: (job: Job) => void) =>
  listen<Job>("localization", (event) => handle(event.payload));
export const openLogsFolder = () => invoke<void>("open_logs_folder");
