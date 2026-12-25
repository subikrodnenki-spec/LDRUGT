"""Собирает лицензии чужих частей программы в один файл для раздела Releases.

Запуск: python scripts/licenses.py github/THIRD-PARTY-LICENSES.txt
"""

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-pc-windows-msvc"
NAMES = ("license", "licence", "copying", "notice", "unlicense", "ofl")
NPM = ("@fontsource-variable/golos-text", "@tauri-apps/api", "react", "react-dom", "scheduler")


def texts(folder, nested):
    """Файлы лицензий в папке. У частей на C++ они лежат и глубже."""
    files = folder.rglob("*") if nested else folder.iterdir()
    for file in sorted(files):
        if file.is_file() and file.name.lower().startswith(NAMES) and file.stat().st_size < 200_000:
            if file.suffix.lower() in ("", ".txt", ".md") or file.name.lower().startswith("license-"):
                yield file.read_text("utf-8", "replace").strip()


def rust_parts():
    command = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET]
    data = json.loads(subprocess.run(command, cwd=ROOT, capture_output=True, check=True).stdout)
    packages = {package["id"]: package for package in data["packages"]}
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
    # Только то, что попадает в программу: без частей для сборки и тестов.
    queue = [i for i in data["workspace_members"] if packages[i]["name"] == "ugt-app"]
    seen = set(queue)
    while queue:
        for dep in nodes[queue.pop()]["deps"]:
            if dep["pkg"] not in seen and any(kind["kind"] is None for kind in dep["dep_kinds"]):
                seen.add(dep["pkg"])
                queue.append(dep["pkg"])
    for package in sorted((packages[i] for i in seen), key=lambda p: p["name"]):
        if package["source"]:
            folder = Path(package["manifest_path"]).parent
            nested = package.get("links") is not None or package["name"].startswith("ct2")
            yield f"{package['name']} {package['version']}", package["license"], list(texts(folder, nested))


def npm_parts():
    for name in NPM:
        folder = ROOT / "node_modules" / name
        package = json.loads((folder / "package.json").read_text("utf-8"))
        yield f"{name} {package['version']}", package.get("license"), list(texts(folder, False))


def main():
    own = [
        ("Шрифты PT Sans, PT Serif, Press Start 2P, Tiny5", "OFL-1.1", ROOT / "mod/fonts/OFL.txt"),
        ("SteamDB FileDetectionRuleSets", "MIT", ROOT / "crates/ugt-game-scanner/LICENSE-SteamDB"),
    ]
    parts = [(name, kind, [file.read_text("utf-8").strip()]) for name, kind, file in own]
    parts += [*npm_parts(), *rust_parts()]
    by_text, silent = {}, []
    for name, kind, found in parts:
        for text in found:
            by_text.setdefault(text, []).append(f"{name} ({kind})")
        if not found:
            silent.append(f"{name} ({kind})")
    lines = ["Лицензии чужих частей, из которых собрана LDRUGT", ""]
    if silent:
        lines += ["Части без отдельного файла лицензии, она указана в скобках:", *silent, ""]
    for text, names in by_text.items():
        lines += ["=" * 80, *dict.fromkeys(names), "-" * 80, text, ""]
    Path(sys.argv[1]).write_text("\n".join(lines), "utf-8")
    print(f"частей {len(parts)}, текстов {len(by_text)}, без файла {len(silent)}")


main()
