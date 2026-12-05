"""Verifica o setup.exe do LiteGif: instalacao silenciosa em pasta temporaria, --check do
binario instalado, desinstalacao silenciosa e ausencia de arquivos orfaos (H-015 T1).

Uso:
    python scripts/verify_windows_installer.py [caminho/LiteGif-<ver>-windows-x64-setup.exe]
"""

from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import release_common as rc  # noqa: E402

SILENT = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"]


@dataclass(frozen=True)
class InstallerVerificationResult:
    installer_exe: Path
    install_dir: Path
    smoke_output: str


def find_default_installer(version: str | None = None) -> Path:
    version = version or rc.read_app_version()
    expected = rc.RELEASE_DIR / rc.artifact_name(version, "windows-x64", "-setup.exe")
    if expected.is_file():
        return expected
    raise FileNotFoundError(f"instalador nao encontrado: {expected}")


def wait_for_clean_removal(target_dir: Path, timeout: float = 20.0) -> list[str]:
    """O desinstalador do Inno Setup remove a si mesmo via processo auxiliar; aguarda."""
    deadline = time.monotonic() + timeout
    while True:
        if not target_dir.exists():
            return []
        remaining = sorted(p.relative_to(target_dir).as_posix() for p in target_dir.rglob("*"))
        if not remaining:
            try:
                target_dir.rmdir()
            except OSError:
                pass
            return []
        if time.monotonic() >= deadline:
            return remaining
        time.sleep(0.25)


def verify_windows_installer(installer_exe: Path, *, expected_version: str | None = None,
                             ) -> InstallerVerificationResult:
    installer = Path(installer_exe).resolve()
    if not installer.is_file():
        raise FileNotFoundError(f"instalador nao encontrado: {installer}")
    version = expected_version or rc.read_app_version()

    base = Path(tempfile.mkdtemp(prefix="litegif-install-verify-"))
    install_dir = base / "LiteGif-installed"
    uninstaller = install_dir / "unins000.exe"
    uninstalled = False
    try:
        res = subprocess.run([str(installer), *SILENT, f"/DIR={install_dir}",
                              "/CURRENTUSER", "/TASKS="], check=False, timeout=180)
        if res.returncode != 0:
            raise RuntimeError(f"instalacao silenciosa falhou (codigo {res.returncode})")
        exe = install_dir / "litegif.exe"
        for required in (exe, uninstaller, install_dir / "litegif.ico"):
            if not required.is_file():
                raise FileNotFoundError(f"arquivo ausente apos instalar: {required}")
        if (install_dir / rc.PORTABLE_MARKER).exists():
            raise RuntimeError("instalador nao pode incluir portable.marker")

        smoke = rc.smoke_check(exe, expect_portable=False)
        if f"LiteGif {version}" not in smoke:
            raise RuntimeError(f"versao inesperada no --check: {smoke!r}")

        res = subprocess.run([str(uninstaller), *SILENT], check=False, timeout=180)
        if res.returncode != 0:
            raise RuntimeError(f"desinstalacao silenciosa falhou (codigo {res.returncode})")
        uninstalled = True
        leftovers = wait_for_clean_removal(install_dir)
        if leftovers:
            raise RuntimeError(f"desinstalacao deixou arquivos: {leftovers}")
        return InstallerVerificationResult(installer, install_dir, smoke)
    finally:
        if not uninstalled and uninstaller.is_file():
            subprocess.run([str(uninstaller), *SILENT], check=False, timeout=180)
            wait_for_clean_removal(install_dir)
        shutil.rmtree(base, ignore_errors=True)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Verifica o instalador Windows do LiteGif.")
    parser.add_argument("installer", nargs="?", type=Path, default=None)
    args = parser.parse_args(argv)
    installer = args.installer or find_default_installer()
    result = verify_windows_installer(installer)
    print(f"OK instalacao/--check/desinstalacao: {result.smoke_output}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
