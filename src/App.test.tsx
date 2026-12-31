import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

import type {
  AppStatus,
  Fonts,
  Game,
  Job,
  JobStatus,
  ModelChoice,
  ModelDownload,
  ModelStatus,
  PluginPlan,
  ScanReport,
} from "./api";
import { App } from "./App";
import type { SteamGame } from "./covers";
import type { Sharing } from "./sharingApi";

const healthy: AppStatus = {
  version: "0.1.0",
  dataDir: "C:\\Данные",
  databaseError: null,
  loggingError: null,
  liveError: null,
};

const game: Game = {
  id: "1",
  title: "Подземелье",
  installPath: "D:\\Игры\\Подземелье",
  exePath: "D:\\Игры\\Подземелье\\game.exe",
  engine: "rpg_maker_mv",
  createdAt: "2026-12-22T00:00:00.000Z",
  translatedAt: null,
};

const report: ScanReport = {
  title: "Подземелье",
  installPath: game.installPath,
  exePath: game.exePath,
  engine: "rpg_maker_mv",
  engineName: null,
  engineVersion: "1.6.1",
  scriptingBackend: null,
  architecture: "x64",
  anticheat: [],
  online: [],
  protection: [],
  languages: ["English", "JP"],
  hasRussian: false,
  textResources: [],
  textLines: 4766,
  fingerprint: "0",
  support: { mode: "files" },
};

const model: ModelStatus = {
  error: null,
  name: "opus-mt-en-ru",
  license: "Apache-2.0",
  sizeBytes: 82_000_000,
  onGpu: true,
};

const sharing: Sharing = { canShare: false, shared: null, publication: null, author: null };

/** Игра на главной: через неё открываются экраны игр. */
const steamGame: SteamGame = {
  appId: 10,
  title: "Подземелье",
  path: game.installPath,
  translated: null,
};

/** Подменяет Rust: ответ команды или функция, которая бросает ошибку. */
function mockCommands(own: Record<string, (args?: unknown) => unknown>) {
  const commands: typeof own = {
    get_steam_games: () => [steamGame],
    find_or_add_game: () => game,
    get_models: () => ({ ...models, smartReady: true, usesSmart: true }),
    ...own,
  };
  mockIPC(
    (command, args) => {
      const reply = commands[command];
      if (!reply) throw `неизвестная команда ${command}`;
      return reply(args);
    },
    { shouldMockEvents: true },
  );
}

/** Команды, которые нужны экрану игры. */
const gamePage = (translatedAt: () => string | null) => ({
  get_app_status: () => healthy,
  get_games: () => [{ ...game, translatedAt: translatedAt() }],
  get_game_details: () => ({ game: { ...game, translatedAt: translatedAt() }, report, hero: null, sharing, ownCover: false }),
  get_model_status: () => model,
  get_game_fonts: () => ({ kind: "after_launch" }),
  get_job_progress: () => null,
  get_game_update: () => ({ updated: false, blocked: null, lost: null }),
  get_updated_games: () => [],
});

const sendJob = (status: JobStatus, gameId = game.id) =>
  act(() => emit("localization", { gameId, task: "install", status } satisfies Job));

const scroller = () => document.getElementById("screen") as HTMLElement;

const fail = (message: string) => () => {
  throw message;
};

// В тестовом окне нет размеров, а следить за ними программа должна уметь.
vi.stubGlobal("ResizeObserver", class {
  observe() {}
  disconnect() {}
});

afterEach(() => {
  cleanup();
  clearMocks();
});

test("показывает рабочее состояние, а без Steam просто просит выбрать папку", async () => {
  mockCommands({ get_app_status: () => healthy, get_steam_games: () => [] });
  render(<App />);

  expect(await screen.findByText("Работает")).toBeTruthy();
  expect(screen.getByText("Записывается")).toBeTruthy();
  expect(screen.getByText("Состояние приложения").closest("details")?.open).toBe(false);
  expect(screen.queryByText("Ваши игры из Steam")).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
});

test("игра из Steam открывается с главной, переведённая сразу, без проверки", async () => {
  const check = vi.fn(() => game);
  mockCommands({
    ...gamePage(() => "2026-12-22T10:00:00.000Z"),
    get_steam_games: () => [steamGame, { ...steamGame, appId: 20, title: "Лес", translated: "1" }],
    find_or_add_game: check,
  });
  const { container } = render(<App />);

  expect(await screen.findByText("Переведена")).toBeTruthy();
  const cover = container.querySelector("img.cover");
  expect(cover?.getAttribute("src")).toBe("http://cover.localhost/steam/10/portrait");
  // Картинки нет: вместо неё рисуется своя обложка с названием.
  if (cover) fireEvent.error(cover);
  expect(container.querySelector(".cover-drawn")?.textContent).toBe("Подземелье");

  fireEvent.click(screen.getByText("Лес"));
  expect(await screen.findByText(/На русском с/)).toBeTruthy();
  expect(check).not.toHaveBeenCalled();
});

