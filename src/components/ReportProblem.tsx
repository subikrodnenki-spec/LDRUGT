import { useState } from "react";

import { ActionRow } from "./ActionRow";
import { ReportForm } from "./ReportForm";

/** Жалоба со страницы игры. */
export function ReportProblem({ gameId }: { gameId: string }) {
  const [open, setOpen] = useState(false);
  return (
    <section aria-label="Проблема с игрой">
      {open ? (
        <ReportForm subject={{ game: gameId }} onClose={() => setOpen(false)} />
      ) : (
        <ActionRow icon="flag" title="Сообщить о проблеме" onClick={() => setOpen(true)}>
          Если сломано то, что не починить в редакторе. Описание увидит разработчик LDRUGT
        </ActionRow>
      )}
    </section>
  );
}
