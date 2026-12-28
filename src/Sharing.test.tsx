import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

import { App } from "./App";
import type { CatalogRow, Shared, Sharing } from "./sharingApi";

const game = {
  id: "1",
  title: "Подземелье",
  installPath: "D:\\Игры\\Подземелье",
  exePath: "D:\\Игры\\Подземелье\\game.exe",
  engine: "rpg_maker_mv",
  createdAt: "2026-12-22T00:00:00.000Z",
  translatedAt: null as string | null,
};

const report = {
  ...game,
  engineName: null,
  engineVersion: null,
  scriptingBackend: null,
  architecture: "x64",
  anticheat: [],
  online: [],
  protection: [],
  languages: [],
  hasRussian: false,
  textResources: [],
  textLines: 10,
  fingerprint: "0",
  support: { mode: "files" },
};

const shared: Shared = {
  title: "Dungeon",
  author: "Лис",
  note: "Имена <b>оставлены</b>",
  lines: 9,
  reviewed: 4,
  matched: 8,
  total: 10,
  sameVersion: true,
  catalogId: null,
  sha256: "a",
  importedAt: "2026-12-23T12:00:00.000Z",
};

const nothing: Sharing = { canShare: false, shared: null, publication: null, author: null };

const row: CatalogRow = {
  id: "c1",
  title: "Dungeon",
  author: "Лис",
  note: null,
  basedOn: null,
  engine: "rpg_maker_mv",
  steamId: null,
  lines: 9,
  reviewed: 4,
  sizeBytes: 1000,
  sha256: "a",
  downloads: 2,
  updatedAt: "2026-12-23T12:00:00.000Z",
  mine: false,
  votes: 0,
  rating: null,
  myStars: null,
  game: null,
  place: null,
};

type Commands = Record<string, (args?: unknown) => unknown>;

