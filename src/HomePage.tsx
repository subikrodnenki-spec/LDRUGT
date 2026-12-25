import { getAppStatus } from "./api";
import { AppHealth } from "./components/AppHealth";
import { Feature } from "./components/Feature";
import { Setup } from "./components/Setup";
import { SteamGames } from "./components/SteamGames";
import { useLoaded } from "./useLoaded";

interface Props {
  onPick: (path: string) => void;
  onOpen: (id: string) => void;
  onModels: () => void;
}

export function HomePage({ onPick, onOpen, onModels }: Props) {
  const status = useLoaded(getAppStatus);

  return (
    <main>
      <Feature onOpen={onOpen} />
      <div className="page">
        <Setup onModels={onModels} />
        <SteamGames onPick={onPick} onOpen={onOpen} />
        <AppHealth status={status} />
      </div>
    </main>
  );
}
