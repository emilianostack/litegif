"""Empacotamento nativo de release do LiteGif via PyInstaller com smoke test isolado."""

from __future__ import annotations

import argparse
import os
import platform
import re
import subprocess
import sys
import tempfile
from collections.abc import Mapping
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPEC_FILE = ROOT / "packaging" / "litegif.spec"
ASSETS_DIR = ROOT / "packaging" / "assets"
DIST_DIR = ROOT / "dist"

_PYTHON_ENV_KEYS = (
    "PYTHONHOME",
    "PYTHONPATH",
    "PYTHONSTARTUP",
    "PYTHONUSERBASE",
    "VIRTUAL_ENV",
    "CONDA_PREFIX",
    "PYENV_ROOT",
)


def read_app_version(project_root: Path = ROOT) -> str:
    """Le __version__ diretamente de src/litegif/__init__.py."""
    init_text = (project_root / "src" / "litegif" / "__init__.py").read_text(encoding="utf-8")
    match = re.search(r'__version__\s*=\s*["\']([^"\']+)["\']', init_text)
    if not match:
        raise RuntimeError("Nao foi possivel localizar __version__ em src/litegif/__init__.py")
    return match.group(1)


def expected_bundle_executable(
    dist_dir: Path = DIST_DIR,
    platform_name: str | None = None,
) -> Path:
    """Retorna o caminho esperado do executavel gerado pelo PyInstaller."""
    plat = platform_name or sys.platform
    if plat == "win32":
        return dist_dir / "LiteGif" / "LiteGif.exe"
    if plat == "darwin":
        return dist_dir / "LiteGif.app" / "Contents" / "MacOS" / "LiteGif"
    return dist_dir / "LiteGif" / "LiteGif"


def build_isolated_env(
    base_env: Mapping[str, str] | None = None,
    *,
    config_dir: Path,
) -> dict[str, str]:
    """Cria ambiente sem variaveis/paths de Python para validar independencia do bundle."""
    env = dict(os.environ if base_env is None else base_env)
    for key in _PYTHON_ENV_KEYS:
        env.pop(key, None)

    path_key = next((k for k in env if k.upper() == "PATH"), "PATH")
    raw_path = env.get(path_key, "")
    if raw_path:
        filtered = [
            entry
            for entry in raw_path.split(os.pathsep)
            if entry and "python" not in entry.lower() and ".venv" not in entry.lower()
        ]
        env[path_key] = os.pathsep.join(filtered)

    env["LITEGIF_CONFIG_DIR"] = str(config_dir)
    return env


def ensure_icons(assets_dir: Path = ASSETS_DIR) -> None:
    """Garante que litegif.png, litegif.ico e litegif.icns existam antes do PyInstaller."""
    required = (
        assets_dir / "litegif.png",
        assets_dir / "litegif.ico",
        assets_dir / "litegif.icns",
    )
    if all(p.is_file() for p in required):
        return
    script = ROOT / "scripts" / "generate_icons.py"
    res = subprocess.run(
        [sys.executable, str(script), "--output-dir", str(assets_dir)],
        cwd=ROOT,
        check=False,
    )
    if res.returncode != 0:
        raise RuntimeError(f"Falha ao gerar icones via {script} (codigo {res.returncode})")


def run_isolated_smoke_test(
    executable: Path,
    *,
    expected_version: str | None = None,
    timeout: float = 30.0,
) -> subprocess.CompletedProcess[str]:
    """Executa `<executable> --check` em ambiente isolado sem Python do sistema."""
    exe = Path(executable)
    if not exe.is_file():
        raise FileNotFoundError(f"Executavel do bundle nao encontrado: {exe}")

    version = expected_version or read_app_version()
    with tempfile.TemporaryDirectory(prefix="litegif-smoke-cfg-") as cfg_tmp:
        env = build_isolated_env(config_dir=Path(cfg_tmp))
        res = subprocess.run(
            [str(exe), "--check"],
            cwd=exe.parent,
            env=env,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )

    if res.returncode != 0:
        raise RuntimeError(
            f"Smoke test falhou (codigo {res.returncode}): "
            f"stdout={res.stdout!r} stderr={res.stderr!r}"
        )

    expected_token = f"LiteGif {version} check OK"
    if expected_token not in res.stdout:
        raise RuntimeError(
            f"Saida inesperada no smoke test: esperado {expected_token!r}, obtido {res.stdout!r}"
        )
    return res


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Empacota o LiteGif via PyInstaller e valida com smoke test --check isolado."
    )
    parser.add_argument(
        "--skip-smoke",
        action="store_true",
        help="Pula a execucao do smoke test --check apos o PyInstaller.",
    )
    args = parser.parse_args(argv)

    version = read_app_version()
    print(f"Empacotando LiteGif {version} para {platform.system()} ({platform.machine()})...")
    ensure_icons()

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

    exe_path = expected_bundle_executable()
    if not exe_path.is_file():
        print(f"ERRO: executavel esperado nao encontrado: {exe_path}", file=sys.stderr)
        return 1

    if not args.skip_smoke:
        print(f"Executando smoke test isolado em {exe_path}...")
        smoke = run_isolated_smoke_test(exe_path, expected_version=version)
        print(f"Smoke test OK: {smoke.stdout.strip()}")

    print(f"OK bundle gerado em {exe_path.parent}.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
