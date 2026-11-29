"""Verifica instalacao silenciosa, --check isolado e desinstalacao limpa do instalador Windows."""

from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_RELEASE_DIR = ROOT / "dist" / "release"

if str(Path(__file__).resolve().parent) not in sys.path:
    sys.path.insert(0, str(Path(__file__).resolve().parent))

import build_bundle  # noqa: E402
import checksums  # noqa: E402


@dataclass(frozen=True, slots=True)
class InstallerVerificationResult:
    """Resultado consolidado da verificacao do instalador Windows."""

    installer_exe: Path
    install_dir: Path
    smoke_output: str
    leftover_entries: tuple[str, ...]


def find_default_installer(release_dir: Path = DEFAULT_RELEASE_DIR) -> Path:
    """Localiza o instalador LiteGif-<versao>-windows-x64-setup.exe em dist/release."""
    version = build_bundle.read_app_version()
    expected = Path(release_dir) / f"LiteGif-{version}-windows-x64-setup.exe"
    if expected.is_file():
        return expected
    matches = sorted(Path(release_dir).glob("LiteGif-*-windows-x64-setup.exe"))
    if matches:
        return matches[-1]
    raise FileNotFoundError(f"Instalador Windows nao encontrado em {release_dir}")


def wait_for_clean_removal(target_dir: Path, *, timeout: float = 15.0) -> list[str]:
    """Aguarda remocao final pelo processo auxiliar do desinstalador Inno Setup."""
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
        time.sleep(0.2)


def verify_windows_installer(
    installer_exe: Path,
    *,
    work_root: Path | None = None,
    expected_version: str | None = None,
    uninstall_timeout: float = 15.0,
    verify_sha256: bool = True,
) -> InstallerVerificationResult:
    """Executa instalacao silenciosa, smoke test --check isolado e desinstalacao limpa."""
    installer = Path(installer_exe).resolve()
    if not installer.is_file():
        raise FileNotFoundError(f"Instalador nao encontrado: {installer}")

    if verify_sha256:
        cs_file = installer.parent / "SHA256SUMS.txt"
        if cs_file.is_file():
            cs_errors = checksums.verify_checksums(cs_file, base_dir=installer.parent)
            if cs_errors:
                raise RuntimeError("Falha na verificacao SHA256SUMS.txt: " + "; ".join(cs_errors))

    version = expected_version or build_bundle.read_app_version()
    created_root = work_root is None
    base_dir = (
        Path(tempfile.mkdtemp(prefix="litegif-install-verify-"))
        if work_root is None
        else Path(work_root)
    )
    install_dir = base_dir / "LiteGif-installed"
    uninstaller = install_dir / "unins000.exe"
    smoke_output = ""
    uninstalled = False

    try:
        # 1. Instalacao silenciosa em pasta controlada
        install_cmd = [
            str(installer),
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            f"/DIR={install_dir}",
        ]
        inst_res = subprocess.run(install_cmd, check=False, timeout=120)
        if inst_res.returncode != 0:
            raise RuntimeError(f"Instalacao silenciosa falhou com codigo {inst_res.returncode}")

        installed_exe = install_dir / "LiteGif.exe"
        if not installed_exe.is_file():
            raise FileNotFoundError(f"LiteGif.exe nao encontrado apos instalacao: {installed_exe}")
        if not uninstaller.is_file():
            raise FileNotFoundError(f"Desinstalador nao encontrado apos instalacao: {uninstaller}")

        # 2. Smoke test --check em ambiente isolado (sem Python do sistema)
        smoke = build_bundle.run_isolated_smoke_test(installed_exe, expected_version=version)
        smoke_output = smoke.stdout.strip()

        # 3. Desinstalacao silenciosa limpa
        uninstall_cmd = [
            str(uninstaller),
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
        ]
        uninst_res = subprocess.run(uninstall_cmd, check=False, timeout=120)
        if uninst_res.returncode != 0:
            raise RuntimeError(
                f"Desinstalacao silenciosa falhou com codigo {uninst_res.returncode}"
            )
        uninstalled = True

        # 4. Comprova ausencia de arquivos orfaos
        leftovers = wait_for_clean_removal(install_dir, timeout=uninstall_timeout)
        if leftovers:
            raise RuntimeError(
                f"Desinstalacao deixou arquivos orfaos em {install_dir}: {leftovers}"
            )

        return InstallerVerificationResult(
            installer_exe=installer,
            install_dir=install_dir,
            smoke_output=smoke_output,
            leftover_entries=tuple(leftovers),
        )
    finally:
        if not uninstalled and uninstaller.is_file():
            subprocess.run(
                [str(uninstaller), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"],
                check=False,
                timeout=120,
            )
            wait_for_clean_removal(install_dir, timeout=uninstall_timeout)
        if created_root and base_dir.exists():
            shutil.rmtree(base_dir, ignore_errors=True)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Valida instalacao silenciosa, --check e desinstalacao limpa do LiteGif."
    )
    parser.add_argument(
        "--installer",
        type=Path,
        default=None,
        help="Caminho do instalador .exe (padrao: dist/release/LiteGif-*-windows-x64-setup.exe).",
    )
    parser.add_argument(
        "--skip-checksums",
        action="store_true",
        help="Nao verifica SHA256SUMS.txt antes da instalacao.",
    )
    args = parser.parse_args(argv)

    installer = args.installer if args.installer is not None else find_default_installer()
    print(f"Verificando instalador Windows: {installer}")
    result = verify_windows_installer(installer, verify_sha256=not args.skip_checksums)
    print(f"Smoke test instalado OK: {result.smoke_output}")
    print("Desinstalacao silenciosa OK: zero arquivos orfaos.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
