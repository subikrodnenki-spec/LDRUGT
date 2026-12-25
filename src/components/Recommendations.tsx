import type { ReactNode } from "react";

import { type CatalogRow, getRecommendations } from "../sharingApi";
import { useLoaded } from "../useLoaded";
import { lines } from "../words";
import { Cover } from "./Cover";
import { Score } from "./Rating";

interface Props {
  cover: (row: CatalogRow) => string | null;
  actions: (row: CatalogRow) => ReactNode;
}

/** Переводы игр, похожих на те, в которые пользователь играет чаще всего. */
export function Recommendations({ cover, actions }: Props) {
  const found = useLoaded(getRecommendations);

  // Если каталог недоступен, об этом уже сказано ниже.
  if (found.state !== "ready" || found.value.likes.length === 0) return null;
  const { likes, rows } = found.value;
  return (
    <section className="recommendations" aria-labelledby="recommended">
      <div>
        <h2 id="recommended">Вам может понравиться</h2>
        <p>
          Судя по времени в Steam, вам ближе всего: {likes.join(", ").toLowerCase()}.
          {rows.length === 0 &&
            " Переводов похожих игр в каталоге пока нет. Когда они появятся, вы увидите их здесь."}
        </p>
      </div>
      {rows.length > 0 && (
        <ul className="recommended">
          {rows.map((row) => (
            <li key={row.id}>
              <Cover src={cover(row)} title={row.title} shape="wide" />
              <h3>{row.title}</h3>
              <p>Похоже на ваши игры: {row.tags.join(", ").toLowerCase()}</p>
              <Score rating={row.rating} votes={row.votes} />
              <p>
                {lines(row.lines)}
                {row.downloads === 0 && ". Новый перевод, его ещё никто не скачивал"}
              </p>
              <div className="actions">{actions(row)}</div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
