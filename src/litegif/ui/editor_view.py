"""Tela de edicao do LiteGif: pre-visualizacao, cortes (trim/meio) e descarte."""

from __future__ import annotations

import tkinter as tk
from collections.abc import Callable
from tkinter import messagebox, ttk

from PIL import ImageTk

from litegif.core.errors import LiteGifError
from litegif.core.i18n import I18nService
from litegif.core.models import RecordingSession
from litegif.core.playback import PlaybackController
from litegif.core.timeline import TimelineState
from litegif.ui.widgets import TimelineCanvas, format_elapsed_ms, format_timestamp_ms

DiscardConfirmer = Callable[[str, str], bool]


class EditorView(ttk.Frame):
    """Tela de edicao com pre-visualizacao, cortes nao destrutivos, Desfazer e Descartar."""

    DEFAULT_CANVAS_WIDTH = 520
    DEFAULT_CANVAS_HEIGHT = 280

    def __init__(
        self,
        master: ttk.Frame,
        *,
        i18n: I18nService,
        on_discard_confirmed: Callable[[], None],
        on_error: Callable[[LiteGifError | str], None] | None = None,
        on_clear_error: Callable[[], None] | None = None,
        confirm_discard: DiscardConfirmer | None = None,
    ) -> None:
        super().__init__(master)
        self.i18n = i18n
        self._on_discard_confirmed = on_discard_confirmed
        self._on_error = on_error
        self._on_clear_error = on_clear_error
        self._confirm_discard = confirm_discard

        self._playback: PlaybackController | None = None
        self._play_after_id: str | None = None
        self._photo_image: ImageTk.PhotoImage | None = None
        self._canvas_image_id: int | None = None
        self._last_rendered_index: int | None = None
        self._cut_sel_start_ms: int | None = None
        self._cut_sel_end_ms: int | None = None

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

        self.timeline = TimelineCanvas(
            self,
            on_seek_ratio=self._on_timeline_seek,
            on_trim_changed=self._on_timeline_trim_changed,
            on_selection_changed=self._on_timeline_selection_changed,
        )
        self.timeline.pack(fill="x", pady=(0, 8))

        controls = ttk.Frame(self)
        controls.pack(fill="x", pady=(0, 8))

        self._play_pause_btn = ttk.Button(controls, command=self.toggle_playback)
        self._play_pause_btn.pack(side="left", padx=(0, 10))

        self._time_lbl = ttk.Label(controls)
        self._time_lbl.pack(side="left", padx=(0, 12))

        self._frame_lbl = ttk.Label(controls)
        self._frame_lbl.pack(side="left", fill="x", expand=True)

        self._discard_btn = ttk.Button(controls, command=self.request_discard)
        self._discard_btn.pack(side="right")

        # Barra de cortes (trim inicio/fim, trecho do meio, Desfazer e Restaurar original)
        self._cut_frame = ttk.LabelFrame(self, padding=(8, 6))
        self._cut_frame.pack(fill="x")

        cut_row = ttk.Frame(self._cut_frame)
        cut_row.pack(fill="x")

        self._mark_start_btn = ttk.Button(cut_row, command=self.mark_cut_start)
        self._mark_start_btn.pack(side="left", padx=(0, 6))

        self._mark_end_btn = ttk.Button(cut_row, command=self.mark_cut_end)
        self._mark_end_btn.pack(side="left", padx=(0, 6))

        self._remove_seg_btn = ttk.Button(cut_row, command=self.remove_selected_segment)
        self._remove_seg_btn.pack(side="left", padx=(0, 12))

        self._undo_btn = ttk.Button(cut_row, command=self.undo_cut)
        self._undo_btn.pack(side="left", padx=(0, 6))

        self._restore_btn = ttk.Button(cut_row, command=self.restore_original)
        self._restore_btn.pack(side="left")

        info_row = ttk.Frame(self._cut_frame)
        info_row.pack(fill="x", pady=(6, 0))

        self._selection_lbl = ttk.Label(info_row)
        self._selection_lbl.pack(side="left", fill="x", expand=True)

        self._trim_lbl = ttk.Label(info_row)
        self._trim_lbl.pack(side="right")

    @property
    def playback(self) -> PlaybackController | None:
        return self._playback

    @property
    def timeline_state(self) -> TimelineState | None:
        return self._playback.timeline if self._playback is not None else None

    @property
    def session(self) -> RecordingSession | None:
        return self._playback.session if self._playback is not None else None

    def load_session(self, session: RecordingSession) -> None:
        """Carrega uma sessao gravada no editor e exibe o primeiro quadro."""
        self.unload_session()
        self._playback = PlaybackController(session)
        self._cut_sel_start_ms = None
        self._cut_sel_end_ms = None
        self._sync_timeline_visuals()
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
        self._cut_sel_start_ms = None
        self._cut_sel_end_ms = None
        if self.winfo_exists():
            self.preview_canvas.delete("all")
            self.timeline.set_duration_ms(0)
            self.timeline.set_trim_ratios(0.0, 1.0)
            self.timeline.set_cut_ratios([])
            self.timeline.set_selection_ratios(None)
            self.timeline.set_progress(0.0)

    def _clear_error(self) -> None:
        if self._on_clear_error is not None:
            self._on_clear_error()

    def _report_error(self, err: LiteGifError | str) -> None:
        if self._on_error is not None:
            self._on_error(err)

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
        self._playback.seek_original_ratio(ratio)
        self._render_current_frame()

    def apply_trim(self, start_ms: int, end_ms: int) -> bool:
        """Aplica marcadores de inicio e fim (trim), bloqueando duracao/quadros zero."""
        if self._playback is None:
            return False
        try:
            self._playback.timeline.set_trim(start_ms, end_ms)
        except LiteGifError as err:
            self._report_error(err)
            self._sync_timeline_visuals()
            return False

        self._clear_error()
        self._playback.sync_to_timeline()
        self._sync_timeline_visuals()
        self._render_current_frame()
        self._update_header_summary()
        return True

    def set_cut_selection(self, start_ms: int, end_ms: int) -> None:
        """Define o intervalo selecionado para remocao de trecho do meio."""
        self._cut_sel_start_ms = min(int(start_ms), int(end_ms))
        self._cut_sel_end_ms = max(int(start_ms), int(end_ms))
        self._sync_timeline_visuals()
        self._update_cut_controls()

    def mark_cut_start(self) -> None:
        """Marca o instante atual do cursor como inicio do trecho a remover."""
        if self._playback is None:
            return
        pos_ms = self._playback.current_original_time_ms
        self._cut_sel_start_ms = pos_ms
        if self._cut_sel_end_ms is not None and self._cut_sel_end_ms < pos_ms:
            self._cut_sel_end_ms = pos_ms
        self._sync_timeline_visuals()
        self._update_cut_controls()

    def mark_cut_end(self) -> None:
        """Marca o fim do quadro atual como fim do trecho a remover."""
        if self._playback is None:
            return
        spans = self._playback.timeline.active_frame_spans()
        if not spans:
            return
        idx = min(max(0, self._playback.current_index), len(spans) - 1)
        end_ms = spans[idx][2]
        self._cut_sel_end_ms = end_ms
        if self._cut_sel_start_ms is None:
            self._cut_sel_start_ms = spans[idx][1]
        elif self._cut_sel_start_ms > end_ms:
            self._cut_sel_start_ms, self._cut_sel_end_ms = end_ms, self._cut_sel_start_ms
        self._sync_timeline_visuals()
        self._update_cut_controls()

    def remove_selected_segment(self) -> bool:
        """Remove o trecho selecionado do meio da gravacao de forma nao destrutiva."""
        if self._playback is None:
            return False
        if self._cut_sel_start_ms is None or self._cut_sel_end_ms is None:
            self._report_error(LiteGifError("error.timeline.invalid_selection"))
            return False

        try:
            self._playback.timeline.add_cut_range(self._cut_sel_start_ms, self._cut_sel_end_ms)
        except LiteGifError as err:
            self._report_error(err)
            return False

        self._clear_error()
        self._cut_sel_start_ms = None
        self._cut_sel_end_ms = None
        self._playback.sync_to_timeline()
        self._sync_timeline_visuals()
        self._render_current_frame()
        self._update_header_summary()
        return True

    def undo_cut(self) -> bool:
        """Desfaz o ultimo corte aplicado sem precisar regravar."""
        if self._playback is None:
            return False
        if not self._playback.timeline.undo():
            return False
        self._clear_error()
        self._playback.sync_to_timeline()
        self._sync_timeline_visuals()
        self._render_current_frame()
        self._update_header_summary()
        return True

    def restore_original(self) -> bool:
        """Restaura todos os quadros originais da gravacao."""
        if self._playback is None:
            return False
        if not self._playback.timeline.restore_original():
            return False
        self._clear_error()
        self._cut_sel_start_ms = None
        self._cut_sel_end_ms = None
        self._playback.sync_to_timeline()
        self._sync_timeline_visuals()
        self._render_current_frame()
        self._update_header_summary()
        return True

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

    def _on_timeline_trim_changed(self, start_ratio: float, end_ratio: float) -> None:
        if self._playback is None:
            return
        orig_ms = self._playback.original_duration_ms
        self.apply_trim(round(start_ratio * orig_ms), round(end_ratio * orig_ms))

    def _on_timeline_selection_changed(self, start_ratio: float, end_ratio: float) -> None:
        if self._playback is None:
            return
        orig_ms = self._playback.original_duration_ms
        self.set_cut_selection(round(start_ratio * orig_ms), round(end_ratio * orig_ms))

    def _sync_timeline_visuals(self) -> None:
        if self._playback is None:
            return
        tl = self._playback.timeline
        orig = tl.original_duration_ms
        self.timeline.set_duration_ms(orig)
        if orig > 0:
            self.timeline.set_trim_ratios(tl.trim_start_ms / orig, tl.trim_end_ms / orig)
            self.timeline.set_cut_ratios(
                [(c.start_ms / orig, c.end_ms / orig) for c in tl.cut_ranges]
            )
            if self._cut_sel_start_ms is not None and self._cut_sel_end_ms is not None:
                self.timeline.set_selection_ratios(
                    (self._cut_sel_start_ms / orig, self._cut_sel_end_ms / orig)
                )
            else:
                self.timeline.set_selection_ratios(None)
        else:
            self.timeline.set_trim_ratios(0.0, 1.0)
            self.timeline.set_cut_ratios([])
            self.timeline.set_selection_ratios(None)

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
            self._report_error(err)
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

        self.timeline.set_progress(self._playback.original_progress_ratio)
        self._update_controls_text()

    def _update_cut_controls(self) -> None:
        self._cut_frame.configure(text=self.i18n.t("editor.cut.section"))
        self._mark_start_btn.configure(text=self.i18n.t("editor.cut.mark_start"))
        self._mark_end_btn.configure(text=self.i18n.t("editor.cut.mark_end"))
        self._remove_seg_btn.configure(text=self.i18n.t("editor.action.remove_segment"))
        self._undo_btn.configure(text=self.i18n.t("editor.action.undo"))
        self._restore_btn.configure(text=self.i18n.t("editor.action.restore"))

        if self._playback is None:
            for btn in (
                self._mark_start_btn,
                self._mark_end_btn,
                self._remove_seg_btn,
                self._undo_btn,
                self._restore_btn,
            ):
                btn.state(["disabled"])
            self._selection_lbl.configure(text=self.i18n.t("editor.cut.selection_none"))
            self._trim_lbl.configure(text="")
            return

        tl = self._playback.timeline
        self._mark_start_btn.state(["!disabled"])
        self._mark_end_btn.state(["!disabled"])
        self._remove_seg_btn.state(["!disabled"])
        self._undo_btn.state(["!disabled" if tl.can_undo else "disabled"])
        self._restore_btn.state(["!disabled" if tl.has_edits else "disabled"])

        if self._cut_sel_start_ms is not None and self._cut_sel_end_ms is not None:
            self._selection_lbl.configure(
                text=self.i18n.t(
                    "editor.cut.selection_range",
                    start=format_timestamp_ms(self._cut_sel_start_ms),
                    end=format_timestamp_ms(self._cut_sel_end_ms),
                )
            )
        else:
            self._selection_lbl.configure(text=self.i18n.t("editor.cut.selection_none"))

        self._trim_lbl.configure(
            text=self.i18n.t(
                "editor.cut.trim_info",
                start=format_timestamp_ms(tl.trim_start_ms),
                end=format_timestamp_ms(tl.trim_end_ms),
            )
        )

    def _update_controls_text(self) -> None:
        is_playing = self._playback is not None and self._playback.is_playing
        play_key = "editor.action.pause" if is_playing else "editor.action.play"
        self._play_pause_btn.configure(text=self.i18n.t(play_key))
        self._discard_btn.configure(text=self.i18n.t("editor.action.discard"))

        if self._playback is None or self._playback.frame_count == 0:
            self._time_lbl.configure(text="00:00.0 / 00:00.0")
            self._frame_lbl.configure(text="")
            self._play_pause_btn.state(["disabled"])
            self._update_cut_controls()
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
        self._update_cut_controls()

    def _update_header_summary(self) -> None:
        self._title_lbl.configure(text=self.i18n.t("editor.placeholder.title"))
        session = self.session
        if session is None or self._playback is None:
            self._summary_lbl.configure(text="")
            return
        self._summary_lbl.configure(
            text=self.i18n.t(
                "editor.placeholder.summary",
                frames=self._playback.frame_count,
                width=session.width,
                height=session.height,
                duration=format_elapsed_ms(self._playback.total_duration_ms),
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
