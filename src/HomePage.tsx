import { type AppStatus, getAppStatus, getDatabaseDamage } from "./api";
import { AppHealth } from "./components/AppHealth";
import { Feature } from "./components/Feature";
import { Setup } from "./components/Setup";
import { SteamGames } from "./components/SteamGames";
import { type Loaded, useLoaded } from "./useLoaded";

interface Props {
  onPick: (path: string) => void;
  onOpen: (id: string) => void;
  onModels: () => void;
}

export function HomePage({ onPick, onOpen, onModels }: Props) {
  const status = useLoaded(getAppStatus);
  const damage = useLoaded(getDatabaseDamage);

  return (
    <main>
      <Feature onOpen={onOpen} />
      <div className="page">
        <Setup onModels={onModels} />
        <SteamGames onPick={onPick} onOpen={onOpen} />
        <AppHealth status={withDamage(status, damage)} />
      </div>
    </main>
  );
}

/** Повреждение базы находится позже, чем открывается страница. */
function withDamage(status: Loaded<AppStatus>, damage: Loaded<string | null>): Loaded<AppStatus> {
  if (status.state !== "ready" || damage.state !== "ready" || damage.value === null) return status;
  return { state: "ready", value: { ...status.value, databaseError: damage.value } };
}
