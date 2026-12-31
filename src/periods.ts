import type { Period, Step } from "./statisticsApi";

/** Готовые периоды и «свои даты». */
export type Choice = "today" | "yesterday" | "week" | "month" | "quarter" | "all" | "own";

export const CHOICES: { name: Choice; title: string }[] = [
  { name: "today", title: "Сегодня" },
  { name: "yesterday", title: "Вчера" },
  { name: "week", title: "7 дней" },
  { name: "month", title: "30 дней" },
  { name: "quarter", title: "90 дней" },
  { name: "all", title: "Всё время" },
  { name: "own", title: "Свои даты" },
];

/** Свои даты так, как их отдаёт поле выбора даты: «2026-12-31». */
export interface Dates {
  first: string;
  last: string;
}

const DAY = 24 * 60 * 60 * 1000;

/** Начало дня по часам компьютера: через `days` дней после дня `date`. */
const midnight = (date: Date, days = 0) =>
  new Date(date.getFullYear(), date.getMonth(), date.getDate() + days);

export const dateField = (date: Date) =>
  [date.getFullYear(), date.getMonth() + 1, date.getDate()]
    .map((part) => String(part).padStart(2, "0"))
    .join("-");

/** null, если свои даты ещё не выбраны или перепутаны местами. */
export function periodOf(choice: Choice, dates: Dates, now: Date): Period | null {
  const between = (from: Date, to: Date) => ({ from: from.toISOString(), to: to.toISOString() });
  const lastDays = (days: number) => between(midnight(now, 1 - days), midnight(now, 1));
  switch (choice) {
    case "today":
      return lastDays(1);
    case "yesterday":
      return between(midnight(now, -1), midnight(now));
    case "week":
      return lastDays(7);
    case "month":
      return lastDays(30);
    case "quarter":
      return lastDays(90);
    case "all":
      return { from: null, to: midnight(now, 1).toISOString() };
    case "own": {
      const first = new Date(`${dates.first}T00:00`);
      const last = new Date(`${dates.last}T00:00`);
      if (!(first <= last)) return null;
      return between(first, midnight(last, 1));
    }
  }
}

/** Столбиков должно быть не слишком много и не слишком мало. */
export function stepOf({ from, to }: Period, since: string | null): Step {
  const start = from ?? since;
  // Начало неизвестно: месяцев точно хватит на любой срок.
  const days = start ? (Date.parse(to) - Date.parse(start)) / DAY : Infinity;
  if (days <= 2.1) return "hour";
  if (days <= 92) return "day";
  return days <= 730 ? "week" : "month";
}

/** Подпись столбика. `at`: местное время без пояса. */
export function barName(at: string, step: Step): string {
  const date = new Date(at);
  if (step === "hour") {
    const next = String((date.getHours() + 1) % 24).padStart(2, "0");
    return `${date.toLocaleDateString("ru", { day: "numeric", month: "long" })}, ${at.slice(11)}–${next}:00`;
  }
  if (step === "month") return date.toLocaleDateString("ru", { month: "long", year: "numeric" });
  const day = date.toLocaleDateString("ru", { day: "numeric", month: "long" });
  return step === "week" ? `неделя с ${day}` : day;
}

/** Короткая подпись под осью. */
export function barMark(at: string, step: Step): string {
  if (step === "hour") return at.slice(11);
  return new Date(at).toLocaleDateString(
    "ru",
    step === "month" ? { month: "short", year: "2-digit" } : { day: "numeric", month: "short" },
  );
}
