import { useState } from "react";

interface Column {
  /** Полная подпись: «31 декабря». */
  name: string;
  /** Короткая, под осью. */
  mark: string;
  value: number;
}

interface Props {
  title: string;
  /** Что значат столбики. */
  note: string;
  columns: Column[];
  /** «5 человек» */
  say: (value: number) => string;
}

const MOST_MARKS = 7;

/** Ровное число не меньше самого высокого столбика; делится пополам без дроби. */
export function top(largest: number): number {
  if (largest <= 2) return 2;
  const power = 10 ** Math.floor(Math.log10(largest));
  const round = [1, 2, 4, 6, 8, 10].map((part) => part * power).find((value) => value >= largest);
  return round && round % 2 === 0 ? round : Math.ceil(largest / 2) * 2;
}

/** График одного числа по времени. Те же числа есть в таблице под графиками. */
export function Columns({ title, note, columns, say }: Props) {
  const [active, setActive] = useState<number | null>(null);
  const height = top(Math.max(0, ...columns.map((column) => column.value)));
  const every = Math.ceil(columns.length / MOST_MARKS);
  const shown = active === null ? null : columns[active];
  const place = active === null ? 0 : ((active + 0.5) / columns.length) * 100;

  return (
    <figure className="columns">
      <figcaption>
        <h2>{title}</h2>
        <p>{note}</p>
      </figcaption>
      <div className="plot" onPointerLeave={() => setActive(null)}>
        {[height, height / 2, 0].map((value) => (
          <span key={value} className="level" style={{ bottom: `${(value / height) * 100}%` }}>
            {value.toLocaleString("ru")}
          </span>
        ))}
        <div className="bars" aria-hidden="true">
          {columns.map((column, index) => (
            <div
              key={column.name}
              data-active={index === active || undefined}
              onPointerEnter={() => setActive(index)}
            >
              <i style={{ height: `${(column.value / height) * 100}%` }} />
              {index % every === 0 && <span>{column.mark}</span>}
            </div>
          ))}
        </div>
        {shown && (
          <p
            className="tip"
            role="status"
            style={{ left: `${place}%`, translate: `${-place}% 0` }}
          >
            <b>{say(shown.value)}</b> {shown.name}
          </p>
        )}
      </div>
    </figure>
  );
}