test("показывает причину, если база не открылась", async () => {
  mockCommands({
    get_app_status: () => ({ ...healthy, databaseError: "файл повреждён" }),
    get_steam_games: fail("база данных недоступна"),
  });
  render(<App />);

  const reason = await screen.findByText("Не работает: файл повреждён");
  expect(reason.closest("details")?.open).toBe(true);
  expect(await screen.findByText(/Игры из Steam не нашлись: база данных недоступна/)).toBeTruthy();
  expect(screen.queryByText("Работает")).toBeNull();
});

test("показывает повреждение базы, найденное после запуска", async () => {
  mockCommands({
    get_app_status: () => healthy,
    get_database_damage: () => "файл ugt.db повреждён",
  });
  render(<App />);

  const reason = await screen.findByText("Не работает: файл ugt.db повреждён");
  expect(reason.closest("details")?.open).toBe(true);
});

test("сообщает, если папка журнала не открылась", async () => {
  mockCommands({
    get_app_status: () => healthy,
    get_games: () => [],
    open_logs_folder: fail("не удалось открыть папку"),
  });
  render(<App />);

  fireEvent.click(await screen.findByRole("button", { name: "Открыть папку журнала" }));
  expect(await screen.findByText("не удалось открыть папку")).toBeTruthy();
});

test("проверяет выбранную игру и сразу открывает её", async () => {
  const check = vi.fn(() => game);
  mockCommands({
    ...gamePage(() => null),
    pick_game_folder: () => game.installPath,
    find_or_add_game: check,
  });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Папка" }));
  expect(await screen.findByText(/Игра подходит/)).toBeTruthy();
  expect(screen.getByRole("heading", { name: "Подземелье" })).toBeTruthy();
  expect(screen.getByText("RPG Maker MV 1.6.1")).toBeTruthy();
  expect(screen.getByText(/4\s766/)).toBeTruthy();
  expect(check).toHaveBeenCalledOnce();
  expect(check).toHaveBeenCalledWith({ path: game.installPath });
});

test("обложку можно сменить на свою и вернуть", async () => {
  let ownCover = false;
  const page = gamePage(() => null);
  mockCommands({
    ...page,
    get_game_details: () => ({ ...page.get_game_details(), ownCover }),
    choose_cover: () => (ownCover = true),
    reset_cover: () => {
      ownCover = false;
      return null;
    },
  });
  const { container } = render(<App />);
  const source = () => container.querySelector(".game-side img")?.getAttribute("src");

  fireEvent.click(await screen.findByText("Подземелье"));
  const change = await screen.findByRole("button", { name: "Сменить обложку" });
  const before = source();
  fireEvent.click(change);
  const reset = await screen.findByRole("button", { name: "Вернуть обычную" });
  expect(source(), "окно не должно взять старую картинку").not.toBe(before);
  fireEvent.click(reset);
  await waitFor(() => expect(screen.queryByRole("button", { name: "Вернуть обычную" })).toBeNull());
});

test("после очистки памяти игру можно перевести заново", async () => {
  const start = vi.fn();
  const page = gamePage(() => "2026-12-22T10:00:00.000Z");
  mockCommands({
    ...page,
    get_game_details: () => ({ ...page.get_game_details(), cleared: true }),
    get_game_update: () => ({ updated: false, blocked: null, lost: null }),
    start_localization: start,
  });
  render(<App />);
  fireEvent.click(await screen.findByText("Подземелье"));
  await screen.findByText(/Вы очистили перевод этой игры/);
  expect(screen.queryByRole("button", { name: "Играть" })).toBeNull();
  const again = screen.getByRole<HTMLButtonElement>("button", { name: "Русифицировать" });
  await waitFor(() => expect(again.disabled).toBe(false));
  fireEvent.click(again);
  await waitFor(() =>
    expect(start).toHaveBeenCalledWith({ id: game.id, modAccepted: true, knownOnly: false }),
  );
});

test("отказ от выбора папки оставляет на главной", async () => {
  mockCommands({
    get_app_status: () => healthy,
    get_games: () => [],
    pick_game_folder: () => null,
  });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Папка" }));
  await screen.findByText("Работает");
  expect(screen.getByRole("heading", { name: "Игры из Steam" })).toBeTruthy();
});

