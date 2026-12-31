import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

import type { Job, JobStatus, Task } from "./api";
import { EditorPage } from "./EditorPage";
import type { StringRow, StringsPage } from "./editorApi";
import { MemoryPage } from "./MemoryPage";

const row = (id: string, source: string, change: Partial<StringRow> = {}): StringRow => ({
  id,
  source,
  resource: "www/data/Items.json",
  key: id,
  context: null,
  translation: `Перевод ${id}`,
  origin: "model",
  status: "draft",
  issue: null,
  ...change,
});

const pageOf = (rows: StringRow[], change: Partial<StringsPage> = {}): StringsPage => ({
  page: { total: rows.length, rows },
  pageSize: 50,
  counts: { total: rows.length, issues: 0, missing: 0, draft: rows.length, reviewed: 0, mine: 0 },
  lastStep: null,
  ...change,
});

function mockCommands(commands: Record<string, (args?: unknown) => unknown>) {
  const all: typeof commands = {
    get_game_details: () => ({
      game: { id: "1", title: "Лес", translatedAt: "2026-12-22T10:00:00.000Z" },
      report: { support: { mode: "files" } },
      hero: null,
      sharing: { canShare: true, shared: null, publication: null, author: null },
      ownCover: false,
    }),
    check_strings: () => null,
    get_job_progress: () => null,
    get_similar: () => [],
    get_length_limits: () => ({ shortUpTo: 20, shortPercent: 200, longPercent: 150 }),
    ...commands,
  };
  mockIPC(
    (command, args) => {
      const reply = all[command];
      if (!reply) throw `неизвестная команда ${command}`;
      return reply(args);
    },
    { shouldMockEvents: true },
  );
}

const sendJob = (task: Task, status: JobStatus) =>
  act(() => emit("localization", { gameId: "1", task, status } satisfies Job));

const openEditor = () => render(<EditorPage id="1" onBack={() => {}} />);

afterEach(() => {
  cleanup();
  clearMocks();
});

test("строку можно исправить, и видно, что останется метками", async () => {
  let rows = [row("a", "Take {name} home"), row("b", "Potion")];
  const save = vi.fn((_: unknown) => {
    rows = [row("a", "Take {name} home", { translation: "Отведи {name} домой", origin: "user", status: "reviewed" }), rows[1]!];
    return 1;
  });
  mockCommands({ get_strings: () => pageOf(rows), save_string: save });
  openEditor();

  fireEvent.click(await screen.findByRole("button", { name: "Перевод a" }));
  expect(screen.getByText("{name}")).toBeTruthy();
  fireEvent.change(screen.getByRole("textbox", { name: "Перевод" }), {
    target: { value: "Отведи {name} домой" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  expect(await screen.findByText("Ваш перевод")).toBeTruthy();
  expect(save).toHaveBeenCalledWith({
    id: "1",
    string: "a",
    text: "Отведи {name} домой",
    withSame: true,
  });
});

test("ошибка в переменной видна, а набранный текст не пропадает", async () => {
  mockCommands({
    get_strings: () => pageOf([row("a", "Take {name} home")]),
    save_string: () => {
      throw "не сохранено: потеряно {name}";
    },
  });
  openEditor();

  fireEvent.click(await screen.findByRole("button", { name: "Перевод a" }));
  const field = screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Перевод" });
  fireEvent.change(field, { target: { value: "Отведи домой" } });
  fireEvent.keyDown(field, { key: "Enter", ctrlKey: true });
  expect((await screen.findByRole("alert")).textContent).toContain("потеряно {name}");
  expect(field.value).toBe("Отведи домой");
});

test("похожий перевод вставляется в поле только по нажатию", async () => {
  mockCommands({
    get_strings: () => pageOf([row("a", "Red potion")]),
    get_similar: () => [
      { source: "Potion", translation: "Зелье", game: "Замок", reviewed: true, likeness: 80 },
    ],
  });
  openEditor();

  fireEvent.click(await screen.findByRole("button", { name: "Перевод a" }));
  const field = screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Перевод" });
  const hint = await screen.findByRole("button", { name: /Зелье.*80%, проверено, Замок/ });
  expect(field.value).toBe("Перевод a");
  fireEvent.click(hint);
  expect(field.value).toBe("Зелье");
});

test("поиск и фильтр уходят в базу, а страницы листаются", async () => {
  const get = vi.fn((_: unknown) => pageOf([row("a", "Potion")], { page: { total: 120, rows: [row("a", "Potion")] } }));
  mockCommands({ get_strings: get });
  openEditor();

  expect(await screen.findByText("1–50 из 120")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Следующие" }));
  expect(await screen.findByText("51–100 из 120")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /С замечаниями/ }));
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "зелье" } });
  await waitFor(() =>
    expect(get).toHaveBeenLastCalledWith({
      id: "1",
      filter: { show: "issues", search: "зелье" },
      offset: 0,
    }),
  );
});