function show(sharing: () => Sharing, commands: Commands = {}, translatedAt: string | null = null) {
  const all: Commands = {
    get_app_status: () => ({ version: "1", dataDir: "", databaseError: null, loggingError: null, liveError: null }),
    get_games: () => [{ ...game, translatedAt }],
    get_steam_games: () => [
      { appId: 10, title: "Подземелье", path: game.installPath, translated: null },
    ],
    find_or_add_game: () => game,
    get_game_details: () => ({ game: { ...game, translatedAt }, report, hero: null, sharing: sharing(), ownCover: false, untranslated: 0 }),
    get_model_status: () => ({ error: null, name: "модель", license: "", sizeBytes: 1, onGpu: true }),
    get_game_fonts: () => ({ kind: "after_launch" }),
    get_job_progress: () => null,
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
  render(<App />);
}

const openGame = async () => fireEvent.click(await screen.findByText("Подземелье"));
const button = (name: string) => screen.findByRole<HTMLButtonElement>("button", { name });

afterEach(() => {
  cleanup();
  clearMocks();
});

test("чужой перевод из файла ставится и без модели", async () => {
  let state = nothing;
  const start = vi.fn(() => null);
  show(() => state, {
    get_model_status: () => ({ error: "модель перевода не найдена", name: null, license: null, sizeBytes: null, onGpu: false }),
    import_translation: () => {
      state = { ...nothing, shared };
      return { title: "Dungeon", author: "Лис", lines: 9, damaged: 0, terms: 0 };
    },
    start_localization: start,
  });
  await openGame();
  await screen.findByText("модель перевода не найдена");
  expect((await button("Русифицировать")).disabled).toBe(true);
  expect(screen.queryByRole("button", { name: "Поделиться переводом" })).toBeNull();

  fireEvent.click(await button("Загрузить из файла"));
  expect(await screen.findByText(/В нём есть 8 из 10 строк вашей игры/)).toBeTruthy();
  expect(await screen.findByText(/останутся на английском/)).toBeTruthy();
  expect(screen.getByText("Имена <b>оставлены</b>"), "пояснение показано как текст").toBeTruthy();
  const install = await button("Русифицировать");
  expect(install.disabled).toBe(false);
  fireEvent.click(install);
  await waitFor(() =>
    expect(start).toHaveBeenCalledWith({ id: "1", modAccepted: false, knownOnly: true }),
  );
});

test("в уже переведённую игру загруженный перевод ставится отдельной кнопкой", async () => {
  show(() => ({ ...nothing, shared }), {}, "2026-12-23T11:00:00.000Z");
  await openGame();
  expect(await button("Поставить загруженный перевод")).toBeTruthy();
  cleanup();
  clearMocks();

  show(() => ({ ...nothing, shared }), {}, "2026-12-23T13:00:00.000Z");
  await openGame();
  await button("Играть");
  expect(screen.queryByRole("button", { name: "Поставить загруженный перевод" })).toBeNull();
});

test("перевод уходит в каталог только после заполнения и нажатия", async () => {
  let state: Sharing = { ...nothing, canShare: true, author: "Лис" };
  const publish = vi.fn(() => {
    state = {
      ...state,
      publication: { catalogId: "c1", title: "Dungeon", note: null, sha256: "a", publishedAt: "2026-12-23T12:00:00.000Z" },
    };
    return state.publication;
  });
  show(() => state, { publish_translation: publish });
  await openGame();
  fireEvent.click(await button("Поделиться переводом"));
  expect(screen.getByText(/Самой игры, её английского текста и ваших папок там нет/)).toBeTruthy();
  expect(publish).not.toHaveBeenCalled();

  const title = screen.getByLabelText("Название игры");
  fireEvent.change(title, { target: { value: " " } });
  expect((await button("Выложить в каталог")).disabled).toBe(true);
  fireEvent.change(title, { target: { value: "Dungeon" } });
  fireEvent.click(await button("Выложить в каталог"));
  expect(await screen.findByText(/Ваш перевод лежит в каталоге/)).toBeTruthy();
  expect(publish).toHaveBeenCalledWith({
    id: "1",
    details: { title: "Dungeon", author: "Лис", note: null },
  });
  expect(await button("Убрать из каталога")).toBeTruthy();
});

test("перевод из каталога скачивается для найденной игры и открывает её", async () => {
  const take = vi.fn(() => ({ title: "Dungeon", author: null, lines: 9, damaged: 0, terms: 0 }));
  show(() => ({ ...nothing, shared }), {
    search_catalog: () => ({
      total: 1,
      pageSize: 20,
      rows: [{ ...row, game: { id: "1", title: "Подземелье", taken: "no", installed: false } }],
    }),
    take_translation: take,
  });
  fireEvent.click(await button("Каталог"));
  fireEvent.click(await button("Установить перевод"));
  expect(await screen.findByText(/Загружен перевод другого игрока, его автор Лис/)).toBeTruthy();
  expect(take).toHaveBeenCalledWith({ id: "1", entry: "c1" });
});

test("игра с другого диска находится сама, а папку спрашивают, только если это не она", async () => {
  const add = vi.fn((_args?: unknown) => game);
  const path = "E:\\SteamLibrary\\steamapps\\common\\Dungeon";
  const take = vi.fn(() => ({ title: "Dungeon", author: null, lines: 9, damaged: 0, terms: 0, installing: true }));
  show(() => ({ ...nothing, shared }), {
    search_catalog: () => ({
      total: 1,
      pageSize: 20,
      rows: [{ ...row, place: { title: "Dungeon", path } }],
    }),
    find_or_add_game: add,
    pick_game_folder: () => "D:\\Игры\\Подземелье",
    take_translation: take,
  });
  fireEvent.click(await button("Каталог"));
  expect(await screen.findByText(`Игра найдена: ${path}`)).toBeTruthy();
  fireEvent.click(await button("Установить перевод"));
  await waitFor(() => expect(take).toHaveBeenCalledWith({ id: "1", entry: "c1" }));
  expect(add).toHaveBeenCalledWith({ path });

  fireEvent.click(await button("Назад"));
  fireEvent.click(await button("Игра в другой папке"));
  await waitFor(() => expect(add).toHaveBeenLastCalledWith({ path: "D:\\Игры\\Подземелье" }));
});

test("строки, которых нет в чужом переводе, можно допереводить", async () => {
  const start = vi.fn(() => null);
  const installed = "2026-12-23T13:00:00.000Z";
  show(
    () => ({ ...nothing, shared }),
    {
      get_game_details: () => ({
        game: { ...game, translatedAt: installed },
        report,
        hero: null,
        sharing: { ...nothing, shared },
        ownCover: false,
        untranslated: 2,
      }),
      get_game_update: () => ({ updated: false, blocked: null, lost: null }),
      start_localization: start,
    },
    installed,
  );
  await openGame();
  expect(await screen.findByText(/нет 2 строк вашей игры/)).toBeTruthy();
  fireEvent.click(await button("Перевести остальное"));
  await waitFor(() =>
    expect(start).toHaveBeenCalledWith({ id: "1", modAccepted: true, knownOnly: false }),
  );
});

test("для незнакомой игры каталог просит папку, а ошибку показывает", async () => {
  const add = vi.fn(() => game);
  let folder: string | null = null;
  show(() => nothing, {
    search_catalog: () => ({ total: 1, pageSize: 20, rows: [row] }),
    pick_game_folder: () => folder,
    find_or_add_game: add,
    take_translation: () => {
      throw "этот перевод сделан для другой игры: «Dungeon»";
    },
  });
  fireEvent.click(await button("Каталог"));
  fireEvent.click(await button("Указать папку с игрой"));
  await waitFor(async () => expect((await button("Указать папку с игрой")).disabled).toBe(false));
  expect(add).not.toHaveBeenCalled();

  folder = "D:\\Игры\\Подземелье";
  fireEvent.click(await button("Указать папку с игрой"));
  expect(await screen.findByText(/сделан для другой игры/)).toBeTruthy();
  expect(add).toHaveBeenCalledWith({ path: folder });
});

test("свой перевод можно убрать, а без связи каталог объясняет, что делать", async () => {
  const remove = vi.fn(() => null);
  let answer: () => unknown = () => {
    throw "каталог сейчас недоступен";
  };
  show(() => nothing, {
    search_catalog: () => answer(),
    unpublish_translation: remove,
  });
  fireEvent.click(await button("Каталог"));
  expect(await screen.findByText("каталог сейчас недоступен")).toBeTruthy();
  answer = () => ({ total: 1, pageSize: 20, rows: [{ ...row, mine: true }] });
  fireEvent.click(await button("Попробовать ещё раз"));
  expect(await screen.findByText("Это ваш перевод.")).toBeTruthy();
  answer = () => ({ total: 0, pageSize: 20, rows: [] });
  fireEvent.click(await button("Убрать из каталога"));
  expect(await screen.findByText(/Пока пусто/)).toBeTruthy();
  expect(remove).toHaveBeenCalledWith({ entry: "c1" });
});

test("рекомендации объясняют, чем игра похожа, и пропадают при поиске", async () => {
  const take = vi.fn(() => ({ title: "Dungeon", author: null, lines: 9, damaged: 0, terms: 0 }));
  const known = { ...row, downloads: 0, game: { id: "1", title: "Подземелье", taken: "no", installed: false } };
  show(() => nothing, {
    search_catalog: () => ({ total: 0, pageSize: 20, rows: [] }),
    get_recommendations: () => ({ likes: ["Хоррор", "Гонки"], rows: [{ ...known, tags: ["Хоррор"] }] }),
    take_translation: take,
  });
  fireEvent.click(await button("Каталог"));
  expect(await screen.findByText(/вам ближе всего: хоррор, гонки/)).toBeTruthy();
  expect(screen.getByText("Похоже на ваши игры: хоррор")).toBeTruthy();
  expect(screen.getByText(/ещё никто не скачивал/)).toBeTruthy();

  const search = screen.getByRole("searchbox", { name: "Поиск игры" });
  fireEvent.change(search, { target: { value: "а" } });
  expect(screen.queryByText("Вам может понравиться")).toBeNull();
  fireEvent.change(search, { target: { value: "" } });
  fireEvent.click(await button("Установить перевод"));
  await waitFor(() => expect(take).toHaveBeenCalledWith({ id: "1", entry: "c1" }));
});

test("пока похожих переводов нет, так и сказано, а без Steam раздела нет", async () => {
  let likes = ["Хоррор"];
  show(() => nothing, {
    search_catalog: () => ({ total: 0, pageSize: 20, rows: [] }),
    get_recommendations: () => ({ likes, rows: [] }),
  });
  fireEvent.click(await button("Каталог"));
  expect(await screen.findByText(/Переводов похожих игр в каталоге пока нет/)).toBeTruthy();
  likes = [];
  fireEvent.click(await button("Память"));
  fireEvent.click(await button("Назад"));
  await screen.findByText(/Пока пусто/);
  expect(screen.queryByText("Вам может понравиться")).toBeNull();
});

const facts = {
  title: "Подземелье",
  engine: "other",
  engineVersion: "движок Godot-подобный 2",
  steamId: 480,
  fingerprint: "0123456789abcdef",
  translation: "сделан на этом компьютере",
  catalogId: null,
  ugtVersion: "0.1.0",
};

test("поставленный перевод из каталога можно оценить", async () => {
  let entry: CatalogRow = { ...row, votes: 2, rating: 4.5 };
  const rate = vi.fn(() => {
    entry = { ...entry, votes: 3, rating: 4.3, myStars: 4 };
    return entry;
  });
  const commands = { get_catalog_entry: () => entry, rate_translation: rate };
  const taken = { ...nothing, shared: { ...shared, catalogId: "c1" } };
  show(() => taken, commands, "2026-12-23T13:00:00.000Z");
  await openGame();
  expect(await screen.findByText(/из 5, 2 оценки/)).toBeTruthy();
  fireEvent.click(await screen.findByRole("radio", { name: /4, хорошо/ }));
  await waitFor(() => expect(rate).toHaveBeenCalledWith({ entry: "c1", stars: 4 }));
  expect(await screen.findByText(/из 5, 3 оценки/)).toBeTruthy();
  expect(screen.getByText(/ваша оценка учтена/)).toBeTruthy();
  cleanup();
  clearMocks();

  // Перевод загружен, но в игру ещё не поставлен: оценивать нечего.
  show(() => taken, commands, "2026-12-23T11:00:00.000Z");
  await openGame();
  await button("Сообщить о проблеме");
  expect(screen.queryByText("Как вам этот перевод?")).toBeNull();
});

test("оценить перевод можно и в каталоге, а если нельзя, сказано почему", async () => {
  const rate = vi.fn(() => ({ ...row, votes: 1, rating: 5, myStars: 5 }));
  const game = { id: "1", title: "Подземелье", taken: "yes" as const, installed: true };
  const rows: CatalogRow[] = [
    { ...row, game },
    { ...row, id: "c2", title: "Forest" },
    { ...row, id: "c3", title: "Castle", mine: true },
  ];
  show(() => nothing, {
    search_catalog: () => ({ total: 3, pageSize: 20, reports: null, rows }),
    rate_translation: rate,
  });
  fireEvent.click(await button("Каталог"));
  fireEvent.click(await screen.findByRole("radio", { name: /5, отлично/ }));
  await waitFor(() => expect(rate).toHaveBeenCalledWith({ entry: "c1", stars: 5 }));
  expect(await screen.findByText(/из 5, 1 оценка/)).toBeTruthy();
  expect(screen.getAllByRole("radio")).toHaveLength(5);
  expect(screen.getByText(/когда этот перевод встанет в вашу игру/)).toBeTruthy();
  expect(screen.getByText(/Свой перевод оценить нельзя/)).toBeTruthy();
});

test("жалоба уходит со снимком только после нажатия, а лишний снимок убирается", async () => {
  let next = 0;
  const send = vi.fn(() => null);
  const drop = vi.fn(() => null);
  show(() => nothing, {
    get_report_facts: () => facts,
    pick_report_picture: () => next++,
    paste_report_picture: () => next++,
    drop_report_pictures: drop,
    send_report: send,
  });
  await openGame();
  fireEvent.click(await button("Сообщить о проблеме"));
  expect(await screen.findByText("движок Godot-подобный 2")).toBeTruthy();
  const submit = await button("Отправить жалобу");
  expect(submit.disabled, "без описания отправить нельзя").toBe(true);
  const message = screen.getByLabelText(/Что сломано/);
  fireEvent.change(message, { target: { value: "Буквы наезжают на кнопку" } });

  fireEvent.click(await button("Выбрать снимок"));
  await screen.findByAltText("Снимок 1");
  fireEvent.paste(message, { clipboardData: { types: ["Files"] } });
  await screen.findByAltText("Снимок 2");
  fireEvent.paste(message, { clipboardData: { types: ["text/plain"] } });
  expect(next, "текст снимком не становится").toBe(2);
  fireEvent.click(screen.getAllByRole("button", { name: "Убрать снимок" })[0] as HTMLElement);
  expect(drop).toHaveBeenCalledWith({ ids: [0] });
  expect(send).not.toHaveBeenCalled();

  fireEvent.click(submit);
  await waitFor(() =>
    expect(send).toHaveBeenCalledWith({
      subject: { game: "1" },
      message: "Буквы наезжают на кнопку",
      pictures: [1],
    }),
  );
  expect(await screen.findByText(/Жалоба отправлена/)).toBeTruthy();
});

test("жалобы видит только хозяин каталога", async () => {
  let rows = [
    {
      ...facts,
      id: "r1",
      message: "Перевод <b>сломан</b>",
      createdAt: "2026-12-23T12:00:00.000Z",
      entry: "c1",
      hidden: false,
      pictures: 2,
      canAnswer: false,
      answer: null,
      seen: false,
    },
  ];
  let reports: number | null = null;
  const hide = vi.fn(() => {
    rows = rows.map((report) => ({ ...report, hidden: true }));
    return null;
  });
  const commands: Commands = {
    search_catalog: () => ({ total: 1, pageSize: 20, rows: [row], reports }),
    get_recommendations: () => ({ likes: [], rows: [] }),
    get_inbox: () => ({ total: rows.length, rows }),
    hide_translation: hide,
    close_report: () => {
      rows = [];
      return null;
    },
  };
  show(() => nothing, commands);
  fireEvent.click(await button("Каталог"));
  expect(await screen.findByText("Оценок пока нет")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Жалобы игроков/ })).toBeNull();
  cleanup();
  clearMocks();

  reports = 1;
  show(() => nothing, commands);
  fireEvent.click(await button("Каталог"));
  fireEvent.click(await button("Жалобы игроков: 1"));
  expect(await screen.findByText("Перевод <b>сломан</b>"), "жалоба показана как текст").toBeTruthy();
  expect(screen.getAllByAltText(/Снимок/)).toHaveLength(2);
  fireEvent.click(await button("Спрятать перевод из каталога"));
  expect(await button("Вернуть перевод в каталог")).toBeTruthy();
  expect(hide).toHaveBeenCalledWith({ entry: "c1", hidden: true });
  fireEvent.click(await button("Удалить жалобу"));
  expect(await screen.findByText("Жалоб нет.")).toBeTruthy();
});

