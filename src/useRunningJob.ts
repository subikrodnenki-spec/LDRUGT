import { useEffect, useState } from "react";

import { getGames, getJobProgress, type Job, onJobChange, type Progress } from "./api";

export interface RunningJob {
  gameId: string;
  /** null, пока название ещё не прочитано. */
  title: string | null;
  progress: Progress | null;
}

/** Игра, которая переводится прямо сейчас, какой бы экран ни был открыт. */
export function useRunningJob(): RunningJob | null {
  const [job, setJob] = useState<Job | null>(null);
  const [title, setTitle] = useState<string | null>(null);
  const isRunning = job?.status.kind === "running";
  const gameId = isRunning ? job.gameId : null;

  useEffect(() => {
    let active = true;
    let sawEvent = false;
    const subscription = onJobChange((changed) => {
      sawEvent = true;
      if (active) setJob(changed);
    });
    subscription
      .then(getJobProgress)
      .then((known) => active && !sawEvent && setJob(known))
      // О том, что сломалось, скажет страница игры.
      .catch(() => {});
    return () => {
      active = false;
      subscription.then((unsubscribe) => unsubscribe()).catch(() => {});
    };
  }, []);

  useEffect(() => {
    if (gameId === null) return;
    let active = true;
    setTitle(null);
    getGames()
      .then((games) => active && setTitle(games.find((game) => game.id === gameId)?.title ?? null))
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [gameId]);

  if (gameId === null || job?.status.kind !== "running") return null;
  return { gameId, title, progress: job.status.progress };
}
