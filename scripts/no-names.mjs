// Запускает команду так, чтобы в собранную программу не попал путь к папке
// пользователя: в нём видно имя пользователя Windows.
//
// node scripts/no-names.mjs tauri build
//
// Компиляторы записывают в программу пути исходников для сообщений об ошибках.
// Rust и C++ убирают их по-разному, поэтому настройки две.
import { spawnSync } from "node:child_process";
import { homedir } from "node:os";

const [command, ...args] = process.argv.slice(2);
if (!command) {
  console.error("напишите команду, например: tauri build");
  process.exit(1);
}

const env = { ...process.env };
// Проверкам и режиму разработки это не нужно: там всё пришлось бы собирать дважды.
if (process.platform === "win32" && args.includes("build")) {
  const home = homedir();
  // Эта переменная заменяет rustflags из .cargo/config.toml, поэтому crt-static
  // повторяется здесь.
  env.CARGO_ENCODED_RUSTFLAGS = [
    "-C",
    "target-feature=+crt-static",
    `--remap-path-prefix=${home}=~`,
  ].join("\x1f");
  // Переменную CL компилятор Microsoft читает сам. Начало то же, что в .cargo/config.toml.
  env.CL = `/O2 /Ob2 /DNDEBUG /d1trimfile:"${home}"`;
}

const result = spawnSync([command, ...args].map((part) => (/[\s"&|<>^]/.test(part) ? `"${part.replaceAll('"', '\\"')}"` : part)).join(" "), {
  env,
  shell: true,
  stdio: "inherit",
});
process.exit(result.status ?? 1);
