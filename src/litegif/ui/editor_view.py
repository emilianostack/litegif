"""Tela de edicao do LiteGif: pre-visualizacao, cortes (H-004) e anotacoes (H-005)."""

from __future__ import annotations

import math
import queue
import threading
import tkinter as tk
from collections.abc import Callable
from pathlib import Path
from tkinter import filedialog, messagebox, ttk

from PIL import ImageTk

from litegif.core.annotations import (
    COLOR_PALETTE,
    DEFAULT_ANNOTATION_COLOR,
    Annotation,
    AnnotationKind,
    AnnotationStore,
)
from litegif.core.errors import LiteGifError
from litegif.core.export_service import ExportService
from litegif.core.gif_encoder import EncodeResult, GifEncoder
from litegif.core.i18n import I18nService
from litegif.core.models import RecordingSession
from litegif.core.playback import PlaybackController
from litegif.core.profiles import (
    ExportOptions,
    estimate_gif_size_bytes,
    format_file_size,
    resolve_export_settings,
)
from litegif.core.timeline import TimelineState
from litegif.ui.widgets import (
    QualityPanel,
    TimelineCanvas,
    format_elapsed_ms,
    format_timestamp_ms,
)

DiscardConfirmer = Callable[[str, str], bool]
SavePathPicker = Callable[[str | None, str], str]


def _parse_seconds_to_ms(raw_value: str) -> int:
    """Converte entrada textual em segundos para milissegundos rejeitando valores nao finitos."""
    seconds = float(raw_value.strip().replace(",", "."))
    ms_float = seconds * 1000.0
    if not math.isfinite(seconds) or not math.isfinite(ms_float):
        raise ValueError("Non-finite time value")
    return round(ms_float)


