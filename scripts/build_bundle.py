"""Empacotamento nativo de release do LiteGif via PyInstaller (Windows x64 e macOS ARM64/x64)."""

from __future__ import annotations

import platform
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPEC_FILE = ROOT / "packaging" / "litegif.spec"


def main() -> int:
    print(f"Empacotando LiteGif para {platform.system()} ({platform.machine()})...")
    cmd = [
        sys.executable,
        "-m",
        "PyInstaller",
        "--noconfirm",
        "--clean",
        str(SPEC_FILE),
    ]
    res = subprocess.run(cmd, cwd=ROOT, check=False)
    if res.returncode != 0:
        print(
            "ERRO: falha no PyInstaller. Verifique se instalou o extra packaging: "
            'python scripts/run_venv.py -m pip install -e ".[packaging]"',
            file=sys.stderr,
        )
        return res.returncode
    print("OK bundle gerado em dist/.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
