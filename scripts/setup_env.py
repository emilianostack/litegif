"""Cria o ambiente virtual .venv (se nao existir) e instala dependencias do projeto."""

from __future__ import annotations

import os
import subprocess
import venv
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VENV_DIR = ROOT / ".venv"


def venv_python() -> Path:
    if os.name == "nt":
        return VENV_DIR / "Scripts" / "python.exe"
    return VENV_DIR / "bin" / "python"


def main() -> int:
    py = venv_python()
    if not py.exists():
        print(f"Criando ambiente virtual em {VENV_DIR}...")
        venv.create(VENV_DIR, with_pip=True)
    cmd = [str(py), "-m", "pip", "install", "-e", ".[dev]"]
    print("Executando:", " ".join(cmd))
    res = subprocess.run(cmd, cwd=ROOT, check=False)
    return res.returncode


if __name__ == "__main__":
    raise SystemExit(main())
