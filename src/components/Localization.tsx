import { type ReactNode, useState } from "react";

import {
  cancelLocalization,
  finishEarly,
  type Changes,
  type Game,
  type GameUpdate,
  type Gender,
  getGameUpdate,
  getModelStatus,
  type Job,
  type JobState,
  type JobStatus,
  launchGame,
  type Progress,
  type Restored,
  type ScanReport,
  startLocalization,
  type Summary,
  uninstallTranslation,
} from "../api";
import type { Shared } from "../sharingApi";
import { useJob } from "../useJob";
import { useLoaded } from "../useLoaded";
import { count, day, lines } from "../words";
import { ActionTile, ActionTiles } from "./ActionTile";
import { GameBar } from "./GameBar";
import { Hero } from "./Hero";
import { PlayIcon } from "./Icon";
import { ModGuide, ModTerms } from "./Mod";
import { ReportProblem } from "./ReportProblem";
import { Verdict } from "./Verdict";

interface Props {
  game: Game;
  report: ScanReport;
  hero: Gender | null;
  /** Загруженный перевод другого игрока. */
  shared: Shared | null;
  /** Сколько строк осталось без перевода. */
  untranslated: number;
  /** Переводы игры стёрты из памяти. */
  cleared: boolean;
  /** Задача, которая была до чтения этих сведений. */
  jobBefore: Job | null;
  /** Оценка перевода, если его уже можно оценить. */
  rating: ReactNode;
  onChanged: () => void;
  onEdit: () => void;
  /** Обмен переводом. */
  children: ReactNode;
}

/** В этих файлах перевод записан на место английского текста. */
const IN_PLACE_OF_ENGLISH = [
  "rpg_maker_language_table",
  "rpg_maker_message_table",
  "unreal_archive",
  "unreal_text",
  "game_maker_table",
  "game_maker_language",
  "game_maker_data",
];

