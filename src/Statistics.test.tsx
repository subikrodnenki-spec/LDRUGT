import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";

import { top } from "./components/Columns";
import { barName, periodOf, stepOf } from "./periods";
import { StatisticsPage } from "./StatisticsPage";
import type { Feed, Statistics } from "./statisticsApi";
import { VisitView } from "./visits";

const open = () =>
  render(
    <VisitView visit={{ id: 1, screen: "statistics", scroll: 0, kept: new Map() }}>
      <StatisticsPage />
    </VisitView>,
  );

afterEach(() => {
  cleanup();
  clearMocks();
});

const dates = { first: "2026-12-01", last: "2026-12-03" };
const now = new Date(2026, 11, 31, 15, 20);
const local = (year: number, month: number, day: number) => new Date(year, month - 1, day).toISOString();

test("периоды начинаются и заканчиваются в полночь", () => {
  expect(periodOf("today", dates, now)).toEqual({ from: local(2026, 12, 31), to: local(2027, 1, 1) });
  expect(periodOf("yesterday", dates, now)).toEqual({
    from: local(2026, 12, 30),
    to: local(2026, 12, 31),
  });
  expect(periodOf("week", dates, now)?.from).toBe(local(2026, 12, 25));
  expect(periodOf("all", dates, now)).toEqual({ from: null, to: local(2027, 1, 1) });
  expect(periodOf("own", dates, now)).toEqual({ from: local(2026, 12, 1), to: local(2026, 12, 4) });
  expect(periodOf("own", { first: "2026-12-03", last: "2026-12-01" }, now)).toBeNull();
  expect(periodOf("own", { first: "", last: "2026-12-01" }, now)).toBeNull();
});

test("размер столбика подходит к длине периода", () => {
  const step = (days: number) =>
    stepOf({ from: local(2026, 1, 1), to: local(2026, 1, 1 + days) }, null);
  expect([1, 7, 90, 365, 800].map(step)).toEqual(["hour", "day", "day", "week", "month"]);
  expect(stepOf({ from: null, to: local(2026, 1, 20) }, local(2026, 1, 1))).toBe("day");
  expect(stepOf({ from: null, to: local(2026, 1, 20) }, null)).toBe("month");
  expect(barName("2026-12-31T23:00", "hour")).toBe("31 декабря, 23:00–00:00");
  expect([0, 1, 3, 5, 7, 11, 95, 130].map(top)).toEqual([2, 2, 4, 6, 8, 20, 100, 200]);
});

const statistics: Statistics = {
  since: local(2026, 12, 30),
  online: 3,
  peopleEver: 40,
  people: 21,
  newcomers: 4,
  peak: { people: 9, at: local(2026, 12, 30) },
  translated: 6,
  taken: 2,
  bars: [
    { at: "2026-12-30T00:00", people: 21, peak: 9, games: 8 },
    { at: "2026-12-31T00:00", people: 0, peak: 0, games: 0 },
  ],
  versions: [{ version: "0.1.8", people: 21 }],
};

const feed: Feed = {
  total: 2,
  rows: [
    { at: local(2026, 12, 30), kind: "translated", engine: "unity", steamId: 1, title: "ULTRAKILL", lines: 21 },
    { at: local(2026, 12, 30), kind: "taken", engine: "godot", steamId: null, title: null, lines: 3 },
  ],
};

test("период меняет и числа, и журнал", async () => {
  const asked: { command: string; period: unknown; group?: unknown }[] = [];
  mockIPC((command, payload) => {
    const { period, group } = payload as { period: unknown; group?: unknown };
    asked.push({ command, period, group });
    return command === "get_statistics" ? statistics : feed;
  });
  open();
  await screen.findByText("3 человека");
  expect(screen.getByText("Уникальных людей").parentElement?.textContent).toContain("21новых: 4");
  await screen.findByText("ULTRAKILL, Unity, 21 строка");
  screen.getByText("Игра не из Steam, Godot, 3 строки");

  asked.length = 0;
  fireEvent.click(screen.getByRole("button", { name: "Вчера" }));
  await waitFor(() => expect(asked.length).toBe(2));
  const yesterday = periodOf("yesterday", dates, new Date());
  expect(asked.map(({ command, period }) => [command, period])).toEqual(
    expect.arrayContaining([
      ["get_statistics", yesterday],
      ["get_statistics_feed", yesterday],
    ]),
  );
  asked.length = 0;
  fireEvent.click(screen.getByRole("button", { name: "Новые люди" }));
  await waitFor(() => expect(asked[0]?.group).toBe("people"));

  fireEvent.click(screen.getByRole("button", { name: "Свои даты" }));
  fireEvent.change(screen.getByLabelText("с"), { target: { value: "2099-01-01" } });
  expect((await screen.findByRole("alert")).textContent).toContain("первая не может быть позже");
});

test("таблица повторяет графики, а отказ сервера виден", async () => {
  let fails = false;
  mockIPC((command) => {
    if (fails) throw "это видит только хозяин каталога";
    return command === "get_statistics" ? statistics : feed;
  });
  open();
  const table = (await screen.findAllByRole("table", { hidden: true }))[0] as HTMLElement;
  expect(within(table).getAllByRole("row", { hidden: true })[1]?.textContent).toBe("30 декабря2198");
  fails = true;
  fireEvent.click(screen.getByRole("button", { name: "Сегодня" }));
  expect((await screen.findAllByRole("alert"))[0]?.textContent).toContain("только хозяин");
});
