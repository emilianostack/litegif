"""Testes unitarios e de regressao para SettingsStore (B-001)."""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from litegif.app import create_app_context, main
from litegif.core.settings import AppSettings, SettingsStore


@pytest.mark.parametrize(
    "raw_bytes",
    [
        b"\xff\xfe",
        b"\x80\x81\xfe\xff",
        b'{"schema_version": 1, "language": "\xff"}',
    ],
)
def test_load_ignores_invalid_utf8_bytes_and_returns_defaults(
    tmp_path: Path,
    raw_bytes: bytes,
) -> None:
    cfg_dir = tmp_path / "cfg"
    cfg_dir.mkdir(parents=True, exist_ok=True)
    (cfg_dir / "config.json").write_bytes(raw_bytes)

    store = SettingsStore(cfg_dir)
    assert store.load() == AppSettings()

    ctx_pt = create_app_context(cfg_dir, system_locale="pt_BR")
    assert ctx_pt.settings == AppSettings()
    assert ctx_pt.i18n.language == "pt-BR"

    ctx_en = create_app_context(cfg_dir, system_locale="fr_FR")
    assert ctx_en.settings == AppSettings()
    assert ctx_en.i18n.language == "en"

    # RNF-04: leitura nao cria arquivos temporarios orfaos.
    assert [p.name for p in cfg_dir.iterdir()] == ["config.json"]


@pytest.mark.parametrize(
    "bad_schema_version",
    [
        "abc",
        None,
        True,
        False,
        [],
        {"v": 1},
        1.5,
        "",
    ],
)
def test_load_ignores_non_numeric_schema_version_and_returns_defaults(
    tmp_path: Path,
    bad_schema_version: object,
) -> None:
    cfg_dir = tmp_path / "cfg"
    cfg_dir.mkdir(parents=True, exist_ok=True)
    payload = {
        "schema_version": bad_schema_version,
        "language": "en",
        "last_save_dir": "/tmp/custom",
        "last_profile": "high",
    }
    (cfg_dir / "config.json").write_text(json.dumps(payload), encoding="utf-8")

    store = SettingsStore(cfg_dir)
    assert store.load() == AppSettings()

    ctx_pt = create_app_context(cfg_dir, system_locale="pt_BR")
    assert ctx_pt.settings == AppSettings()
    assert ctx_pt.i18n.language == "pt-BR"

    ctx_en = create_app_context(cfg_dir, system_locale="de_DE")
    assert ctx_en.settings == AppSettings()
    assert ctx_en.i18n.language == "en"


def test_app_check_succeeds_with_corrupted_config_json(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    cfg_dir = tmp_path / "cfg"
    cfg_dir.mkdir(parents=True, exist_ok=True)
    monkeypatch.setenv("LITEGIF_CONFIG_DIR", str(cfg_dir))

    (cfg_dir / "config.json").write_bytes(b"\xff\xfe")
    assert main(["--check"]) == 0

    (cfg_dir / "config.json").write_text('{"schema_version": "abc"}', encoding="utf-8")
    assert main(["--check"]) == 0

    (cfg_dir / "config.json").write_text('{"schema_version": null}', encoding="utf-8")
    assert main(["--check"]) == 0


def test_load_preserves_valid_config_and_missing_schema_version(tmp_path: Path) -> None:
    cfg_dir = tmp_path / "cfg"
    cfg_dir.mkdir(parents=True, exist_ok=True)
    (cfg_dir / "config.json").write_text(
        json.dumps(
            {
                "schema_version": 1,
                "language": "en",
                "last_save_dir": "/tmp/gifs",
                "last_profile": "light",
            }
        ),
        encoding="utf-8",
    )

    store = SettingsStore(cfg_dir)
    assert store.load() == AppSettings(
        schema_version=1,
        language="en",
        last_save_dir="/tmp/gifs",
        last_profile="light",
    )

    # Config valido sem schema_version continua usando padrao 1.
    (cfg_dir / "config.json").write_text(
        json.dumps({"language": "pt-BR"}),
        encoding="utf-8",
    )
    assert store.load() == AppSettings(schema_version=1, language="pt-BR")