test("показывает причину, если игру перевести нельзя или проверить не вышло", async () => {
  let check: () => unknown = fail("в этой папке нет игры");
  mockCommands({
    ...gamePage(() => null),
    pick_game_exe: () => game.exePath,
    find_or_add_game: () => check(),
    get_game_details: () => ({
      game,
      report: {
        ...report,
        anticheat: ["BattlEye"],
        support: { mode: "none", reason: "в игре есть античит" },
      },
      hero: null,
      sharing,
      ownCover: false,
    }),
  });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Файл .exe" }));
  expect(await screen.findByText("в этой папке нет игры")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Вернуться" }));

  check = () => game;
  fireEvent.click(screen.getByRole("button", { name: "Файл .exe" }));
  expect(await screen.findByText("Перевести нельзя: в игре есть античит.")).toBeTruthy();
  expect(screen.queryByText(/Игра подходит/)).toBeNull();
  expect(screen.queryByRole("button", { name: "Русифицировать" })).toBeNull();
});

test("русифицирует игру, показывает ход и возвращает оригинал", async () => {
  let translatedAt: string | null = null;
  const start = vi.fn();
  mockCommands({
    ...gamePage(() => translatedAt),
    start_localization: start,
    uninstall_translation: () => {
      translatedAt = null;
      return { leftAlone: [], keptLoader: false };
    },
  });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByText("Перевод пойдёт на видеокарте.")).toBeTruthy();
  fireEvent.click(await screen.findByRole("button", { name: "Русифицировать" }));
  await waitFor(() => expect(start).toHaveBeenCalledOnce());

  await sendJob({
    kind: "running",
    progress: { state: "translating", done: 1000, total: 4766, secondsLeft: 130 },
  });
  expect(screen.getByText("Перевожу…")).toBeTruthy();
  expect(screen.getByText(/1\s000 из 4\s766 строк, осталось около 3 мин/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Русифицировать" })).toBeNull();

  // Событие о другой игре ничего не меняет.
  await sendJob({ kind: "cancelled" }, "2");
  expect(screen.getByText("Перевожу…")).toBeTruthy();

  translatedAt = "2026-12-22T10:00:00.000Z";
  await sendJob({
    kind: "completed",
    summary: { total: 4766, fromMemory: 0, fromShared: 0, withIssues: 12, left: 0, files: 3, changes: null },
  });
  expect(await screen.findByText(/На русском с/)).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Вернуть оригинал" }));
  expect(await screen.findByRole("button", { name: "Русифицировать" })).toBeTruthy();
});

test("после обновления игры предлагает перевести только новое", async () => {
  let updated = true;
  let job: Job | null = null;
  const start = vi.fn();
  mockCommands({
    ...gamePage(() => "2026-12-22T10:00:00.000Z"),
    get_game_update: () => ({ updated, blocked: null, lost: null }),
    get_updated_games: () => [game.id],
    start_localization: start,
    get_job_progress: () => job,
  });
  render(<App />);

  fireEvent.click(await screen.findByRole("button", { name: "Библиотека" }));
  expect(await screen.findByText("Вышло обновление игры")).toBeTruthy();
  fireEvent.click(screen.getByText("Подземелье"));
  expect(await screen.findByText(/ваши правки останутся/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Перевести новое" }));
  expect(start).toHaveBeenCalledWith({ id: game.id, modAccepted: true, knownOnly: false });

  updated = false;
  const changes = { same: 4000, added: 12, changed: 3, removed: 1, edited: 2 };
  const status: JobStatus = {
    kind: "completed",
    summary: { total: 4015, fromMemory: 4000, fromShared: 0, withIssues: 2, left: 0, files: 3, changes },
  };
  job = { gameId: game.id, task: "install", status };
  await sendJob(status);
  expect(await screen.findByText(/новых строк: 12, изменённых: 3, удалённых: 1/)).toBeTruthy();
  expect(screen.getByText(/изменился английский текст: 2\./)).toBeTruthy();
  await waitFor(() => expect(screen.queryByText(/ваши правки останутся/)).toBeNull());
  expect(screen.queryByRole("button", { name: "Перевести новое" })).toBeNull();
});

test("не предлагает переводить обновлённую игру с античитом", async () => {
  mockCommands({
    ...gamePage(() => "2026-12-22T10:00:00.000Z"),
    get_game_update: () => ({ updated: true, blocked: "в игре есть античит (BattlEye)", lost: null }),
  });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByText(/больше нельзя: в игре есть античит/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Перевести новое" })).toBeNull();
  expect(screen.getByRole("button", { name: "Вернуть оригинал" })).toBeTruthy();
});

test("удалённую игру не называет обновившейся", async () => {
  let lost: "game" | "translation" = "game";
  const start = vi.fn();
  mockCommands({
    ...gamePage(() => "2026-12-22T10:00:00.000Z"),
    get_game_update: () => ({ updated: false, blocked: null, lost }),
    start_localization: start,
  });
  const page = render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByText(/Файлов игры на диске больше нет/)).toBeTruthy();
  expect(screen.queryByText(/вышло её обновление/)).toBeNull();
  expect(screen.getByRole("button", { name: "Играть" })).toHaveProperty("disabled", true);
  page.unmount();

  lost = "translation";
  render(<App />);
  fireEvent.click(await screen.findByText("Подземелье"));
  fireEvent.click(await screen.findByRole("button", { name: "Поставить перевод снова" }));
  expect(start).toHaveBeenCalledOnce();
});

test("отменяет перевод, начатый до открытия экрана", async () => {
  const cancel = vi.fn();
  mockCommands({
    ...gamePage(() => null),
    get_job_progress: (): Job => ({ gameId: game.id, task: "install", status: { kind: "running", progress: null } }),
    cancel_localization: cancel,
  });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  fireEvent.click(await screen.findByRole("button", { name: "Отменить перевод" }));
  expect(cancel).toHaveBeenCalledOnce();
  await sendJob({ kind: "cancelled" });
  expect(await screen.findByText(/в игре стоит оригинал/)).toBeTruthy();
});

test("не показывает ложный успех при ошибке и без модели", async () => {
  mockCommands({
    ...gamePage(() => null),
    get_model_status: () => ({ ...model, error: "модель перевода не найдена" }),
    get_job_progress: (): Job => ({
      gameId: game.id,
      task: "install",
      status: { kind: "failed", reason: "игра сейчас запущена" },
    }),
  });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByText(/не получилось: игра сейчас запущена/)).toBeTruthy();
  expect(await screen.findByText("модель перевода не найдена")).toBeTruthy();
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "Русифицировать" }).disabled).toBe(
    true,
  );
  expect(screen.queryByText(/На русском с/)).toBeNull();
});

