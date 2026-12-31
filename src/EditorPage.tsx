import { useState } from "react";

import { cancelLocalization, getGameDetails, startLocalization } from "./api";
import { Characters } from "./editor/Characters";
import { Glossary } from "./editor/Glossary";
import { Strings } from "./editor/Strings";
import { checkStrings, retranslateStrings } from "./editorApi";
import { useAction } from "./useAction";
import { useJob } from "./useJob";
import { useLoaded } from "./useLoaded";
import { useKept } from "./visits";
import { lines } from "./words";

const TABS = [
  { name: "strings", title: "Строки" },
  { name: "glossary", title: "Словарь" },
  { name: "characters", title: "Персонажи" },
] as const;

type Tab = (typeof TABS)[number]["name"];

/** Правка готового перевода одной игры. */
export function EditorPage({ id, onBack }: { id: string; onBack: () => void }) {
  const opened = useLoaded(async () => {
    const details = await getGameDetails(id);
    await checkStrings(id);
    return details;
  });
  const [tab, setTab] = useKept<Tab>("tab", "strings");
  // Растёт, когда строки меняются не из таблицы: она читает их заново.
  const [revision, setRevision] = useState(0);
  // Есть ли правки, которых ещё нет в игре, и поставились ли они только что.
  const [touched, setTouched] = useState(false);
  const [applied, setApplied] = useState(false);
  const refresh = () => setRevision((value) => value + 1);
  const { pending, error, run } = useAction();
  const retranslation = useJob(id, "retranslate", () => {
    refresh();
    setTouched(true);
  });
  const installation = useJob(id, "install", () => {
    setTouched(false);
    setApplied(true);
  });

  if (opened.state !== "ready") {
    return (
      <main className="page">
        {opened.state === "loading" ? (
          <p role="status">Открываю перевод…</p>
        ) : (
          <p className="problem" role="alert">
            Перевод не открылся: {opened.error}
          </p>
        )}
      </main>
    );
  }

  const { game, report, cleared } = opened.value;
  const running = [retranslation, installation].find((job) => job?.kind === "running");
  const busy = pending || running !== undefined;
  const retranslate = (strings: string[]) => run(() => retranslateStrings(id, strings));

  return (
    <main className="page editor">
      <header className="editor-head">
        <div>
          <h1>Редактор перевода</h1>
          <p>
            {game.title}. Правка сохраняется сразу и запоминается для всех игр. В саму игру правки попадут, когда
            вы нажмёте «Поставить правки в игру».
          </p>
        </div>
        <div className="actions">
          <button type="button" onClick={onBack}>
            К игре
          </button>
          {game.translatedAt && !cleared && (
            <button
              type="button"
              className={touched ? "primary" : undefined}
              disabled={busy}
              onClick={() => run(() => startLocalization(id, report.support.mode === "plugin", true))}
            >
              Поставить правки в игру
            </button>
          )}
        </div>
      </header>

      {running?.kind === "running" && (
        <div className="editor-job" role="status">
          <span>
            {running === retranslation ? "Перевожу заново" : "Ставлю правки"}
            {running.progress && running.progress.total > 0
              ? `: ${running.progress.done.toLocaleString("ru")} из ${running.progress.total.toLocaleString("ru")}`
              : "…"}
          </span>
          <button type="button" onClick={() => run(cancelLocalization)}>
            Отменить
          </button>
        </div>
      )}
      {applied && installation?.kind === "completed" && !touched && (
        <p className="working" role="status">
          Правки в игре: стоит {lines(installation.summary.fromMemory)} перевода.
        </p>
      )}
      {retranslation?.kind === "retranslated" && (
        <p role="status">
          Заново переведено: {lines(retranslation.result.changed)} из{" "}
          {retranslation.result.total.toLocaleString("ru")}.
          {retranslation.result.changed < retranslation.result.total &&
            " Для остальных модель не нашла другого варианта."}
          {retranslation.result.reviewed > 0 &&
            ` Проверенные вами (${retranslation.result.reviewed}) не изменились.`}
        </p>
      )}
      {[retranslation, installation].map(
        (job, index) =>
          job?.kind === "failed" && (
            <p key={index === 0 ? "retranslate" : "install"} className="problem" role="alert">
              Не получилось: {job.reason}
            </p>
          ),
      )}
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}

      <nav className="switch" aria-label="Редактор">
        {TABS.map(({ name, title }) => (
          <button
            key={name}
            type="button"
            aria-current={tab === name ? "page" : undefined}
            onClick={() => setTab(name)}
          >
            {title}
          </button>
        ))}
      </nav>
      {tab === "strings" && (
        <Strings
          gameId={id}
          revision={revision}
          busy={busy}
          onRetranslate={retranslate}
          onEdited={() => setTouched(true)}
        />
      )}
      {tab === "glossary" && <Glossary gameId={id} busy={busy} onRetranslate={retranslate} />}
      {tab === "characters" && <Characters gameId={id} busy={busy} onRetranslate={retranslate} />}
    </main>
  );
}
