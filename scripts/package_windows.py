"""Empacota o LiteGif para Windows x64: setup.exe (Inno Setup 6) + portable.zip (H-015 T1).

Uso:
    python scripts/package_windows.py            # compila release, gera e verifica tudo
    python scripts/package_windows.py --skip-build --binary target/release/litegif.exe
    python scripts/package_windows.py --no-verify

Artefatos em dist/release/:
    LiteGif-<ver>-windows-x64-setup.exe
    LiteGif-<ver>-windows-x64-portable.zip   (litegif.exe + portable.marker + README-PORTABLE.txt)
"""

from __future__ import annotations

import argparse
import os
import shutil
import sys
import tempfile
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import release_common as rc  # noqa: E402

PLATFORM_TAG = "windows-x64"
ISS_FILE = rc.PACKAGING_DIR / "windows" / "litegif.iss"


def find_iscc() -> Path:
    """Localiza o compilador do Inno Setup 6 (ISCC.exe)."""
    candidates: list[Path] = []
    if os.environ.get("ISCC"):
        candidates.append(Path(os.environ["ISCC"]))
    found = shutil.which("ISCC") or shutil.which("iscc")
    if found:
        candidates.append(Path(found))
    if os.environ.get("LOCALAPPDATA"):
        candidates.append(Path(os.environ["LOCALAPPDATA"]) / "Programs" / "Inno Setup 6"
                          / "ISCC.exe")
    for var in ("ProgramFiles(x86)", "ProgramFiles"):
        if os.environ.get(var):
            candidates.append(Path(os.environ[var]) / "Inno Setup 6" / "ISCC.exe")
    for cand in candidates:
        if cand.is_file():
            return cand
    raise FileNotFoundError("ISCC.exe (Inno Setup 6) nao encontrado; instale-o ou defina ISCC")


def stage(binary: Path, version: str) -> tuple[Path, Path]:
    """Monta as pastas de staging do instalador e da versao portatil."""
    base = rc.reset_dir(rc.STAGING_DIR / "windows")
    installer_dir = base / "installer"
    portable_dir = base / "portable"
    installer_dir.mkdir()
    portable_dir.mkdir()
    shutil.copy2(binary, installer_dir / "litegif.exe")
    shutil.copy2(rc.ASSETS_DIR / "litegif.ico", installer_dir / "litegif.ico")
    shutil.copy2(binary, portable_dir / "litegif.exe")
    rc.write_portable_files(portable_dir, version)
    return installer_dir, portable_dir


def build_installer(installer_dir: Path, version: str) -> Path:
    iscc = find_iscc()
    rc.RELEASE_DIR.mkdir(parents=True, exist_ok=True)
    base_name = rc.artifact_name(version, PLATFORM_TAG, "-setup")
    rc.run([iscc, "/Q", f"/DAppVersion={version}", f"/DSourceDir={installer_dir}",
            f"/DOutputDir={rc.RELEASE_DIR}", f"/DOutputBaseFilename={base_name}",
            f"/DIconFile={rc.ASSETS_DIR / 'litegif.ico'}", ISS_FILE])
    out = rc.RELEASE_DIR / f"{base_name}.exe"
    if not out.is_file():
        raise FileNotFoundError(f"ISCC nao gerou {out}")
    return out


def build_portable(portable_dir: Path, version: str) -> Path:
    out = rc.RELEASE_DIR / rc.artifact_name(version, PLATFORM_TAG, "-portable.zip")
    return rc.make_zip(portable_dir, out, root_name=f"LiteGif-{version}-portable",
                       executables=["litegif.exe"])


def verify_portable_zip(zip_path: Path, version: str) -> str:
    """Extrai o zip num diretorio novo e valida --check em modo portatil sem tocar na home."""
    with tempfile.TemporaryDirectory(prefix="litegif-portable-verify-") as tmp:
        with zipfile.ZipFile(zip_path) as zf:
            names = zf.namelist()
            root = f"LiteGif-{version}-portable/"
            for required in ("litegif.exe", rc.PORTABLE_MARKER, "README-PORTABLE.txt"):
                if root + required not in names:
                    raise RuntimeError(f"{zip_path.name} sem {root + required}")
            zf.extractall(tmp)
        exe = Path(tmp) / root / "litegif.exe"
        # `--check` detecta portable.marker (portable=true), valida internamente que o config
        # resolve para ./data/config.json e smoke_check garante que nada foi gravado na home.
        return rc.smoke_check(exe, expect_portable=True)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--skip-build", action="store_true", help="nao compila; usa --binary")
    parser.add_argument("--binary", type=Path, default=None, help="litegif.exe ja compilado")
    parser.add_argument("--target", default=None, help="alvo Rust (ex. x86_64-pc-windows-msvc)")
    parser.add_argument("--no-verify", action="store_true", help="pula verificacoes")
    args = parser.parse_args(argv)

    version = rc.read_app_version()
    if args.skip_build:
        binary = args.binary or rc.ROOT / "target" / "release" / "litegif.exe"
        if not binary.is_file():
            parser.error(f"binario nao encontrado: {binary}")
    else:
        binary = rc.build_release_binary(args.target)

    print(f"[windows] LiteGif {version} a partir de {binary}")
    installer_dir, portable_dir = stage(binary, version)
    setup_exe = build_installer(installer_dir, version)
    portable_zip = build_portable(portable_dir, version)
    print(f"[windows] gerado {setup_exe.name}\n[windows] gerado {portable_zip.name}")

    if not args.no_verify:
        print("[windows] verificando portable.zip ->", verify_portable_zip(portable_zip, version))
        import verify_windows_installer  # noqa: PLC0415

        result = verify_windows_installer.verify_windows_installer(setup_exe,
                                                                   expected_version=version)
        print(f"[windows] instalador OK -> {result.smoke_output}")

    rc.write_checksums([setup_exe, portable_zip],
                       rc.RELEASE_DIR / f"SHA256SUMS-{PLATFORM_TAG}.txt")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
