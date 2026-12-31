import { useState } from "react";

import { gameCover } from "../covers";
import { tint } from "./Cover";

/** Верх страницы игры: большая картинка, как в библиотеке Steam. */
export function GameHead({ id, title }: { id: string; title: string }) {
  const [hero, setHero] = useState<"loading" | "shown" | "missing">("loading");
  return (
    <div aria-hidden="true" className={`game-head game-head-${hero}`} style={tint(title)}>
      {hero !== "missing" && (
        <img
          className="game-hero"
          src={gameCover(id, "hero")}
          alt=""
          draggable={false}
          onLoad={() => setHero("shown")}
          onError={() => setHero("missing")}
        />
      )}
    </div>
  );
}
