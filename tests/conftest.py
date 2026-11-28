"""Fixtures compartilhadas para os testes do LiteGif."""

from __future__ import annotations

from pathlib import Path

import pytest


@pytest.fixture()
def isolated_config_dir(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    cfg = tmp_path / "config"
    monkeypatch.setenv("LITEGIF_CONFIG_DIR", str(cfg))
    return cfg
