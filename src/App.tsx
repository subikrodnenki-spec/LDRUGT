import { useEffect, useRef } from "react";

import { CatalogPage } from "./CatalogPage";
import { EditorPage } from "./EditorPage";
import { GamePage } from "./GamePage";
import { HomePage } from "./HomePage";
import { InboxPage } from "./InboxPage";
import { LibraryPage } from "./LibraryPage";
import { MemoryPage } from "./MemoryPage";
import { ModelsPage } from "./ModelsPage";
import { ScanPage } from "./ScanPage";
import { StatisticsPage } from "./StatisticsPage";
import { AnswerNotice } from "./components/AnswerNotice";
import { Icon } from "./components/Icon";
import { StatusBar } from "./components/StatusBar";
import { TitleBar } from "./components/TitleBar";
import { UpdateNotice } from "./components/UpdateNotice";
import { useVisits, VisitView } from "./visits";

type Screen =
  | { name: "home" }
  | { name: "library" }
  | { name: "catalog" }
  | { name: "inbox" }
  | { name: "statistics" }
  | { name: "memory" }
  | { name: "models" }
  | { name: "scan"; path: string }
  | { name: "game"; id: string }
  | { name: "editor"; id: string };

const TABS: { screen: Screen; title: string }[] = [
  { screen: { name: "home" }, title: "Главная" },
  { screen: { name: "library" }, title: "Библиотека" },
  { screen: { name: "catalog" }, title: "Каталог" },
  { screen: { name: "memory" }, title: "Память" },
  { screen: { name: "models" }, title: "Модели" },
];

/** Какая вкладка подсвечена, когда открыт экран. */
const SECTION: Record<Screen["name"], Screen["name"]> = {
  home: "home",
  library: "library",
  catalog: "catalog",
  inbox: "catalog",
  statistics: "catalog",
  memory: "memory",
  models: "models",
  scan: "home",
  game: "library",
  editor: "library",
};

/** Боковые кнопки мыши. */
const MOUSE_BACK = 3;
const MOUSE_FORWARD = 4;

export function App() {
  const { current, canGoBack, canGoForward, open, replace, back, forward } = useVisits<Screen>({
    name: "home",
  });
  const { screen } = current;
  const openGame = (id: string) => open({ name: "game", id });
  const goHome = () => open({ name: "home" });
  const openModels = () => open({ name: "models" });
  const scan = (path: string) => open({ name: "scan", path });

  const latest = useRef({ back, forward });
  latest.current = { back, forward };
  useEffect(() => {
    const onMouse = (event: MouseEvent) => {
      if (event.button === MOUSE_BACK) latest.current.back();
      if (event.button === MOUSE_FORWARD) latest.current.forward();
    };
    const onKey = (event: KeyboardEvent) => {
      if (!event.altKey || (event.key !== "ArrowLeft" && event.key !== "ArrowRight")) return;
      event.preventDefault();
      if (event.key === "ArrowLeft") latest.current.back();
      else latest.current.forward();
    };
    addEventListener("mouseup", onMouse);
    addEventListener("keydown", onKey);
    return () => {
      removeEventListener("mouseup", onMouse);
      removeEventListener("keydown", onKey);
    };
  }, []);

  return (
    <>
      <header className="top" data-tauri-drag-region="deep">
        <TitleBar>
          <nav className="tabs" aria-label="Разделы">
            <Arrow title="Назад" disabled={!canGoBack} onClick={back} />
            <Arrow title="Вперёд" disabled={!canGoForward} onClick={forward} />
            {TABS.map((tab) => (
              <button
                key={tab.title}
                type="button"
                aria-current={SECTION[screen.name] === tab.screen.name ? "page" : undefined}
                onClick={() => open(tab.screen)}
              >
                {tab.title}
              </button>
            ))}
          </nav>
        </TitleBar>
      </header>
      <UpdateNotice />
      <AnswerNotice />
      <VisitView key={current.id} visit={current}>
        {screen.name === "home" && (
          <HomePage onPick={scan} onOpen={openGame} onModels={openModels} />
        )}
        {screen.name === "library" && <LibraryPage onOpen={openGame} onAdd={goHome} />}
        {screen.name === "catalog" && (
          <CatalogPage
            onOpen={openGame}
            onInbox={() => open({ name: "inbox" })}
            onStatistics={() => open({ name: "statistics" })}
          />
        )}
        {screen.name === "inbox" && <InboxPage />}
        {screen.name === "statistics" && <StatisticsPage />}
        {screen.name === "memory" && <MemoryPage onOpen={openGame} />}
        {screen.name === "models" && <ModelsPage />}
        {screen.name === "scan" && (
          <ScanPage
            path={screen.path}
            onBack={back}
            onFound={(id) => replace({ name: "game", id })}
          />
        )}
        {screen.name === "game" && (
          <GamePage id={screen.id} onEdit={() => open({ name: "editor", id: screen.id })} />
        )}
        {screen.name === "editor" && <EditorPage id={screen.id} onBack={back} />}
      </VisitView>
      <StatusBar onPick={scan} onOpen={openGame} onModels={openModels} />
    </>
  );
}

interface ArrowProps {
  title: "Назад" | "Вперёд";
  disabled: boolean;
  onClick: () => void;
}

/** Стрелка в верхней полосе, как в Steam. */
function Arrow({ title, disabled, onClick }: ArrowProps) {
  return (
    <button
      type="button"
      className="arrow"
      aria-label={title}
      title={title}
      disabled={disabled}
      onClick={onClick}
    >
      <Icon name={title === "Назад" ? "back" : "forward"} />
    </button>
  );
}
