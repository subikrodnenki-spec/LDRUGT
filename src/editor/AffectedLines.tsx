import type { Affected } from "../editorApi";
import { lines } from "../words";

interface Props {
  affected: Affected;
  busy: boolean;
  onRetranslate: (strings: string[]) => void;
}

/** Что делать со строками, которые переведены не по словарю. */
export function AffectedLines({ affected, busy, onRetranslate }: Props) {
  const { drafts, reviewed } = affected;
  if (drafts.length === 0 && reviewed === 0) {
    return <p role="status">Сохранено. Готовый перевод этому не противоречит.</p>;
  }
  return (
    <div className="affected" role="status">
      <p>
        Сохранено.
        {drafts.length > 0 && ` По-другому пока переведено: ${lines(drafts.length)}.`}
        {reviewed > 0 &&
          ` Ещё ${lines(reviewed)} с отметкой «проверено»: их LDRUGT сам не меняет, посмотрите их в таблице.`}
      </p>
      {drafts.length > 0 && (
        <button type="button" disabled={busy} onClick={() => onRetranslate(drafts)}>
          Перевести их заново
        </button>
      )}
    </div>
  );
}
