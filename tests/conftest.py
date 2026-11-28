"""Fixtures compartilhadas para os testes do LiteGif."""

from __future__ import annotations

import tkinter as tk
from collections.abc import Iterator
from pathlib import Path

import pytest


@pytest.fixture()
def isolated_config_dir(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    cfg = tmp_path / "config"
    monkeypatch.setenv("LITEGIF_CONFIG_DIR", str(cfg))
    return cfg


@pytest.fixture(scope="session")
def tk_root() -> Iterator[tk.Tk]:
    """Cria um unico interpretador Tk por sessao pytest (evita bug do Tcl no Windows)."""
    try:
        root = tk.Tk()
    except tk.TclError as exc:
        pytest.skip(f"Ambiente sem display grafico para Tkinter: {exc}")
    root.withdraw()
    try:
        yield root
    finally:
        root.destroy()
