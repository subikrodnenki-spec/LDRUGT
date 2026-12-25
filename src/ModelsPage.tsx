import { chooseModel, type Offer, openDriverPage, removeModel } from "./api";
import { type ActionsProps, ModelDownloads, OldDriver, size } from "./components/ModelDownloads";
import { Icon } from "./components/Icon";
import { describe } from "./components/Setup";
import { useModels } from "./useModels";

/** Какой моделью переводить и скачивание моделей. */
export function ModelsPage() {
  const { models, error, pending, run } = useModels();

  return (
    <main className="page">
      <div>
        <h1>Модели</h1>
        <p>
          Модель это программа, которая переводит текст. Она работает на вашем компьютере, и текст
          игры не уходит в интернет.
        </p>
      </div>
      {!models && !error && <p role="status">Проверяю модели…</p>}
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
      {models && (
        <p className="computer">
          <Icon name="chip" />
          {describe(models.computer)}
        </p>
      )}
      {models && (
        <ul className="models">
          <li>
            <div>
              <h2>Умная</h2>
              <p>{size(models.offer.sizeBytes)}</p>
            </div>
            <div>
              <p>
                Понимает смысл, соседние строки и игровые слова, поэтому переводит заметно лучше.
                Работает медленнее и занимает в памяти видеокарты почти столько же, сколько на диске.
              </p>
              {!models.computer.suitsSmart && (
                <p>
                  На вашем компьютере она будет работать очень медленно: ей нужна видеокарта с
                  памятью от 4 ГБ и 8 ГБ оперативной памяти.
                </p>
              )}
              <Source offer={models.offer} />
              {models.usesSmart && <p className="working">Переводит эта модель.</p>}
            </div>
            <SmartActions models={models} pending={pending} run={run} />
          </li>
          {models.smartReady && (models.booster.suits || models.booster.ready) && (
            <li>
              <div>
                <h2>Ускорение для NVIDIA</h2>
                <p>{size(models.booster.offer.sizeBytes)}</p>
              </div>
              <div>
                <p>
                  У вас видеокарта NVIDIA. С этим дополнением умная модель переводит игру целиком
                  примерно в полтора раза быстрее. Качество перевода то же.
                </p>
                <Source offer={models.booster.offer} />
                {models.booster.ready && <p className="working">Ускорение установлено.</p>}
              </div>
              <BoosterActions models={models} pending={pending} run={run} />
            </li>
          )}
          {models.smartReady && !models.booster.suits && models.computer.driverIsOld && (
            <li>
              <OldDriver computer={models.computer} onOpen={() => run(openDriverPage)} />
            </li>
          )}
          <li>
            <div>
              <h2>Быстрая</h2>
              <p>{size(models.fastOffer.sizeBytes)}</p>
            </div>
            <div>
              <p>
                Переводит в несколько раз быстрее, но не понимает контекста и часто
                ошибается в коротких словах.
              </p>
              <Source offer={models.fastOffer} />
              {!models.usesSmart && !models.fast.error && (
                <p className="working">Переводит эта модель.</p>
              )}
            </div>
            {models.fast.error && (
              <ModelDownloads models={models} pending={pending} run={run} items={["fast"]} />
            )}
            {models.usesSmart && !models.fast.error && (
              <div className="actions">
                <button
                  type="button"
                  disabled={pending}
                  onClick={() => run(() => chooseModel(false))}
                >
                  Переводить быстрой
                </button>
              </div>
            )}
          </li>
        </ul>
      )}
    </main>
  );
}

function Source({ offer }: { offer: Offer }) {
  const { name, license, source, files } = offer;
  return (
    <details>
      <summary>Откуда она и как проверяется</summary>
      <p>
        {name}, лицензия {license}.
      </p>
      <p className="path">{source}</p>
      {files.map((file) => (
        <p key={file.url} className="path">
          {file.url} SHA-256: {file.sha256}
        </p>
      ))}
    </details>
  );
}

function SmartActions(props: ActionsProps) {
  const { models, pending, run } = props;
  if (!models.smartReady) {
    return <ModelDownloads {...props} items={["smart"]} />;
  }
  return (
    <div className="actions">
      {!models.usesSmart && (
        <button
          type="button"
          className="primary"
          disabled={pending}
          onClick={() => run(() => chooseModel(true))}
        >
          Переводить умной
        </button>
      )}
      <button type="button" disabled={pending} onClick={() => run(() => removeModel("smart"))}>
        Удалить с диска
      </button>
    </div>
  );
}

function BoosterActions(props: ActionsProps) {
  const { models, pending, run } = props;
  if (!models.booster.ready) {
    return <ModelDownloads {...props} items={["booster"]} />;
  }
  return (
    <div className="actions">
      <button type="button" disabled={pending} onClick={() => run(() => removeModel("booster"))}>
        Удалить ускорение
      </button>
    </div>
  );
}
