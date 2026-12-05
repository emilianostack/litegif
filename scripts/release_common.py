"""Utilitarios compartilhados pelos scripts de empacotamento (Python stdlib apenas).

Usado por package_windows.py, package_linux.py e package_macos.py. Nao executa nada ao importar.
"""

from __future__ import annotations

import os
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from collections.abc import Iterable, Sequence
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DIST_DIR = ROOT / "dist"
RELEASE_DIR = DIST_DIR / "release"
STAGING_DIR = DIST_DIR / "staging"
PACKAGING_DIR = ROOT / "packaging"
ASSETS_DIR = PACKAGING_DIR / "assets"

APP_NAME = "LiteGif"
BIN_NAME = "litegif"
APP_ID = "io.github.emilianostack.litegif"
PORTABLE_MARKER = "portable.marker"
HOMEPAGE = "https://github.com/emilianostack/litegif"
SUMMARY_PT = "Grave a tela, edite rapido e gere GIFs leves - 100% offline."
SUMMARY_EN = "Record your screen, edit quickly and export lightweight GIFs - 100% offline."

PORTABLE_README = """LiteGif {version} - versao portatil / portable edition

PT-BR
- Esta pasta contem o arquivo portable.marker. Enquanto ele existir ao lado do executavel,
  o LiteGif grava as configuracoes apenas em ./data/config.json (nada em %APPDATA%,
  ~/.config ou ~/Library). Apague portable.marker para usar o modo instalado.
- Verificacao rapida sem abrir janela: litegif --check
- Guia completo e avisos do SmartScreen/Gatekeeper: {homepage}/blob/main/docs/instalacao.md

EN
- This folder contains portable.marker. While it sits next to the executable, LiteGif stores
  settings only in ./data/config.json (nothing in %APPDATA%, ~/.config or ~/Library).
  Delete portable.marker to use installed mode.
- Quick headless check: litegif --check
- Full guide and SmartScreen/Gatekeeper notes: {homepage}/blob/main/docs/instalacao.md
"""


def read_app_version(cargo_toml: Path | None = None) -> str:
    """Le `version` de `[workspace.package]` no Cargo.toml da raiz."""
    text = Path(cargo_toml or ROOT / "Cargo.toml").read_text(encoding="utf-8")
    section = re.search(r"^\[workspace\.package\](.*?)(?=^\[|\Z)", text, re.M | re.S)
    if not section:
        raise ValueError("Cargo.toml sem secao [workspace.package]")
    match = re.search(r'^version\s*=\s*"([^"]+)"', section.group(1), re.M)
    if not match:
        raise ValueError("Cargo.toml sem version em [workspace.package]")
    return match.group(1)


def artifact_name(version: str, platform_tag: str, suffix: str) -> str:
    """Nome padrao de artefato: LiteGif-<ver>-<plataforma><sufixo> (ADR-010)."""
    return f"{APP_NAME}-{version}-{platform_tag}{suffix}"


def run(cmd: Sequence[str], *, cwd: Path | None = None, env: dict[str, str] | None = None,
        timeout: float | None = None, capture: bool = False) -> subprocess.CompletedProcess:
    """Executa comando sem shell, falhando com mensagem clara."""
    printable = " ".join(str(c) for c in cmd)
    print(f"[release] $ {printable}", flush=True)
    res = subprocess.run([str(c) for c in cmd], cwd=cwd or ROOT, env=env, timeout=timeout,
                         check=False, capture_output=capture, text=capture or None,
                         encoding="utf-8" if capture else None,
                         errors="replace" if capture else None)
    if res.returncode != 0:
        detail = ""
        if capture:
            detail = f"\n{res.stdout or ''}{res.stderr or ''}"
        raise RuntimeError(f"comando falhou ({res.returncode}): {printable}{detail}")
    return res


