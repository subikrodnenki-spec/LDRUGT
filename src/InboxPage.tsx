import { AnswerForm } from "./components/AnswerForm";
import { FactList } from "./components/ReportForm";
import { Pager } from "./components/Pager";
import {
  closeReport,
  getInbox,
  hideTranslation,
  INBOX_PAGE,
  type Report,
  reportPicture,
} from "./reportsApi";
import { useAction } from "./useAction";
import { useQuery } from "./useQuery";
import { useKept } from "./visits";
import { day } from "./words";

/** Жалобы игроков. Их видит только хозяин каталога. */
export function InboxPage() {
  const [offset, setOffset] = useKept("offset", 0);
  const inbox = useQuery(String(offset), () => getInbox(offset));
  const { pending, error, run } = useAction();
  const page = inbox.error ? null : inbox.value;

  const close = (report: Report) =>
    run(
      () => closeReport(report.id),
      () => {
        // На последней странице больше ничего не осталось.
        if (page?.rows.length === 1 && offset > 0) setOffset(offset - INBOX_PAGE);
        else inbox.reload();
      },
    );

  return (
    <main className="page">
      <div>
        <h1>Жалобы игроков</h1>
        <p>
          Их видите только вы. Сверху те, на которые ещё нет ответа. Разобранную жалобу удалите: ваш
          ответ игрок всё равно получит. Остальные сервер сам удалит через 90 дней.
        </p>
      </div>
      <div className="catalog">
        {(error ?? inbox.error) && (
          <p className="problem" role="alert">
            {error ?? inbox.error}
          </p>
        )}
        {!page && !inbox.error && <p role="status">Открываю жалобы…</p>}
        {page?.total === 0 && <p>Жалоб нет.</p>}
        {page && (
          <ul className="reports">
            {page.rows.map((report) => (
              <li key={report.id}>
                <h2>{report.title}</h2>
                <p>{day(report.createdAt)}</p>
                <p className="author-note">{report.message}</p>
                {report.pictures > 0 && (
                  <div className="pictures large">
                    {Array.from({ length: report.pictures }, (_, number) => (
                      <img
                        key={number}
                        src={reportPicture(report.id, number)}
                        alt={`Снимок ${number + 1}`}
                      />
                    ))}
                  </div>
                )}
                <FactList facts={report} />
                {report.hidden && <p>Этот перевод спрятан из каталога, игроки его не видят.</p>}
                <AnswerForm report={report} onSent={inbox.reload} />
                <div className="actions">
                  <button type="button" disabled={pending} onClick={() => close(report)}>
                    Удалить жалобу
                  </button>
                  {report.entry && (
                    <button
                      type="button"
                      disabled={pending}
                      onClick={() =>
                        run(
                          () => hideTranslation(report.entry as string, !report.hidden),
                          inbox.reload,
                        )
                      }
                    >
                      {report.hidden ? "Вернуть перевод в каталог" : "Спрятать перевод из каталога"}
                    </button>
                  )}
                </div>
              </li>
            ))}
          </ul>
        )}
        {page && (
          <Pager offset={offset} size={INBOX_PAGE} total={page.total} onMove={setOffset} />
        )}
      </div>
    </main>
  );
}