test("перечисляет файлы, которые нельзя было вернуть", async () => {
  mockCommands({
    ...gamePage(() => "2026-12-22T10:00:00.000Z"),
    uninstall_translation: () => ({ leftAlone: ["www/data/text.csv"], keptLoader: false }),
  });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  fireEvent.click(await screen.findByRole("button", { name: "Вернуть оригинал" }));
  expect(await screen.findByText(/не тронул: www\/data\/text\.csv/)).toBeTruthy();
});

test("в библиотеке только переведённые игры, и их можно запустить", async () => {
  const launch = vi.fn(fail("игра не запустилась"));
  mockCommands({
    get_app_status: () => healthy,
    get_games: () => [
      game,
      { ...game, id: "2", title: "Лес", translatedAt: "2026-12-22T10:00:00.000Z" },
    ],
    launch_game: launch,
  });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Библиотека" }));
  expect(await screen.findByRole("heading", { name: "Лес" })).toBeTruthy();
  expect(screen.getByText(/Переведена 22 декабря/)).toBeTruthy();
  expect(screen.queryByText("Подземелье")).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Играть в Лес" }));
  expect(await screen.findByText("игра не запустилась")).toBeTruthy();
  expect(launch).toHaveBeenCalledOnce();
});

const plan: PluginPlan = {
  packages: [
    {
      name: "BepInEx",
      version: "6.0.0",
      purpose: "запускает моды",
      license: "LGPL-2.1",
      url: "https://example.org/a.zip",
      mirror: null,
      sha256: "ab12",
      sizeBytes: 40_460_870,
    },
  ],
  unityLibraries: true,
  textAddon: "fit_and_fonts",
};

/** Экран игры на Unity, которой нужен мод. */
const modPage = (translatedAt: () => string | null, textLines: number | null = null) => ({
  ...gamePage(translatedAt),
  get_game_details: () => ({
    game: { ...game, engine: "unity", translatedAt: translatedAt() },
    report: { ...report, engine: "unity", scriptingBackend: "il2cpp", languages: ["english", "日本語"], textLines, support: { mode: "plugin" } },
    hero: null,
    sharing,
    ownCover: false,
  }),
  get_plugin_plan: () => plan,
});

test("мод ставится только после согласия, и видно, что будет скачано", async () => {
  const start = vi.fn();
  mockCommands({ ...modPage(() => null), start_localization: start });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByText(/40,5 МБ: запускает моды/)).toBeTruthy();
  expect(screen.getByText("https://example.org/a.zip")).toBeTruthy();
  expect(screen.getByText(/мод обойдётся без них/)).toBeTruthy();
  expect(screen.getByText(/помещался в кнопки и облачка/)).toBeTruthy();
  const button = screen.getByRole<HTMLButtonElement>("button", { name: "Русифицировать" });
  expect(button.disabled).toBe(true);

  fireEvent.click(screen.getByRole("checkbox", { name: /Это одиночная игра/ }));
  expect(button.disabled).toBe(false);
  fireEvent.click(button);
  await waitFor(() => expect(start).toHaveBeenCalledOnce());

  await sendJob({
    kind: "running",
    progress: { state: "extracting", done: 20_000_000, total: 40_460_870, secondsLeft: null },
  });
  expect(screen.getByText("Скачиваю мод…")).toBeTruthy();
  expect(screen.getByText("20 из 40,5 МБ")).toBeTruthy();
});

