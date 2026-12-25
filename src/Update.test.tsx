import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

import { App } from "./App";

const update = { version: "0.2.0", notes: "Новые игры\n<b>Оценки</b>", sizeBytes: 16_044_248 };

function show(commands: Record<string, (args?: unknown) => unknown>) {
  const all: typeof commands = {
    get_app_status: () => ({ version: "0.1.0", dataDir: "", databaseError: null, loggingError: null, liveError: null }),
    get_games: () => [],
    get_steam_games: () => [],
    get_update: () => update,
    ...commands,
  };
  // В jsdom окна поверх страницы нет.
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
    this.setAttribute("open", "");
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

const button = (name: string) => screen.findByRole<HTMLButtonElement>("button", { name });

afterEach(() => {
  cleanup();
  clearMocks();
});

test("окно обновления появляется само и откладывается", async () => {
  const postpone = vi.fn(() => null);
  show({ postpone_update: postpone });
  expect(await screen.findByText("Вышло обновление")).toBeTruthy();
  expect(screen.getByText(/LDRUGT 0\.2\.0, скачать нужно 16 МБ/)).toBeTruthy();
  expect(screen.getByText(/<b>Оценки<\/b>/), "описание показано как текст").toBeTruthy();
  fireEvent.click(await button("Напомнить позже"));
  await waitFor(() => expect(screen.queryByText("Вышло обновление")).toBeNull());
  expect(postpone).toHaveBeenCalledWith({ version: "0.2.0" });
});

test("неудачное обновление объясняет причину и его можно повторить", async () => {
  let fail: (reason: string) => void = () => {};
  const install = vi.fn(() => new Promise((_, reject) => (fail = reject)));
  show({ install_update: install });
  fireEvent.click(await button("Обновить"));
  expect(await screen.findByText("Скачиваю обновление…")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Напомнить позже" })).toBeNull();
  fail("обновление не прошло проверку подписи");
  expect(await screen.findByText("обновление не прошло проверку подписи")).toBeTruthy();
  fireEvent.click(await button("Обновить"));
  await waitFor(() => expect(install).toHaveBeenCalledTimes(2));
});

test("без связи окно молчит, а по просьбе объясняет", async () => {
  const get = vi.fn((args: unknown) => {
    if ((args as { asked: boolean }).asked) return null;
    throw "нет связи";
  });
  show({ get_update: get });
  fireEvent.click(await button("Проверить обновления"));
  expect(await screen.findByText("У вас последняя версия.")).toBeTruthy();
  expect(screen.queryByText("нет связи")).toBeNull();
  expect(screen.queryByText("Вышло обновление")).toBeNull();
});