test("выбранные строки отмечаются, переводятся заново, и это можно отменить", async () => {
  const review = vi.fn((_: unknown) => 2);
  const retranslate = vi.fn((_: unknown) => null);
  const undo = vi.fn(() => ({ label: "повторный перевод", strings: 2 }));
  mockCommands({
    get_strings: () =>
      pageOf([row("a", "Potion"), row("b", "Sword")], {
        lastStep: { label: "повторный перевод", strings: 2 },
      }),
    review_strings: review,
    retranslate_strings: retranslate,
    undo_edit: undo,
  });
  openEditor();

  fireEvent.click(await screen.findByRole("checkbox", { name: "Выбрать страницу" }));
  fireEvent.click(screen.getByRole("button", { name: "Отметить проверенными" }));
  await waitFor(() =>
    expect(review).toHaveBeenCalledWith({ id: "1", strings: ["a", "b"], reviewed: true }),
  );

  fireEvent.click(await screen.findByRole("checkbox", { name: "Выбрать: Sword" }));
  fireEvent.click(screen.getByRole("button", { name: "Перевести заново" }));
  await waitFor(() => expect(retranslate).toHaveBeenCalledWith({ id: "1", strings: ["b"] }));
  await sendJob("retranslate", {
    kind: "running",
    progress: { state: "translating", done: 0, total: 1, secondsLeft: null },
  });
  expect(screen.getByText("Перевожу заново: 0 из 1")).toBeTruthy();
  await sendJob("retranslate", {
    kind: "retranslated",
    result: { total: 1, changed: 0, reviewed: 0 },
  });
  expect(screen.getByText(/модель не нашла другого варианта/)).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: /Отменить: повторный перевод, 2 строки/ }));
  expect(await screen.findByText("Отменено: повторный перевод, 2 строки.")).toBeTruthy();
});

test("правки ставятся в игру без нового перевода, а сбой виден", async () => {
  const start = vi.fn((_: unknown) => null);
  mockCommands({ get_strings: () => pageOf([row("a", "Potion")]), start_localization: start });
  openEditor();

  fireEvent.click(await screen.findByRole("button", { name: "Поставить правки в игру" }));
  await waitFor(() =>
    expect(start).toHaveBeenCalledWith({ id: "1", modAccepted: false, knownOnly: true }),
  );
  await sendJob("install", { kind: "failed", reason: "игра сейчас запущена" });
  expect(screen.getByText("Не получилось: игра сейчас запущена")).toBeTruthy();
  expect(screen.queryByText(/Правки в игре/)).toBeNull();
  await sendJob("install", {
    kind: "completed",
    summary: { total: 21, fromMemory: 21, fromShared: 0, withIssues: 0, left: 0, files: 2, changes: null },
  });
  expect(screen.getByText(/Правки в игре: стоит 21 строка/)).toBeTruthy();
});