test("текст из файлов переводится до установки мода, и ждать конца не обязательно", async () => {
  const enough = vi.fn();
  const done: JobStatus = {
    kind: "completed",
    summary: { total: 7202, fromMemory: 0, fromShared: 0, withIssues: 5, left: 5202, files: 40, changes: null },
  };
  let job: Job | null = null;
  let translatedAt: string | null = null;
  mockCommands({
    ...modPage(() => translatedAt, 7202),
    start_localization: () => null,
    finish_early: enough,
    get_job_progress: () => job,
  });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByText(/LDRUGT переведёт заранее/)).toBeTruthy();
  fireEvent.click(screen.getByRole("checkbox", { name: /Это одиночная игра/ }));
  fireEvent.click(screen.getByRole("button", { name: "Русифицировать" }));
  const translating = (done: number): JobStatus => ({
    kind: "running",
    progress: { state: "translating", done, total: 7202, secondsLeft: 600 },
  });
  await sendJob(translating(0));
  expect(screen.queryByRole("button", { name: "Установить сейчас" })).toBeNull();
  await sendJob(translating(2000));
  expect(screen.getByText(/2\s000 из 7\s202 строк/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Установить сейчас" }));
  expect(enough).toHaveBeenCalledOnce();

  translatedAt = "2026-12-22T10:00:00.000Z";
  job = { gameId: game.id, task: "install", status: done };
  await sendJob(done);
  expect(await screen.findByText(/На русском с/)).toBeTruthy();
  expect(screen.getByText(/Ещё 5\s202 переведутся во время игры/)).toBeTruthy();
});

test("если в игре чужой мод, поставить перевод нельзя", async () => {
  mockCommands({
    ...modPage(() => null),
    get_plugin_plan: fail("в игре уже стоит загрузчик модов MelonLoader"),
  });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByText(/уже стоит загрузчик модов MelonLoader/)).toBeTruthy();
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Русифицировать" }).disabled,
  ).toBe(true);
});

test("с установленным модом видно, как играть и почему нет перевода", async () => {
  mockCommands({
    ...modPage(() => "2026-12-22T10:00:00.000Z"),
    get_app_status: () => ({ ...healthy, liveError: "порт занят" }),
    uninstall_translation: () => ({ leftAlone: [], keptLoader: true }),
  });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByText(/поэтому не закрывайте его/)).toBeTruthy();
  expect(screen.getByText(/выберите английский язык/)).toBeTruthy();
  expect(await screen.findByText(/сейчас не переводятся: порт занят/)).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Вернуть оригинал" }));
  expect(await screen.findByText(/Загрузчик модов BepInEx остался/)).toBeTruthy();
});

const models: ModelChoice = {
  fast: model,
  fastOffer: {
    name: "opus",
    license: "Apache-2.0",
    source: "https://example.com/opus",
    sizeBytes: 82_460_000,
    files: [{ url: "https://example.com/opus.bin", sha256: "012" }],
  },
  smartReady: false,
  usesSmart: false,
  offer: {
    name: "gemma",
    license: "Apache-2.0",
    source: "https://example.com/gemma",
    sizeBytes: 4_600_000_000,
    files: [{ url: "https://example.com/gemma.gguf", sha256: "abc" }],
  },
  booster: {
    suits: true,
    ready: false,
    offer: {
      name: "llama-cuda",
      license: "MIT",
      source: "https://example.com/llama",
      sizeBytes: 700_000_000,
      files: [{ url: "https://example.com/cuda.zip", sha256: "def" }],
    },
  },
  download: { kind: "idle" },
  computer: {
    card: "NVIDIA GeForce RTX 3060 Ti",
    cardMemory: 8_589_934_592,
    memory: 17_110_000_000,
    suitsSmart: true,
    driverIsOld: false,
  },
  isNew: false,
  advised: ["smart", "booster"],
};

const noModel: ModelStatus = { error: "нет", name: null, license: null, sizeBytes: null, onGpu: false };

test("страница не застывает, если установка закончилась, пока она открывалась", async () => {
  let translatedAt: string | null = null;
  let status: JobStatus = { kind: "running", progress: null };
  const page = gamePage(() => translatedAt);
  mockCommands({
    ...page,
    get_job_progress: (): Job => ({ gameId: game.id, task: "install", status }),
    get_game_details: () => {
      const details = page.get_game_details();
      // Сведения уже прочитаны, а установка заканчивается только теперь.
      translatedAt = "2026-12-24T10:00:00.000Z";
      status = {
        kind: "completed",
        summary: { total: 1, fromMemory: 0, fromShared: 0, withIssues: 0, left: 0, files: 1, changes: null },
      };
      return details;
    },
  });
  render(<App />);
  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByRole("button", { name: "Вернуть оригинал" })).toBeTruthy();
});

