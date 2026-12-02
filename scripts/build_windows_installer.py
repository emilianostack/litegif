"""Gera distribuicao Windows x64: instalador Inno Setup (.exe), portatil (.zip) e SHA256SUMS.txt."""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import zipfile
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_BUNDLE_DIR = ROOT / "dist" / "LiteGif"
DEFAULT_RELEASE_DIR = ROOT / "dist" / "release"
DEFAULT_ISS_FILE = ROOT / "packaging" / "windows" / "litegif.iss"
DEFAULT_ICON_FILE = ROOT / "packaging" / "assets" / "litegif.ico"

# Garante import local de scripts/checksums.py quando executado via python scripts/...
if str(Path(__file__).resolve().parent) not in sys.path:
    sys.path.insert(0, str(Path(__file__).resolve().parent))

import checksums  # noqa: E402


@dataclass(frozen=True, slots=True)
class WindowsReleaseArtifacts:
    """Artefatos Windows x64 produzidos em dist/release."""

    installer_exe: Path
    portable_zip: Path
    checksums_file: Path


def read_app_version(project_root: Path = ROOT) -> str:
    """Le __version__ diretamente de src/litegif/__init__.py."""
    init_text = (project_root / "src" / "litegif" / "__init__.py").read_text(encoding="utf-8")
    match = re.search(r'__version__\s*=\s*["\']([^"\']+)["\']', init_text)
    if not match:
        raise RuntimeError("Nao foi possivel localizar __version__ em src/litegif/__init__.py")
    return match.group(1)


def find_iscc(explicit_path: Path | None = None) -> Path | None:
    """Localiza o compilador ISCC.exe do Inno Setup 6."""
    candidates: list[Path] = []
    if explicit_path is not None:
        candidates.append(Path(explicit_path))

    env_path = os.environ.get("INNO_SETUP_ISCC", "").strip()
    if env_path:
        candidates.append(Path(env_path))

    for binary in ("ISCC", "iscc"):
        found = shutil.which(binary)
        if found:
            candidates.append(Path(found))

    local_app_data = os.environ.get("LOCALAPPDATA", "")
    if local_app_data:
        candidates.append(Path(local_app_data) / "Programs" / "Inno Setup 6" / "ISCC.exe")

    for prog_env in ("ProgramFiles(x86)", "ProgramFiles"):
        prog_base = os.environ.get(prog_env, "")
        if prog_base:
            candidates.append(Path(prog_base) / "Inno Setup 6" / "ISCC.exe")

    for candidate in candidates:
        if candidate.is_file():
            return candidate
    return None


def create_portable_zip(
    bundle_dir: Path,
    zip_path: Path,
    *,
    root_folder_name: str = "LiteGif",
) -> Path:
    """Empacota o diretorio do bundle em arquivo .zip portatil com entradas ordenadas."""
    src_dir = Path(bundle_dir)
    if not src_dir.is_dir():
        raise FileNotFoundError(f"Diretorio de bundle nao encontrado: {src_dir}")

    out_zip = Path(zip_path)
    out_zip.parent.mkdir(parents=True, exist_ok=True)
    tmp_zip = out_zip.with_name(f".{out_zip.name}.tmp")

    files = sorted((p for p in src_dir.rglob("*") if p.is_file()), key=lambda p: p.as_posix())
    if not files:
        raise ValueError(f"Diretorio de bundle vazio: {src_dir}")

    try:
        with zipfile.ZipFile(
            tmp_zip,
            mode="w",
            compression=zipfile.ZIP_DEFLATED,
            compresslevel=9,
        ) as zf:
            for item in files:
                rel = item.relative_to(src_dir).as_posix()
                arcname = f"{root_folder_name}/{rel}" if root_folder_name else rel
                zf.write(item, arcname=arcname)
        tmp_zip.replace(out_zip)
    except Exception:
        tmp_zip.unlink(missing_ok=True)
        raise

    return out_zip


