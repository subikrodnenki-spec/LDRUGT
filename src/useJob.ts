import { useEffect, useRef, useState } from "react";

import { getJobProgress, type Job, type JobStatus, onJobChange, type Task } from "./api";

/**
 * Состояние задачи с этой игрой. `onFinished` вызывается, когда она успешно
 * закончилась у нас на глазах.
 *
 * `before` это задача, которая была до чтения сведений об игре. Если с тех пор
 * она успела закончиться, сведения устарели, и `onFinished` тоже вызывается.
 */
export function useJob(
  gameId: string,
  task: Task,
  onFinished: () => void,
  before?: Job | null,
): JobStatus | null {
  const [status, setStatus] = useState<JobStatus | null>(null);
  const finished = useRef(onFinished);
  finished.current = onFinished;
  const known = useRef(before);

  useEffect(() => {
    let active = true;
    let sawEvent = false;
    const show = (job: Job | null) => {
      if (active && isOurs(job)) setStatus(job.status);
    };
    const isOurs = (job: Job | null): job is Job => job?.gameId === gameId && job.task === task;
    const isDone = ({ status }: Job) =>
      status.kind === "completed" || status.kind === "retranslated";
    const subscription = onJobChange((job) => {
      sawEvent = true;
      show(job);
      if (active && isOurs(job) && isDone(job)) finished.current();
    });
    // Сначала подписка, потом вопрос о текущем состоянии: так ничего не
    // потеряется между ними, а запоздалый ответ не затрёт свежее событие.
    subscription
      .then(getJobProgress)
      .then((job) => {
        if (sawEvent) return;
        show(job);
        const isNews =
          known.current !== undefined && JSON.stringify(job) !== JSON.stringify(known.current);
        if (active && isNews && isOurs(job) && isDone(job)) finished.current();
      })
      .catch((error: unknown) => {
        if (active) setStatus({ kind: "failed", reason: String(error) });
      });
    return () => {
      active = false;
      subscription.then((unsubscribe) => unsubscribe()).catch(() => {});
    };
  }, [gameId, task]);

  return status;
}