test("новичку сразу предлагают подходящие модели одной кнопкой", async () => {
  const asked = vi.fn();
  let state: ModelChoice = { ...models, fast: noModel, isNew: true };
  mockCommands({
    get_app_status: () => healthy,
    get_games: () => [],
    get_models: () => state,
    download_models: asked,
  });
  const send = (download: ModelDownload) => act(() => emit("model-download", download));
  render(<App />);

  expect(await screen.findByText(/RTX 3060 Ti, 8 ГБ видеопамяти, 16 ГБ оперативной/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Скачать 5,3 ГБ" }));
  await waitFor(() => expect(asked).toHaveBeenCalledWith({ items: ["smart", "booster"] }));

  await send({ kind: "running", item: "smart", done: 2_300_000_000, total: 4_600_000_000, next: ["booster"] });
  expect(await screen.findByText("Умная модель: 2,3 из 4,6 ГБ")).toBeTruthy();
  expect(screen.getByText("Дальше в очереди: Ускорение для NVIDIA.")).toBeTruthy();
  await send({ kind: "failed", item: "booster", reason: "связь оборвалась", next: [] });
  expect((await screen.findByRole("alert")).textContent).toContain("связь оборвалась");
  expect(screen.getByRole("button", { name: "Скачать 0,7 ГБ" })).toBeTruthy();

  state = { ...models, isNew: false, smartReady: true, usesSmart: true, advised: [] };
  await send({ kind: "idle" });
  await waitFor(() => expect(screen.queryByText(/скачайте модель/)).toBeNull());
});

test("слабому компьютеру предлагают быструю модель, а старый драйвер обновить", async () => {
  const opened = vi.fn();
  const weak = { ...models.computer, card: "Intel UHD Graphics", cardMemory: 134_217_728, suitsSmart: false };
  let state: ModelChoice = { ...models, fast: noModel, isNew: true, advised: ["fast"], computer: weak };
  mockCommands({
    get_app_status: () => healthy,
    get_games: () => [],
    get_models: () => state,
    open_driver_page: opened,
  });
  const view = render(<App />);
  expect(await screen.findByText(/Умной модели на нём было бы тесно/)).toBeTruthy();
  expect(screen.getByText(/Intel UHD Graphics, 16 ГБ оперативной/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "Скачать 83 МБ" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Выбрать модель самому" }));
  expect(await screen.findByText(/будет работать очень медленно/)).toBeTruthy();

  view.unmount();
  state = { ...models, fast: noModel, isNew: true, advised: ["smart"], computer: { ...models.computer, driverIsOld: true } };
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Открыть страницу драйверов" }));
  await waitFor(() => expect(opened).toHaveBeenCalledOnce());
});

test("умная модель скачивается с прогрессом и начинает работать", async () => {
  let state = models;
  mockCommands({
    get_app_status: () => healthy,
    get_games: () => [],
    get_models: () => state,
    download_models: () => {
      state = { ...models, download: { kind: "running", item: "smart", done: 0, total: 4_600_000_000, next: [] } };
    },
  });
  const send = (download: ModelDownload) => act(() => emit("model-download", download));
  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: "Модели" }));

  fireEvent.click(await screen.findByRole("button", { name: "Скачать 4,6 ГБ" }));
  expect(await screen.findByRole("button", { name: "Остановить" })).toBeTruthy();
  await send({ kind: "running", item: "smart", done: 2_300_000_000, total: 4_600_000_000, next: [] });
  expect(await screen.findByText("2,3 из 4,6 ГБ")).toBeTruthy();

  await send({ kind: "failed", item: "smart", reason: "связь оборвалась", next: [] });
  expect((await screen.findByRole("alert")).textContent).toContain("связь оборвалась");

  state = { ...models, smartReady: true, usesSmart: true };
  await send({ kind: "idle" });
  expect(await screen.findByRole("button", { name: "Удалить с диска" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Переводить быстрой" })).toBeTruthy();
});

test("ускорение для NVIDIA предлагается только к умной модели", async () => {
  const downloaded = vi.fn();
  let state: ModelChoice = { ...models, smartReady: true, usesSmart: true };
  mockCommands({
    get_app_status: () => healthy,
    get_games: () => [],
    get_models: () => state,
    download_models: downloaded,
  });
  const view = render(<App />);
  fireEvent.click(screen.getByRole("button", { name: "Модели" }));
  fireEvent.click(await screen.findByRole("button", { name: "Скачать 0,7 ГБ" }));
  await waitFor(() => expect(downloaded).toHaveBeenCalledWith({ items: ["booster"] }));

  state = { ...state, booster: { ...models.booster, ready: true } };
  await act(() => emit("model-download", { kind: "idle" } satisfies ModelDownload));
  expect(await screen.findByText("Ускорение установлено.")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Удалить ускорение" })).toBeTruthy();

  view.unmount();
  state = models;
  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: "Модели" }));
  expect(await screen.findByRole("button", { name: "Скачать 4,6 ГБ" })).toBeTruthy();
  expect(screen.queryByText("Ускорение для NVIDIA")).toBeNull();
});

test("можно сказать, кто главный герой", async () => {
  const chosen = vi.fn();
  mockCommands({ ...modPage(() => null), choose_hero: chosen });
  render(<App />);
  fireEvent.click(await screen.findByText("Подземелье"));
  const hero = await screen.findByRole<HTMLSelectElement>("combobox", { name: "Главный герой" });
  fireEvent.change(hero, { target: { value: "woman" } });
  await waitFor(() => expect(chosen).toHaveBeenCalledWith({ id: game.id, hero: "woman" }));
  await waitFor(() => expect(hero.value).toBe("woman"));
});

test("модель можно сменить, а отказ виден", async () => {
  const chosen = vi.fn();
  mockCommands({
    get_app_status: () => healthy,
    get_games: () => [],
    get_models: () => ({ ...models, smartReady: true }),
    choose_model: () => {
      chosen();
      throw "сейчас переводится игра";
    },
  });
  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: "Модели" }));
  fireEvent.click(await screen.findByRole("button", { name: "Переводить умной" }));
  expect((await screen.findByRole("alert")).textContent).toContain("сейчас переводится игра");
  expect(chosen).toHaveBeenCalledOnce();
});

