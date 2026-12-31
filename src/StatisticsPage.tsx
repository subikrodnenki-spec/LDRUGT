import { useEffect, useState } from "react";

import { Columns } from "./components/Columns";
import { Pager } from "./components/Pager";
import { ENGINE_NAMES } from "./engines";
import {
  barMark,
  barName,
  CHOICES,
  type Choice,
  dateField,
  type Dates,
  periodOf,
  stepOf,
} from "./periods";
import {
  FEED_PAGE,
  getFeed,
  getStatistics,
  type Group,
  type Happened,
  type Period,
  type Statistics,
  type Step,
} from "./statisticsApi";
import { useQuery } from "./useQuery";
import { useKept } from "./visits";
import { count, lines } from "./words";

/** Так часто числа на странице обновляются сами. */
const REFRESH = 60_000;

const people = (value: number) => count(value, "человек", "человека", "человек");
const games = (value: number) => count(value, "игра", "игры", "игр");
const moment = (iso: string) =>
  new Date(iso).toLocaleString("ru", {
    day: "numeric",
    month: "long",
    hour: "2-digit",
    minute: "2-digit",
  });

/** Сколько людей в программе и что они делают. Страницу видит только хозяин каталога. */
export function StatisticsPage() {
  const [choice, setChoice] = useKept<Choice>("choice", "week");
  const [dates, setDates] = useKept<Dates>("dates", {
    first: dateField(new Date()),
    last: dateField(new Date()),
  });
  const [since, setSince] = useKept<string | null>("since", null);
  const [now, setNow] = useState(() => new Date());
  const period = periodOf(choice, dates, now);

  useEffect(() => {
    const timer = setInterval(() => setNow(new Date()), REFRESH);
    return () => clearInterval(timer);
  }, []);

  return (
    <main className="page">
      <div>
        <h1>Статистика</h1>
        <p>
          Её видите только вы. Считаются люди с версией 0.1.8 и новее, у которых есть интернет. Один
          человек на двух компьютерах считается за двоих.
        </p>
      </div>
      <div className="periods filters" role="group" aria-label="За какое время">
        <div className="switch">
          {CHOICES.map(({ name, title }) => (
            <button
              key={name}
              type="button"
              aria-pressed={name === choice}
              onClick={() => setChoice(name)}
            >
              {title}
            </button>
          ))}
        </div>
        {choice === "own" && (
          <>
            <label>
              с{" "}
              <input
                type="date"
                value={dates.first}
                onChange={(event) => setDates({ ...dates, first: event.target.value })}
              />
            </label>
            <label>
              по{" "}
              <input
                type="date"
                value={dates.last}
                onChange={(event) => setDates({ ...dates, last: event.target.value })}
              />
            </label>
          </>
        )}
      </div>
      {period ? (
        <Shown
          period={period}
          step={stepOf(period, since)}
          tick={now.getTime()}
          onSince={(found) => found !== since && setSince(found)}
        />
      ) : (
        <p className="problem" role="alert">
          Выберите обе даты: первая не может быть позже второй.
        </p>
      )}
    </main>
  );
}

interface ShownProps {
  period: Period;
  step: Step;
  /** Меняется, когда пора спросить сервер ещё раз. */
  tick: number;
  onSince: (since: string | null) => void;
}

function Shown({ period, step, tick, onSince }: ShownProps) {
  const loaded = useQuery(JSON.stringify([period, step, tick]), async () => {
    const statistics = await getStatistics(period, step);
    onSince(statistics.since);
    return { statistics, step };
  });

  if (loaded.error) {
    return (
      <>
        <p className="problem" role="alert">
          {loaded.error}
        </p>
        <div className="actions">
          <button type="button" onClick={loaded.reload}>
            Попробовать ещё раз
          </button>
        </div>
      </>
    );
  }
  if (!loaded.value) return <p role="status">Считаю…</p>;
  return (
    <>
      <Numbers statistics={loaded.value.statistics} />
      <Charts statistics={loaded.value.statistics} step={loaded.value.step} />
      <Journal key={JSON.stringify(period)} period={period} tick={tick} />
    </>
  );
}

