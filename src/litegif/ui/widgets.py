"""Controles reutilizaveis da interface grafica do LiteGif."""

from __future__ import annotations

import tkinter as tk
from collections.abc import Callable
from tkinter import ttk

from litegif.core.i18n import I18nService
from litegif.core.models import RecordingState
from litegif.core.profiles import (
    ALLOWED_FPS_OVERRIDES,
    ALLOWED_SCALE_OVERRIDES,
    DEFAULT_PROFILE_ID,
    ExportOptions,
    format_file_size,
)


def format_elapsed_ms(elapsed_ms: int) -> str:
    """Formata milissegundos decorridos como MM:SS."""
    total_seconds = max(0, int(elapsed_ms) // 1000)
    minutes, seconds = divmod(total_seconds, 60)
    return f"{minutes:02d}:{seconds:02d}"


class RecordingBar(ttk.Frame):
    """Barra de acompanhamento da contagem regressiva e gravacao em andamento."""

    def __init__(
        self,
        master: ttk.Frame,
        *,
        i18n: I18nService,
        on_stop: Callable[[], object],
        on_cancel: Callable[[], object],
    ) -> None:
        super().__init__(master, padding=(8, 8))
        self.i18n = i18n
        self._state: RecordingState = RecordingState.IDLE
        self._countdown_seconds: int = 0
        self._elapsed_ms: int = 0

        self._indicator_lbl = ttk.Label(self, style="Recording.TLabel")
        self._indicator_lbl.pack(side="left", padx=(0, 12))

        self._elapsed_lbl = ttk.Label(self)
        self._elapsed_lbl.pack(side="left", fill="x", expand=True)

        self._cancel_btn = ttk.Button(self, command=on_cancel)
        self._cancel_btn.pack(side="right", padx=(8, 0))

        self._stop_btn = ttk.Button(self, command=on_stop)
        self._stop_btn.pack(side="right")

        self.retranslate()

    @property
    def state(self) -> RecordingState:
        return self._state

    def show_countdown(self, seconds_left: int) -> None:
        """Exibe contagem regressiva com botao Cancelar ativo e Parar desabilitado."""
        self._state = RecordingState.COUNTDOWN
        self._countdown_seconds = max(0, int(seconds_left))
        self._elapsed_ms = 0
        self._stop_btn.state(["disabled"])
        self._cancel_btn.state(["!disabled"])
        self.retranslate()

    def show_recording(self, elapsed_ms: int) -> None:
        """Exibe indicador ativo de gravacao, tempo decorrido e botoes Parar/Cancelar."""
        self._state = RecordingState.RECORDING
        self._elapsed_ms = max(0, int(elapsed_ms))
        self._stop_btn.state(["!disabled"])
        self._cancel_btn.state(["!disabled"])
        self.retranslate()

    def reset(self) -> None:
        """Restaura estado ocioso da barra de gravacao."""
        self._state = RecordingState.IDLE
        self._countdown_seconds = 0
        self._elapsed_ms = 0
        self._stop_btn.state(["disabled"])
        self._cancel_btn.state(["disabled"])
        self.retranslate()

    def retranslate(self) -> None:
        self._stop_btn.configure(text=self.i18n.t("capture.action.stop"))
        self._cancel_btn.configure(text=self.i18n.t("capture.action.cancel"))
        if self._state == RecordingState.COUNTDOWN:
            self._indicator_lbl.configure(
                text=self.i18n.t("capture.recording.countdown", seconds=self._countdown_seconds)
            )
            self._elapsed_lbl.configure(text="")
        elif self._state == RecordingState.RECORDING:
            self._indicator_lbl.configure(
                text=f"● {self.i18n.t('capture.recording.active')}"
            )
            self._elapsed_lbl.configure(
                text=self.i18n.t(
                    "capture.recording.elapsed",
                    elapsed=format_elapsed_ms(self._elapsed_ms),
                )
            )
        else:
            self._indicator_lbl.configure(text="")
            self._elapsed_lbl.configure(text="")


def format_timestamp_ms(time_ms: int) -> str:
    """Formata tempo em milissegundos como MM:SS.d para exibicao na linha do tempo."""
    clamped = max(0, int(time_ms))
    total_tenths = clamped // 100
    tenths = total_tenths % 10
    total_seconds = total_tenths // 10
    minutes, seconds = divmod(total_seconds, 60)
    return f"{minutes:02d}:{seconds:02d}.{tenths}"


def ratio_from_canvas_x(x: float, width: int, padding: int = 12) -> float:
    """Converte coordenada X do canvas da linha do tempo em ratio [0.0, 1.0]."""
    usable = width - 2 * padding
    if usable <= 0:
        return 0.0
    return min(1.0, max(0.0, (x - padding) / usable))


def canvas_x_from_ratio(ratio: float, width: int, padding: int = 12) -> float:
    """Converte ratio [0.0, 1.0] em coordenada X desenhavel no canvas."""
    clamped = min(1.0, max(0.0, float(ratio)))
    usable = max(0, width - 2 * padding)
    return padding + clamped * usable


class TimelineCanvas(tk.Canvas):
    """Linha do tempo interativa com cursor arrastavel, marcadores de trim e cortes."""

    TRACK_PADDING = 14
    HANDLE_HIT_PX = 9

    def __init__(
        self,
        master: tk.Misc,
        *,
        on_seek_ratio: Callable[[float], None] | None = None,
        on_trim_changed: Callable[[float, float], None] | None = None,
        on_selection_changed: Callable[[float, float], None] | None = None,
        height: int = 52,
    ) -> None:
        super().__init__(
            master,
            height=height,
            bg="#f1f5f9",
            highlightthickness=1,
            highlightbackground="#cbd5e1",
            cursor="hand2",
        )
        self._on_seek_ratio = on_seek_ratio
        self._on_trim_changed = on_trim_changed
        self._on_selection_changed = on_selection_changed

        self._progress: float = 0.0
        self._duration_ms: int = 0
        self._trim_start_ratio: float = 0.0
        self._trim_end_ratio: float = 1.0
        self._cut_ratios: list[tuple[float, float]] = []
        self._selection_ratios: tuple[float, float] | None = None
        self._drag_mode: str | None = None
        self._sel_anchor_ratio: float | None = None

        self.bind("<ButtonPress-1>", self._handle_press)
        self.bind("<B1-Motion>", self._handle_motion)
        self.bind("<ButtonRelease-1>", self._handle_release)
        self.bind("<Shift-ButtonPress-1>", self._handle_shift_press)
        self.bind("<Shift-B1-Motion>", self._handle_shift_motion)
        self.bind("<Configure>", self._handle_configure)
        self.redraw()

    @property
    def progress(self) -> float:
        return self._progress

    @property
    def duration_ms(self) -> int:
        return self._duration_ms

    @property
    def trim_start_ratio(self) -> float:
        return self._trim_start_ratio

    @property
    def trim_end_ratio(self) -> float:
        return self._trim_end_ratio

    def set_duration_ms(self, duration_ms: int) -> None:
        self._duration_ms = max(0, int(duration_ms))
        self.redraw()

    def set_progress(self, ratio: float) -> None:
        self._progress = min(1.0, max(0.0, float(ratio)))
        self.redraw()

    def set_trim_ratios(self, start_ratio: float, end_ratio: float) -> None:
        self._trim_start_ratio = min(1.0, max(0.0, float(start_ratio)))
        self._trim_end_ratio = min(1.0, max(self._trim_start_ratio, float(end_ratio)))
        self.redraw()

    def set_cut_ratios(self, cuts: list[tuple[float, float]]) -> None:
        self._cut_ratios = [
            (min(1.0, max(0.0, float(s))), min(1.0, max(0.0, float(e)))) for s, e in cuts if e > s
        ]
        self.redraw()

    def set_selection_ratios(self, selection: tuple[float, float] | None) -> None:
        if selection is None:
            self._selection_ratios = None
        else:
            s, e = min(selection), max(selection)
            self._selection_ratios = (min(1.0, max(0.0, float(s))), min(1.0, max(0.0, float(e))))
        self.redraw()

    def drag_trim_start_to_ratio(self, ratio: float) -> None:
        """Move marcador de inicio (trim) e notifica callback."""
        new_start = min(1.0, max(0.0, float(ratio)))
        if self._on_trim_changed is not None:
            self._on_trim_changed(new_start, self._trim_end_ratio)

    def drag_trim_end_to_ratio(self, ratio: float) -> None:
        """Move marcador de fim (trim) e notifica callback."""
        new_end = min(1.0, max(0.0, float(ratio)))
        if self._on_trim_changed is not None:
            self._on_trim_changed(self._trim_start_ratio, new_end)

    def _canvas_width(self) -> int:
        return max(int(self.winfo_width()), int(self.winfo_reqwidth()), 100)

    def seek_at_x(self, x: float) -> float:
        width = self._canvas_width()
        ratio = ratio_from_canvas_x(x, width, padding=self.TRACK_PADDING)
        self.set_progress(ratio)
        if self._on_seek_ratio is not None:
            self._on_seek_ratio(ratio)
        return ratio

    def _handle_press(self, event: tk.Event[tk.Misc]) -> None:
        self._sel_anchor_ratio = None
        width = self._canvas_width()
        x = float(event.x)
        start_x = canvas_x_from_ratio(self._trim_start_ratio, width, padding=self.TRACK_PADDING)
        end_x = canvas_x_from_ratio(self._trim_end_ratio, width, padding=self.TRACK_PADDING)

        if self._on_trim_changed is not None and abs(x - start_x) <= self.HANDLE_HIT_PX:
            self._drag_mode = "trim_start"
            return
        if self._on_trim_changed is not None and abs(x - end_x) <= self.HANDLE_HIT_PX:
            self._drag_mode = "trim_end"
            return

        self._drag_mode = "seek"
        self.seek_at_x(x)

    def _extend_selection_to_x(self, x: float) -> None:
        if self._sel_anchor_ratio is None:
            return
        width = self._canvas_width()
        ratio = ratio_from_canvas_x(x, width, padding=self.TRACK_PADDING)
        self.set_selection_ratios((self._sel_anchor_ratio, ratio))
        if self._on_selection_changed is not None and self._selection_ratios is not None:
            self._on_selection_changed(*self._selection_ratios)

    def _handle_motion(self, event: tk.Event[tk.Misc]) -> None:
        if self._drag_mode == "select":
            self._extend_selection_to_x(float(event.x))
            return
        width = self._canvas_width()
        ratio = ratio_from_canvas_x(float(event.x), width, padding=self.TRACK_PADDING)
        if self._drag_mode == "trim_start":
            self._trim_start_ratio = min(ratio, self._trim_end_ratio)
            self.redraw()
            return
        if self._drag_mode == "trim_end":
            self._trim_end_ratio = max(ratio, self._trim_start_ratio)
            self.redraw()
            return
        self.seek_at_x(float(event.x))

    def _handle_release(self, _event: tk.Event[tk.Misc]) -> None:
        mode = self._drag_mode
        self._drag_mode = None
        self._sel_anchor_ratio = None
        if mode in {"trim_start", "trim_end"} and self._on_trim_changed is not None:
            self._on_trim_changed(self._trim_start_ratio, self._trim_end_ratio)

    def _handle_shift_press(self, event: tk.Event[tk.Misc]) -> None:
        width = self._canvas_width()
        ratio = ratio_from_canvas_x(float(event.x), width, padding=self.TRACK_PADDING)
        self._drag_mode = "select"
        self._sel_anchor_ratio = ratio
        self.set_selection_ratios((ratio, ratio))

    def _handle_shift_motion(self, event: tk.Event[tk.Misc]) -> None:
        self._extend_selection_to_x(float(event.x))

    def _handle_configure(self, _event: tk.Event[tk.Misc]) -> None:
        self.redraw()

    def redraw(self) -> None:
        self.delete("all")
        width = self._canvas_width()
        height = max(int(self.winfo_height()), int(self.winfo_reqheight()), 52)
        pad = self.TRACK_PADDING
        mid_y = height // 2
        right_edge = max(pad + 1, width - pad)

        # Trilho base
        self.create_rectangle(pad, mid_y - 5, right_edge, mid_y + 5, fill="#cbd5e1", outline="")

        trim_start_x = canvas_x_from_ratio(self._trim_start_ratio, width, padding=pad)
        trim_end_x = canvas_x_from_ratio(self._trim_end_ratio, width, padding=pad)

        # Regioes fora do trim (desativadas)
        if trim_start_x > pad:
            self.create_rectangle(
                pad, mid_y - 5, trim_start_x, mid_y + 5, fill="#94a3b8", outline=""
            )
        if trim_end_x < right_edge:
            self.create_rectangle(
                trim_end_x, mid_y - 5, right_edge, mid_y + 5, fill="#94a3b8", outline=""
            )

        # Progresso ativo ate o cursor
        cursor_x = canvas_x_from_ratio(self._progress, width, padding=pad)
        prog_start = trim_start_x
        prog_end = min(max(cursor_x, trim_start_x), trim_end_x)
        if prog_end > prog_start:
            self.create_rectangle(
                prog_start, mid_y - 5, prog_end, mid_y + 5, fill="#2563eb", outline=""
            )

        # Trechos removidos no meio (vermelho claro)
        for cut_s, cut_e in self._cut_ratios:
            cx1 = canvas_x_from_ratio(cut_s, width, padding=pad)
            cx2 = canvas_x_from_ratio(cut_e, width, padding=pad)
            self.create_rectangle(cx1, mid_y - 6, cx2, mid_y + 6, fill="#ef4444", outline="")

        # Selecao ativa para remocao (ambar)
        if self._selection_ratios is not None:
            sel_s, sel_e = self._selection_ratios
            sx1 = canvas_x_from_ratio(sel_s, width, padding=pad)
            sx2 = canvas_x_from_ratio(sel_e, width, padding=pad)
            self.create_rectangle(
                sx1, mid_y - 8, max(sx1 + 2, sx2), mid_y + 8, fill="#f59e0b", outline="#b45309"
            )

        # Marcadores arrastaveis de inicio e fim (trim)
        for hx in (trim_start_x, trim_end_x):
            self.create_line(hx, 4, hx, height - 4, fill="#16a34a", width=2)
            self.create_rectangle(hx - 4, 4, hx + 4, 13, fill="#16a34a", outline="#ffffff")

        # Alca do cursor de reproducao
        self.create_line(cursor_x, 12, cursor_x, height - 4, fill="#1d4ed8", width=2)
        self.create_oval(
            cursor_x - 6,
            mid_y - 6,
            cursor_x + 6,
            mid_y + 6,
            fill="#1d4ed8",
            outline="#ffffff",
            width=2,
        )


class QualityPanel(ttk.LabelFrame):
    """Painel de selecao de perfil de qualidade, overrides de FPS/escala e progresso."""

    def __init__(
        self,
        master: tk.Misc,
        *,
        i18n: I18nService,
        on_options_changed: Callable[[ExportOptions], None],
        on_generate: Callable[[], object],
        on_cancel: Callable[[], object],
        on_save: Callable[[], object] | None = None,
        on_copy: Callable[[], object] | None = None,
    ) -> None:
        super().__init__(master, padding=(8, 6))
        self.i18n = i18n
        self._on_options_changed = on_options_changed

        self._profile_var = tk.StringVar(value=DEFAULT_PROFILE_ID)
        self._fps_var = tk.StringVar()
        self._scale_var = tk.StringVar()
        self._fps_override: int | None = None
        self._scale_override: float | None = None

        self._size_mode: str = "none"  # "none" | "estimated" | "generated"
        self._size_bytes: int = 0
        self._is_generating: bool = False
        self._progress_percent: int = 0
        self._was_cancelled: bool = False
        self._has_session: bool = False
        self._feedback_key: str | None = None
        self._feedback_params: dict[str, object] = {}

        self._build_ui(on_generate, on_cancel, on_save, on_copy)
        self.retranslate()

    def _build_ui(
        self,
        on_generate: Callable[[], object],
        on_cancel: Callable[[], object],
        on_save: Callable[[], object] | None,
        on_copy: Callable[[], object] | None,
    ) -> None:
        row1 = ttk.Frame(self)
        row1.pack(fill="x")

        self._profile_lbl = ttk.Label(row1)
        self._profile_lbl.pack(side="left", padx=(0, 8))

        self._light_radio = ttk.Radiobutton(
            row1,
            value="light",
            variable=self._profile_var,
            command=self._notify_options_changed,
        )
        self._light_radio.pack(side="left", padx=(0, 10))

        self._balanced_radio = ttk.Radiobutton(
            row1,
            value="balanced",
            variable=self._profile_var,
            command=self._notify_options_changed,
        )
        self._balanced_radio.pack(side="left", padx=(0, 10))

        self._high_radio = ttk.Radiobutton(
            row1,
            value="high",
            variable=self._profile_var,
            command=self._notify_options_changed,
        )
        self._high_radio.pack(side="left", padx=(0, 16))

        self._fps_lbl = ttk.Label(row1)
        self._fps_lbl.pack(side="left", padx=(0, 4))
        self._fps_combo = ttk.Combobox(
            row1,
            textvariable=self._fps_var,
            state="readonly",
            width=8,
        )
        self._fps_combo.pack(side="left", padx=(0, 10))
        self._fps_combo.bind("<<ComboboxSelected>>", self._on_fps_selected)

        self._scale_lbl = ttk.Label(row1)
        self._scale_lbl.pack(side="left", padx=(0, 4))
        self._scale_combo = ttk.Combobox(
            row1,
            textvariable=self._scale_var,
            state="readonly",
            width=8,
        )
        self._scale_combo.pack(side="left")
        self._scale_combo.bind("<<ComboboxSelected>>", self._on_scale_selected)

        row2 = ttk.Frame(self)
        row2.pack(fill="x", pady=(6, 0))

        self._size_lbl = ttk.Label(row2)
        self._size_lbl.pack(side="left", padx=(0, 12))

        self._progress_var = tk.DoubleVar(value=0.0)
        self._progress_bar = ttk.Progressbar(
            row2,
            variable=self._progress_var,
            maximum=100.0,
            length=120,
        )
        self._progress_bar.pack(side="left", padx=(0, 8))

        self._status_lbl = ttk.Label(row2)
        self._status_lbl.pack(side="left", fill="x", expand=True)

        self._cancel_btn = ttk.Button(row2, command=on_cancel)
        self._cancel_btn.pack(side="right", padx=(6, 0))

        self._copy_btn = ttk.Button(row2, command=on_copy or (lambda: None))
        self._copy_btn.pack(side="right", padx=(6, 0))

        self._save_btn = ttk.Button(row2, command=on_save or (lambda: None))
        self._save_btn.pack(side="right", padx=(6, 0))

        self._generate_btn = ttk.Button(row2, command=on_generate)
        self._generate_btn.pack(side="right")

    def current_options(self) -> ExportOptions:
        return ExportOptions(
            profile_id=self._profile_var.get() or DEFAULT_PROFILE_ID,
            fps_override=self._fps_override,
            scale_override=self._scale_override,
        )

    def select_profile(self, profile_id: str) -> None:
        self._profile_var.set(profile_id)
        self._notify_options_changed()

    def set_fps_override(self, fps: int | None) -> None:
        self._fps_override = fps
        self._refresh_override_combos()
        self._notify_options_changed()

    def set_scale_override(self, scale: float | None) -> None:
        self._scale_override = scale
        self._refresh_override_combos()
        self._notify_options_changed()

    def set_has_session(self, has_session: bool) -> None:
        self._has_session = has_session
        if not has_session:
            self._size_mode = "none"
            self._size_bytes = 0
            self._is_generating = False
            self._progress_percent = 0
            self._was_cancelled = False
            self._feedback_key = None
            self._feedback_params = {}
            self._progress_var.set(0.0)
        self._update_states_and_texts()

    def set_estimated_size(self, size_bytes: int) -> None:
        self._size_mode = "estimated"
        self._size_bytes = max(0, int(size_bytes))
        self._update_states_and_texts()

    def set_generated_size(self, size_bytes: int) -> None:
        self._size_mode = "generated"
        self._size_bytes = max(0, int(size_bytes))
        self._is_generating = False
        self._was_cancelled = False
        self._progress_percent = 100
        self._progress_var.set(100.0)
        self._update_states_and_texts()

    def set_feedback(self, key: str | None, **params: object) -> None:
        self._feedback_key = key
        self._feedback_params = dict(params)
        self._was_cancelled = False
        self._update_states_and_texts()

    def set_generating(self, generating: bool, percent: int = 0) -> None:
        self._is_generating = generating
        self._was_cancelled = False
        if generating:
            self._feedback_key = None
            self._feedback_params = {}
        self._progress_percent = min(100, max(0, int(percent)))
        self._progress_var.set(float(self._progress_percent))
        self._update_states_and_texts()

    def set_cancelled(self) -> None:
        self._is_generating = False
        self._was_cancelled = True
        self._progress_percent = 0
        self._progress_var.set(0.0)
        self._update_states_and_texts()

    def _notify_options_changed(self) -> None:
        self._was_cancelled = False
        self._feedback_key = None
        self._feedback_params = {}
        self._on_options_changed(self.current_options())

    def _on_fps_selected(self, _event: object) -> None:
        idx = self._fps_combo.current()
        if idx <= 0:
            self._fps_override = None
        elif idx - 1 < len(ALLOWED_FPS_OVERRIDES):
            self._fps_override = ALLOWED_FPS_OVERRIDES[idx - 1]
        self._notify_options_changed()

    def _on_scale_selected(self, _event: object) -> None:
        idx = self._scale_combo.current()
        if idx <= 0:
            self._scale_override = None
        elif idx - 1 < len(ALLOWED_SCALE_OVERRIDES):
            self._scale_override = ALLOWED_SCALE_OVERRIDES[idx - 1]
        self._notify_options_changed()

    def _refresh_override_combos(self) -> None:
        auto_label = self.i18n.t("editor.quality.auto")
        fps_values = (auto_label, *(str(f) for f in ALLOWED_FPS_OVERRIDES))
        self._fps_combo.configure(values=fps_values)
        if self._fps_override is None:
            self._fps_combo.current(0)
        else:
            self._fps_combo.current(ALLOWED_FPS_OVERRIDES.index(self._fps_override) + 1)

        scale_values = (auto_label, *(f"{round(s * 100)}%" for s in ALLOWED_SCALE_OVERRIDES))
        self._scale_combo.configure(values=scale_values)
        if self._scale_override is None:
            self._scale_combo.current(0)
        else:
            self._scale_combo.current(ALLOWED_SCALE_OVERRIDES.index(self._scale_override) + 1)

    def _update_states_and_texts(self) -> None:
        controls_enabled = self._has_session and not self._is_generating
        ctrl_flag = "!disabled" if controls_enabled else "disabled"
        for widget in (
            self._light_radio,
            self._balanced_radio,
            self._high_radio,
            self._fps_combo,
            self._scale_combo,
            self._generate_btn,
            self._save_btn,
            self._copy_btn,
        ):
            widget.state([ctrl_flag])
        self._cancel_btn.state(["!disabled" if self._is_generating else "disabled"])

        if self._size_mode == "estimated":
            self._size_lbl.configure(
                text=self.i18n.t(
                    "editor.quality.size_estimated",
                    size=format_file_size(self._size_bytes),
                )
            )
        elif self._size_mode == "generated":
            self._size_lbl.configure(
                text=self.i18n.t(
                    "editor.quality.size_generated",
                    size=format_file_size(self._size_bytes),
                )
            )
        else:
            self._size_lbl.configure(text="")

        if self._is_generating:
            self._status_lbl.configure(
                text=self.i18n.t("editor.quality.generating", percent=self._progress_percent)
            )
        elif self._was_cancelled:
            self._status_lbl.configure(text=self.i18n.t("editor.quality.cancelled"))
        elif self._feedback_key is not None:
            self._status_lbl.configure(
                text=self.i18n.t(self._feedback_key, **self._feedback_params)
            )
        else:
            self._status_lbl.configure(text="")

    def retranslate(self) -> None:
        self.configure(text=self.i18n.t("editor.quality.section"))
        self._profile_lbl.configure(text=self.i18n.t("editor.quality.profile_label"))
        self._light_radio.configure(text=self.i18n.t("profile.light"))
        self._balanced_radio.configure(text=self.i18n.t("profile.balanced"))
        self._high_radio.configure(text=self.i18n.t("profile.high"))
        self._fps_lbl.configure(text=self.i18n.t("editor.quality.fps_label"))
        self._scale_lbl.configure(text=self.i18n.t("editor.quality.scale_label"))
        self._generate_btn.configure(text=self.i18n.t("editor.quality.generate_btn"))
        self._save_btn.configure(text=self.i18n.t("editor.action.save_gif"))
        self._copy_btn.configure(text=self.i18n.t("editor.action.copy_gif"))
        self._cancel_btn.configure(text=self.i18n.t("editor.quality.cancel_btn"))
        self._refresh_override_combos()
        self._update_states_and_texts()
