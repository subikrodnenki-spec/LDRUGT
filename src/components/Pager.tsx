interface Props {
  offset: number;
  size: number;
  total: number;
  onMove: (offset: number) => void;
}

/** Переход между страницами длинного списка. */
export function Pager({ offset, size, total, onMove }: Props) {
  if (total <= size) return null;
  const last = Math.min(offset + size, total);
  return (
    <nav className="pager" aria-label="Страницы">
      <button type="button" disabled={offset === 0} onClick={() => onMove(Math.max(0, offset - size))}>
        Предыдущие
      </button>
      <span>
        {(offset + 1).toLocaleString("ru")}–{last.toLocaleString("ru")} из{" "}
        {total.toLocaleString("ru")}
      </span>
      <button type="button" disabled={last >= total} onClick={() => onMove(offset + size)}>
        Следующие
      </button>
    </nav>
  );
}
