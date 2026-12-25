import { useState } from "react";

import { gameCover } from "../covers";
import { tint } from "./Cover";

/** Верх страницы игры: большая картинка и логотип, как в библиотеке Steam. */
export function GameHead({ id, title }: { id: string; title: string }) {
  const [hero, setHero] = useState<"loading" | "shown" | "missing">("loading");
  const [hasLogo, setHasLogo] = useState(true);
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
      {hasLogo ? (
        <img
          className="game-logo"
          src={gameCover(id, "logo")}
          alt=""
          draggable={false}
          onError={() => setHasLogo(false)}
        />
      ) : (
        <span className="game-logo-text">{title}</span>
      )}
    </div>
  );
}