test("на жалобу можно ответить готовой фразой, а старая жалоба ответа не ждёт", async () => {
  const old = {
    ...facts,
    id: "r1",
    message: "Старая жалоба",
    createdAt: "2026-12-23T12:00:00.000Z",
    entry: null,
    hidden: false,
    pictures: 0,
    canAnswer: false,
    answer: null as string | null,
    seen: false,
  };
  let rows = [{ ...old, id: "r2", message: "Мод не скачался", canAnswer: true }, old];
  const answer = vi.fn((sent: { id: string; answer: string }) => {
    rows = rows.map((report) => (report.id === sent.id ? { ...report, answer: sent.answer } : report));
    return null;
  });
  show(() => nothing, {
    search_catalog: () => ({ total: 0, pageSize: 20, rows: [], reports: 2 }),
    get_recommendations: () => ({ likes: [], rows: [] }),
    get_inbox: () => ({ total: rows.length, rows }),
    answer_report: answer as unknown as () => unknown,
  });
  fireEvent.click(await button("Каталог"));
  fireEvent.click(await button("Жалобы игроков: 2"));
  expect(await screen.findByText(/Ответить на эту жалобу нельзя/)).toBeTruthy();
  fireEvent.click(await button("Ответить"));
  expect((await button("Отправить ответ")).disabled, "пустой ответ не уходит").toBe(true);
  fireEvent.click(await button("Исправлено"));
  expect(answer).not.toHaveBeenCalled();
  fireEvent.click(await button("Отправить ответ"));
  expect(await screen.findByText(/игрок его ещё не видел/)).toBeTruthy();
  expect(screen.getByText(/^Исправили\. Обновите LDRUGT/)).toBeTruthy();
  expect(answer).toHaveBeenCalledOnce();
  expect(answer.mock.calls[0]?.[0].id).toBe("r2");
});

test("игрок видит ответы на свои жалобы по одному", async () => {
  const seen = vi.fn(() => null);
  const one = {
    id: "r1",
    title: "Подземелье",
    message: "Не скачался мод",
    answer: "Обновите <b>LDRUGT</b>",
    answeredAt: "2026-12-28T12:00:00+00:00",
  };
  show(() => nothing, {
    get_answers: () => [one, { ...one, id: "r2", answer: "Нужен снимок" }],
    mark_answer_seen: seen,
  });
  expect(await screen.findByText("Обновите <b>LDRUGT</b>"), "ответ показан как текст").toBeTruthy();
  expect(screen.getByText(/Не скачался мод/)).toBeTruthy();
  fireEvent.click(await button("Понятно, дальше"));
  expect(seen).toHaveBeenCalledWith({ id: "r1", answeredAt: one.answeredAt });
  expect(await screen.findByText("Нужен снимок")).toBeTruthy();
  fireEvent.click(await button("Понятно"));
  expect(screen.queryByText("Нужен снимок")).toBeNull();
});