function Numbers({ statistics }: { statistics: Statistics }) {
  const { peak } = statistics;
  return (
    <>
      <p className="online">
        Сейчас в программе <b>{people(statistics.online)}</b>. Всего за всё время:{" "}
        {people(statistics.peopleEver)}.
      </p>
      <dl className="totals">
        <div>
          <dt>Уникальных людей</dt>
          <dd>{statistics.people.toLocaleString("ru")}</dd>
          <dd>новых: {statistics.newcomers.toLocaleString("ru")}</dd>
        </div>
        <div>
          <dt>Пиковый онлайн</dt>
          <dd>{(peak?.people ?? 0).toLocaleString("ru")}</dd>
          <dd>{peak ? moment(peak.at) : "никого не было"}</dd>
        </div>
        <div>
          <dt>Перевели игр</dt>
          <dd>{statistics.translated.toLocaleString("ru")}</dd>
          <dd>сами, на своём компьютере</dd>
        </div>
        <div>
          <dt>Поставили готовый перевод</dt>
          <dd>{statistics.taken.toLocaleString("ru")}</dd>
          <dd>из каталога или файлом</dd>
        </div>
      </dl>
    </>
  );
}

function Charts({ statistics, step }: { statistics: Statistics; step: Step }) {
  const columns = (value: "people" | "peak" | "games") =>
    statistics.bars.map((bar) => ({
      name: barName(bar.at, step),
      mark: barMark(bar.at, step),
      value: bar[value],
    }));
  const each = { hour: "час", day: "день", week: "неделю", month: "месяц" }[step];
  return (
    <>
      <div className="charts">
        <Columns
          title="Люди"
          note={`Сколько разных людей за ${each}`}
          columns={columns("people")}
          say={people}
        />
        <Columns
          title="Пиковый онлайн"
          note={`Больше всего людей одновременно за ${each}`}
          columns={columns("peak")}
          say={people}
        />
        <Columns
          title="Игры"
          note={`Перевели или поставили готовый перевод за ${each}`}
          columns={columns("games")}
          say={games}
        />
      </div>
      <details className="numbers">
        <summary>Те же числа таблицей и версии программы</summary>
        <div>
          <table>
            <thead>
              <tr>
                <th>Время</th>
                <th>Люди</th>
                <th>Пик</th>
                <th>Игры</th>
              </tr>
            </thead>
            <tbody>
              {statistics.bars.map((bar) => (
                <tr key={bar.at}>
                  <td>{barName(bar.at, step)}</td>
                  <td>{bar.people.toLocaleString("ru")}</td>
                  <td>{bar.peak.toLocaleString("ru")}</td>
                  <td>{bar.games.toLocaleString("ru")}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <table>
            <thead>
              <tr>
                <th>Версия</th>
                <th>Люди</th>
              </tr>
            </thead>
            <tbody>
              {statistics.versions.map((used) => (
                <tr key={used.version}>
                  <td>{used.version}</td>
                  <td>{used.people.toLocaleString("ru")}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>
    </>
  );
}

const GROUPS: { group: Group | null; title: string }[] = [
  { group: null, title: "Всё" },
  { group: "games", title: "Игры" },
  { group: "people", title: "Новые люди" },
  { group: "catalog", title: "Каталог и жалобы" },
];

const DEEDS: Record<Happened["kind"], string> = {
  translated: "Перевели игру",
  taken: "Поставили готовый перевод",
  updated: "Обновили перевод",
  restored: "Вернули оригинал",
  joined: "Новый человек открыл программу",
  published: "Выложили перевод в каталог",
  reported: "Пожаловались",
};

function Journal({ period, tick }: { period: Period; tick: number }) {
  const [group, setGroup] = useKept<Group | null>("group", null);
  const [offset, setOffset] = useState(0);
  const feed = useQuery(JSON.stringify([group, offset, tick]), () =>
    getFeed(period, group, offset),
  );
  const page = feed.error ? null : feed.value;
  return (
    <section className="journal">
      <h2>Что и когда делали</h2>
      <div className="switch" role="group" aria-label="Что показать">
        {GROUPS.map((shown) => (
          <button
            key={shown.title}
            type="button"
            aria-pressed={shown.group === group}
            onClick={() => {
              setGroup(shown.group);
              setOffset(0);
            }}
          >
            {shown.title}
          </button>
        ))}
      </div>
      {feed.error && (
        <p className="problem" role="alert">
          {feed.error}
        </p>
      )}
      {page?.total === 0 && <p>За это время ничего не было.</p>}
      {page && (
        <ul>
          {page.rows.map((row, index) => (
            <li key={`${row.at} ${index}`}>
              <time dateTime={row.at}>{moment(row.at)}</time>
              <span>{DEEDS[row.kind]}</span>
              <span>{about(row)}</span>
            </li>
          ))}
        </ul>
      )}
      {page && <Pager offset={offset} size={FEED_PAGE} total={page.total} onMove={setOffset} />}
    </section>
  );
}

/** «ULTRAKILL, Unity, 2 100 строк» */
function about({ engine, title, lines: size }: Happened): string {
  if (!engine) return "";
  return [title ?? "Игра не из Steam", ENGINE_NAMES[engine], size ? lines(size) : ""]
    .filter(Boolean)
    .join(", ");
}
