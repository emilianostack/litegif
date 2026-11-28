"""Ponto de entrada da aplicacao LiteGif."""

from __future__ import annotations

import argparse
import logging
import os
from collections.abc import Sequence

from litegif import __version__
from litegif.core.i18n import I18nService
from litegif.core.profiles import PROFILES
from litegif.core.settings import SettingsStore


def configure_logging() -> None:
    level_name = os.environ.get("LITEGIF_LOG_LEVEL", "INFO").upper()
    level = getattr(logging, level_name, logging.INFO)
    logging.basicConfig(
        level=level,
        format="%(asctime)s %(levelname)s %(name)s: %(message)s",
    )


def run_check() -> int:
    """Verificacao headless usada pelo build_check do portao."""
    store = SettingsStore()
    settings = store.load()
    i18n = I18nService(initial_language=settings.language)
    assert i18n.t("app.title") == "LiteGif"
    assert set(PROFILES.keys()) == {"light", "balanced", "high"}
    print(f"LiteGif {__version__} check OK (lang={i18n.language})")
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

    from litegif.ui.main_window import MainWindow

    store = SettingsStore()
    settings = store.load()
    i18n = I18nService(initial_language=settings.language)

    root = tk.Tk()
    MainWindow(root=root, i18n=i18n, settings_store=store, settings=settings)
    root.mainloop()
    return 0
