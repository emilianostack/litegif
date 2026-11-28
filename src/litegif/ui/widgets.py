"""Controles reutilizaveis da interface grafica do LiteGif."""

from __future__ import annotations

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