test("установленный мод можно поставить заново с новым переводом", async () => {
  const start = vi.fn();
  mockCommands({ ...modPage(() => "2026-12-22T10:00:00.000Z"), start_localization: start });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  fireEvent.click(await screen.findByRole("button", { name: "Обновить перевод" }));
  await waitFor(() => expect(start).toHaveBeenCalledOnce());
});

test("перевод в файлах игры тоже можно обновить", async () => {
  const start = vi.fn();
  mockCommands({ ...gamePage(() => "2026-12-22T10:00:00.000Z"), start_localization: start });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  const button = await screen.findByRole<HTMLButtonElement>("button", { name: "Обновить перевод" });
  await waitFor(() => expect(button.disabled).toBe(false));
  fireEvent.click(button);
  await waitFor(() => expect(start).toHaveBeenCalledOnce());
});

test("видно, есть ли в шрифтах игры русские буквы и чем их заменили", async () => {
  const fonts: Fonts = {
    kind: "checked",
    fonts: [
      { name: "Dogica", hasRussian: false, replacement: "PressStart2P" },
      { name: "Noto Sans", hasRussian: true, replacement: null },
      { name: "broken.woff", hasRussian: null, replacement: null },
    ],
  };
  mockCommands({ ...modPage(() => null), get_game_fonts: () => fonts });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByText("Русских букв нет, их показывает PressStart2P")).toBeTruthy();
  expect(screen.getByText("Русские буквы есть")).toBeTruthy();
  expect(screen.getByText(/Проверить не удалось/)).toBeTruthy();
});

test("до запуска игры честно сказано, что шрифты ещё не проверены", async () => {
  mockCommands(modPage(() => null));
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByText(/видны только во время игры/)).toBeTruthy();
});

test("у игры на Unreal видно, какой язык выбрать и когда проверяются шрифты", async () => {
  const pak = { relativePath: "Game.pak", format: "unreal_archive", sha256: "", sizeBytes: 1 };
  const translated = { ...game, translatedAt: "2026-12-23T10:00:00Z" };
  mockCommands({
    ...gamePage(() => translated.translatedAt),
    get_game_details: () => ({
      game: translated,
      report: { ...report, engine: "unreal", textResources: [pak] },
      hero: null,
      sharing,
      ownCover: false,
    }),
    get_game_fonts: () => ({ kind: "on_install" }),
  });
  render(<App />);

  fireEvent.click(await screen.findByText("Подземелье"));
  expect(await screen.findByText(/выберите язык English/)).toBeTruthy();
  expect(await screen.findByText(/проверит их во время установки/)).toBeTruthy();
});

test("«Назад» возвращает на то же место с тем же поиском", async () => {
  const games = Array.from({ length: 13 }, (_, index) => ({
    ...steamGame,
    appId: index + 1,
    title: `Игра ${index + 1}`,
  }));
  mockCommands({
    ...gamePage(() => null),
    get_steam_games: () => games,
  });
  render(<App />);

  const back = screen.getByRole<HTMLButtonElement>("button", { name: "Назад" });
  expect(back.disabled).toBe(true);
  const search = await screen.findByRole("searchbox", { name: "Поиск среди игр Steam" });
  fireEvent.change(search, { target: { value: "игра 1" } });
  scroller().scrollTop = 240;
  fireEvent.click(screen.getByRole("button", { name: /Игра 12/ }));
  await screen.findByRole("heading", { name: game.title });
  expect(scroller().scrollTop).toBe(0);

  // Экран проверки пропускается: сразу видна главная.
  fireEvent.click(back);
  const again = await screen.findByRole<HTMLInputElement>("searchbox", {
    name: "Поиск среди игр Steam",
  });
  expect(again.value).toBe("игра 1");
  expect(screen.queryByText("Игра 2")).toBeNull();
  expect(scroller().scrollTop).toBe(240);
  expect(back.disabled).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Вперёд" }));
  await screen.findByRole("heading", { name: game.title });
});