/** Русификация игры и возврат оригинала. */
export function Localization({
  game,
  report,
  hero,
  shared,
  untranslated,
  cleared,
  jobBefore,
  rating,
  onChanged,
  onEdit,
  children,
}: Props) {
  const job = useJob(game.id, "install", onChanged, jobBefore);
  const model = useLoaded(getModelStatus);
  const check = useLoaded(() =>
    game.translatedAt ? getGameUpdate(game.id) : Promise.resolve<GameUpdate | null>(null),
  );
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [restored, setRestored] = useState<Restored | null>(null);
  const [modAccepted, setModAccepted] = useState(false);

  const usesMod = report.support.mode === "plugin";

  const run = <T,>(action: () => Promise<T>, done?: (result: T) => void) => {
    setPending(true);
    setError(null);
    action()
      .then(done, (reason: unknown) => setError(String(reason)))
      .finally(() => setPending(false));
  };
  const restore = () =>
    run(
      () => uninstallTranslation(game.id),
      (result) => {
        if (result.leftAlone.length > 0 || result.keptLoader) setRestored(result);
        else onChanged();
      },
    );

  if (job?.kind === "running") {
    return (
      <Running
        title={game.title}
        usesMod={usesMod}
        progress={job.progress}
        onCancel={() => run(cancelLocalization)}
        onEnough={() => run(finishEarly)}
      >
        <ActionTiles>
          {children}
          <ReportProblem gameId={game.id} />
        </ActionTiles>
      </Running>
    );
  }

  const modelError = model.state === "ready" ? model.value.error : null;
  // Чужой перевод уже готов, поэтому поставить его можно и без модели.
  const withoutModel = shared !== null && modelError !== null;
  const start = (accepted: boolean) =>
    run(() => startLocalization(game.id, accepted, withoutModel));
  const translated = game.translatedAt !== null && restored === null;
  // Если проверить не вышло, причина уже в журнале, а играть это не мешает.
  const update = translated && check.state === "ready" && check.value?.updated ? check.value : null;
  const lost = translated && check.state === "ready" ? (check.value?.lost ?? null) : null;
  const canRenew = update !== null && update.blocked === null;
  const waiting =
    shared !== null && (!translated || shared.importedAt > (game.translatedAt ?? ""));
  // Память очищена, а убрать перевод из игры не вышло: её переводят как впервые.
  const canRedo = translated && cleared && !update && !lost && !waiting;
  // Чужой перевод ставится сразу, а чего в нём нет, переводит программа.
  const canFinish =
    translated && !canRedo && !usesMod && !update && !lost && !waiting && shared !== null && untranslated > 0;
  const replacesEnglish = report.textResources.some(
    (r) => IN_PLACE_OF_ENGLISH.includes(r.format),
  );
  const translate = (
    <button
      type="button"
      className="primary"
      disabled={pending || (modelError !== null && !withoutModel) || (usesMod && !modAccepted)}
      onClick={() => start(modAccepted)}
    >
      Русифицировать
    </button>
  );
  const tiles = (
    <ActionTiles>
      <ActionTile icon="edit" title="Исправить перевод" onClick={onEdit}>
        Фразы, словарь и имена
      </ActionTile>
      {translated && !update && !lost && !canRedo && !canFinish && (
        <ActionTile
          icon="refresh"
          title="Обновить перевод"
          disabled={pending || (!usesMod && modelError !== null)}
          onClick={() => run(() => startLocalization(game.id, true))}
        >
          После новой версии LDRUGT. Ваши правки останутся
        </ActionTile>
      )}
      {children}
      <ReportProblem gameId={game.id} />
      {translated && (
        <ActionTile icon="undo" title="Вернуть оригинал" disabled={pending} onClick={restore}>
          Убрать перевод из игры
        </ActionTile>
      )}
    </ActionTiles>
  );
  return (
    <>
      <GameBar
        title={game.title}
        status={
          <p className={translated && !canRedo ? "ready" : undefined}>
            {translated && game.translatedAt
              ? canRedo
                ? "Перевод очищен"
                : `На русском с ${day(game.translatedAt)}`
              : "Ещё не переведена"}
          </p>
        }
      >
        {translated ? (
          <>
            {canRenew && (
              <button
                type="button"
                className="primary"
                disabled={pending || (modelError !== null && !withoutModel)}
                onClick={() => start(true)}
              >
                Перевести новое
              </button>
            )}
            {lost === "translation" && (
              <button
                type="button"
                className="primary"
                disabled={pending || (modelError !== null && !withoutModel)}
                onClick={() => start(true)}
              >
                Поставить перевод снова
              </button>
            )}
            {!canRedo && (
              <button
                type="button"
                className="play"
                disabled={pending || lost === "game"}
                onClick={() => run(() => launchGame(game.id))}
              >
                <PlayIcon />
                Играть
              </button>
            )}
            {waiting && (
              <button type="button" disabled={pending} onClick={() => start(true)}>
                Поставить загруженный перевод
              </button>
            )}
            {canRedo && (
              <button
                type="button"
                className="primary"
                disabled={pending || modelError !== null}
                onClick={() => start(true)}
              >
                Русифицировать
              </button>
            )}
            {canFinish && modelError === null && (
              <button type="button" disabled={pending} onClick={() => start(true)}>
                Перевести остальное
              </button>
            )}
          </>
        ) : (
          !usesMod && translate
        )}
      </GameBar>
      <section className="localization" aria-label="Перевод">
        {error && (
          <p className="problem" role="alert">
            {error}
          </p>
        )}
        <Outcome job={job} translated={translated} usesMod={usesMod} />
        <Verdict report={report} translated={translated} />
        {update && <Updated blocked={update.blocked} />}
        {canRedo && (
          <p className="notice" role="status">
            Вы очистили перевод этой игры. Нажмите «Русифицировать», и программа переведёт её с начала. До
            этого в файлах игры остаётся прежний перевод.
          </p>
        )}
        {lost && (
          <p className="notice" role="status">
            {LOST[lost]}
          </p>
        )}
        {waiting && (
          <SharedPlan
            shared={shared}
            button={translated ? "Поставить загруженный перевод" : "Русифицировать"}
            withoutModel={withoutModel}
            usesMod={usesMod}
          />
        )}
        {canFinish && (
          <p>
            В переводе другого игрока нет {count(untranslated, "строки", "строк", "строк")} вашей игры: они остались на
            английском.{" "}
            {modelError === null
              ? "Нажмите «Перевести остальное», и их переведёт программа."
              : "Чтобы программа перевела их сама, скачайте модель перевода."}
          </p>
        )}
        {translated && replacesEnglish && (
          <p>
            Русский текст стоит на месте английского: в настройках самой игры выберите язык English.
          </p>
        )}
        {translated && tiles}
        {translated && rating}
        {translated && usesMod && <ModGuide report={report} />}
        {!translated && usesMod && (
          <ModTerms
            gameId={game.id}
            report={report}
            accepted={modAccepted}
            onAccept={setModAccepted}
          />
        )}
        {!translated && !usesMod && (
          <p>
            LDRUGT сохранит копии изменяемых файлов, поэтому оригинал можно будет вернуть одной кнопкой.
            Переводит программа, а не человек: ошибки будут.
          </p>
        )}
        {(!translated || usesMod) && <Hero gameId={game.id} hero={hero} />}
        {!translated && usesMod && <div className="actions">{translate}</div>}
        {model.state === "ready" && !modelError && !translated && (
          <p>
            {model.value.onGpu
              ? "Перевод пойдёт на видеокарте."
              : "Перевод пойдёт на процессоре: это в несколько раз дольше, чем на видеокарте NVIDIA."}
          </p>
        )}
        {modelError && !withoutModel && (!translated || canRenew || canRedo || lost === "translation") && (
          <p className="problem" role="alert">
            {modelError}
          </p>
        )}
        {restored && (
          <p role="status">
            Оригинал возвращён.
            {restored.leftAlone.length > 0 &&
              ` Эти файлы изменились после установки перевода, скорее всего игра обновилась, поэтому LDRUGT их не тронул: ${restored.leftAlone.join(", ")}.`}
            {restored.keptLoader &&
              " Загрузчик модов BepInEx остался: в игре есть и другие моды, без него они не работают."}
          </p>
        )}
        {!translated && tiles}
      </section>
    </>
  );
}

