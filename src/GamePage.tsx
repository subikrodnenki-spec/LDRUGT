import { useState } from "react";

import { getGameDetails, getJobProgress } from "./api";
import { ActionTiles } from "./components/ActionTile";
import { FontReport } from "./components/FontReport";
import { GameBar } from "./components/GameBar";
import { GameFacts } from "./components/GameFacts";
import { GameHead } from "./components/GameHead";
import { Localization } from "./components/Localization";
import { Rating } from "./components/Rating";
import { ReportProblem } from "./components/ReportProblem";
import { Sharing } from "./components/Sharing";
import { Verdict } from "./components/Verdict";
import { useLoaded } from "./useLoaded";

export function GamePage({ id, onEdit }: { id: string; onEdit: () => void }) {
  // После установки и возврата оригинала сведения об игре читаются заново.
  const [revision, setRevision] = useState(0);
  return (
    <main className="game">
      <Details
        key={revision}
        id={id}
        onEdit={onEdit}
        onChanged={() => setRevision((value) => value + 1)}
      />
    </main>
  );
}

interface Props {
  id: string;
  onEdit: () => void;
  onChanged: () => void;
}

function Details({ id, onEdit, onChanged }: Props) {
  const details = useLoaded(async () => {
    // Сначала задача: если она закончится, пока читаются сведения, это будет видно.
    const jobBefore = await getJobProgress().catch(() => null);
    return { ...(await getGameDetails(id)), jobBefore };
  });

  if (details.state === "loading") {
    return (
      <p className="page" role="status">
        Открываю игру…
      </p>
    );
  }
  if (details.state === "failed") {
    return (
      <p className="page problem" role="alert">
        Игра не открылась: {details.error}
      </p>
    );
  }
  const { game, report, hero, sharing, ownCover, untranslated, cleared, jobBefore } = details.value;
  const { shared } = sharing;
  // Оценивают то, что видели в игре: перевод из каталога должен уже стоять.
  const rated =
    shared && game.translatedAt && shared.importedAt <= game.translatedAt ? shared.catalogId : null;
  return (
    <article>
      <GameHead id={game.id} title={game.title} />
      <div className="page game-body">
        <div className="game-main">
          {report.support.mode === "none" ? (
            <>
              <GameBar title={game.title} status={null} />
              <section className="localization" aria-label="Перевод">
                <Verdict report={report} translated={false} />
                <ActionTiles>
                  <ReportProblem gameId={game.id} />
                </ActionTiles>
              </section>
            </>
          ) : (
            <Localization
              game={game}
              report={report}
              hero={hero}
              shared={shared}
              untranslated={untranslated}
              cleared={cleared ?? false}
              jobBefore={jobBefore}
              rating={rated && <Rating entry={rated} />}
              onChanged={onChanged}
              onEdit={onEdit}
            >
              <Sharing game={game} sharing={sharing} onChanged={onChanged} />
            </Localization>
          )}
        </div>
        <div className="game-side">
          <GameFacts id={game.id} report={report} ownCover={ownCover} onChanged={onChanged} />
          {report.support.mode !== "none" && <FontReport gameId={game.id} />}
        </div>
      </div>
    </article>
  );
}
