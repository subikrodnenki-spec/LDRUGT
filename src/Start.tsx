import { App } from "./App";
import { waitForStart } from "./api";
import rabbit from "./assets/rabbit.png";
import { TitleBar } from "./components/TitleBar";
import { useLoaded } from "./useLoaded";

/** Заставка, пока программа готовится. Окно при этом уже можно двигать и закрыть. */
export function Start() {
  const start = useLoaded(waitForStart);
  if (start.state === "ready") return <App />;

  return (
    <>
      <header className="top" data-tauri-drag-region="deep">
        <TitleBar />
      </header>
      <main className="starting">
        <img src={rabbit} alt="" draggable={false} />
        {start.state === "failed" ? (
          <p role="alert">LDRUGT не запустился: {start.error}. Закройте его и откройте снова.</p>
        ) : (
          <div className="starting-note">
            <p role="status">Запускаю LDRUGT…</p>
            <progress aria-hidden="true" />
          </div>
        )}
      </main>
    </>
  );
}
