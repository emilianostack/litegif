"""Motor de geracao e otimizacao de GIF leve em Pillow com cancelamento seguro (ADR-003)."""

from __future__ import annotations

import logging
import threading
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from pathlib import Path

from PIL import Image, ImageChops, ImageStat

from litegif.core.annotations import Annotation
from litegif.core.errors import LiteGifError
from litegif.core.models import FrameInfo, RecordingSession
from litegif.core.profiles import ExportOptions, resolve_export_settings
from litegif.core.renderer import FrameRenderer
from litegif.core.timeline import TimelineState

logger = logging.getLogger(__name__)

MIN_GIF_FRAME_MS = 20


@dataclass(frozen=True, slots=True)
class EncodeResult:
    """Resultado da geracao de um arquivo GIF."""

    output_path: Path | None
    size_bytes: int
    frame_count: int
    width: int
    height: int
    cancelled: bool = False


def _mean_abs_error(img_a: Image.Image, img_b: Image.Image) -> float:
    """Calcula erro medio absoluto por canal entre dois quadros RGB de mesmo tamanho."""
    if img_a.size != img_b.size:
        return 255.0
    diff = ImageChops.difference(img_a, img_b)
    try:
        means = ImageStat.Stat(diff).mean
    finally:
        diff.close()
    if not means:
        return 0.0
    return float(sum(means) / len(means))


def _resample_spans_to_fps(
    spans: list[tuple[FrameInfo, int, int]],
    target_fps: int,
) -> list[tuple[FrameInfo, int, int]]:
    """Reamostra quadros ativos para o FPS alvo preservando duracao real total."""
    if not spans:
        return []
    min_step_ms = max(MIN_GIF_FRAME_MS, round(1000.0 / max(1, target_fps)))
    selected: list[tuple[FrameInfo, int, int]] = []
    accum_ms = 0

    for frame, orig_start, _orig_end in spans:
        dur = max(1, int(frame.duration_ms))
        if not selected:
            selected.append((frame, orig_start, dur))
            accum_ms = dur
            continue

        if accum_ms < min_step_ms:
            prev_frame, prev_start, prev_dur = selected[-1]
            selected[-1] = (prev_frame, prev_start, prev_dur + dur)
            accum_ms += dur
        else:
            selected.append((frame, orig_start, dur))
            accum_ms = dur

    return selected


class GifEncoder:
    """Codifica uma RecordingSession em GIF otimizado com cortes, anotacoes e cancelamento."""

    def __init__(self, renderer: FrameRenderer | None = None) -> None:
        self._renderer = renderer or FrameRenderer()

    def encode(
        self,
        session: RecordingSession,
        output_path: Path,
        options: ExportOptions | None = None,
        *,
        timeline: TimelineState | None = None,
        annotations: Sequence[Annotation] = (),
        cancel_event: threading.Event | None = None,
        on_progress: Callable[[float], None] | None = None,
    ) -> EncodeResult:
        """Executa o pipeline completo ADR-003 e grava GIF atomico em output_path."""
        settings = resolve_export_settings(options)
        tl = timeline if timeline is not None else TimelineState(session)
        active_spans = tl.active_frame_spans()
        if not active_spans:
            raise LiteGifError("error.timeline.empty")

        if cancel_event is not None and cancel_event.is_set():
            return EncodeResult(None, 0, 0, 0, 0, cancelled=True)

        sampled = _resample_spans_to_fps(active_spans, settings.fps)
        out_w, out_h = settings.target_dimensions(session.width, session.height)
        dither_mode = Image.Dither.FLOYDSTEINBERG if settings.dither else Image.Dither.NONE

        quantized_frames: list[Image.Image] = []
        durations_ms: list[int] = []
        last_kept_rgb: Image.Image | None = None
        total_steps = max(1, len(sampled))
        tmp_path = output_path.with_name(output_path.name + ".tmp")

        try:
            for idx, (frame, orig_start_ms, frame_dur_ms) in enumerate(sampled):
                if cancel_event is not None and cancel_event.is_set():
                    return EncodeResult(None, 0, 0, 0, 0, cancelled=True)

                frame_path = session.frame_path(frame)
                try:
                    with Image.open(frame_path) as src:
                        rgb = src.convert("RGB")
                except OSError as exc:
                    raise LiteGifError("error.editor.frame_load_failed", reason=str(exc)) from exc

                if rgb.size != (out_w, out_h):
                    resized = rgb.resize((out_w, out_h), Image.Resampling.LANCZOS)
                    rgb.close()
                    rgb = resized

                if annotations:
                    annotated = self._renderer.render_frame(
                        rgb,
                        annotations,
                        timestamp_ms=orig_start_ms,
                        source_size=(session.width, session.height),
                    )
                    rgb.close()
                    rgb = annotated

                if last_kept_rgb is not None:
                    mae = _mean_abs_error(last_kept_rgb, rgb)
                    if mae <= settings.dedup_mae_threshold:
                        durations_ms[-1] += frame_dur_ms
                        rgb.close()
                        if on_progress is not None:
                            on_progress(0.85 * ((idx + 1) / total_steps))
                        continue

                if last_kept_rgb is not None:
                    last_kept_rgb.close()
                last_kept_rgb = rgb

                quantized = rgb.quantize(
                    colors=settings.max_colors,
                    method=Image.Quantize.MEDIANCUT,
                    dither=dither_mode,
                )
                quantized_frames.append(quantized)
                durations_ms.append(max(MIN_GIF_FRAME_MS, frame_dur_ms))

                if on_progress is not None:
                    on_progress(0.85 * ((idx + 1) / total_steps))

            if cancel_event is not None and cancel_event.is_set():
                return EncodeResult(None, 0, 0, 0, 0, cancelled=True)

            if not quantized_frames:
                raise LiteGifError("error.timeline.empty")

            output_path.parent.mkdir(parents=True, exist_ok=True)
            first, *rest = quantized_frames
            try:
                first.save(
                    tmp_path,
                    format="GIF",
                    save_all=True,
                    append_images=rest,
                    duration=durations_ms,
                    loop=0,
                    optimize=True,
                    disposal=2,
                )
            except OSError as exc:
                tmp_path.unlink(missing_ok=True)
                logger.warning("Erro ao gravar GIF %s: %s", output_path, exc)
                raise LiteGifError("error.save.failed", reason=str(exc)) from exc

            if cancel_event is not None and cancel_event.is_set():
                tmp_path.unlink(missing_ok=True)
                return EncodeResult(None, 0, 0, 0, 0, cancelled=True)

            try:
                tmp_path.replace(output_path)
            except OSError as exc:
                tmp_path.unlink(missing_ok=True)
                raise LiteGifError("error.save.failed", reason=str(exc)) from exc

            size_bytes = output_path.stat().st_size
            if on_progress is not None:
                on_progress(1.0)
            return EncodeResult(
                output_path=output_path,
                size_bytes=size_bytes,
                frame_count=len(quantized_frames),
                width=out_w,
                height=out_h,
                cancelled=False,
            )
        finally:
            if last_kept_rgb is not None:
                last_kept_rgb.close()
            for q_img in quantized_frames:
                q_img.close()
            if tmp_path.exists():
                try:
                    tmp_path.unlink()
                except OSError:
                    pass
