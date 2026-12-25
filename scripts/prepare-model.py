"""Готовит модель перевода для UGT: переводит OPUS-MT в формат CTranslate2.

Нужно только разработчику, один раз. Пользователи получают готовую папку models.

    python -m venv .venv
    .venv\\Scripts\\pip install ctranslate2==4.9.4 transformers==5.20.2 torch sentencepiece
    .venv\\Scripts\\python scripts\\prepare-model.py ПАПКА_С_ИСХОДНОЙ_МОДЕЛЬЮ

Исходная модель: файлы config.json, generation_config.json, pytorch_model.bin,
source.spm, target.spm, tokenizer_config.json, vocab.json из REPOSITORY ниже,
именно той ревизии, что указана в REVISION.
"""

import hashlib
import json
import sys
from pathlib import Path

from ctranslate2.converters import TransformersConverter

REPOSITORY = "https://huggingface.co/Helsinki-NLP/opus-mt-en-ru"
REVISION = "bb09c99d180016eac6819df3dae68edb1690fdee"
TOKENIZER_FILES = ["source.spm", "target.spm"]


def main() -> None:
    source = Path(sys.argv[1])
    target = Path(__file__).parent.parent / "models" / "opus-mt-en-ru"
    converter = TransformersConverter(str(source), copy_files=TOKENIZER_FILES)
    converter.convert(str(target), quantization="int8", force=True)

    files = [
        {
            "name": path.name,
            "sizeBytes": path.stat().st_size,
            "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
        }
        for path in sorted(target.iterdir())
        if path.name != "model.json"
    ]
    manifest = {
        "name": "opus-mt-en-ru",
        "version": f"{REVISION[:8]}-int8",
        "sourceLang": "en",
        "targetLang": "ru",
        "license": "Apache-2.0",
        "source": f"{REPOSITORY}/tree/{REVISION}",
        "files": files,
    }
    text = json.dumps(manifest, ensure_ascii=False, indent=2)
    (target / "model.json").write_text(text + "\n", encoding="utf-8")
    print(f"Готово: {target}")


if __name__ == "__main__":
    main()
