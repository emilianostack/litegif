"""Persistencia local de preferencias do LiteGif em JSON."""

from __future__ import annotations

import json
import logging
import os
import sys
from dataclasses import asdict, dataclass
from pathlib import Path

from litegif.core.profiles import DEFAULT_PROFILE_ID

logger = logging.getLogger(__name__)

CONFIG_FILENAME = "config.json"


def _parse_schema_version(value: object) -> int | None:
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value
    if isinstance(value, str):
        try:
            return int(value)
        except ValueError:
            return None
    return None


@dataclass(slots=True)
class AppSettings:
    schema_version: int = 1
    language: str | None = None
    last_save_dir: str = ""
    last_profile: str = DEFAULT_PROFILE_ID


def default_config_dir() -> Path:
    """Retorna o diretorio padrao de configuracao para Windows, macOS ou testes."""
    override = os.environ.get("LITEGIF_CONFIG_DIR")
    if override:
        return Path(override)
    if sys.platform == "win32":
        base = os.environ.get("APPDATA")
        return (Path(base) if base else Path.home() / "AppData" / "Roaming") / "LiteGif"
    if sys.platform == "darwin":
        return Path.home() / "Library" / "Application Support" / "LiteGif"
    return Path.home() / ".config" / "litegif"


class SettingsStore:
    """Le e grava config.json de forma atomica e resiliente."""

    def __init__(self, config_dir: Path | None = None) -> None:
        self.config_dir = config_dir or default_config_dir()
        self.config_path = self.config_dir / CONFIG_FILENAME

    def load(self) -> AppSettings:
        if not self.config_path.exists():
            return AppSettings()
        try:
            raw = json.loads(self.config_path.read_text(encoding="utf-8"))
        except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
            logger.warning("Ignorando config.json corrompido em %s: %s", self.config_path, exc)
            return AppSettings()
        if not isinstance(raw, dict):
            logger.warning(
                "Ignorando config.json invalido em %s: raiz nao e objeto JSON",
                self.config_path,
            )
            return AppSettings()
        schema_version = _parse_schema_version(raw.get("schema_version", 1))
        if schema_version is None:
            logger.warning(
                "Ignorando config.json corrompido em %s: schema_version invalido (%r)",
                self.config_path,
                raw.get("schema_version"),
            )
            return AppSettings()
        return AppSettings(
            schema_version=schema_version,
            language=raw.get("language") if isinstance(raw.get("language"), str) else None,
            last_save_dir=(
                raw.get("last_save_dir", "") if isinstance(raw.get("last_save_dir"), str) else ""
            ),
            last_profile=(
                raw.get("last_profile", DEFAULT_PROFILE_ID)
                if isinstance(raw.get("last_profile"), str)
                else DEFAULT_PROFILE_ID
            ),
        )

    def save(self, settings: AppSettings) -> None:
        self.config_dir.mkdir(parents=True, exist_ok=True)
        tmp_path = self.config_path.with_suffix(".json.tmp")
        tmp_path.write_text(
            json.dumps(asdict(settings), ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
        )
        tmp_path.replace(self.config_path)
