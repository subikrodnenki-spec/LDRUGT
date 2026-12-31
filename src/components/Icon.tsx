/** Рисунки значков на поле 24 на 24. */
const PATHS = {
  back: "M15 5l-7 7 7 7",
  forward: "M9 5l7 7-7 7",
  search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM16.2 16.2 20.5 20.5",
  folder: "M3.5 6.5h6l2 2.5h9v9.5h-17z",
  file: "M6 3.5h8l4 4v13H6zM14 3.5v4h4",
  plus: "M12 5v14M5 12h14",
  chip: "M7 7h10v10H7zM10 3.5V7M14 3.5V7M10 17v3.5M14 17v3.5M3.5 10H7M3.5 14H7M17 10h3.5M17 14h3.5",
  edit: "M5 19l1-4L16.5 4.5l3 3L9 18z",
  refresh: "M19 12a7 7 0 1 1-2-5M19 4v4h-4",
  share: "M12 15V4M8 7.5L12 3.5l4 4M5 13v7h14v-7",
  flag: "M6 21V4h11l-2 4 2 4H6",
  undo: "M8 5L4 9l4 4M4 9h10a5.5 5.5 0 0 1 0 11h-3",
  image: "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4",
  download: "M12 4v11M8 11l4 4 4-4M5 20h14",
  trash: "M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13M10.5 11v5M13.5 11v5",
  check: "M5 12.5l4.5 4.5L19 7.5",
} as const;

export type IconName = keyof typeof PATHS;

/** Значок рядом с надписью. Сам по себе он ничего не сообщает. */
export function Icon({ name }: { name: IconName }) {
  return (
    <svg className="icon" viewBox="0 0 24 24" aria-hidden="true">
      <path d={PATHS[name]} />
    </svg>
  );
}

/** Треугольник на кнопке «Играть». */
export function PlayIcon() {
  return (
    <svg className="play-icon" viewBox="0 0 16 16" aria-hidden="true">
      <path d="M3 1.5v13l11-6.5z" />
    </svg>
  );
}