const LOST = {
  game: "Файлов игры на диске больше нет: похоже, её удалили. Установите игру заново в ту же папку и откройте эту страницу ещё раз. Готовый перевод сохранён, переводить всё с начала не придётся.",
  translation:
    "В папке игры стоят её обычные файлы, без перевода: возможно, игру переустановили. Нажмите «Поставить перевод снова»: готовые строки и ваши правки сохранены.",
};

/** Игра обновилась после установки перевода. */
function Updated({ blocked }: { blocked: string | null }) {
  return (
    <p className="notice" role="status">
      {blocked === null
        ? "Файлы игры изменились: скорее всего, вышло её обновление. Нажмите «Перевести новое»: готовые строки и ваши правки останутся, переведутся только новые и изменённые."
        : `Игра обновилась, и переводить её больше нельзя: ${blocked}. Нажмите «Вернуть оригинал».`}
    </p>
  );
}

interface SharedPlanProps {
  shared: Shared;
  button: string;
  withoutModel: boolean;
  usesMod: boolean;
}

/** Что произойдёт с загруженным переводом другого игрока. */
function SharedPlan({ shared, button, withoutModel, usesMod }: SharedPlanProps) {
  const { matched, total } = shared;
  const rest = usesMod
    ? "Остальное переведёт программа, часть прямо во время игры."
    : withoutModel
      ? "Остальные строки останутся на английском: модели перевода на компьютере нет."
      : "Остальные строки переведёт программа.";
  return (
    <p role="status">
      Загружен перевод другого игрока.{" "}
      {matched !== null && total !== null
        ? `В нём есть ${matched.toLocaleString("ru")} из ${lines(total)} вашей игры. `
        : "Сколько строк подойдёт, станет видно во время игры. "}
      Нажмите «{button}», чтобы поставить его. {matched !== total && rest} Ваши собственные правки
      останутся.
    </p>
  );
}

const STEPS: Partial<Record<JobState, string>> = {
  scanning: "Проверяю игру",
  extracting: "Читаю текст игры",
  translating: "Перевожу",
  building: "Собираю файлы с переводом",
  validating: "Проверяю собранные файлы",
  backing_up: "Сохраняю копии оригинала",
  installing: "Ставлю перевод",
};

const MOD_STEPS: Partial<Record<JobState, string>> = {
  ...STEPS,
  building: "Собираю мод",
  backing_up: "Готовлю папку игры",
  installing: "Ставлю мод",
};

interface RunningProps {
  title: string;
  usesMod: boolean;
  progress: Progress | null;
  onCancel: () => void;
  onEnough: () => void;
  children: ReactNode;
}

