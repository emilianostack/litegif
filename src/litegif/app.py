"""Ponto de entrada da aplicacao LiteGif."""

from __future__ import annotations

import argparse
import atexit
import logging
import os
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

from litegif import __version__
from litegif.core.i18n import I18nService
from litegif.core.profiles import PROFILES
from litegif.core.session import SessionManager
from litegif.core.settings import AppSettings, SettingsStore


@dataclass(slots=True)
class AppContext:
    """Servicos base inicializados na abertura do aplicativo."""

    settings_store: SettingsStore
    settings: AppSettings
    i18n: I18nService
    session_manager: SessionManager


def configure_logging() -> None:
    level_name = os.environ.get("LITEGIF_LOG_LEVEL", "INFO").upper()
    level = getattr(logging, level_name, logging.INFO)
    logging.basicConfig(
        level=level,
        format="%(asctime)s %(levelname)s %(name)s: %(message)s",
    )


def create_app_context(
    config_dir: Path | None = None,
    system_locale: str | None = None,
    *,
    temp_dir: Path | None = None,
    cleanup_orphans: bool = False,
) -> AppContext:
    """Carrega configuracoes locais, inicializa i18n e prepara gerenciador de sessoes."""
    store = SettingsStore(config_dir)
    settings = store.load()
    i18n = I18nService(
        settings_store=store,
        settings=settings,
        system_locale=system_locale,
    )
    session_manager = SessionManager(base_temp_dir=temp_dir)
    if cleanup_orphans:
        session_manager.cleanup_orphan_sessions()
    return AppContext(
        settings_store=store,
        settings=settings,
        i18n=i18n,
        session_manager=session_manager,
    )


def run_check() -> int:
    """Verificacao headless usada pelo build_check do portao."""
    ctx = create_app_context()
    assert ctx.i18n.t("app.title") == "LiteGif"
    assert set(PROFILES.keys()) == {"light", "balanced", "high"}
    print(f"LiteGif {__version__} check OK (lang={ctx.i18n.language})")
    return 0


def main(argv: Sequence[str] | None = None) -> int:
    configure_logging()
    parser = argparse.ArgumentParser(prog="litegif", description="LiteGif desktop app")
    parser.add_argument(
        "--check",
        action="store_true",
        help="Executa verificacao headless do ambiente e encerra sem abrir janela.",
    )
    args = parser.parse_args(argv)
    if args.check:
        return run_check()

    import tkinter as tk

    from litegif.platform.screen import enable_dpi_awareness
    from litegif.ui.main_window import MainWindow

    enable_dpi_awareness()
    ctx = create_app_context(cleanup_orphans=True)
    atexit.register(ctx.session_manager.cleanup_all_active)

    root = tk.Tk()
    MainWindow(
        root=root,
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        session_manager=ctx.session_manager,
    )
    root.mainloop()
    return 0