def build_inno_installer(
    iscc_path: Path,
    iss_path: Path,
    *,
    version: str,
    source_dir: Path,
    output_dir: Path,
    output_base: str,
    icon_file: Path,
) -> Path:
    """Compila o instalador .exe usando Inno Setup (ISCC.exe) sem shell=True."""
    out_dir = Path(output_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    cmd = [
        str(iscc_path),
        f"/DAppVersion={version}",
        f"/DSourceDir={Path(source_dir).resolve()}",
        f"/DOutputDir={out_dir.resolve()}",
        f"/DOutputBaseFilename={output_base}",
        f"/DIconFile={Path(icon_file).resolve()}",
        str(Path(iss_path).resolve()),
    ]
    res = subprocess.run(cmd, cwd=ROOT, check=False)
    if res.returncode != 0:
        raise RuntimeError(f"ISCC falhou com codigo {res.returncode}")

    exe_path = out_dir / f"{output_base}.exe"
    if not exe_path.is_file():
        raise FileNotFoundError(f"Instalador esperado nao foi gerado: {exe_path}")
    return exe_path


def build_windows_release(
    *,
    bundle_dir: Path = DEFAULT_BUNDLE_DIR,
    release_dir: Path = DEFAULT_RELEASE_DIR,
    iss_file: Path = DEFAULT_ISS_FILE,
    icon_file: Path = DEFAULT_ICON_FILE,
    iscc_path: Path | None = None,
    version: str | None = None,
    rebuild_bundle: bool = False,
) -> WindowsReleaseArtifacts:
    """Orquestra geracao do pacote portatil .zip, instalador .exe e SHA256SUMS.txt."""
    app_version = version or read_app_version()

    if rebuild_bundle or not (Path(bundle_dir) / "LiteGif.exe").is_file():
        build_script = ROOT / "scripts" / "build_bundle.py"
        res = subprocess.run([sys.executable, str(build_script)], cwd=ROOT, check=False)
        if res.returncode != 0:
            raise RuntimeError(f"Falha ao gerar bundle Windows (codigo {res.returncode})")

    if not Path(icon_file).is_file():
        icon_script = ROOT / "scripts" / "generate_icons.py"
        res = subprocess.run([sys.executable, str(icon_script)], cwd=ROOT, check=False)
        if res.returncode != 0:
            raise RuntimeError(f"Falha ao gerar icones (codigo {res.returncode})")

    iscc = find_iscc(iscc_path)
    if iscc is None:
        raise FileNotFoundError(
            "Inno Setup 6 (ISCC.exe) nao encontrado. "
            "Instale via 'winget install JRSoftware.InnoSetup' ou informe --iscc."
        )

    out_dir = Path(release_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    zip_name = f"LiteGif-{app_version}-windows-x64-portable.zip"
    setup_base = f"LiteGif-{app_version}-windows-x64-setup"

    portable_zip = create_portable_zip(Path(bundle_dir), out_dir / zip_name)
    installer_exe = build_inno_installer(
        iscc,
        Path(iss_file),
        version=app_version,
        source_dir=Path(bundle_dir),
        output_dir=out_dir,
        output_base=setup_base,
        icon_file=Path(icon_file),
    )

    checksums_file = out_dir / "SHA256SUMS.txt"
    checksums.generate_checksums([installer_exe, portable_zip], checksums_file)

    return WindowsReleaseArtifacts(
        installer_exe=installer_exe,
        portable_zip=portable_zip,
        checksums_file=checksums_file,
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Gera instalador Windows (.exe), portatil (.zip) e SHA256SUMS.txt."
    )
    parser.add_argument("--bundle-dir", type=Path, default=DEFAULT_BUNDLE_DIR)
    parser.add_argument("--release-dir", type=Path, default=DEFAULT_RELEASE_DIR)
    parser.add_argument("--iss-file", type=Path, default=DEFAULT_ISS_FILE)
    parser.add_argument("--icon-file", type=Path, default=DEFAULT_ICON_FILE)
    parser.add_argument("--iscc", type=Path, default=None, help="Caminho explicito para ISCC.exe.")
    parser.add_argument(
        "--rebuild-bundle",
        action="store_true",
        help="Reexecuta scripts/build_bundle.py antes de gerar .exe e .zip.",
    )
    args = parser.parse_args(argv)

    artifacts = build_windows_release(
        bundle_dir=args.bundle_dir,
        release_dir=args.release_dir,
        iss_file=args.iss_file,
        icon_file=args.icon_file,
        iscc_path=args.iscc,
        rebuild_bundle=args.rebuild_bundle,
    )
    print(f"OK distribuicao Windows gerada em {artifacts.checksums_file.parent}:")
    print(
        f"  - {artifacts.installer_exe.name} ({artifacts.installer_exe.stat().st_size} bytes)"
    )
    print(
        f"  - {artifacts.portable_zip.name} ({artifacts.portable_zip.stat().st_size} bytes)"
    )
    print(f"  - {artifacts.checksums_file.name}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
