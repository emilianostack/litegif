"""Controles reutilizaveis da interface grafica do LiteGif."""

from __future__ import annotations

import tkinter as tk
from collections.abc import Callable
from tkinter import ttk

from litegif.core.i18n import I18nService
from litegif.core.models import RecordingState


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
    """Linha do tempo interativa com cursor arrastavel (extensivel para cortes em H-004)."""

    TRACK_PADDING = 14

    def __init__(
        self,
        master: tk.Misc,
        *,
        on_seek_ratio: Callable[[float], None] | None = None,
        height: int = 44,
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
        self._progress: float = 0.0
        self._duration_ms: int = 0

        self.bind("<ButtonPress-1>", self._handle_pointer)
        self.bind("<B1-Motion>", self._handle_pointer)
        self.bind("<Configure>", self._handle_configure)
        self.redraw()

    @property
    def progress(self) -> float:
        return self._progress

    @property
    def duration_ms(self) -> int:
        return self._duration_ms

    def set_duration_ms(self, duration_ms: int) -> None:
        self._duration_ms = max(0, int(duration_ms))
        self.redraw()

    def set_progress(self, ratio: float) -> None:
        self._progress = min(1.0, max(0.0, float(ratio)))
        self.redraw()

    def seek_at_x(self, x: float) -> float:
        width = max(int(self.winfo_width()), int(self.winfo_reqwidth()), 100)
        ratio = ratio_from_canvas_x(x, width, padding=self.TRACK_PADDING)
        self.set_progress(ratio)
        if self._on_seek_ratio is not None:
            self._on_seek_ratio(ratio)
        return ratio

    def _handle_pointer(self, event: tk.Event[tk.Misc]) -> None:
        self.seek_at_x(float(event.x))

    def _handle_configure(self, _event: tk.Event[tk.Misc]) -> None:
        self.redraw()

    def redraw(self) -> None:
        self.delete("all")
        width = max(int(self.winfo_width()), int(self.winfo_reqwidth()), 100)
        height = max(int(self.winfo_height()), int(self.winfo_reqheight()), 44)
        pad = self.TRACK_PADDING
        mid_y = height // 2

        # Trilho base
        self.create_rectangle(
            pad,
            mid_y - 4,
            max(pad + 1, width - pad),
            mid_y + 4,
            fill="#cbd5e1",
            outline="",
        )

        cursor_x = canvas_x_from_ratio(self._progress, width, padding=pad)
        # Progresso percorrido
        self.create_rectangle(
            pad,
            mid_y - 4,
            cursor_x,
            mid_y + 4,
            fill="#2563eb",
            outline="",
        )

        # Alca do cursor arrastavel
        self.create_line(cursor_x, 6, cursor_x, height - 6, fill="#1d4ed8", width=2)
        self.create_oval(
            cursor_x - 6,
            mid_y - 6,
            cursor_x + 6,
            mid_y + 6,
            fill="#1d4ed8",
            outline="#ffffff",
            width=2,
        )
