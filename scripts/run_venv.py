"""Executa um comando Python usando o interpretador da .venv do projeto (Windows/macOS/Linux)."""

from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VENV_DIR = ROOT / ".venv"


def venv_python() -> Path:
    if os.name == "nt":
        return VENV_DIR / "Scripts" / "python.exe"
    return VENV_DIR / "bin" / "python"


def main() -> int:
    if len(sys.argv) < 2:
        print("Uso: python scripts/run_venv.py <argumentos para python>", file=sys.stderr)
        return 2
    py = venv_python()
    if not py.exists():
        print(
            "ERRO: .venv nao encontrada. Rode primeiro: python scripts/setup_env.py",
            file=sys.stderr,
        )
        return 1
    env = os.environ.copy()
    src_path = str(ROOT / "src")
    existing = env.get("PYTHONPATH", "")
    env["PYTHONPATH"] = f"{src_path}{os.pathsep}{existing}" if existing else src_path
    res = subprocess.run([str(py), *sys.argv[1:]], cwd=ROOT, env=env, check=False)
    return res.returncode


if __name__ == "__main__":
    raise SystemExit(main())