class EditorView(ttk.Frame):
    """Tela de edicao com pre-visualizacao, cortes nao destrutivos, anotacoes e descarte."""

    DEFAULT_CANVAS_WIDTH = 520
    DEFAULT_CANVAS_HEIGHT = 280
    HANDLE_RADIUS = 6

    def __init__(
        self,
        master: ttk.Frame,
        *,
        i18n: I18nService,
        on_discard_confirmed: Callable[[], None],
        on_error: Callable[[LiteGifError | str], None] | None = None,
        on_clear_error: Callable[[], None] | None = None,
        on_status: Callable[..., None] | None = None,
        confirm_discard: DiscardConfirmer | None = None,
        export_service: ExportService | None = None,
        ask_save_path: SavePathPicker | None = None,
    ) -> None:
        super().__init__(master)
        self.i18n = i18n
        self._on_discard_confirmed = on_discard_confirmed
        self._on_error = on_error
        self._on_clear_error = on_clear_error
        self._on_status = on_status
        self._confirm_discard = confirm_discard
        self._ask_save_path = ask_save_path

        self._playback: PlaybackController | None = None
        self._annotation_store = AnnotationStore()
        self._selected_annotation_id: str | None = None
        self._rendered_annotation_ids: set[str] = set()

        self._play_after_id: str | None = None
        self._photo_image: ImageTk.PhotoImage | None = None
        self._canvas_image_id: int | None = None
        self._last_rendered_index: int | None = None
        self._display_box: tuple[int, int, int, int] = (0, 0, 1, 1)
        self._source_size: tuple[int, int] = (1, 1)

        self._drag_ann_mode: str | None = None
        self._drag_last_src: tuple[int, int] | None = None

        self._cut_sel_start_ms: int | None = None
        self._cut_sel_end_ms: int | None = None

        self._color_hex_to_label: dict[str, str] = {}
        self._color_label_to_hex: dict[str, str] = {}

        self._export_service = export_service or ExportService(encoder=GifEncoder())
        self._gif_encoder = self._export_service.encoder
        self._encode_queue: queue.SimpleQueue[Callable[[], None]] = queue.SimpleQueue()
        self._encode_poll_id: str | None = None
        self._encode_cancel_event = threading.Event()
        self._encode_thread: threading.Thread | None = None
        self._encode_running = False
        self._last_encode_result: EncodeResult | None = None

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
        self.preview_canvas.bind("<ButtonPress-1>", self._on_canvas_press)
        self.preview_canvas.bind("<B1-Motion>", self._on_canvas_drag)
        self.preview_canvas.bind("<ButtonRelease-1>", self._on_canvas_release)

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

        self._cut_frame = ttk.LabelFrame(self, padding=(8, 6))
        self._cut_frame.pack(fill="x", pady=(0, 8))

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

        self._ann_frame = ttk.LabelFrame(self, padding=(8, 6))
        self._ann_frame.pack(fill="x")

        ann_add_row = ttk.Frame(self._ann_frame)
        ann_add_row.pack(fill="x")

        self._ann_text_lbl = ttk.Label(ann_add_row)
        self._ann_text_lbl.pack(side="left", padx=(0, 4))

        self._ann_text_var = tk.StringVar()
        self._ann_text_entry = ttk.Entry(ann_add_row, textvariable=self._ann_text_var, width=20)
        self._ann_text_entry.pack(side="left", padx=(0, 6))
        self._ann_text_entry.bind("<Return>", self._on_text_entry_commit)
        self._ann_text_entry.bind("<FocusOut>", self._on_text_entry_focus_out)

        self._add_text_btn = ttk.Button(ann_add_row, command=self.add_text_annotation)
        self._add_text_btn.pack(side="left", padx=(0, 6))

        self._add_arrow_btn = ttk.Button(ann_add_row, command=self.add_arrow_annotation)
        self._add_arrow_btn.pack(side="left", padx=(0, 6))

        self._add_rect_btn = ttk.Button(ann_add_row, command=self.add_rect_annotation)
        self._add_rect_btn.pack(side="left")

        ann_props_row = ttk.Frame(self._ann_frame)
        ann_props_row.pack(fill="x", pady=(6, 0))

        self._ann_color_lbl = ttk.Label(ann_props_row)
        self._ann_color_lbl.pack(side="left", padx=(0, 4))

        self._ann_color_var = tk.StringVar()
        self._ann_color_combo = ttk.Combobox(
            ann_props_row,
            textvariable=self._ann_color_var,
            state="readonly",
            width=11,
        )
        self._ann_color_combo.pack(side="left", padx=(0, 10))
        self._ann_color_combo.bind("<<ComboboxSelected>>", self._on_annotation_color_selected)

        self._ann_full_gif_var = tk.BooleanVar(value=True)
        self._ann_full_gif_chk = ttk.Checkbutton(
            ann_props_row,
            variable=self._ann_full_gif_var,
            command=self._on_full_gif_toggled,
        )
        self._ann_full_gif_chk.pack(side="left", padx=(0, 10))

        self._ann_start_lbl = ttk.Label(ann_props_row)
        self._ann_start_lbl.pack(side="left", padx=(0, 4))
        self._ann_start_var = tk.StringVar(value="0.0")
        self._ann_start_entry = ttk.Entry(ann_props_row, textvariable=self._ann_start_var, width=6)
        self._ann_start_entry.pack(side="left", padx=(0, 8))

        self._ann_end_lbl = ttk.Label(ann_props_row)
        self._ann_end_lbl.pack(side="left", padx=(0, 4))
        self._ann_end_var = tk.StringVar(value="0.0")
        self._ann_end_entry = ttk.Entry(ann_props_row, textvariable=self._ann_end_var, width=6)
        self._ann_end_entry.pack(side="left", padx=(0, 8))

        self._ann_apply_btn = ttk.Button(ann_props_row, command=self.apply_annotation_properties)
        self._ann_apply_btn.pack(side="left", padx=(0, 6))

        self._ann_remove_btn = ttk.Button(ann_props_row, command=self.remove_selected_annotation)
        self._ann_remove_btn.pack(side="right")

        self.quality_panel = QualityPanel(
            self,
            i18n=self.i18n,
            on_options_changed=self._on_quality_options_changed,
            on_generate=self.start_gif_generation,
            on_cancel=self.cancel_gif_generation,
            on_save=self.save_gif,
            on_copy=self.copy_gif,
        )
        self.quality_panel.pack(fill="x", pady=(8, 0))

    @property
    def last_encode_result(self) -> EncodeResult | None:
        return self._last_encode_result

    @property
    def is_generating_gif(self) -> bool:
        return self._encode_running

    @property
    def playback(self) -> PlaybackController | None:
        return self._playback

    @property
    def timeline_state(self) -> TimelineState | None:
        return self._playback.timeline if self._playback is not None else None

    @property
    def annotation_store(self) -> AnnotationStore:
        return self._annotation_store

    @property
    def selected_annotation_id(self) -> str | None:
        return self._selected_annotation_id

    @property
    def session(self) -> RecordingSession | None:
        return self._playback.session if self._playback is not None else None

    def load_session(self, session: RecordingSession) -> None:
        """Carrega uma sessao gravada no editor e exibe o primeiro quadro."""
        self.unload_session()
        self._playback = PlaybackController(session)
        self._source_size = (max(1, session.width), max(1, session.height))
        self._cut_sel_start_ms = None
        self._cut_sel_end_ms = None
        self.quality_panel.set_has_session(True)
        self._refresh_size_estimate()
        self._sync_timeline_visuals()
        self._render_current_frame()
        self.retranslate()

    def unload_session(self) -> None:
        """Para timers, libera cache de quadros, limpa anotacoes e canvas."""
        self._cancel_playback_timer()
        self.cancel_gif_generation(wait=True)
        self._export_service.invalidate_cache()
        self._last_encode_result = None
        if self._playback is not None:
            self._playback.close()
            self._playback = None
        self._annotation_store.clear()
        self._selected_annotation_id = None
        self._rendered_annotation_ids.clear()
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
            self.quality_panel.set_has_session(False)

    def _clear_error(self) -> None:
        if self._on_clear_error is not None:
            self._on_clear_error()

    def _report_error(self, err: LiteGifError | str) -> None:
        if self._on_error is not None:
            self._on_error(err)

    def toggle_playback(self) -> bool:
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
        if self._playback is None:
            return
        self._playback.seek_original_ratio(ratio)
        self._render_current_frame()

    def apply_trim(self, start_ms: int, end_ms: int) -> bool:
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
        self._invalidate_generated_gif()
        return True

    def set_cut_selection(self, start_ms: int, end_ms: int) -> None:
        self._cut_sel_start_ms = min(int(start_ms), int(end_ms))
        self._cut_sel_end_ms = max(int(start_ms), int(end_ms))
        self._sync_timeline_visuals()
        self._update_cut_controls()

    def mark_cut_start(self) -> None:
        if self._playback is None:
            return
        pos_ms = self._playback.current_original_time_ms
        self._cut_sel_start_ms = pos_ms
        if self._cut_sel_end_ms is not None and self._cut_sel_end_ms < pos_ms:
            self._cut_sel_end_ms = pos_ms
        self._sync_timeline_visuals()
        self._update_cut_controls()

    def mark_cut_end(self) -> None:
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
        self._invalidate_generated_gif()
        return True

    def undo_cut(self) -> bool:
        if self._playback is None:
            return False
        if not self._playback.timeline.undo():
            return False
        self._clear_error()
        self._playback.sync_to_timeline()
        self._sync_timeline_visuals()
        self._render_current_frame()
        self._update_header_summary()
        self._invalidate_generated_gif()
        return True

    def restore_original(self) -> bool:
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
        self._invalidate_generated_gif()
        return True

    def _current_color_hex(self) -> str:
        return self._color_label_to_hex.get(self._ann_color_var.get(), DEFAULT_ANNOTATION_COLOR)

    def _default_shape_box(self) -> tuple[int, int, int, int]:
        src_w, src_h = self._source_size
        w = max(40, round(src_w * 0.35))
        h = max(24, round(src_h * 0.25))
        x = max(4, (src_w - w) // 2)
        y = max(4, (src_h - h) // 2)
        return (x, y, min(src_w - 2, x + w), min(src_h - 2, y + h))

    def _current_duration_ms(self) -> int:
        return self._playback.original_duration_ms if self._playback is not None else 0

    def add_text_annotation(self, text: str | None = None) -> Annotation | None:
        if self._playback is None:
            return None
        raw_text = self._ann_text_var.get() if text is None else text
        x, y, x2, y2 = self._default_shape_box()
        try:
            ann = self._annotation_store.add(
                AnnotationKind.TEXT,
                x=x,
                y=y,
                x2=x2,
                y2=y2,
                color=self._current_color_hex(),
                text=raw_text,
                full_gif=True,
                start_ms=0,
                end_ms=self._current_duration_ms(),
            )
        except LiteGifError as err:
            self._report_error(err)
            return None

        self._clear_error()
        self._invalidate_generated_gif()
        self.select_annotation(ann.id)
        return ann

    def add_arrow_annotation(self) -> Annotation | None:
        if self._playback is None:
            return None
        x, y, x2, y2 = self._default_shape_box()
        ann = self._annotation_store.add(
            AnnotationKind.ARROW,
            x=x,
            y=y2,
            x2=x2,
            y2=y,
            color=self._current_color_hex(),
            full_gif=True,
            start_ms=0,
            end_ms=self._current_duration_ms(),
        )
        self._clear_error()
        self._invalidate_generated_gif()
        self.select_annotation(ann.id)
        return ann

    def add_rect_annotation(self) -> Annotation | None:
        if self._playback is None:
            return None
        x, y, x2, y2 = self._default_shape_box()
        ann = self._annotation_store.add(
            AnnotationKind.RECT,
            x=x,
            y=y,
            x2=x2,
            y2=y2,
            color=self._current_color_hex(),
            full_gif=True,
            start_ms=0,
            end_ms=self._current_duration_ms(),
        )
        self._clear_error()
        self._invalidate_generated_gif()
        self.select_annotation(ann.id)
        return ann

    def select_annotation(self, annotation_id: str | None) -> None:
        if annotation_id is not None and self._annotation_store.get(annotation_id) is None:
            annotation_id = None
        self._selected_annotation_id = annotation_id
        self._sync_annotation_fields_from_selection()
        self._render_current_frame()

    def move_selected_annotation(self, dx: int, dy: int) -> Annotation | None:
        if self._selected_annotation_id is None:
            return None
        src_w, src_h = self._source_size
        updated = self._annotation_store.move(
            self._selected_annotation_id,
            dx,
            dy,
            frame_width=src_w,
            frame_height=src_h,
        )
        if updated is not None:
            self._invalidate_generated_gif()
        self._render_current_frame()
        return updated

    def resize_selected_annotation(
        self,
        *,
        x: int,
        y: int,
        x2: int,
        y2: int,
    ) -> Annotation | None:
        if self._selected_annotation_id is None:
            return None
        updated = self._annotation_store.resize(
            self._selected_annotation_id,
            x=x,
            y=y,
            x2=x2,
            y2=y2,
        )
        if updated is not None:
            self._invalidate_generated_gif()
        self._render_current_frame()
        return updated

    def apply_annotation_properties(self) -> bool:
        """Aplica cor, texto e intervalo de tempo na anotacao selecionada."""
        if self._selected_annotation_id is None:
            return False
        ann = self._annotation_store.get(self._selected_annotation_id)
        if ann is None:
            return False

        full_gif = bool(self._ann_full_gif_var.get())
        start_ms = ann.start_ms
        end_ms = ann.end_ms
        if not full_gif:
            try:
                start_ms = _parse_seconds_to_ms(self._ann_start_var.get())
                end_ms = _parse_seconds_to_ms(self._ann_end_var.get())
            except (ValueError, OverflowError):
                self._report_error(LiteGifError("error.annotation.invalid_range"))
                self._update_annotation_controls()
                return False

        try:
            self._annotation_store.update(
                ann.id,
                color=self._current_color_hex(),
                text=self._ann_text_var.get() if ann.kind == AnnotationKind.TEXT else None,
                full_gif=full_gif,
                start_ms=start_ms,
                end_ms=end_ms,
                max_duration_ms=self._current_duration_ms(),
            )
        except LiteGifError as err:
            self._report_error(err)
            if err.code == "error.annotation.invalid_range":
                self._update_annotation_controls()
            else:
                self._sync_annotation_fields_from_selection()
            return False

        self._clear_error()
        self._invalidate_generated_gif()
        self._sync_annotation_fields_from_selection()
        self._render_current_frame()
        return True

    def remove_selected_annotation(self) -> bool:
        if self._selected_annotation_id is None:
            return False
        removed = self._annotation_store.remove(self._selected_annotation_id)
        if removed:
            self._selected_annotation_id = None
            self._clear_error()
            self._invalidate_generated_gif()
            self._sync_annotation_fields_from_selection()
            self._render_current_frame()
        return removed

    def _on_annotation_color_selected(self, _event: object) -> None:
        if self._selected_annotation_id is not None:
            self.apply_annotation_properties()

    def _on_full_gif_toggled(self) -> None:
        self._update_annotation_controls()
        if self._selected_annotation_id is not None and self._ann_full_gif_var.get():
            self.apply_annotation_properties()

    def _on_text_entry_commit(self, _event: object) -> None:
        if self._selected_annotation_id is None:
            self.add_text_annotation()
            return
        ann = self._annotation_store.get(self._selected_annotation_id)
        if ann is not None and ann.kind == AnnotationKind.TEXT:
            self.apply_annotation_properties()

    def _on_text_entry_focus_out(self, _event: object) -> None:
        if self._selected_annotation_id is None:
            return
        ann = self._annotation_store.get(self._selected_annotation_id)
        if ann is not None and ann.kind == AnnotationKind.TEXT:
            if self._ann_text_var.get().strip() != ann.text:
                self.apply_annotation_properties()

    def _sync_annotation_fields_from_selection(self) -> None:
        ann = (
            self._annotation_store.get(self._selected_annotation_id)
            if self._selected_annotation_id is not None
            else None
        )
        if ann is None:
            self._update_annotation_controls()
            return

        if ann.kind == AnnotationKind.TEXT:
            self._ann_text_var.set(ann.text)
        label = self._color_hex_to_label.get(ann.color)
        if label:
            self._ann_color_var.set(label)
        self._ann_full_gif_var.set(ann.full_gif)
        self._ann_start_var.set(f"{ann.start_ms / 1000:.1f}")
        self._ann_end_var.set(f"{ann.end_ms / 1000:.1f}")
        self._update_annotation_controls()

    def _source_to_canvas(self, sx: float, sy: float) -> tuple[float, float]:
        left, top, disp_w, disp_h = self._display_box
        src_w, src_h = self._source_size
        return (left + (sx / src_w) * disp_w, top + (sy / src_h) * disp_h)

    def _canvas_to_source(self, cx: float, cy: float) -> tuple[int, int]:
        left, top, disp_w, disp_h = self._display_box
        src_w, src_h = self._source_size
        sx = round(((cx - left) / max(1, disp_w)) * src_w)
        sy = round(((cy - top) / max(1, disp_h)) * src_h)
        return (min(max(0, sx), src_w), min(max(0, sy), src_h))

    def _on_canvas_press(self, event: tk.Event[tk.Misc]) -> None:
        if self._playback is None:
            return
        cx, cy = float(event.x), float(event.y)
        src_pt = self._canvas_to_source(cx, cy)

        if self._selected_annotation_id is not None:
            sel = self._annotation_store.get(self._selected_annotation_id)
            if sel is not None and sel.id in self._rendered_annotation_ids:
                hx1, hy1 = self._source_to_canvas(sel.x, sel.y)
                hx2, hy2 = self._source_to_canvas(sel.x2, sel.y2)
                tol = self.HANDLE_RADIUS + 4
                if abs(cx - hx1) <= tol and abs(cy - hy1) <= tol:
                    self._drag_ann_mode = "resize_start"
                    self._drag_last_src = src_pt
                    return
                if abs(cx - hx2) <= tol and abs(cy - hy2) <= tol:
                    self._drag_ann_mode = "resize_end"
                    self._drag_last_src = src_pt
                    return

        ts_ms = self._playback.current_original_time_ms
        for ann in reversed(self._annotation_store.active_at(ts_ms)):
            if ann.contains_point(src_pt[0], src_pt[1], tolerance=10):
                self.select_annotation(ann.id)
                self._drag_ann_mode = "move"
                self._drag_last_src = src_pt
                return

        self._drag_ann_mode = None
        self._drag_last_src = None
        self.select_annotation(None)

    def _on_canvas_drag(self, event: tk.Event[tk.Misc]) -> None:
        if self._drag_ann_mode is None or self._selected_annotation_id is None:
            return
        ann = self._annotation_store.get(self._selected_annotation_id)
        if ann is None or self._drag_last_src is None:
            return

        cur_src = self._canvas_to_source(float(event.x), float(event.y))
        if self._drag_ann_mode == "move":
            dx = cur_src[0] - self._drag_last_src[0]
            dy = cur_src[1] - self._drag_last_src[1]
            self._drag_last_src = cur_src
            if dx != 0 or dy != 0:
                self.move_selected_annotation(dx, dy)
        elif self._drag_ann_mode == "resize_start":
            self.resize_selected_annotation(x=cur_src[0], y=cur_src[1], x2=ann.x2, y2=ann.y2)
        elif self._drag_ann_mode == "resize_end":
            self.resize_selected_annotation(x=ann.x, y=ann.y, x2=cur_src[0], y2=cur_src[1])

    def _on_canvas_release(self, _event: tk.Event[tk.Misc]) -> None:
        self._drag_ann_mode = None
        self._drag_last_src = None

    def _render_annotations_overlay(self) -> None:
        self._rendered_annotation_ids.clear()
        if self._playback is None:
            return
        ts_ms = self._playback.current_original_time_ms
        visible = self._annotation_store.active_at(ts_ms)
        _, _, disp_w, disp_h = self._display_box
        src_w, src_h = self._source_size
        avg_scale = ((disp_w / max(1, src_w)) + (disp_h / max(1, src_h))) / 2.0

        for ann in visible:
            self._rendered_annotation_ids.add(ann.id)
            x1, y1 = self._source_to_canvas(ann.x, ann.y)
            x2, y2 = self._source_to_canvas(ann.x2, ann.y2)
            width = max(1, round(ann.stroke_width * avg_scale))

            if ann.kind == AnnotationKind.RECT:
                self.preview_canvas.create_rectangle(
                    min(x1, x2),
                    min(y1, y2),
                    max(x1, x2),
                    max(y1, y2),
                    outline=ann.color,
                    width=width,
                )
            elif ann.kind == AnnotationKind.ARROW:
                self.preview_canvas.create_line(
                    x1,
                    y1,
                    x2,
                    y2,
                    fill=ann.color,
                    width=width,
                    arrow=tk.LAST,
                    arrowshape=(12, 14, 6),
                )
            elif ann.kind == AnnotationKind.TEXT:
                font_px = max(8, round(ann.font_size * avg_scale))
                self.preview_canvas.create_text(
                    x1,
                    y1,
                    text=ann.text,
                    fill=ann.color,
                    anchor="nw",
                    font=("TkDefaultFont", font_px, "bold"),
                )

            if ann.id == self._selected_annotation_id:
                bl, bt, br, bb = ann.bounds()
                cx1, cy1 = self._source_to_canvas(bl, bt)
                cx2, cy2 = self._source_to_canvas(br, bb)
                self.preview_canvas.create_rectangle(
                    cx1 - 3,
                    cy1 - 3,
                    cx2 + 3,
                    cy2 + 3,
                    outline="#38bdf8",
                    dash=(4, 2),
                    width=1,
                )
                for hx, hy in ((x1, y1), (x2, y2)):
                    r = self.HANDLE_RADIUS
                    self.preview_canvas.create_rectangle(
                        hx - r,
                        hy - r,
                        hx + r,
                        hy + r,
                        fill="#ffffff",
                        outline="#2563eb",
                        width=2,
                    )

    def request_discard(self) -> bool:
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
        self._cancel_playback_timer()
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
        self._rendered_annotation_ids.clear()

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
            self._last_rendered_index = None
            self.pause()
            self._report_error(err)
            return

        if img is not None:
            disp_w, disp_h = img.size
            left = (canvas_w - disp_w) // 2
            top = (canvas_h - disp_h) // 2
            self._display_box = (left, top, disp_w, disp_h)
            self._photo_image = ImageTk.PhotoImage(img, master=self.preview_canvas)
            self._canvas_image_id = self.preview_canvas.create_image(
                canvas_w // 2,
                canvas_h // 2,
                image=self._photo_image,
                anchor="center",
            )
            self._last_rendered_index = self._playback.current_index
            self._render_annotations_overlay()

        self.timeline.set_progress(self._playback.original_progress_ratio)
        self._update_controls_text()

    def _refresh_color_options(self) -> None:
        current_hex = self._current_color_hex()
        self._color_hex_to_label = {
            hex_val: self.i18n.t(key) for hex_val, key in COLOR_PALETTE
        }
        self._color_label_to_hex = {v: k for k, v in self._color_hex_to_label.items()}
        labels = tuple(self._color_hex_to_label[h] for h, _ in COLOR_PALETTE)
        self._ann_color_combo.configure(values=labels)
        self._ann_color_var.set(self._color_hex_to_label[current_hex])

    def _update_annotation_controls(self) -> None:
        self._ann_frame.configure(text=self.i18n.t("editor.ann.section"))
        self._ann_text_lbl.configure(text=self.i18n.t("editor.ann.text_label"))
        self._add_text_btn.configure(text=self.i18n.t("editor.ann.add_text"))
        self._add_arrow_btn.configure(text=self.i18n.t("editor.ann.add_arrow"))
        self._add_rect_btn.configure(text=self.i18n.t("editor.ann.add_rect"))
        self._ann_color_lbl.configure(text=self.i18n.t("editor.ann.color_label"))
        self._ann_full_gif_chk.configure(text=self.i18n.t("editor.ann.full_gif"))
        self._ann_start_lbl.configure(text=self.i18n.t("editor.ann.start_label"))
        self._ann_end_lbl.configure(text=self.i18n.t("editor.ann.end_label"))
        self._ann_apply_btn.configure(text=self.i18n.t("editor.ann.apply"))
        self._ann_remove_btn.configure(text=self.i18n.t("editor.ann.remove"))
        self._refresh_color_options()

        has_session = self._playback is not None
        has_selection = (
            self._selected_annotation_id is not None
            and self._annotation_store.get(self._selected_annotation_id) is not None
        )
        session_flag = "!disabled" if has_session else "disabled"
        sel_flag = "!disabled" if has_selection else "disabled"
        for btn in (self._add_text_btn, self._add_arrow_btn, self._add_rect_btn):
            btn.state([session_flag])
        for ctrl in (self._ann_full_gif_chk, self._ann_apply_btn, self._ann_remove_btn):
            ctrl.state([sel_flag])

        range_enabled = has_selection and not self._ann_full_gif_var.get()
        range_flag = "!disabled" if range_enabled else "disabled"
        self._ann_start_entry.state([range_flag])
        self._ann_end_entry.state([range_flag])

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
            self._update_annotation_controls()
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
        self._update_annotation_controls()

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

    def current_export_options(self) -> ExportOptions:
        return self.quality_panel.current_options()

    def _invalidate_generated_gif(self) -> None:
        """Invalida o ultimo GIF gerado e restaura o rotulo para tamanho estimado."""
        self._last_encode_result = None
        self.quality_panel.set_feedback(None)
        self._refresh_size_estimate()

    def _on_quality_options_changed(self, _options: ExportOptions) -> None:
        self._invalidate_generated_gif()

    def _refresh_size_estimate(self) -> None:
        if self._playback is None or self.session is None:
            return
        settings = resolve_export_settings(self.quality_panel.current_options())
        est = estimate_gif_size_bytes(
            self.session.width,
            self.session.height,
            self._playback.total_duration_ms,
            settings,
            frame_count=self._playback.frame_count,
        )
        self.quality_panel.set_estimated_size(est)

    @property
    def export_service(self) -> ExportService:
        return self._export_service

    def _run_export_job(
        self,
        action: str,
        job_fn: Callable[[threading.Event, Callable[[float], None]], EncodeResult],
    ) -> bool:
        """Executa geracao, salvamento ou copia do GIF em thread sem travar a UI."""
        if self._playback is None or self.session is None or self._encode_running:
            return False

        self._clear_error()
        self._encode_cancel_event = threading.Event()
        self._encode_running = True
        self.quality_panel.set_generating(True, percent=0)
        self._start_encode_polling()

        def _enqueue_progress(frac: float) -> None:
            pct = round(frac * 100)
            self._encode_queue.put(lambda: self._on_encode_progress_ui(pct))

        def _worker() -> None:
            result: EncodeResult | None = None
            err: LiteGifError | None = None
            try:
                result = job_fn(self._encode_cancel_event, _enqueue_progress)
            except LiteGifError as exc:
                err = exc
            except Exception as exc:
                err = LiteGifError("error.save.failed", reason=str(exc))
            finally:
                self._encode_queue.put(lambda: self._on_encode_finished_ui(action, result, err))
                self._encode_running = False

        self._encode_thread = threading.Thread(
            target=_worker,
            name=f"litegif-gif-{action}",
            daemon=True,
        )
        self._encode_thread.start()
        return True

    def start_gif_generation(self, output_path: Path | None = None) -> bool:
        """Inicia geracao do GIF em thread de fundo com progresso e cancelamento seguro."""
        if self._playback is None or self.session is None:
            return False
        session = self.session
        timeline = self._playback.timeline
        annotations = self._annotation_store.items
        options = self.quality_panel.current_options()

        def _job(cancel_ev: threading.Event, on_prog: Callable[[float], None]) -> EncodeResult:
            if output_path is not None:
                return self._gif_encoder.encode(
                    session,
                    output_path,
                    options,
                    timeline=timeline,
                    annotations=annotations,
                    cancel_event=cancel_ev,
                    on_progress=on_prog,
                )
            return self._export_service.ensure_encoded_gif(
                session,
                options,
                timeline=timeline,
                annotations=annotations,
                cancel_event=cancel_ev,
                on_progress=on_prog,
            )

        return self._run_export_job("generate", _job)

    def save_gif(self) -> bool:
        """Abre dialogo lembrando ultima pasta e salva o GIF final no local escolhido."""
        if self._playback is None or self.session is None or self._encode_running:
            return False

        initial_dir_path = self._export_service.initial_save_dir()
        initial_dir = str(initial_dir_path) if initial_dir_path is not None else None
        default_name = f"litegif-{self.session.session_id}.gif"

        if self._ask_save_path is not None:
            chosen = self._ask_save_path(initial_dir, default_name)
        else:
            kwargs: dict[str, object] = {
                "parent": self.winfo_toplevel(),
                "title": self.i18n.t("editor.export.save_dialog_title"),
                "defaultextension": ".gif",
                "filetypes": [("GIF", "*.gif")],
                "initialfile": default_name,
            }
            if initial_dir is not None:
                kwargs["initialdir"] = initial_dir
            chosen = filedialog.asksaveasfilename(**kwargs)  # type: ignore[arg-type]

        if not chosen:
            return False
        return self.save_gif_to_path(Path(chosen))

    def save_gif_to_path(self, destination: Path) -> bool:
        """Salva o GIF editado no caminho informado em background thread."""
        if self._playback is None or self.session is None:
            return False
        session = self.session
        timeline = self._playback.timeline
        annotations = self._annotation_store.items
        options = self.quality_panel.current_options()

        def _job(cancel_ev: threading.Event, on_prog: Callable[[float], None]) -> EncodeResult:
            return self._export_service.save_gif(
                session,
                destination,
                options,
                timeline=timeline,
                annotations=annotations,
                cancel_event=cancel_ev,
                on_progress=on_prog,
            )

        return self._run_export_job("save", _job)

    def copy_gif(self) -> bool:
        """Gera/reutiliza o GIF e copia o arquivo para a area de transferencia do sistema."""
        if self._playback is None or self.session is None:
            return False
        session = self.session
        timeline = self._playback.timeline
        annotations = self._annotation_store.items
        options = self.quality_panel.current_options()

        def _job(cancel_ev: threading.Event, on_prog: Callable[[float], None]) -> EncodeResult:
            return self._export_service.copy_gif(
                session,
                options,
                timeline=timeline,
                annotations=annotations,
                cancel_event=cancel_ev,
                on_progress=on_prog,
            )

        return self._run_export_job("copy", _job)

    def cancel_gif_generation(self, *, wait: bool = False) -> None:
        """Cancela a geracao do GIF em andamento sem travar a interface."""
        self._encode_cancel_event.set()
        thread = self._encode_thread
        if wait and thread is not None and thread.is_alive():
            thread.join(timeout=5.0)
            self._stop_encode_polling()
            self.drain_encode_events()

    def drain_encode_events(self) -> None:
        """Processa na main thread os eventos pendentes da geracao de GIF."""
        while True:
            try:
                fn = self._encode_queue.get_nowait()
            except queue.Empty:
                break
            fn()

    def _start_encode_polling(self) -> None:
        if self._encode_poll_id is not None:
            return
        self._schedule_encode_poll()

    def _schedule_encode_poll(self) -> None:
        try:
            if self.winfo_exists():
                self._encode_poll_id = self.after(30, self._encode_poll_tick)
        except tk.TclError:
            self._encode_poll_id = None

    def _stop_encode_polling(self) -> None:
        if self._encode_poll_id is not None:
            try:
                if self.winfo_exists():
                    self.after_cancel(self._encode_poll_id)
            except tk.TclError:
                pass
            self._encode_poll_id = None

    def _encode_poll_tick(self) -> None:
        self._encode_poll_id = None
        if not self.winfo_exists():
            return
        still_active = self._encode_running
        self.drain_encode_events()
        if still_active or not self._encode_queue.empty():
            self._schedule_encode_poll()

    def _on_encode_progress_ui(self, percent: int) -> None:
        if not self.winfo_exists() or not self._encode_running:
            return
        self.quality_panel.set_generating(True, percent=percent)

    def _on_encode_finished_ui(
        self,
        action: str,
        result: EncodeResult | None,
        error: LiteGifError | None,
    ) -> None:
        self._stop_encode_polling()
        self._encode_thread = None
        if not self.winfo_exists():
            return
        if error is not None:
            self.quality_panel.set_generating(False, percent=0)
            self._report_error(error)
            return
        if result is None or result.cancelled:
            self.quality_panel.set_cancelled()
            self._refresh_size_estimate()
            return
        self._last_encode_result = result
        self.quality_panel.set_generated_size(result.size_bytes)
        size_text = format_file_size(result.size_bytes)
        if action == "save" and result.output_path is not None:
            self.quality_panel.set_feedback(
                "editor.export.saved",
                filename=result.output_path.name,
                size=size_text,
            )
            if self._on_status is not None:
                self._on_status(
                    "editor.export.saved",
                    filename=result.output_path.name,
                    size=size_text,
                )
        elif action == "copy":
            self.quality_panel.set_feedback("editor.export.copied", size=size_text)
            if self._on_status is not None:
                self._on_status("editor.export.copied", size=size_text)

    def _on_view_destroy(self, event: tk.Event[tk.Misc]) -> None:
        if event.widget is self:
            self._cancel_playback_timer()
            self._stop_encode_polling()
            self.cancel_gif_generation(wait=True)
            self._photo_image = None
            if self._playback is not None:
                self._playback.close()
                self._playback = None

    def retranslate(self) -> None:
        self._update_header_summary()
        self._update_controls_text()
        self.quality_panel.retranslate()
        if self._playback is None or self._playback.frame_count == 0:
            self._render_current_frame()
