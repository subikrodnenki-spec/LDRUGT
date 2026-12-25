import { createContext, type ReactNode, useContext, useLayoutEffect, useState } from "react";

/** Сколько экранов помнят кнопки «Назад» и «Вперёд». */
const LONGEST = 50;
/** Сколько ждать, пока экран загрузится и снова станет длинным, мс. */
const PATIENCE = 4000;

/** Открытый экран и всё, что нужно, чтобы вернуться на то же место. */
interface Visit<S> {
  id: number;
  screen: S;
  scroll: number;
  /** Поиск, страница списка и другое, что выбрал пользователь. */
  kept: Map<string, unknown>;
}

const Kept = createContext<Map<string, unknown>>(new Map());

let next = 0;
const visit = <S,>(screen: S): Visit<S> => ({ id: next++, screen, scroll: 0, kept: new Map() });
const same = (left: unknown, right: unknown) => JSON.stringify(left) === JSON.stringify(right);

/** Прокручивается только середина окна, шапка и нижняя полоса стоят на месте. */
const SCREEN = "screen";
const scroller = () => document.getElementById(SCREEN) ?? document.documentElement;

/** Экраны, которые пользователь открывал, по порядку, и какой из них виден. */
export function useVisits<S>(first: S) {
  const [{ visits, at }, setHistory] = useState(() => ({ visits: [visit(first)], at: 0 }));
  const current = visits[at] as Visit<S>;

  /** Показывает экран, запомнив, докуда был прокручен нынешний. */
  const show = (all: Visit<S>[], index: number) => {
    current.scroll = scroller().scrollTop;
    setHistory({ visits: all, at: index });
  };
  const move = (step: number) => () => {
    if (visits[at + step]) show(visits, at + step);
  };
  return {
    current,
    canGoBack: at > 0,
    canGoForward: at < visits.length - 1,
    back: move(-1),
    forward: move(1),
    open: (screen: S) => {
      if (same(screen, current.screen)) {
        scroller().scrollTop = 0;
        return;
      }
      const all = [...visits.slice(0, at + 1), visit(screen)].slice(-LONGEST);
      show(all, all.length - 1);
    },
    /** Открывает экран вместо нынешнего: «Назад» его пропустит. */
    replace: (screen: S) => show([...visits.slice(0, at), visit(screen)], at),
  };
}

/** Показывает экран и прокручивает его туда, где его оставили. */
export function VisitView<S>({ visit, children }: { visit: Visit<S>; children: ReactNode }) {
  useLayoutEffect(() => {
    const page = scroller();
    // Чтобы страницу сразу можно было листать клавишами.
    page.focus({ preventScroll: true });
    page.scrollTop = visit.scroll;
    if (visit.scroll === 0) return;
    // Список ещё загружается, и прокрутить его пока некуда.
    const stop = () => {
      observer.disconnect();
      clearTimeout(timer);
      for (const name of ACTIONS) removeEventListener(name, stop);
    };
    const observer = new ResizeObserver(() => {
      page.scrollTop = visit.scroll;
      if (Math.abs(page.scrollTop - visit.scroll) < 2) stop();
    });
    const timer = setTimeout(stop, PATIENCE);
    for (const name of ACTIONS) addEventListener(name, stop, { passive: true });
    if (page.firstElementChild) observer.observe(page.firstElementChild);
    return stop;
  }, [visit]);

  return (
    <Kept.Provider value={visit.kept}>
      <div id={SCREEN} className="screen" tabIndex={-1}>
        <div>{children}</div>
      </div>
    </Kept.Provider>
  );
}

/** Пользователь начал действовать сам: прокрутка ему больше не помогает. */
const ACTIONS = ["wheel", "keydown", "pointerdown"] as const;

/** То же, что `useState`, но значение сохранится, если вернуться «Назад» или «Вперёд». */
export function useKept<T>(name: string, initial: T) {
  const kept = useContext(Kept);
  const [value, setValue] = useState<T>(() => (kept.has(name) ? (kept.get(name) as T) : initial));
  const set = (changed: T) => {
    kept.set(name, changed);
    setValue(changed);
  };
  return [value, set] as const;
}
