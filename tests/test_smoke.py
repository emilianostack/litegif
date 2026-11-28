"""Testes iniciais do esqueleto do LiteGif (RNF-04, configuracoes e perfis)."""

from __future__ import annotations

from pathlib import Path

from litegif import __version__
from litegif.app import main
from litegif.core.models import Region
from litegif.core.profiles import PROFILES, get_profile
from litegif.core.settings import AppSettings, SettingsStore


def test_app_check_mode_succeeds(isolated_config_dir: Path) -> None:
    assert __version__
    assert main(["--check"]) == 0


def test_quality_profiles_hierarchy() -> None:
    light = get_profile("light")
    balanced = get_profile("balanced")
    high = get_profile("high")
    assert set(PROFILES.keys()) == {"light", "balanced", "high"}
    assert light.fps < balanced.fps < high.fps
    assert light.max_colors < balanced.max_colors < high.max_colors
    assert light.scale < balanced.scale < high.scale


def test_settings_roundtrip(isolated_config_dir: Path) -> None:
    store = SettingsStore(isolated_config_dir)
    initial = store.load()
    assert initial.language is None

    store.save(AppSettings(language="pt-BR", last_save_dir="/tmp/gifs", last_profile="light"))
    reloaded = store.load()
    assert reloaded.language == "pt-BR"
    assert reloaded.last_save_dir == "/tmp/gifs"
    assert reloaded.last_profile == "light"


def test_region_min_dimensions() -> None:
    assert Region(0, 0, 16, 16).is_valid()
    assert not Region(0, 0, 15, 16).is_valid()
    assert not Region(0, 0, 16, 10).is_valid()