test("из разделов тоже можно вернуться, в том числе с клавиатуры и мышью", async () => {
  mockCommands({
    get_app_status: () => healthy,
    get_games: () => [],
  });
  render(<App />);
  const tab = (name: string) => screen.getByRole("button", { name });
  fireEvent.click(tab("Библиотека"));
  // Второе нажатие на ту же вкладку ничего не добавляет.
  fireEvent.click(tab("Библиотека"));
  fireEvent.click(tab("Главная"));
  fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
  expect(tab("Библиотека").getAttribute("aria-current")).toBe("page");
  fireEvent.mouseUp(window, { button: 3 });
  expect(tab("Главная").getAttribute("aria-current")).toBe("page");
  expect((tab("Назад") as HTMLButtonElement).disabled).toBe(true);

  // «Вперёд» проходит тот же путь обратно, а новый экран его обрывает.
  fireEvent.click(tab("Вперёд"));
  expect(tab("Библиотека").getAttribute("aria-current")).toBe("page");
  fireEvent.keyDown(window, { key: "ArrowRight", altKey: true });
  expect(tab("Главная").getAttribute("aria-current")).toBe("page");
  expect((tab("Вперёд") as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(tab("Назад"));
  fireEvent.click(tab("Главная"));
  expect((tab("Вперёд") as HTMLButtonElement).disabled).toBe(true);
});

test("идущий перевод виден внизу на любом экране, и оттуда открывается игра", async () => {
  const running: JobStatus = {
    kind: "running",
    progress: { state: "translating", done: 1000, total: 4766, secondsLeft: 180 },
  };
  mockCommands({
    ...gamePage(() => null),
    get_job_progress: () => ({ gameId: game.id, task: "install", status: running }),
  });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Память" }));
  expect(await screen.findByText("Перевожу: Подземелье")).toBeTruthy();
  expect(screen.getByText(/1\s000 \/ 4\s766/)).toBeTruthy();
  fireEvent.click(screen.getByText("Перевожу: Подземелье"));
  expect(await screen.findByRole("button", { name: "Отменить перевод" })).toBeTruthy();

  await sendJob({ kind: "cancelled" });
  expect(screen.queryByText("Перевожу: Подземелье")).toBeNull();
});

test("на главной первой видна игра, у которой вышло обновление", async () => {
  const start = vi.fn();
  const older = { ...game, id: "2", title: "Лес", translatedAt: "2026-12-20T10:00:00.000Z" };
  mockCommands({
    ...gamePage(() => "2026-12-22T10:00:00.000Z"),
    get_steam_games: () => [],
    get_games: () => [{ ...game, translatedAt: "2026-12-22T10:00:00.000Z" }, older],
    get_updated_games: () => ["2"],
    start_localization: start,
  });
  render(<App />);

  expect(await screen.findByRole("region", { name: "Лес" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Перевести новое" }));
  await waitFor(() =>
    expect(start).toHaveBeenCalledWith({ id: "2", modAccepted: true, knownOnly: false }),
  );
});

test("своими кнопками окно сворачивается, разворачивается и закрывается", async () => {
  const pressed: string[] = [];
  const remember = (name: string) => () => void pressed.push(name);
  mockCommands({
    "plugin:window|is_maximized": () => true,
    "plugin:window|minimize": remember("свернуть"),
    "plugin:window|toggle_maximize": remember("размер"),
    "plugin:window|close": remember("закрыть"),
  });
  mockWindows("main");
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Свернуть" }));
  fireEvent.click(await screen.findByRole("button", { name: "Свернуть в окно" }));
  fireEvent.click(screen.getByRole("button", { name: "Закрыть" }));
  await waitFor(() => expect(pressed).toEqual(["свернуть", "размер", "закрыть"]));
});

test("удалённая с компьютера игра уходит из библиотеки, когда человек вернулся в окно", async () => {
  const translatedAt = "2026-12-22T10:00:00.000Z";
  let games = ["Лес", "Море"].map((title, id) => ({ ...game, id: String(id), title, translatedAt }));
  mockCommands({ get_games: () => games, get_updated_games: () => [] });
  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: "Библиотека" }));
  expect(await screen.findByRole("button", { name: "Играть в Лес" })).toBeTruthy();

  games = games.slice(1);
  fireEvent.focus(window);
  await waitFor(() => expect(screen.queryByRole("button", { name: "Играть в Лес" })).toBeNull());
  expect(screen.getByRole("button", { name: "Играть в Море" })).toBeTruthy();
});

test("в библиотеке можно найти игру по названию", async () => {
  mockCommands({
    ...gamePage(() => "2026-12-22T10:00:00.000Z"),
    get_games: () =>
      ["Лес", "Море"].map((title, id) => ({ ...game, id: String(id), title, translatedAt: "2026-12-22T10:00:00.000Z" })),
  });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Библиотека" }));
  const search = await screen.findByRole("searchbox", { name: "Поиск в библиотеке" });
  fireEvent.change(search, { target: { value: "мор" } });
  expect(screen.getByRole("heading", { name: "Море" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "Лес" })).toBeNull();
});
