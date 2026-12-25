/** «1 строка», «3 строки», «5 строк». */
export function count(value: number, one: string, few: string, many: string): string {
  const tens = value % 100;
  const units = value % 10;
  const word =
    units === 1 && tens !== 11
      ? one
      : units >= 2 && units <= 4 && (tens < 12 || tens > 14)
        ? few
        : many;
  return `${value.toLocaleString("ru")} ${word}`;
}

export const lines = (value: number) => count(value, "строка", "строки", "строк");

/** «23 декабря», а если год не нынешний, то «23 декабря 2025 г.» */
export function day(iso: string): string {
  const date = new Date(iso);
  const isThisYear = date.getFullYear() === new Date().getFullYear();
  return date.toLocaleDateString("ru", {
    day: "numeric",
    month: "long",
    year: isThisYear ? undefined : "numeric",
  });
}
