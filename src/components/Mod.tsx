import { getAppStatus, getPluginPlan, type Package, type ScanReport } from "../api";
import { useLoaded } from "../useLoaded";

interface TermsProps {
  gameId: string;
  report: ScanReport;
  accepted: boolean;
  onAccept: (accepted: boolean) => void;
}

/** Что будет скачано и добавлено в игру, и согласие на это. */
export function ModTerms({ gameId, report, accepted, onAccept }: TermsProps) {
  const plan = useLoaded(() => getPluginPlan(gameId));
  if (plan.state === "loading") return <p role="status">Проверяю папку игры…</p>;
  if (plan.state === "failed") {
    return (
      <p className="problem" role="alert">
        Поставить перевод нельзя: {plan.error}.
      </p>
    );
  }
  const hasProtection = (report.protection?.length ?? 0) > 0;
  const { packages, unityLibraries, textAddon } = plan.value;
  return (
    <>
      <p>
        Записать перевод прямо в файлы этой игры LDRUGT не может, поэтому добавит в её папку мод. Он показывает
        русский текст вместо английского прямо во время игры. Файлы самой игры не меняются, а мод
        можно убрать одной кнопкой.
      </p>
      <p>
        Надписи и реплики, которые видны в файлах игры, LDRUGT переведёт заранее, до запуска: обычно
        это несколько минут. Ждать конца не обязательно: установить мод можно и раньше.
      </p>
      <p>
        LDRUGT скачает точную копию со своей страницы на GitHub или файл с официальной страницы. Откуда
        именно, видно под каждым названием:
      </p>
      <ul className="packages">
        {packages.map((item) => (
          <PackageItem key={item.url} item={item} />
        ))}
      </ul>
      {textAddon && (
        <p>
          Ещё LDRUGT добавит своё маленькое дополнение к моду. Оно следит, чтобы русский текст
          помещался в кнопки и облачка и не обрезался в конце.
          {textAddon === "fit_and_fonts" &&
            " А если в шрифте игры нет русских букв, подберёт похожий шрифт."}
        </p>
      )}
      {unityLibraries && (
        <p>
          Ещё LDRUGT возьмёт с сайта BepInEx файлы для версии Unity, на которой сделана игра: около 2
          МБ. Если сайт не откроется, мод обойдётся без них. Первый запуск игры займёт около минуты:
          мод к ней готовится.
        </p>
      )}
      <p>
        Моды годятся только для одиночных игр: в сетевой за них могут заблокировать аккаунт. LDRUGT не
        нашёл признаков сетевой игры и античита, но заметить может не всё.
      </p>
      {hasProtection && (
        <p className="problem" role="alert">
          В игру встроена защита от взлома ({report.protection?.join(", ")}). LDRUGT её не трогает и не
          обходит, но она может принять мод за взлом: игра закроется или испортит сохранение. Сначала
          скопируйте сохранения, а если игра поведёт себя странно, нажмите «Вернуть оригинал».
        </p>
      )}
      <label className="consent">
        <input
          type="checkbox"
          checked={accepted}
          onChange={(event) => onAccept(event.target.checked)}
        />
        {hasProtection
          ? "Это одиночная игра, про защиту я понимаю, добавить мод можно"
          : "Это одиночная игра, добавить в неё мод можно"}
      </label>
    </>
  );
}

function PackageItem({ item }: { item: Package }) {
  const size = (item.sizeBytes / 1_000_000).toLocaleString("ru", { maximumFractionDigits: 1 });
  return (
    <li>
      <strong>
        {item.name} {item.version}
      </strong>
      , {size} МБ: {item.purpose}. Лицензия {item.license}.
      <details>
        <summary>Откуда и как проверяется</summary>
        <p className="path">{item.mirror ?? item.url}</p>
        {item.mirror && <p className="path">Если не откроется: {item.url}</p>}
        <p className="path">SHA-256: {item.sha256}</p>
      </details>
    </li>
  );
}

/** Как играть с установленным модом. */
export function ModGuide({ report }: { report: ScanReport }) {
  const status = useLoaded(getAppStatus);
  const problem = status.state === "ready" ? status.value.liveError : null;
  return (
    <>
      <p>
        То, что переведено заранее, появится в игре сразу. Остальное LDRUGT переводит во время игры,
        поэтому не закрывайте его.
        Новая строка сначала появится
        на английском и через мгновение станет русской. Уже переведённое останется русским, даже
        если LDRUGT закрыт. Alt+T в игре показывает оригинал и снова перевод.
      </p>
      {report.languages.length > 1 && (
        <p>В настройках самой игры выберите английский язык: мод переводит только с него.</p>
      )}
      {report.scriptingBackend === "il2cpp" && (
        <p>
          Первый запуск игры займёт около минуты: мод готовит свои файлы. Окно игры появится не
          сразу, это нормально.
        </p>
      )}
      {problem && (
        <p className="problem" role="alert">
          Новые строки сейчас не переводятся: {problem}.
        </p>
      )}
    </>
  );
}
