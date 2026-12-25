import { type Computer, type ModelItem, openDriverPage } from "../api";
import { useModels } from "../useModels";
import { ModelDownloads, OldDriver } from "./ModelDownloads";

/**
 * Подготовка к первому переводу: что за компьютер, какая модель ему подходит и
 * сколько скачивать. Когда всё на месте, ничего не показывает.
 */
export function Setup({ onModels }: { onModels: () => void }) {
  const { models, error, pending, run } = useModels();

  if (!models) {
    return error && <p className="problem" role="alert">{error}</p>;
  }
  const { download, computer, advised } = models;
  if (download.kind === "idle" && !models.isNew) return null;

  const items = download.kind === "idle" ? advised : [download.item, ...download.next];
  if (items.length === 0) return null;
  return (
    <section className="setup" aria-labelledby="setup-title">
      <h2 id="setup-title">
        {download.kind === "running"
          ? "Скачивается модель перевода"
          : "Чтобы переводить, скачайте модель"}
      </h2>
      <p>{describe(computer)}</p>
      <p>{advice(items, computer)}</p>
      <ModelDownloads
        models={models}
        pending={pending}
        items={items}
        run={run}
      />
      {download.kind === "running" ? (
        <p>
          Можно пользоваться программой. Если закрыть её, скачивание продолжится при следующем
          запуске.
        </p>
      ) : (
        <button type="button" className="quiet" onClick={onModels}>
          Выбрать модель самому
        </button>
      )}
      <OldDriver computer={computer} onOpen={() => run(openDriverPage)} />
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

export function describe({ card, cardMemory, memory }: Computer): string {
  const own = gibibytes(cardMemory);
  const video = card ? `${card}${own > 0 ? `, ${own} ГБ видеопамяти` : ""}` : "видеокарта не найдена";
  return `Ваш компьютер: ${video}, ${gibibytes(memory)} ГБ оперативной памяти.`;
}

function advice(items: ModelItem[], { suitsSmart }: Computer): string {
  if (items.includes("smart") && items.includes("booster")) {
    return "Для него лучше всего умная модель с ускорением для видеокарт NVIDIA: перевод будет и точным, и быстрым.";
  }
  if (items.includes("smart")) {
    return "Умная модель понимает смысл и соседние строки, поэтому переводит точнее всего.";
  }
  if (items.includes("booster")) {
    return "С ускорением умная модель переводит игру целиком примерно в полтора раза быстрее.";
  }
  return suitsSmart
    ? "Быстрая модель переводит в несколько раз быстрее умной, но хуже понимает смысл."
    : "Умной модели на нём было бы тесно, она переводила бы очень медленно. Быстрая модель подойдёт: она маленькая и работает на любом компьютере, хотя ошибается чаще.";
}

/** Память считают двоичными гигабайтами: так она написана на коробке. */
const gibibytes = (bytes: number) => Math.round(bytes / 2 ** 30);
