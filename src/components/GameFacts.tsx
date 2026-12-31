import type { ReactNode } from "react";

import type { ScanReport } from "../api";
import { chooseCover, gameCover, resetCover } from "../covers";
import { ENGINE_NAMES } from "../engines";
import { useAction } from "../useAction";
import { Cover } from "./Cover";
import { Icon } from "./Icon";

const BACKENDS = { mono: "Mono", il2cpp: "IL2CPP" } as const;
const ARCHITECTURES = { x86: "32-разрядная", x64: "64-разрядная" } as const;

interface Props {
  id: string;
  report: ScanReport;
  ownCover: boolean;
  onChanged: () => void;
}

/** Сбоку от перевода: обложка и что LDRUGT узнал об игре. */
export function GameFacts({ id, report, ownCover, onChanged }: Props) {
  const { pending, error, run } = useAction();
  const engine = [
    report.engineName ?? ENGINE_NAMES[report.engine],
    report.engineVersion,
    report.scriptingBackend && BACKENDS[report.scriptingBackend],
  ];
  return (
    <aside className="card" aria-labelledby="facts-title">
      <h2 id="facts-title">Об игре</h2>
      <dl className="fact-list">
        <Fact name="Движок">{engine.filter(Boolean).join(" ")}</Fact>
        {report.textLines !== null && (
          <Fact name="Строк с текстом">{report.textLines.toLocaleString("ru")}</Fact>
        )}
        <Fact name="Файлов с текстом">{report.textResources.length}</Fact>
        <Fact name="Языки">{listOr(report.languages, "Не указаны")}</Fact>
        <Fact name="Античит">{listOr(report.anticheat, "Не найден")}</Fact>
        <Fact name="Игра по сети">{listOr(report.online, "Признаков не найдено")}</Fact>
        {report.architecture && (
          <Fact name="Программа">{ARCHITECTURES[report.architecture]}</Fact>
        )}
        <Fact name="Файл игры" long>{report.exePath}</Fact>
      </dl>
      <div className="own-cover">
        <Cover src={gameCover(id, "portrait")} title={report.title} />
        <div>
          <button
            type="button"
            disabled={pending}
            onClick={() => run(() => chooseCover(id), (changed) => changed && onChanged())}
          >
            <Icon name="image" />
            Сменить обложку
          </button>
          {ownCover && (
            <button
              type="button"
              className="quiet"
              disabled={pending}
              onClick={() => run(() => resetCover(id), onChanged)}
            >
              Вернуть обычную
            </button>
          )}
        </div>
      </div>
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
    </aside>
  );
}

/** Длинное значение встаёт под названием, а короткое напротив. */
function Fact({ name, long, children }: { name: string; long?: boolean; children: ReactNode }) {
  return (
    <div className={long ? "fact-long" : undefined}>
      <dt>{name}</dt>
      <dd className={long ? "path" : undefined}>{children}</dd>
    </div>
  );
}

const listOr = (items: string[], empty: string) => (items.length > 0 ? items.join(", ") : empty);
