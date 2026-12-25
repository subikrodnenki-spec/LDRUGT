import type { ScanReport } from "../api";

/** Можно ли перевести игру и как. Переведённой игре ответ уже не нужен. */
export function Verdict({ report, translated }: { report: ScanReport; translated: boolean }) {
  const { support } = report;
  if (support.mode === "none") {
    return <p className="problem">Перевести нельзя: {support.reason}.</p>;
  }
  return (
    <>
      {!translated && report.hasRussian && (
        <p className="notice">В игре уже есть русский язык. Проверьте её настройки.</p>
      )}
      {!translated && (support.mode === "files" ? (
        <p>
          Игра подходит: её текст лежит в файлах, которые LDRUGT умеет читать.
        </p>
      ) : (
        <p>
          Игре подходит перевод через мод. Он годится только для одиночных игр: сетевую игру LDRUGT
          распознаёт не всегда.
        </p>
      ))}
      {!translated && report.caution && <p className="notice">{report.caution}</p>}
      {report.online.length > 0 && (
        <p>
          Это сетевая игра: с изменёнными файлами может не получиться играть с другими, а в худшем
          случае аккаунт заблокируют.
        </p>
      )}
    </>
  );
}