function Running({ title, usesMod, progress, onCancel, onEnough, children }: RunningProps) {
  const [cancelling, setCancelling] = useState(false);
  const [enough, setEnough] = useState(false);
  const counted = progress !== null && progress.total > 0;
  // Мод скачивается до перевода, на шаге, где читается текст игры.
  const downloading =
    usesMod && counted && (progress.state === "extracting" || progress.state === "building");
  const step = downloading
    ? "Скачиваю мод"
    : ((progress && (usesMod ? MOD_STEPS : STEPS)[progress.state]) ?? "Начинаю");
  const canStopWaiting = usesMod && progress?.state === "translating" && progress.done > 0;
  return (
    <>
      <GameBar
        title={title}
        status={<p role="status">{cancelling ? "Останавливаю…" : `${step}…`}</p>}
      />
      <section className="localization" aria-label="Перевод">
        <div className="card job">
          <progress
            aria-label={step}
            max={counted ? progress.total : undefined}
            value={counted ? progress.done : undefined}
          />
          {counted && (
            <p>
              {downloading
                ? `${megabytes(progress.done)} из ${megabytes(progress.total)} МБ`
                : `${progress.done.toLocaleString("ru")} из ${progress.total.toLocaleString("ru")} строк`}
              {progress.secondsLeft !== null && `, осталось ${timeLeft(progress.secondsLeft)}`}
            </p>
          )}
          {canStopWaiting && (
            <p>
              Можно не ждать конца: нажмите «Установить сейчас», и остальные строки переведутся прямо во
              время игры. Доперевести их заранее можно и потом кнопкой «Обновить перевод».
            </p>
          )}
          <div className="actions">
            {canStopWaiting && (
              <button
                type="button"
                disabled={enough || cancelling}
                onClick={() => {
                  setEnough(true);
                  onEnough();
                }}
              >
                Установить сейчас
              </button>
            )}
            <button
              type="button"
              disabled={cancelling || progress?.state === "installing"}
              onClick={() => {
                setCancelling(true);
                onCancel();
              }}
            >
              Отменить перевод
            </button>
          </div>
        </div>
        {children}
      </section>
    </>
  );
}

interface OutcomeProps {
  job: JobStatus | null;
  translated: boolean;
  usesMod: boolean;
}

function Outcome({ job, translated, usesMod }: OutcomeProps) {
  if (job?.kind === "failed") {
    return (
      <p className="problem" role="alert">
        Перевести игру не получилось: {job.reason}.
      </p>
    );
  }
  if (job?.kind === "cancelled" && !translated) {
    return <p role="status">Перевод отменён, в игре стоит оригинал. Готовые строки сохранены.</p>;
  }
  if (!translated || job?.kind !== "completed" || job.summary.total === 0) return null;
  return <SummaryText summary={job.summary} usesMod={usesMod} />;
}

const number = (value: number) => value.toLocaleString("ru");

function SummaryText({ summary, usesMod }: { summary: Summary; usesMod: boolean }) {
  return (
    <p>
      {summary.changes && <ChangesText changes={summary.changes} />}
      Строк в игре: {number(summary.total)}, взято готовыми: {number(summary.fromMemory)}
      {summary.fromShared > 0 && ` (из перевода другого игрока ${number(summary.fromShared)})`}, стоит проверить: {number(summary.withIssues)}.
      {summary.left > 0 &&
        (usesMod
          ? ` Ещё ${number(summary.left)} переведутся во время игры.`
          : ` Осталось на английском: ${number(summary.left)}.`)}
    </p>
  );
}

function ChangesText({ changes }: { changes: Changes }) {
  return (
    <>
      После обновления игры новых строк: {number(changes.added)}, изменённых:{" "}
      {number(changes.changed)}, удалённых: {number(changes.removed)}, прежних: {number(changes.same)}.{" "}
      {changes.edited > 0 &&
        `Строк с вашим переводом, где изменился английский текст: ${number(changes.edited)}. В редакторе они отмечены, прежний перевод записан рядом. `}
    </>
  );
}

function megabytes(bytes: number): string {
  return (bytes / 1_000_000).toLocaleString("ru", { maximumFractionDigits: 1 });
}

function timeLeft(seconds: number): string {
  return seconds < 60 ? "меньше минуты" : `около ${Math.ceil(seconds / 60)} мин`;
}
