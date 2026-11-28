"""Janela inicial do LiteGif (esqueleto base com seletor de idioma)."""

from __future__ import annotations

import tkinter as tk
from tkinter import ttk

from litegif.core.i18n import I18nService
from litegif.core.settings import AppSettings, SettingsStore
from litegif.ui.theme import apply_theme


class MainWindow:
    """Janela principal do aplicativo."""

    def __init__(
        self,
        root: tk.Tk,
        i18n: I18nService,
        settings_store: SettingsStore,
        settings: AppSettings,
    ) -> None:
        self.root = root
        self.i18n = i18n
        self.settings_store = settings_store
        self.settings = settings

        apply_theme(self.root)
        self.root.minsize(560, 360)

        self._container = ttk.Frame(self.root, padding=16)
        self._container.pack(fill="both", expand=True)

        header = ttk.Frame(self._container)
        header.pack(fill="x", pady=(0, 12))

        self._title_lbl = ttk.Label(header, style="Title.TLabel")
        self._title_lbl.pack(side="left")

        lang_box = ttk.Frame(header)
        lang_box.pack(side="right")

        self._lang_lbl = ttk.Label(lang_box)
        self._lang_lbl.pack(side="left", padx=(0, 6))

        self._lang_var = tk.StringVar(value=self.i18n.language)
        self._lang_combo = ttk.Combobox(
            lang_box,
            textvariable=self._lang_var,
            values=("pt-BR", "en"),
            state="readonly",
            width=8,
        )
        self._lang_combo.pack(side="left")
        self._lang_combo.bind("<<ComboboxSelected>>", self._on_language_selected)

        self._subtitle_lbl = ttk.Label(self._container, style="Subtitle.TLabel")
        self._subtitle_lbl.pack(anchor="w", pady=(0, 16))

        self._status_lbl = ttk.Label(self._container)
        self._status_lbl.pack(anchor="w")

        self.i18n.subscribe(self._on_language_changed)
        self.retranslate()

    def _on_language_selected(self, _event: object) -> None:
        selected = self._lang_var.get()
        self.i18n.set_language(selected)
        self.settings.language = selected
        self.settings_store.save(self.settings)

    def _on_language_changed(self, _lang: str) -> None:
        self.retranslate()

    def retranslate(self) -> None:
        self.root.title(self.i18n.t("app.title"))
        self._title_lbl.configure(text=self.i18n.t("app.title"))
        self._subtitle_lbl.configure(text=self.i18n.t("app.subtitle"))
        self._lang_lbl.configure(text=self.i18n.t("lang.label"))
        self._status_lbl.configure(text=self.i18n.t("status.ready"))
