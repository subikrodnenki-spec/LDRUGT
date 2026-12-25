import {
  type Computer,
  cancelModelDownload,
  downloadModels,
  type ModelChoice,
  type ModelItem,
} from "../api";

const TITLES: Record<ModelItem, string> = {
  smart: "Умная модель",
  booster: "Ускорение для NVIDIA",
  fast: "Быстрая модель",
};

export interface ActionsProps {
  models: ModelChoice;
  pending: boolean;
  run: (action: () => Promise<void>) => void;
}

/** Кнопка «Скачать», а потом ход скачивания. */
export function ModelDownloads({ models, pending, run, items }: ActionsProps & { items: ModelItem[] }) {
  const { download } = models;
  const isMine = download.kind !== "idle" && items.includes(download.item);
  if (download.kind === "running" && isMine) {
    return (
      <div className="actions">
        <progress aria-label="Скачивание" max={download.total} value={download.done} />
        <p>
          {items.length > 1 && `${TITLES[download.item]}: `}
          {progress(download.done, download.total)}
        </p>
        {items.length > 1 && download.next.length > 0 && (
          <p>Дальше в очереди: {download.next.map((item) => TITLES[item]).join(", ")}.</p>
        )}
        <button type="button" onClick={() => run(cancelModelDownload)}>
          Остановить
        </button>
      </div>
    );
  }
  const total = items.reduce((sum, item) => sum + offerOf(models, item).sizeBytes, 0);
  return (
    <div className="actions">
      <button
        type="button"
        className="primary"
        disabled={pending || download.kind === "running"}
        onClick={() => run(() => downloadModels(items))}
      >
        Скачать {size(total)}
      </button>
      {download.kind === "failed" && isMine && (
        <p className="problem" role="alert">
          {download.reason}. Нажмите ещё раз, и скачивание продолжится с того же места.
        </p>
      )}
    </div>
  );
}

/** Официальный драйвер ставит сам пользователь: программе это не разрешено. */
export function OldDriver({ computer, onOpen }: { computer: Computer; onOpen: () => void }) {
  if (!computer.driverIsOld) return null;
  return (
    <div className="actions">
      <p>
        Драйвер вашей видеокарты старый, и ускорение с ним не работает. Обновите драйвер с сайта
        NVIDIA и откройте LDRUGT снова: ускорение появится на вкладке «Модели».
      </p>
      <button type="button" onClick={onOpen}>
        Открыть страницу драйверов
      </button>
    </div>
  );
}

const offerOf = (models: ModelChoice, item: ModelItem) =>
  item === "smart" ? models.offer : item === "booster" ? models.booster.offer : models.fastOffer;

const GIGABYTE = 1_000_000_000;

const number = (value: number) => value.toLocaleString("ru", { maximumFractionDigits: 1 });

export const size = (bytes: number) =>
  bytes < GIGABYTE / 10 ? `${Math.ceil(bytes / 1_000_000)} МБ` : `${number(bytes / GIGABYTE)} ГБ`;

/** Обе величины в одних единицах, чтобы их было легко сравнить. */
const progress = (done: number, total: number) =>
  total < GIGABYTE / 10
    ? `${Math.floor(done / 1_000_000)} из ${Math.ceil(total / 1_000_000)} МБ`
    : `${number(done / GIGABYTE)} из ${number(total / GIGABYTE)} ГБ`;
