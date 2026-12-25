import { type CSSProperties, useState } from "react";

interface Props {
  /** null, если картинки точно нет. */
  src: string | null;
  title: string;
  shape?: "portrait" | "wide";
}

/** Обложка игры. Если картинки нет, рисуется своя, в рамке игрового меню. */
export function Cover({ src, title, shape = "portrait" }: Props) {
  const [failed, setFailed] = useState<string | null>(null);
  if (src === null || failed === src) {
    return (
      <span className={`cover cover-${shape} cover-drawn`} style={tint(title)} aria-hidden="true">
        <span>{title}</span>
      </span>
    );
  }
  return (
    <img
      className={`cover cover-${shape}`}
      src={src}
      alt=""
      loading="lazy"
      draggable={false}
      onError={() => setFailed(src)}
    />
  );
}

/** У каждой игры свой цвет, и он не меняется от запуска к запуску. */
export function tint(title: string): CSSProperties {
  let sum = 0;
  for (const letter of title) sum = (sum * 31 + (letter.codePointAt(0) ?? 0)) % 360;
  return { "--hue": sum } as CSSProperties;
}
