"""Готовит всё, что нужно для перевода на видеокарте NVIDIA.

Запуск из папки проекта (нужен Python 3.10 или новее, скачается около 720 МБ):

    python scripts/prepare-gpu.py

Скачивает официальные части CUDA с сайта NVIDIA, сверяет SHA-256 и раскладывает:

    tools/cuda  компилятор CUDA, нужен только для сборки UGT
    gpu         библиотеки cuBLAS, нужны рядом с программой во время работы

В систему ничего не устанавливается. Если удалить папку gpu, UGT будет
переводить на процессоре.
"""

import hashlib
import shutil
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
TOOLKIT = ROOT / "tools" / "cuda"
RUNTIME = ROOT / "gpu"
RUNTIME_FILES = {"cublas64_12.dll", "cublasLt64_12.dll"}

SITE = "https://developer.download.nvidia.com/compute/cuda/redist/"
# Адреса и суммы взяты из redistrib_12.9.2.json на том же сайте.
PACKAGES = [
    (
        "cuda_nvcc/windows-x86_64/cuda_nvcc-windows-x86_64-12.9.86-archive.zip",
        "227b109663b5e57d2718bcabb24a4ba0d9d4e52d958e327dc476f7c28691be85",
    ),
    (
        "cuda_cudart/windows-x86_64/cuda_cudart-windows-x86_64-12.9.79-archive.zip",
        "179e9c43b0735ffe67207b3da556eb5a0c50f3047961882b7657d3b822d34ef8",
    ),
    (
        "cuda_cccl/windows-x86_64/cuda_cccl-windows-x86_64-12.9.27-archive.zip",
        "17aaa7c6b8f94a417d8f3261780b7e34b9cbdfab7513bce86768623b06aa28b5",
    ),
    (
        "libcurand/windows-x86_64/libcurand-windows-x86_64-10.3.10.19-archive.zip",
        "d0411f0b8c07e90d0fb6e01bfa7a54c9cb80f2ddf67e4ded2d96a50e19aadad6",
    ),
    (
        "libcublas/windows-x86_64/libcublas-windows-x86_64-12.9.2.10-archive.zip",
        "62782c354e1536118caab8fe5fd295ac5fd9076e4814aba0bdaf032fe2b833ae",
    ),
]


def download(path: str, sha256: str, folder: Path) -> Path:
    target = folder / path.rsplit("/", 1)[1]
    digest = hashlib.sha256()
    with urllib.request.urlopen(SITE + path) as source, target.open("wb") as file:
        while chunk := source.read(1 << 20):
            digest.update(chunk)
            file.write(chunk)
    if digest.hexdigest() != sha256:
        sys.exit(f"Контрольная сумма не совпала: {target.name}")
    return target


def unpack(package: Path) -> None:
    """В архиве одна папка, а в ней bin, include, lib, nvvm и LICENSE."""
    with zipfile.ZipFile(package) as archive:
        for name in archive.namelist():
            parts = PurePosixPath(name).parts[1:]
            if name.endswith("/") or not parts or ".." in parts:
                continue
            targets = [TOOLKIT.joinpath(*parts)]
            if parts[-1] in RUNTIME_FILES:
                targets = [RUNTIME / parts[-1]]
            elif parts == ("LICENSE",):
                targets = [TOOLKIT / "LICENSE.txt", RUNTIME / "LICENSE-NVIDIA.txt"]
            elif package.name.startswith("lib") and parts[0] != "include":
                continue  # от библиотек для сборки нужны только заголовки
            for target in targets:
                target.parent.mkdir(parents=True, exist_ok=True)
                with archive.open(name) as source, target.open("wb") as file:
                    shutil.copyfileobj(source, file, 1 << 20)


def main() -> None:
    with tempfile.TemporaryDirectory() as folder:
        for path, sha256 in PACKAGES:
            print("Скачиваю", path.rsplit("/", 1)[1], flush=True)
            unpack(download(path, sha256, Path(folder)))
    print("Готово:", TOOLKIT, "и", RUNTIME)


if __name__ == "__main__":
    main()