test("новое слово показывает строки, которые ему противоречат", async () => {
  const save = vi.fn((_: unknown) => ({ drafts: ["a", "b"], reviewed: 1 }));
  const retranslate = vi.fn((_: unknown) => null);
  mockCommands({
    get_strings: () => pageOf([row("a", "Potion")]),
    get_glossary: () => ({
      terms: [{ id: "t", source: "Elf", translation: null, note: null, common: true }],
      characters: [],
    }),
    save_term: save,
    retranslate_strings: retranslate,
  });
  openEditor();

  fireEvent.click(await screen.findByRole("button", { name: "Словарь" }));
  expect(await screen.findByText("не переводится")).toBeTruthy();
  fireEvent.change(screen.getByRole("textbox", { name: "На английском" }), {
    target: { value: "Potion" },
  });
  fireEvent.change(screen.getByRole("textbox", { name: "На русском" }), {
    target: { value: "зелье" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Добавить слово" }));
  expect(await screen.findByText(/По-другому пока переведено: 2 строки/)).toBeTruthy();
  expect(screen.getByText(/Ещё 1 строка с отметкой «проверено»/)).toBeTruthy();
  expect(save).toHaveBeenCalledWith({
    id: "1",
    term: { id: "", source: "Potion", translation: "зелье", note: null, common: false },
  });
  fireEvent.click(screen.getByRole("button", { name: "Перевести их заново" }));
  await waitFor(() => expect(retranslate).toHaveBeenCalledWith({ id: "1", strings: ["a", "b"] }));
});

test("слово, которое нашла программа, можно исправить", async () => {
  const save = vi.fn((_: unknown) => ({ drafts: [], reviewed: 0 }));
  const found = { id: "t", source: "Vault", translation: "Свод", note: null, common: false, found: true };
  mockCommands({
    get_strings: () => pageOf([row("a", "Vault")]),
    get_glossary: () => ({ terms: [found], characters: [] }),
    save_term: save,
  });
  openEditor();

  fireEvent.click(await screen.findByRole("button", { name: "Словарь" }));
  expect(await screen.findByText("Нашла программа")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Изменить Vault" }));
  fireEvent.change(screen.getByRole("textbox", { name: "На русском" }), {
    target: { value: "Хранилище" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Сохранить слово" }));
  await waitFor(() =>
    expect(save).toHaveBeenCalledWith({ id: "1", term: { ...found, translation: "Хранилище" } }),
  );
});

test("пол персонажа можно исправить", async () => {
  const save = vi.fn((_: unknown) => ({ drafts: [], reviewed: 0 }));
  mockCommands({
    get_strings: () => pageOf([row("a", "Potion")]),
    get_glossary: () => ({
      terms: [],
      characters: [{ name: "Rin", translation: "Рин", gender: "man", byUser: false }],
    }),
    save_character: save,
  });
  openEditor();

  fireEvent.click(await screen.findByRole("button", { name: "Персонажи" }));
  fireEvent.click(await screen.findByRole("button", { name: "Изменить Rin" }));
  fireEvent.change(screen.getByRole("combobox", { name: "Пол" }), { target: { value: "woman" } });
  fireEvent.click(screen.getByRole("button", { name: "Сохранить персонажа" }));
  expect(await screen.findByText(/Готовый перевод этому не противоречит/)).toBeTruthy();
  expect(save).toHaveBeenCalledWith({
    id: "1",
    before: "Rin",
    character: { name: "Rin", translation: "Рин", gender: "woman", byUser: false },
  });
});

test("в памяти можно исправить и удалить перевод, а файл загрузить", async () => {
  const edit = vi.fn((_: unknown) => ({ games: [], waiting: [] }));
  const remove = vi.fn((_: unknown) => null);
  mockCommands({
    get_memory_games: () => [],
    search_memory: () => ({
      total: 1,
      rows: [
        { id: "m", source: "Potion", translation: "Микстура", context: null, game: null, origin: "import", status: "draft" },
      ],
    }),
    edit_memory: edit,
    delete_memory: remove,
    export_memory: () => null,
    import_memory: () => ({ total: 10, added: 7, damaged: 1 }),
  });
  render(<MemoryPage onOpen={vi.fn()} />);

  fireEvent.click(await screen.findByRole("button", { name: "Изменить: Микстура" }));
  const entry = within(screen.getByRole("listitem"));
  fireEvent.change(entry.getByRole("textbox"), { target: { value: "Зелье" } });
  fireEvent.click(entry.getByRole("button", { name: "Сохранить" }));
  await waitFor(() => expect(edit).toHaveBeenCalledWith({ entry: "m", text: "Зелье" }));

  fireEvent.click(await screen.findByRole("button", { name: "Изменить: Микстура" }));
  fireEvent.click(screen.getByRole("button", { name: "Удалить из памяти" }));
  await waitFor(() => expect(remove).toHaveBeenCalledWith({ entry: "m" }));

  // Отказ от сохранения файла ничего не обещает.
  fireEvent.click(screen.getByRole("button", { name: "Сохранить в файл" }));
  await waitFor(() => expect(screen.getByText("Запись удалена.")).toBeTruthy());
  fireEvent.click(screen.getByRole("button", { name: "Загрузить из файла" }));
  expect(
    await screen.findByText(
      "Добавлено: 7 записей из 10. С ошибками и поэтому пропущено: 1. Остальные у вас уже есть.",
    ),
  ).toBeTruthy();
});

test("память отбирается по игре, а правка рассказывает, когда попадёт в игру", async () => {
  const search = vi.fn((_: unknown) => ({
    total: 1,
    rows: [
      { id: "m", source: "Potion", translation: "Микстура", context: null, game: "ULTRAKILL", origin: "model", status: "draft" },
    ],
  }));
  const again = vi.fn((_: unknown) => null);
  const games = [
    { id: "1", title: "ULTRAKILL", translated: true },
    { id: "2", title: "Лес", translated: false },
  ];
  let waiting: unknown[] = [{ gameId: "1", stage: { kind: "installing" } }];
  mockCommands({
    get_memory_games: () => games.map(({ id, title }) => ({ id, title })),
    search_memory: search,
    edit_memory: () => ({ games, waiting }),
    get_waiting_edits: () => waiting,
    install_edits: again,
  });
  render(<MemoryPage onOpen={vi.fn()} />);
  await screen.findByRole("option", { name: "ULTRAKILL" });
  fireEvent.change(screen.getByRole("combobox", { name: "Игра" }), { target: { value: "1" } });
  await waitFor(() =>
    expect(search).toHaveBeenLastCalledWith({
      filter: { search: "", reviewedOnly: false, game: "1" },
      offset: 0,
    }),
  );

  fireEvent.click(await screen.findByRole("button", { name: "Изменить: Микстура" }));
  fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
  await screen.findByText("Ставлю правку в «ULTRAKILL»…");
  expect(screen.getByText(/В «Лес» сейчас стоит оригинал/)).toBeTruthy();

  const change = async (stage: object | null) => {
    waiting = stage ? [{ gameId: "1", stage }] : [];
    await emit("edits", waiting);
  };
  await change({ kind: "gameRunning" });
  await screen.findByText(/встанет сама, когда вы закроете игру/);
  await change({ kind: "failed", reason: "нет места на диске" });
  expect((await screen.findByRole("alert")).textContent).toContain("нет места на диске");
  fireEvent.click(screen.getByRole("button", { name: "Попробовать ещё раз" }));
  await waitFor(() => expect(again).toHaveBeenCalledWith({ id: "1" }));
  await change(null);
  await screen.findByText("Правка уже в «ULTRAKILL», можно запускать игру.");
});

test("память очищается только после подтверждения: у одной игры или у всех", async () => {
  // В jsdom окна поверх страницы нет.
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
    this.setAttribute("open", "");
  };
  const clear = vi.fn((_: unknown): string[] => []);
  const count = vi.fn((_: unknown) => ({ total: 3633, mine: 2 }));
  let games = [{ id: "1", title: "ULTRAKILL" }];
  mockCommands({
    get_memory_games: () => games,
    search_memory: () => ({ total: 0, rows: [] }),
    count_memory: count,
    clear_memory: clear,
  });
  const openPage = vi.fn();
  render(<MemoryPage onOpen={openPage} />);
  await screen.findByRole("option", { name: "ULTRAKILL" });
  const select = screen.getByRole<HTMLSelectElement>("combobox", { name: "Игра" });
  fireEvent.change(select, { target: { value: "1" } });

  const open = async () => {
    fireEvent.click(screen.getByRole("button", { name: "Очистить перевод" }));
    return screen.findByRole("alertdialog");
  };
  expect((await open()).textContent).toMatch(
    /Удалить переводы игры «ULTRAKILL»\?.*3\s633 записи, из них исправлено вами: 2/,
  );
  expect(count).toHaveBeenLastCalledWith({ game: "1" });
  fireEvent.click(screen.getByRole("button", { name: "Не удалять" }));
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(clear).not.toHaveBeenCalled();

  await open();
  games = [];
  fireEvent.click(screen.getByRole("button", { name: "Удалить" }));
  await screen.findByText(/Переводы игры «ULTRAKILL» удалены/);
  expect(clear).toHaveBeenLastCalledWith({ game: "1" });
  await waitFor(() => expect(screen.queryByRole("option", { name: "ULTRAKILL" })).toBeNull());
  expect(select.value).toBe("");
  fireEvent.click(screen.getByRole("button", { name: "Открыть страницу игры" }));
  expect(openPage).toHaveBeenCalledWith("1");

  expect((await open()).textContent).toContain("Удалить переводы всех игр?");
  clear.mockReturnValue(["Tiny Quest"]);
  fireEvent.click(screen.getByRole("button", { name: "Удалить" }));
  await screen.findByText(/Перевод остался здесь: Tiny Quest\./);
  expect(clear).toHaveBeenLastCalledWith({ game: null });
  expect(screen.queryByRole("button", { name: "Открыть страницу игры" })).toBeNull();
});
