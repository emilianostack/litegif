"""Tela de selecao do modo de captura e controle de gravacao (H-001 e H-002)."""

from __future__ import annotations

import queue
import tkinter as tk
from collections.abc import Callable
from tkinter import ttk

from litegif.core.capture import CaptureTargetService, RecordingController
from litegif.core.errors import LiteGifError
from litegif.core.i18n import I18nService
from litegif.core.models import (
    CaptureMode,
    CaptureTarget,
    RecordingSession,
    RecordingState,
    Region,
)
from litegif.platform.contracts import MonitorInfo, WindowInfo
from litegif.ui.area_overlay import AreaSelectionOverlay
from litegif.ui.widgets import RecordingBar

OverlayLauncher = Callable[
    [Region, Callable[[Region], None], Callable[[], None]],
    object,
]


class CaptureView(ttk.Frame):
    """View principal para selecionar alvo de captura, gravar, parar e cancelar."""

    def __init__(
        self,
        master: ttk.Frame,
        *,
        i18n: I18nService,
        capture_service: CaptureTargetService,
        on_error: Callable[[LiteGifError | str], None],
        on_clear_error: Callable[[], None],
        on_status: Callable[..., None],
        recording_controller: RecordingController | None = None,
        on_start_recording: Callable[[CaptureTarget], None] | None = None,
        on_recording_finished: Callable[[RecordingSession], None] | None = None,
        overlay_launcher: OverlayLauncher | None = None,
    ) -> None:
        super().__init__(master)
        self.i18n = i18n
        self.capture_service = capture_service
        self.recording_controller = recording_controller
        self._on_error = on_error
        self._on_clear_error = on_clear_error
        self._on_status = on_status
        self._on_start_recording = on_start_recording
        self._on_recording_finished = on_recording_finished
        self._overlay_launcher = overlay_launcher

        self._mode_var = tk.StringVar(value=self.capture_service.mode.value)
        self._windows: list[WindowInfo] = []
        self._monitors: list[MonitorInfo] = []
        self._selected_window_idx: int | None = None
        self._selected_monitor_idx: int | None = None
        self._active_overlay: AreaSelectionOverlay | None = None
        self._ui_queue: queue.SimpleQueue[Callable[[], None]] = queue.SimpleQueue()
        self._poll_after_id: str | None = None

        self._build_ui()
        self._bind_recording_controller()
        self._show_mode_panel(self.capture_service.mode)
        self.bind("<Destroy>", self._on_view_destroy)
        self.retranslate()

    def _build_ui(self) -> None:
        self._mode_frame = ttk.LabelFrame(self, padding=12)
        self._mode_frame.pack(fill="x", pady=(0, 12))

        radios = ttk.Frame(self._mode_frame)
        radios.pack(fill="x")

        self._area_radio = ttk.Radiobutton(
            radios,
            value=CaptureMode.AREA.value,
            variable=self._mode_var,
            command=self._on_mode_changed,
        )
        self._area_radio.pack(side="left", padx=(0, 16))

        self._window_radio = ttk.Radiobutton(
            radios,
            value=CaptureMode.WINDOW.value,
            variable=self._mode_var,
            command=self._on_mode_changed,
        )
        self._window_radio.pack(side="left", padx=(0, 16))

        self._screen_radio = ttk.Radiobutton(
            radios,
            value=CaptureMode.SCREEN.value,
            variable=self._mode_var,
            command=self._on_mode_changed,
        )
        self._screen_radio.pack(side="left")

        self._options_host = ttk.Frame(self)
        self._options_host.pack(fill="x", pady=(0, 12))

        self._area_panel = ttk.Frame(self._options_host)
        self._select_area_btn = ttk.Button(self._area_panel, command=self.open_area_selector)
        self._select_area_btn.pack(side="left", padx=(0, 12))
        self._area_info_lbl = ttk.Label(self._area_panel)
        self._area_info_lbl.pack(side="left", fill="x", expand=True)

        self._window_panel = ttk.Frame(self._options_host)
        self._window_lbl = ttk.Label(self._window_panel)
        self._window_lbl.pack(side="left", padx=(0, 8))
        self._window_var = tk.StringVar()
        self._window_combo = ttk.Combobox(
            self._window_panel,
            textvariable=self._window_var,
            state="readonly",
            width=36,
        )
        self._window_combo.pack(side="left", fill="x", expand=True, padx=(0, 8))
        self._window_combo.bind("<<ComboboxSelected>>", self._on_window_selected)
        self._refresh_windows_btn = ttk.Button(self._window_panel, command=self.refresh_windows)
        self._refresh_windows_btn.pack(side="right")

        self._screen_panel = ttk.Frame(self._options_host)
        self._screen_lbl = ttk.Label(self._screen_panel)
        self._screen_lbl.pack(side="left", padx=(0, 8))
        self._screen_var = tk.StringVar()
        self._screen_combo = ttk.Combobox(
            self._screen_panel,
            textvariable=self._screen_var,
            state="readonly",
            width=36,
        )
        self._screen_combo.pack(side="left", fill="x", expand=True, padx=(0, 8))
        self._screen_combo.bind("<<ComboboxSelected>>", self._on_monitor_selected)
        self._refresh_monitors_btn = ttk.Button(self._screen_panel, command=self.refresh_monitors)
        self._refresh_monitors_btn.pack(side="right")

        self.recording_bar = RecordingBar(
            self,
            i18n=self.i18n,
            on_stop=self.stop_recording,
            on_cancel=self.cancel_recording,
        )

        self._footer = ttk.Frame(self)
        self._footer.pack(fill="x")
        self._target_lbl = ttk.Label(self._footer)
        self._target_lbl.pack(side="left", fill="x", expand=True)
        self._record_btn = ttk.Button(self._footer, command=self.start_recording)
        self._record_btn.pack(side="right")

        self._interactive_controls: tuple[ttk.Widget, ...] = (
            self._area_radio,
            self._window_radio,
            self._screen_radio,
            self._select_area_btn,
            self._window_combo,
            self._refresh_windows_btn,
            self._screen_combo,
            self._refresh_monitors_btn,
            self._record_btn,
        )

    def _bind_recording_controller(self) -> None:
        if self.recording_controller is None:
            return
        self.recording_controller.on_countdown_tick = lambda sec: self._dispatch_ui(
            lambda: self._on_countdown_tick_ui(sec)
        )
        self.recording_controller.on_elapsed_changed = lambda ms: self._dispatch_ui(
            lambda: self._on_elapsed_changed_ui(ms)
        )
        self.recording_controller.on_finished = lambda session: self._dispatch_ui(
            lambda: self._on_recording_finished_ui(session)
        )
        self.recording_controller.on_cancelled = lambda: self._dispatch_ui(
            self._on_recording_cancelled_ui
        )
        self.recording_controller.on_error = lambda err: self._dispatch_ui(
            lambda: self._on_recording_error_ui(err)
        )

    def _dispatch_ui(self, fn: Callable[[], None]) -> None:
        """Enfileira callback da worker thread sem tocar em Tk fora da main thread."""
        self._ui_queue.put(fn)

    def drain_ui_events(self) -> None:
        """Processa na main thread todos os eventos pendentes da gravacao."""
        while True:
            try:
                fn = self._ui_queue.get_nowait()
            except queue.Empty:
                break
            fn()

    def _start_polling(self) -> None:
        if self._poll_after_id is not None:
            return
        self._schedule_next_poll()

    def _schedule_next_poll(self) -> None:
        try:
            if self.winfo_exists():
                self._poll_after_id = self.after(30, self._poll_tick)
        except tk.TclError:
            self._poll_after_id = None

    def _stop_polling(self) -> None:
        if self._poll_after_id is not None:
            try:
                if self.winfo_exists():
                    self.after_cancel(self._poll_after_id)
            except tk.TclError:
                pass
            self._poll_after_id = None

    def _poll_tick(self) -> None:
        self._poll_after_id = None
        if not self.winfo_exists():
            return
        still_active = (
            self.recording_controller is not None
            and self.recording_controller.state != RecordingState.IDLE
        )
        self.drain_ui_events()
        if still_active or not self._ui_queue.empty():
            self._schedule_next_poll()

    def _on_view_destroy(self, event: tk.Event[tk.Misc]) -> None:
        if event.widget is self:
            self._stop_polling()

    def _set_controls_enabled(self, enabled: bool) -> None:
        flag = "!disabled" if enabled else "disabled"
        for widget in self._interactive_controls:
            widget.state([flag])

    def _show_recording_bar(self) -> None:
        if not self.recording_bar.winfo_manager():
            self.recording_bar.pack(fill="x", pady=(0, 12), before=self._footer)

    def _hide_recording_bar(self) -> None:
        self.recording_bar.reset()
        if self.recording_bar.winfo_manager():
            self.recording_bar.pack_forget()

    def _on_countdown_tick_ui(self, seconds_left: int) -> None:
        if not self.winfo_exists():
            return
        self._show_recording_bar()
        self.recording_bar.show_countdown(seconds_left)

    def _on_elapsed_changed_ui(self, elapsed_ms: int) -> None:
        if not self.winfo_exists():
            return
        self._show_recording_bar()
        self.recording_bar.show_recording(elapsed_ms)

    def _on_recording_finished_ui(self, session: RecordingSession) -> None:
        if not self.winfo_exists():
            return
        self._hide_recording_bar()
        self._set_controls_enabled(True)
        if self._on_recording_finished is not None:
            self._on_recording_finished(session)

    def _on_recording_cancelled_ui(self) -> None:
        if not self.winfo_exists():
            return
        self._hide_recording_bar()
        self._set_controls_enabled(True)
        self._on_clear_error()
        self._on_status("capture.status.cancelled")

    def _on_recording_error_ui(self, error: LiteGifError) -> None:
        if not self.winfo_exists():
            return
        self._hide_recording_bar()
        self._set_controls_enabled(True)
        self._on_error(error)

    def select_mode(self, mode: CaptureMode) -> None:
        """Altera o modo de captura ativo (Area, Janela ou Tela inteira)."""
        self._mode_var.set(mode.value)
        self._on_mode_changed()

    def _on_mode_changed(self) -> None:
        mode = CaptureMode(self._mode_var.get())
        self.capture_service.set_mode(mode)
        self._on_clear_error()
        self._show_mode_panel(mode)
        if mode == CaptureMode.WINDOW:
            self.refresh_windows()
        elif mode == CaptureMode.SCREEN:
            self.refresh_monitors()
        self._update_target_summary()

    def _show_mode_panel(self, mode: CaptureMode) -> None:
        for panel in (self._area_panel, self._window_panel, self._screen_panel):
            panel.pack_forget()
        if mode == CaptureMode.AREA:
            self._area_panel.pack(fill="x")
        elif mode == CaptureMode.WINDOW:
            self._window_panel.pack(fill="x")
        else:
            self._screen_panel.pack(fill="x")

    def open_area_selector(self) -> None:
        """Abre o overlay para arrastar a area recortada na tela."""
        self._on_clear_error()
        try:
            self.capture_service.ensure_permission()
        except LiteGifError as err:
            self._on_error(err)
            return

        bounds = self.capture_service.virtual_desktop_bounds()
        if self._active_overlay is not None:
            self._active_overlay.close()
            self._active_overlay = None

        if self._overlay_launcher is not None:
            self._overlay_launcher(bounds, self.apply_selected_area, self._on_area_cancelled)
            return

        self._active_overlay = AreaSelectionOverlay(
            self.winfo_toplevel(),
            bounds=bounds,
            i18n=self.i18n,
            on_selected=self.apply_selected_area,
            on_cancelled=self._on_area_cancelled,
        )

    def apply_selected_area(self, region: Region) -> None:
        """Aplica a area escolhida no overlay, validando minimo de 16x16 px."""
        self._active_overlay = None
        try:
            self.capture_service.select_area(region)
        except LiteGifError as err:
            self._on_error(err)
            self._update_target_summary()
            return
        self._on_clear_error()
        self._update_target_summary()

    def _on_area_cancelled(self) -> None:
        self._active_overlay = None

    def refresh_windows(self) -> None:
        """Recarrega a lista de janelas abertas disponiveis."""
        self._windows = self.capture_service.list_windows()
        self._selected_window_idx = None
        if not self._windows:
            self._window_combo.configure(values=())
            self._window_var.set(self.i18n.t("capture.window.empty"))
            self.capture_service.clear_target()
            self._update_target_summary()
            return

        labels = tuple(
            f"{win.title} ({win.region.width}x{win.region.height})" for win in self._windows
        )
        self._window_combo.configure(values=labels)
        self._window_combo.current(0)
        self._apply_window_by_index(0)

    def _on_window_selected(self, _event: object) -> None:
        idx = self._window_combo.current()
        if 0 <= idx < len(self._windows):
            self._apply_window_by_index(idx)

    def _apply_window_by_index(self, idx: int) -> None:
        self._selected_window_idx = idx
        try:
            self.capture_service.select_window(self._windows[idx])
        except LiteGifError as err:
            self._on_error(err)
            self._update_target_summary()
            return
        self._on_clear_error()
        self._update_target_summary()

    def _format_monitor_label(self, mon: MonitorInfo) -> str:
        key = "capture.screen.item_primary" if mon.is_primary else "capture.screen.item"
        return self.i18n.t(
            key,
            id=mon.id,
            width=mon.region.width,
            height=mon.region.height,
        )

    def refresh_monitors(self) -> None:
        """Recarrega a lista de monitores disponiveis e seleciona o primario por padrao."""
        self._monitors = self.capture_service.list_monitors()
        self._selected_monitor_idx = None
        if not self._monitors:
            self._screen_combo.configure(values=())
            self._screen_var.set(self.i18n.t("capture.screen.empty"))
            self.capture_service.clear_target()
            self._update_target_summary()
            return

        labels = tuple(self._format_monitor_label(m) for m in self._monitors)
        self._screen_combo.configure(values=labels)
        primary_idx = next((i for i, m in enumerate(self._monitors) if m.is_primary), 0)
        self._screen_combo.current(primary_idx)
        self._apply_monitor_by_index(primary_idx)

    def _on_monitor_selected(self, _event: object) -> None:
        idx = self._screen_combo.current()
        if 0 <= idx < len(self._monitors):
            self._apply_monitor_by_index(idx)

    def _apply_monitor_by_index(self, idx: int) -> None:
        self._selected_monitor_idx = idx
        try:
            self.capture_service.select_monitor(self._monitors[idx])
        except LiteGifError as err:
            self._on_error(err)
            self._update_target_summary()
            return
        self._on_clear_error()
        self._update_target_summary()

    def start_recording(self) -> CaptureTarget | None:
        """Valida permissao/alvo e inicia contagem regressiva e gravacao local."""
        if (
            self.recording_controller is not None
            and self.recording_controller.state != RecordingState.IDLE
        ):
            return None

        try:
            target = self.capture_service.validate_ready_to_record()
        except LiteGifError as err:
            self._on_error(err)
            return None

        self._on_clear_error()
        self._on_status(
            "capture.status.target_ready",
            width=target.region.width,
            height=target.region.height,
        )
        if self._on_start_recording is not None:
            self._on_start_recording(target)

        if self.recording_controller is not None:
            self._set_controls_enabled(False)
            self._show_recording_bar()
            countdown = self.recording_controller.countdown_seconds
            if countdown > 0:
                self.recording_bar.show_countdown(countdown)
            else:
                self.recording_bar.show_recording(0)
            self._start_polling()
            self.recording_controller.start(target)

        return target

    def stop_recording(self) -> RecordingSession | None:
        """Encerra gravacao em andamento imediatamente e envia sessao para edicao."""
        if self.recording_controller is None:
            return None
        session = self.recording_controller.stop()
        self._stop_polling()
        self.drain_ui_events()
        return session

    def cancel_recording(self) -> None:
        """Cancela contagem regressiva ou gravacao e apaga arquivos temporarios."""
        if self.recording_controller is None:
            return
        self.recording_controller.cancel()
        self._stop_polling()
        self.drain_ui_events()

    def _update_target_summary(self) -> None:
        target = self.capture_service.current_target
        if target is None:
            self._area_info_lbl.configure(text=self.i18n.t("capture.area.none"))
            self._target_lbl.configure(text=self.i18n.t("capture.target.none"))
            return

        reg = target.region
        if target.mode == CaptureMode.AREA:
            self._area_info_lbl.configure(
                text=self.i18n.t(
                    "capture.area.selected",
                    width=reg.width,
                    height=reg.height,
                    left=reg.left,
                    top=reg.top,
                )
            )
            label = self.i18n.t("capture.mode.area")
        elif target.mode == CaptureMode.SCREEN and self._selected_monitor_idx is not None:
            label = self._format_monitor_label(self._monitors[self._selected_monitor_idx])
        else:
            label = target.label

        self._target_lbl.configure(
            text=self.i18n.t(
                "capture.target.ready",
                label=label,
                width=reg.width,
                height=reg.height,
            )
        )

    def retranslate(self) -> None:
        self._mode_frame.configure(text=self.i18n.t("capture.mode.title"))
        self._area_radio.configure(text=self.i18n.t("capture.mode.area"))
        self._window_radio.configure(text=self.i18n.t("capture.mode.window"))
        self._screen_radio.configure(text=self.i18n.t("capture.mode.screen"))
        self._select_area_btn.configure(text=self.i18n.t("capture.area.select_btn"))
        self._window_lbl.configure(text=self.i18n.t("capture.window.label"))
        self._screen_lbl.configure(text=self.i18n.t("capture.screen.label"))
        self._refresh_windows_btn.configure(text=self.i18n.t("capture.action.refresh"))
        self._refresh_monitors_btn.configure(text=self.i18n.t("capture.action.refresh"))
        self._record_btn.configure(text=self.i18n.t("capture.action.record"))
        self.recording_bar.retranslate()

        if not self._windows:
            self._window_var.set(self.i18n.t("capture.window.empty"))
        if self._monitors:
            labels = tuple(self._format_monitor_label(m) for m in self._monitors)
            self._screen_combo.configure(values=labels)
            if self._selected_monitor_idx is not None:
                self._screen_combo.current(self._selected_monitor_idx)
        else:
            self._screen_var.set(self.i18n.t("capture.screen.empty"))

        self._update_target_summary()
