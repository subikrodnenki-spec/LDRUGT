import { useState } from "react";

import { getCatalogEntry, rateTranslation } from "../reportsApi";
import type { CatalogEntry } from "../sharingApi";
import { useAction } from "../useAction";
import { useQuery } from "../useQuery";
import { count } from "../words";

const STARS = [
  { value: 1, meaning: "играть нельзя" },
  { value: 2, meaning: "много ошибок" },
  { value: 3, meaning: "понять можно" },
  { value: 4, meaning: "хорошо" },
  { value: 5, meaning: "отлично" },
];

const Star = ({ full }: { full: boolean }) => (
  <svg viewBox="0 0 24 24" className={full ? "star full" : "star"} aria-hidden="true">
    <path d="m12 2.6 2.9 6 6.6.9-4.8 4.6 1.2 6.5-5.9-3.1-5.9 3.1 1.2-6.5L2.5 9.5l6.6-.9z" />
  </svg>
);

/** Средняя оценка перевода в каталоге. */
export function Score({ rating, votes }: { rating: number | null; votes: number }) {
  if (rating === null) return <p className="score">Оценок пока нет</p>;
  return (
    <p className="score">
      <Star full />
      <b>{rating.toLocaleString("ru", { maximumFractionDigits: 1 })}</b> из 5,{" "}
      {count(votes, "оценка", "оценки", "оценок")}
    </p>
  );
}

/** Звёзды, на которые можно нажать. Новая оценка видна сразу. */
export function Stars({ entry }: { entry: CatalogEntry }) {
  const [current, setCurrent] = useState(entry);
  const { pending, error, run } = useAction();
  return (
    <>
      <fieldset className="stars" disabled={pending}>
        <legend>
          {current.myStars === null
            ? "Поставьте оценку: по ней другие игроки найдут лучший перевод."
            : "Спасибо, ваша оценка учтена. Её можно изменить."}
        </legend>
        {STARS.map(({ value: stars, meaning }) => (
          <label key={stars} title={`${stars}: ${meaning}`}>
            <input
              type="radio"
              name={`stars-${entry.id}`}
              checked={current.myStars === stars}
              onChange={() => run(() => rateTranslation(entry.id, stars), setCurrent)}
            />
            <Star full={stars <= (current.myStars ?? 0)} />
            <span className="sr-only">{`${stars}, ${meaning}`}</span>
          </label>
        ))}
      </fieldset>
      <Score rating={current.rating} votes={current.votes} />
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
    </>
  );
}

/** Средняя оценка звёздами и почему свою поставить пока нельзя. */
export function ClosedStars({ entry }: { entry: CatalogEntry }) {
  return (
    <>
      <div className="stars closed" aria-hidden="true">
        {STARS.map(({ value }) => (
          <Star key={value} full={value <= Math.round(entry.rating ?? 0)} />
        ))}
      </div>
      <Score rating={entry.rating} votes={entry.votes} />
      <p>
        {entry.mine
          ? "Свой перевод оценить нельзя: оценки ставят другие игроки."
          : "Оценить можно будет, когда этот перевод встанет в вашу игру."}
      </p>
    </>
  );
}

/** Оценка перевода, который взят из каталога и стоит в игре. */
export function Rating({ entry }: { entry: string }) {
  const { value, error } = useQuery(entry, () => getCatalogEntry(entry));
  return (
    <section className="game-rating" aria-label="Оценка перевода">
      {error && <p>Оценить пока нельзя: {error}.</p>}
      {value && <Stars entry={value} />}
    </section>
  );
}
