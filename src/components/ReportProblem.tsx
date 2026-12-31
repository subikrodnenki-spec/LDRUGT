import { useState } from "react";

import { ActionTile } from "./ActionTile";
import { ReportForm } from "./ReportForm";

/** Жалоба со страницы игры. */
export function ReportProblem({ gameId }: { gameId: string }) {
  const [open, setOpen] = useState(false);
  if (open) return <ReportForm subject={{ game: gameId }} onClose={() => setOpen(false)} />;
  return (
    <ActionTile icon="flag" title="Сообщить о проблеме" onClick={() => setOpen(true)}>
      Прочитает разработчик LDRUGT
    </ActionTile>
  );
}
