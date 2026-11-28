"""Janela principal do LiteGif com seletor de idioma e re-traducao imediata."""

from __future__ import annotations

import tkinter as tk
from tkinter import ttk
from typing import Protocol

from litegif.core.capture import CaptureTargetService
from litegif.core.errors import LiteGifError
from litegif.core.i18n import I18nService
from litegif.core.settings import AppSettings, SettingsStore
from litegif.ui.capture_view import CaptureView
from litegif.ui.theme import apply_theme


class Translatable(Protocol):
    """Contrato para views e componentes que atualizam textos em tempo real."""

    def retranslate(self) -> None: ...


class MainWindow:
    """Janela principal do aplicativo."""

    def __init__(
        self,
        root: tk.Tk,
        i18n: I18nService,
        settings_store: SettingsStore,
        settings: AppSettings,
        capture_service: CaptureTargetService | None = None,
    ) -> None:
        self.root = root
        self.i18n = i18n
        self.settings_store = settings_store
        self.settings = settings
        self.capture_service = capture_service or CaptureTargetService.from_platform()

        self._views: list[Translatable] = []
        self._label_to_lang: dict[str, str] = {}
        self._lang_to_label: dict[str, str] = {}
        self._status_key: str = "status.ready"
        self._status_params: dict[str, object] = {}
        self._error_key: str | None = None
        self._error_params: dict[str, object] = {}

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

        self._lang_var = tk.StringVar()
        self._lang_combo = ttk.Combobox(
            lang_box,
            textvariable=self._lang_var,
            state="readonly",
            width=18,
        )
        self._lang_combo.pack(side="left")
        self._lang_combo.bind("<<ComboboxSelected>>", self._on_language_selected)

        self._subtitle_lbl = ttk.Label(self._container, style="Subtitle.TLabel")
        self._subtitle_lbl.pack(anchor="w", pady=(0, 12))

        self._error_frame = ttk.Frame(self._container)
        self._error_lbl = ttk.Label(
            self._error_frame,
            style="Error.TLabel",
            wraplength=460,
            justify="left",
        )
        self._error_lbl.pack(side="left", fill="x", expand=True, padx=(0, 8))
        self._error_close_btn = ttk.Button(self._error_frame, command=self.clear_error)
        self._error_close_btn.pack(side="right")

        self._content_frame = ttk.Frame(self._container)
        self._content_frame.pack(fill="both", expand=True, pady=(0, 12))

        self.capture_view = CaptureView(
            self._content_frame,
            i18n=self.i18n,
            capture_service=self.capture_service,
            on_error=self.show_error,
            on_clear_error=self.clear_error,
            on_status=self.set_status,
        )
        self.capture_view.pack(fill="both", expand=True)
        self.register_view(self.capture_view)

        self._status_lbl = ttk.Label(self._container)
        self._status_lbl.pack(anchor="w")

        self._unsubscribe_i18n = self.i18n.subscribe(self._on_language_changed)
        self._container.bind("<Destroy>", self._on_destroy)
        self.retranslate()

    @property
    def content_frame(self) -> ttk.Frame:
        """Area destinada as views filhas (captura e editor)."""
        return self._content_frame

    def register_view(self, view: Translatable) -> None:
        """Registra uma view filha para receber retranslate() automatico."""
        if view not in self._views:
            self._views.append(view)
        view.retranslate()

    def unregister_view(self, view: Translatable) -> None:
        """Remove uma view filha da lista de re-traducao automatica."""
        if view in self._views:
            self._views.remove(view)

    def select_language(self, lang_or_label: str) -> None:
        """Seleciona o idioma por codigo (pt-BR/en) ou rotulo exibido no seletor."""
        code = self._label_to_lang.get(lang_or_label, lang_or_label)
        self.i18n.set_language(code)
        if not self.i18n.has_settings_store:
            self.settings.language = code
            self.settings_store.save(self.settings)

    def set_status(self, key: str, **params: object) -> None:
        """Define a mensagem de status atual por chave i18n."""
        self._status_key = key
        self._status_params = dict(params)
        self._status_lbl.configure(text=self.i18n.t(self._status_key, **self._status_params))

    def show_error(self, error: LiteGifError | str, **params: object) -> None:
        """Exibe banner de erro traduzivel que se atualiza ao trocar de idioma."""
        if isinstance(error, LiteGifError):
            self._error_key = error.code
            self._error_params = dict(error.params)
        else:
            self._error_key = error
            self._error_params = dict(params)

        self._error_lbl.configure(text=self.i18n.t(self._error_key, **self._error_params))
        if not self._error_frame.winfo_ismapped():
            self._error_frame.pack(fill="x", pady=(0, 12), before=self._content_frame)

    def clear_error(self) -> None:
        """Limpa e oculta o banner de erro atual."""
        self._error_key = None
        self._error_params = {}
        self._error_lbl.configure(text="")
        if self._error_frame.winfo_ismapped():
            self._error_frame.pack_forget()

    def _refresh_language_selector(self) -> None:
        options = self.i18n.language_options()
        self._lang_to_label = dict(options)
        self._label_to_lang = {label: code for code, label in options}
        labels = tuple(label for _, label in options)
        self._lang_combo.configure(values=labels)
        current_label = self._lang_to_label[self.i18n.language]
        if self._lang_var.get() != current_label:
            self._lang_var.set(current_label)

    def _on_language_selected(self, _event: object) -> None:
        self.select_language(self._lang_var.get())

    def _on_language_changed(self, _lang: str) -> None:
        self.retranslate()

    def _on_destroy(self, event: tk.Event[tk.Misc]) -> None:
        if event.widget is self._container:
            self._unsubscribe_i18n()

    def retranslate(self) -> None:
        self.root.title(self.i18n.t("app.title"))
        self._title_lbl.configure(text=self.i18n.t("app.title"))
        self._subtitle_lbl.configure(text=self.i18n.t("app.subtitle"))
        self._lang_lbl.configure(text=self.i18n.t("lang.label"))
        self._refresh_language_selector()
        self._error_close_btn.configure(text=self.i18n.t("action.close"))
        if self._error_key is not None:
            self._error_lbl.configure(text=self.i18n.t(self._error_key, **self._error_params))
        self._status_lbl.configure(text=self.i18n.t(self._status_key, **self._status_params))
        for view in list(self._views):
            view.retranslate()