def cargo_env() -> tuple[str, dict[str, str]]:
    """Reaproveita a resolucao de cargo/toolchain do portao (inclui dlltool no windows-gnu)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import cargo_gate  # noqa: PLC0415

    return cargo_gate.resolve_cargo_env()


def build_release_binary(target: str | None = None) -> Path:
    """Compila `litegif` em modo release e devolve o caminho do binario."""
    cargo, env = cargo_env()
    cmd = [cargo, "build", "--release", "--locked", "-p", "litegif-app", "--bin", BIN_NAME]
    if target:
        cmd += ["--target", target]
    run(cmd, env=env)
    target_root = Path(env.get("CARGO_TARGET_DIR", str(ROOT / "target")))
    if not target_root.is_absolute():
        target_root = ROOT / target_root
    out_dir = target_root / target / "release" if target else target_root / "release"
    exe = out_dir / (BIN_NAME + (".exe" if _target_is_windows(target) else ""))
    if not exe.is_file():
        raise FileNotFoundError(f"binario release nao encontrado: {exe}")
    return exe


def _target_is_windows(target: str | None) -> bool:
    return ("windows" in target) if target else os.name == "nt"


def smoke_check(exe: Path, *, expect_portable: bool | None = None,
                cwd: Path | None = None, env_extra: dict[str, str] | None = None) -> str:
    """Roda `<exe> --check` com HOME/APPDATA isolados e valida a linha de resumo."""
    with tempfile.TemporaryDirectory(prefix="litegif-smoke-home-") as home:
        env = os.environ.copy()
        env.update({"HOME": home, "APPDATA": home, "LOCALAPPDATA": home,
                    "XDG_CONFIG_HOME": str(Path(home) / ".config")})
        if env_extra:
            env.update(env_extra)
        res = run([str(exe), "--check"], cwd=cwd or exe.parent, env=env, timeout=120,
                  capture=True)
        out = (res.stdout or "").strip()
        if "check OK" not in out:
            raise RuntimeError(f"--check sem 'check OK': {out!r}")
        if expect_portable is not None and f"portable={str(expect_portable).lower()}" not in out:
            raise RuntimeError(f"--check com modo portatil inesperado: {out!r}")
        if expect_portable:
            # RNF-07: no modo portatil nada pode ser gravado fora da pasta do app.
            leaked = [str(p) for p in Path(home).rglob("*") if p.is_file()]
            if leaked:
                raise RuntimeError(f"modo portatil gravou fora da pasta do app: {leaked}")
        return out


def reset_dir(path: Path) -> Path:
    if path.exists():
        shutil.rmtree(path)
    path.mkdir(parents=True)
    return path


def write_portable_files(folder: Path, version: str) -> None:
    """Cria portable.marker e README-PORTABLE.txt numa pasta de distribuicao portatil."""
    (folder / PORTABLE_MARKER).write_text(
        "LiteGif portable mode: settings are stored in ./data/config.json\n",
        encoding="utf-8", newline="\n")
    (folder / "README-PORTABLE.txt").write_text(
        PORTABLE_README.format(version=version, homepage=HOMEPAGE), encoding="utf-8",
        newline="\n")


def _is_executable_member(path: Path, executables: Iterable[str]) -> bool:
    return path.name in set(executables)


def make_zip(src_dir: Path, zip_path: Path, *, root_name: str,
             executables: Iterable[str] = ()) -> Path:
    """Cria zip deterministico preservando bit de execucao (Unix) dos arquivos indicados."""
    zip_path.parent.mkdir(parents=True, exist_ok=True)
    execs = list(executables)
    with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for path in sorted(src_dir.rglob("*")):
            rel = Path(root_name) / path.relative_to(src_dir)
            info = zipfile.ZipInfo(rel.as_posix() + ("/" if path.is_dir() else ""),
                                   date_time=(2026, 1, 1, 0, 0, 0))
            if path.is_dir():
                info.external_attr = (0o40755 << 16) | 0x10
                zf.writestr(info, b"")
                continue
            mode = 0o755 if _is_executable_member(path, execs) else 0o644
            info.external_attr = (stat.S_IFREG | mode) << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            zf.writestr(info, path.read_bytes())
    return zip_path


def make_tar_gz(src_dir: Path, tar_path: Path, *, root_name: str,
                executables: Iterable[str] = ()) -> Path:
    """Cria .tar.gz com dono root:root, mtime fixo e permissoes Unix corretas."""
    tar_path.parent.mkdir(parents=True, exist_ok=True)
    execs = set(executables)

    def _filter(ti: tarfile.TarInfo) -> tarfile.TarInfo:
        ti.uid = ti.gid = 0
        ti.uname = ti.gname = "root"
        ti.mtime = 1767225600  # 2026-01-01
        if ti.isdir():
            ti.mode = 0o755
        elif Path(ti.name).name in execs:
            ti.mode = 0o755
        else:
            ti.mode = 0o644
        return ti

    with tarfile.open(tar_path, "w:gz", format=tarfile.GNU_FORMAT) as tf:
        tf.add(src_dir, arcname=root_name, filter=_filter)
    return tar_path


def write_checksums(files: Sequence[Path], out: Path | None = None) -> Path:
    """Gera SHA256SUMS.txt (ou o nome indicado) via scripts/checksums.py."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import checksums  # noqa: PLC0415

    out = out or RELEASE_DIR / "SHA256SUMS.txt"
    checksums.generate_checksums(list(files), out)
    print(f"[release] checksums -> {out}")
    return out
