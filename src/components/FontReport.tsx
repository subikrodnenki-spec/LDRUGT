import { type Fonts, type GameFont, getGameFonts } from "../api";
import { useLoaded } from "../useLoaded";

/** Есть ли в шрифтах игры русские буквы и чем показываются недостающие. */
export function FontReport({ gameId }: { gameId: string }) {
  const fonts = useLoaded(() => getGameFonts(gameId));
  if (fonts.state === "loading") return null;
  return (
    <section className="card" aria-labelledby="fonts-title">
      <h2 id="fonts-title">Шрифты</h2>
      {fonts.state === "failed" ? (
        <p className="problem" role="alert">
          Шрифты не проверены: {fonts.error}
        </p>
      ) : (
        <Details fonts={fonts.value} />
      )}
    </section>
  );
}

function Details({ fonts }: { fonts: Fonts }) {
  if (fonts.kind === "checked") {
    return (
      <dl className="fact-list">
        {fonts.fonts.map((font) => (
          <FontRow key={font.name} font={font} />
        ))}
      </dl>
    );
  }
  return <p>{EXPLANATIONS[fonts.kind]}</p>;
}

const EXPLANATIONS: Record<Exclude<Fonts["kind"], "checked">, string> = {
  on_install:
    "Шрифты этой игры лежат в её архиве. LDRUGT проверит их во время установки и заменит похожими те, в которых нет русских букв.",
  system:
    "Если в шрифте игры нет русских букв, движок Godot сам возьмёт их из шрифта Windows. Буквы могут немного отличаться от остальных.",
  after_launch:
    "Шрифты этой игры видны только во время игры. LDRUGT проверит их при запуске с переводом и сам подберёт похожие, если русских букв нет.",
  unknown: "Какой шрифт у этой игры, LDRUGT определить не смог. Проверьте русский текст в самой игре. Если вместо букв квадраты, в шрифте игры нет русских букв: верните оригинал.",
};

function FontRow({ font }: { font: GameFont }) {
  return (
    <div className="fact-long">
      <dt>{font.name}</dt>
      {font.hasRussian === null && <dd>Проверить не удалось, посмотрите текст в игре</dd>}
      {font.hasRussian && <dd className="working">Русские буквы есть</dd>}
      {font.hasRussian === false && (
        <dd>
          {font.replacement
            ? `Русских букв нет, их показывает ${font.replacement}`
            : "Нет некоторых русских букв, надписи этим шрифтом могут не показаться"}
        </dd>
      )}
    </div>
  );
}
