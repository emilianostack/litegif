"""Tela de edicao do LiteGif: pre-visualizacao, linha do tempo e descarte (H-003)."""

from __future__ import annotations

import tkinter as tk
from collections.abc import Callable
from tkinter import messagebox, ttk

from PIL import ImageTk

from litegif.core.errors import LiteGifError
from litegif.core.i18n import I18nService
from litegif.core.models import RecordingSession
from litegif.core.playback import PlaybackController
from litegif.ui.widgets import TimelineCanvas, format_elapsed_ms, format_timestamp_ms

DiscardConfirmer = Callable[[str, str], bool]


class EditorView(ttk.Frame):
    """Tela de edicao com pre-visualizacao sob demanda, Play/Pause, timeline e Descartar."""

    DEFAULT_CANVAS_WIDTH = 520
    DEFAULT_CANVAS_HEIGHT = 280

    def __init__(
        self,
        master: ttk.Frame,
        *,
        i18n: I18nService,
        on_discard_confirmed: Callable[[], None],
        on_error: Callable[[LiteGifError | str], None] | None = None,
        confirm_discard: DiscardConfirmer | None = None,
    ) -> None:
        super().__init__(master)
        self.i18n = i18n
        self._on_discard_confirmed = on_discard_confirmed
        self._on_error = on_error
        self._confirm_discard = confirm_discard

        self._playback: PlaybackController | None = None
        self._play_after_id: str | None = None
        self._photo_image: ImageTk.PhotoImage | None = None
        self._canvas_image_id: int | None = None
        self._last_rendered_index: int | None = None

        self._build_ui()
        self.bind("<Destroy>", self._on_view_destroy)
        self.retranslate()

    def _build_ui(self) -> None:
        header = ttk.Frame(self)
        header.pack(fill="x", pady=(0, 8))

        self._title_lbl = ttk.Label(header, style="Title.TLabel")
        self._title_lbl.pack(anchor="w")

        self._summary_lbl = ttk.Label(header)
        self._summary_lbl.pack(anchor="w", pady=(2, 0))

        self.preview_canvas = tk.Canvas(
            self,
            width=self.DEFAULT_CANVAS_WIDTH,
            height=self.DEFAULT_CANVAS_HEIGHT,
            bg="#111827",
            highlightthickness=1,
            highlightbackground="#334155",
        )
        self.preview_canvas.pack(fill="both", expand=True, pady=(0, 8))
        self.preview_canvas.bind("<Configure>", self._on_preview_resize)

        self.timeline = TimelineCanvas(self, on_seek_ratio=self._on_timeline_seek)
        self.timeline.pack(fill="x", pady=(0, 8))

        controls = ttk.Frame(self)
        controls.pack(fill="x")

        self._play_pause_btn = ttk.Button(controls, command=self.toggle_playback)
        self._play_pause_btn.pack(side="left", padx=(0, 10))

        self._time_lbl = ttk.Label(controls)
        self._time_lbl.pack(side="left", padx=(0, 12))

        self._frame_lbl = ttk.Label(controls)
        self._frame_lbl.pack(side="left", fill="x", expand=True)

        self._discard_btn = ttk.Button(controls, command=self.request_discard)
        self._discard_btn.pack(side="right")

    @property
    def playback(self) -> PlaybackController | None:
        return self._playback

    @property
    def session(self) -> RecordingSession | None:
        return self._playback.session if self._playback is not None else None

    def load_session(self, session: RecordingSession) -> None:
        """Carrega uma sessao gravada no editor e exibe o primeiro quadro."""
        self.unload_session()
        self._playback = PlaybackController(session)
        self.timeline.set_duration_ms(self._playback.total_duration_ms)
        self._render_current_frame()
        self.retranslate()

    def unload_session(self) -> None:
        """Para timers, libera cache de quadros e limpa o canvas."""
        self._cancel_playback_timer()
        if self._playback is not None:
            self._playback.close()
            self._playback = None
        self._photo_image = None
        self._canvas_image_id = None
        self._last_rendered_index = None
        if self.winfo_exists():
            self.preview_canvas.delete("all")
            self.timeline.set_duration_ms(0)
            self.timeline.set_progress(0.0)

    def toggle_playback(self) -> bool:
        """Alterna entre reproduzir e pausar a pre-visualizacao."""
        if self._playback is None:
            return False
        playing = self._playback.toggle_play()
        if playing:
            self._schedule_next_frame()
        else:
            self._cancel_playback_timer()
        self._update_controls_text()
        return playing

    def play(self) -> bool:
        if self._playback is None:
            return False
        started = self._playback.play()
        if started:
            self._schedule_next_frame()
        self._update_controls_text()
        return started

    def pause(self) -> None:
        self._cancel_playback_timer()
        if self._playback is not None:
            self._playback.pause()
        self._update_controls_text()

    def seek_ratio(self, ratio: float) -> None:
        """Move o cursor na linha do tempo e atualiza imediatamente a imagem exibida."""
        if self._playback is None:
            return
        self._playback.seek_ratio(ratio)
        self._render_current_frame()

    def request_discard(self) -> bool:
        """Solicita confirmacao antes de descartar a gravacao atual e voltar a captura."""
        title = self.i18n.t("editor.discard.confirm_title")
        message = self.i18n.t("editor.discard.confirm_message")
        if self._confirm_discard is not None:
            confirmed = bool(self._confirm_discard(title, message))
        else:
            confirmed = bool(
                messagebox.askyesno(title, message, parent=self.winfo_toplevel())
            )
        if not confirmed:
            return False

        self.unload_session()
        self._on_discard_confirmed()
        return True

    def _on_timeline_seek(self, ratio: float) -> None:
        if self._playback is None:
            return
        if self._playback.is_playing:
            self.pause()
        self.seek_ratio(ratio)

    def _on_preview_resize(self, _event: tk.Event[tk.Misc]) -> None:
        if self._playback is not None:
            self._render_current_frame()

    def _schedule_next_frame(self) -> None:
        self._cancel_playback_timer()
        if self._playback is None or not self._playback.is_playing or not self.winfo_exists():
            return
        delay_ms = self._playback.current_frame_delay_ms()
        try:
            self._play_after_id = self.after(delay_ms, self._on_playback_tick)
        except tk.TclError:
            self._play_after_id = None

    def _cancel_playback_timer(self) -> None:
        if self._play_after_id is not None:
            try:
                if self.winfo_exists():
                    self.after_cancel(self._play_after_id)
            except tk.TclError:
                pass
            self._play_after_id = None

    def _on_playback_tick(self) -> None:
        self._play_after_id = None
        if self._playback is None or not self._playback.is_playing or not self.winfo_exists():
            return
        frame, delay_ms = self._playback.advance_frame()
        if frame is not None:
            self._render_current_frame()
        if self._playback.is_playing and delay_ms > 0:
            try:
                self._play_after_id = self.after(delay_ms, self._on_playback_tick)
            except tk.TclError:
                self._play_after_id = None
        else:
            self._update_controls_text()

    def _canvas_dimensions(self) -> tuple[int, int]:
        width = max(int(self.preview_canvas.winfo_width()), self.DEFAULT_CANVAS_WIDTH)
        height = max(int(self.preview_canvas.winfo_height()), self.DEFAULT_CANVAS_HEIGHT)
        return (width, height)

    def _render_current_frame(self) -> None:
        if not self.winfo_exists():
            return
        self.preview_canvas.delete("all")
        self._canvas_image_id = None

        if self._playback is None or self._playback.frame_count == 0:
            self._photo_image = None
            self._last_rendered_index = None
            w, h = self._canvas_dimensions()
            self.preview_canvas.create_text(
                w // 2,
                h // 2,
                text=self.i18n.t("editor.preview.empty"),
                fill="#e2e8f0",
            )
            self._update_controls_text()
            return

        canvas_w, canvas_h = self._canvas_dimensions()
        try:
            img = self._playback.get_current_image(max_size=(canvas_w, canvas_h))
        except LiteGifError as err:
            self._photo_image = None
            if self._on_error is not None:
                self._on_error(err)
            self._update_controls_text()
            return

        if img is not None:
            self._photo_image = ImageTk.PhotoImage(img, master=self.preview_canvas)
            self._canvas_image_id = self.preview_canvas.create_image(
                canvas_w // 2,
                canvas_h // 2,
                image=self._photo_image,
                anchor="center",
            )
            self._last_rendered_index = self._playback.current_index

        self.timeline.set_progress(self._playback.progress_ratio)
        self._update_controls_text()

    def _update_controls_text(self) -> None:
        is_playing = self._playback is not None and self._playback.is_playing
        play_key = "editor.action.pause" if is_playing else "editor.action.play"
        self._play_pause_btn.configure(text=self.i18n.t(play_key))
        self._discard_btn.configure(text=self.i18n.t("editor.action.discard"))

        if self._playback is None or self._playback.frame_count == 0:
            self._time_lbl.configure(text="00:00.0 / 00:00.0")
            self._frame_lbl.configure(text="")
            self._play_pause_btn.state(["disabled"])
            return

        self._play_pause_btn.state(["!disabled"])
        cur_str = format_timestamp_ms(self._playback.current_time_ms)
        tot_str = format_timestamp_ms(self._playback.total_duration_ms)
        self._time_lbl.configure(text=f"{cur_str} / {tot_str}")
        self._frame_lbl.configure(
            text=self.i18n.t(
                "editor.preview.frame_info",
                current=self._playback.current_index + 1,
                total=self._playback.frame_count,
            )
        )

    def _update_header_summary(self) -> None:
        self._title_lbl.configure(text=self.i18n.t("editor.placeholder.title"))
        session = self.session
        if session is None:
            self._summary_lbl.configure(text="")
            return
        self._summary_lbl.configure(
            text=self.i18n.t(
                "editor.placeholder.summary",
                frames=session.frame_count,
                width=session.width,
                height=session.height,
                duration=format_elapsed_ms(session.total_duration_ms),
            )
        )

    def _on_view_destroy(self, event: tk.Event[tk.Misc]) -> None:
        if event.widget is self:
            self._cancel_playback_timer()
            self._photo_image = None
            if self._playback is not None:
                self._playback.close()
                self._playback = None

    def retranslate(self) -> None:
        self._update_header_summary()
        self._update_controls_text()
        if self._playback is None or self._playback.frame_count == 0:
            self._render_current_frame()
