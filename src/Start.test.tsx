import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test } from "vitest";

import { Start } from "./Start";

beforeEach(() => mockWindows("main"));
afterEach(() => {
  cleanup();
  clearMocks();
});

test("до готовности видна заставка, и другие команды не вызываются", async () => {
  const asked: string[] = [];
  let finish = () => {};
  mockIPC(
    (command) => {
      if (command === "wait_for_start") return new Promise<void>((resolve) => (finish = resolve));
      asked.push(command);
      throw `неизвестная команда ${command}`;
    },
    { shouldMockEvents: true },
  );
  render(<Start />);

  expect(await screen.findByText("Запускаю LDRUGT…")).toBeTruthy();
  expect(asked.filter((command) => !command.startsWith("plugin:"))).toEqual([]);

  await act(async () => finish());
  expect(await screen.findByRole("button", { name: "Главная" })).toBeTruthy();
  expect(screen.queryByText("Запускаю LDRUGT…")).toBeNull();
});

test("говорит, если подготовка сорвалась", async () => {
  mockIPC(
    () => {
      throw "подготовка прервалась, причина записана в журнал";
    },
    { shouldMockEvents: true },
  );
  render(<Start />);

  expect((await screen.findByRole("alert")).textContent).toContain("подготовка прервалась");
});
