"""Testes unitarios da geracao deterministica de icones (H-009 T1)."""

from __future__ import annotations

import hashlib
import importlib.util
import sys
from pathlib import Path
from types import ModuleType

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent


def _load_script_module(script_name: str) -> ModuleType:
    path = ROOT / "scripts" / script_name
    module_name = f"litegif_script_{path.stem}"
    spec = importlib.util.spec_from_file_location(module_name, path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[module_name] = module
    spec.loader.exec_module(module)
    return module


def _sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def test_generate_icons_creates_valid_png_ico_icns_and_is_deterministic(tmp_path: Path) -> None:
    mod = _load_script_module("generate_icons.py")

    dir_a = tmp_path / "run_a"
    dir_b = tmp_path / "run_b"

    icons_a = mod.generate_icons(dir_a)
    icons_b = mod.generate_icons(dir_b)

    assert icons_a.png_path.is_file()
    assert icons_a.ico_path.is_file()
    assert icons_a.icns_path.is_file()

    # PNG mestre 1024x1024 RGBA com conteudo nao vazio
    with Image.open(icons_a.png_path) as png:
        assert png.format == "PNG"
        assert png.size == (1024, 1024)
        assert png.mode == "RGBA"

    # ICO multi-resolucao contendo todos os tamanhos 16..256 definidos no ADR-007
    with Image.open(icons_a.ico_path) as ico:
        assert ico.format == "ICO"
        ico_sizes = ico.info.get("sizes")
        assert ico_sizes is not None
        expected_sizes = {
            (16, 16),
            (24, 24),
            (32, 32),
            (48, 48),
            (64, 64),
            (128, 128),
            (256, 256),
        }
        assert expected_sizes.issubset(set(ico_sizes))

    # ICNS valido com assinatura magica 'icns' e abertura via Pillow
    icns_bytes = icons_a.icns_path.read_bytes()
    assert icns_bytes[:4] == b"icns"
    assert len(icns_bytes) > 1000
    with Image.open(icons_a.icns_path) as icns:
        assert icns.format == "ICNS"

    # Determinismo: duas execucoes geram exatamente os mesmos bytes (SHA-256 identicos)
    assert _sha256(icons_a.png_path) == _sha256(icons_b.png_path)
    assert _sha256(icons_a.ico_path) == _sha256(icons_b.ico_path)
    assert _sha256(icons_a.icns_path) == _sha256(icons_b.icns_path)


def test_generate_icons_cli_entrypoint(tmp_path: Path) -> None:
    mod = _load_script_module("generate_icons.py")
    out_dir = tmp_path / "cli_out"
    rc = mod.main(["--output-dir", str(out_dir)])
    assert rc == 0
    assert (out_dir / "litegif.png").is_file()
    assert (out_dir / "litegif.ico").is_file()
    assert (out_dir / "litegif.icns").is_file()
