"""Janela principal do LiteGif com seletor de idioma, captura, gravacao e limpeza."""

from __future__ import annotations

import tkinter as tk
from tkinter import ttk
from typing import Protocol

from litegif.core.capture import CaptureTargetService, RecordingController
from litegif.core.errors import LiteGifError
from litegif.core.i18n import I18nService
from litegif.core.models import RecordingSession
from litegif.core.session import SessionManager
from litegif.core.settings import AppSettings, SettingsStore
from litegif.ui.capture_view import CaptureView
from litegif.ui.theme import apply_theme
from litegif.ui.widgets import format_elapsed_ms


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
        session_manager: SessionManager | None = None,
        recording_controller: RecordingController | None = None,
    ) -> None:
        self.root = root
        self.i18n = i18n
        self.settings_store = settings_store
        self.settings = settings
        self.capture_service = capture_service or CaptureTargetService.from_platform()
        self.session_manager = session_manager or SessionManager()
        self.recording_controller = recording_controller or RecordingController(
            screen_capturer=self.capture_service.screen_capturer,
            session_manager=self.session_manager,
        )

        self.active_recording_session: RecordingSession | None = None
        self._cleaned_up = False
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
            recording_controller=self.recording_controller,
            on_error=self.show_error,
            on_clear_error=self.clear_error,
            on_status=self.set_status,
            on_recording_finished=self.open_editor_for_session,
        )
        self.capture_view.pack(fill="both", expand=True)
        self.register_view(self.capture_view)

        # Painel de transicao para a tela de edicao (H-003 substituira pelo EditorView completo)
        self._editor_panel = ttk.Frame(self._content_frame)
        self._editor_title_lbl = ttk.Label(self._editor_panel, style="Title.TLabel")
        self._editor_title_lbl.pack(anchor="w", pady=(0, 6))
        self._editor_summary_lbl = ttk.Label(self._editor_panel)
        self._editor_summary_lbl.pack(anchor="w", pady=(0, 12))
        self._editor_discard_btn = ttk.Button(
            self._editor_panel,
            command=self.discard_current_session,
        )
        self._editor_discard_btn.pack(anchor="w")

        self._status_lbl = ttk.Label(self._container)
        self._status_lbl.pack(anchor="w")

        self._unsubscribe_i18n = self.i18n.subscribe(self._on_language_changed)
        self._container.bind("<Destroy>", self._on_destroy)
        self.root.protocol("WM_DELETE_WINDOW", self.close)
        self.retranslate()

    @property
    def content_frame(self) -> ttk.Frame:
        """Area destinada as views filhas (captura e editor)."""
        return self._content_frame

    @property
    def is_editor_visible(self) -> bool:
        return self.active_recording_session is not None and bool(
            self._editor_panel.winfo_manager()
        )

    def register_view(self, view: Translatable) -> None:
        """Registra uma view filha para receber retranslate() automatico."""
        if view not in self._views:
            self._views.append(view)
        view.retranslate()

    def unregister_view(self, view: Translatable) -> None:
        """Remove uma view filha da lista de re-traducao automatica."""
        if view in self._views:
            self._views.remove(view)

    def open_editor_for_session(self, session: RecordingSession) -> None:
        """Recebe a sessao gravada e transiciona da captura para a tela de edicao."""
        if (
            self.active_recording_session is not None
            and self.active_recording_session is not session
        ):
            self.session_manager.cleanup_session(self.active_recording_session)
        self.active_recording_session = session
        self.clear_error()
        self.capture_view.pack_forget()
        self._editor_panel.pack(fill="both", expand=True)
        self._update_editor_summary()
        self.set_status(
            "capture.status.finished",
            frames=session.frame_count,
            duration=format_elapsed_ms(session.total_duration_ms),
        )

    def discard_current_session(self) -> None:
        """Descarta a sessao gravada, limpa arquivos temporarios e volta a captura."""
        if self.active_recording_session is not None:
            self.session_manager.cleanup_session(self.active_recording_session)
            self.active_recording_session = None
        self._editor_panel.pack_forget()
        self.capture_view.pack(fill="both", expand=True)
        self.set_status("status.ready")

    def _update_editor_summary(self) -> None:
        self._editor_title_lbl.configure(text=self.i18n.t("editor.placeholder.title"))
        self._editor_discard_btn.configure(text=self.i18n.t("editor.action.discard"))
        session = self.active_recording_session
        if session is None:
            self._editor_summary_lbl.configure(text="")
            return
        self._editor_summary_lbl.configure(
            text=self.i18n.t(
                "editor.placeholder.summary",
                frames=session.frame_count,
                width=session.width,
                height=session.height,
                duration=format_elapsed_ms(session.total_duration_ms),
            )
        )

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

    def cleanup(self) -> None:
        """Cancela gravacao ativa, limpa temporarios e desinscreve listeners."""
        if self._cleaned_up:
            return
        self._cleaned_up = True
        self._unsubscribe_i18n()
        self.recording_controller.shutdown()
        if self.active_recording_session is not None:
            self.session_manager.cleanup_session(self.active_recording_session)
            self.active_recording_session = None
        self.session_manager.cleanup_all_active()

    def close(self) -> None:
        """Handler de WM_DELETE_WINDOW: limpa recursos e fecha a janela."""
        self.cleanup()
        try:
            if self.root.winfo_exists():
                self.root.destroy()
        except tk.TclError:
            pass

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
            self.cleanup()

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
        self._update_editor_summary()
        for view in list(self._views):
            view.retranslate()
