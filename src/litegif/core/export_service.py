"""Servico de exportacao de GIF: cache na sessao, escrita atomica, last_save_dir e clipboard."""

from __future__ import annotations

import logging
import shutil
import threading
import uuid
from collections.abc import Callable, Sequence
from pathlib import Path

from litegif.core.annotations import Annotation
from litegif.core.errors import LiteGifError
from litegif.core.gif_encoder import EncodeResult, GifEncoder
from litegif.core.models import RecordingSession
from litegif.core.profiles import ExportOptions
from litegif.core.settings import AppSettings, SettingsStore
from litegif.core.timeline import TimelineState
from litegif.platform.contracts import ClipboardAdapter
from litegif.platform.factory import create_platform_adapters

logger = logging.getLogger(__name__)

EXPORT_CACHE_FILENAME = "export_cache.gif"
CLIPBOARD_GIF_FILENAME = "clipboard.gif"


def compute_export_signature(
    session: RecordingSession,
    options: ExportOptions,
    *,
    timeline: TimelineState | None = None,
    annotations: Sequence[Annotation] = (),
) -> tuple[object, ...]:
    """Calcula assinatura deterministica do estado de edicao+perfil para cache de exportacao."""
    if timeline is not None:
        tl_sig: object = (
            timeline.trim_start_ms,
            timeline.trim_end_ms,
            tuple((c.start_ms, c.end_ms) for c in timeline.cut_ranges),
        )
    else:
        tl_sig = (0, session.total_duration_ms, ())

    ann_sig = tuple(
        (
            a.kind.value,
            a.x,
            a.y,
            a.x2,
            a.y2,
            a.color,
            a.stroke_width,
            a.text,
            a.font_size,
            a.full_gif,
            a.start_ms,
            a.end_ms,
        )
        for a in annotations
    )
    opt_sig = (options.profile_id, options.fps_override, options.scale_override)
    return (session.session_id, session.frame_count, tl_sig, ann_sig, opt_sig)


def ensure_gif_extension(destination: Path) -> Path:
    """Acrescenta .gif ao nome quando nao termina com .gif (case-insensitive)."""
    final_path = Path(destination)
    if final_path.name and not final_path.name.lower().endswith(".gif"):
        return final_path.with_name(f"{final_path.name}.gif")
    return final_path


def _atomic_copy_file(source: Path, destination: Path) -> int:
    """Copia source para destination via arquivo temporario + replace atomico."""
    destination.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = destination.with_name(f".{destination.name}.{uuid.uuid4().hex[:6]}.tmp")
    try:
        shutil.copyfile(source, tmp_path)
        tmp_path.replace(destination)
        return destination.stat().st_size
    except OSError as exc:
        try:
            tmp_path.unlink(missing_ok=True)
        except OSError:
            pass
        raise LiteGifError("error.save.failed", reason=str(exc)) from exc


class ExportService:
    """Orquestra geracao em cache, salvamento atomico, persistencia de pasta e copia."""

    def __init__(
        self,
        *,
        encoder: GifEncoder | None = None,
        settings_store: SettingsStore | None = None,
        settings: AppSettings | None = None,
        clipboard_adapter: ClipboardAdapter | None = None,
    ) -> None:
        self._encoder = encoder or GifEncoder()
        self._settings_store = settings_store
        self._settings = settings
        self._clipboard_adapter = clipboard_adapter or create_platform_adapters().clipboard_adapter
        self._cache_signature: tuple[object, ...] | None = None
        self._cache_result: EncodeResult | None = None

    @property
    def encoder(self) -> GifEncoder:
        return self._encoder

    def invalidate_cache(self) -> None:
        self._cache_signature = None
        self._cache_result = None

    def initial_save_dir(self) -> Path | None:
        """Retorna a ultima pasta usada para salvar se ainda existir no disco."""
        if self._settings is None or not self._settings.last_save_dir:
            return None
        candidate = Path(self._settings.last_save_dir)
        return candidate if candidate.is_dir() else None

    def ensure_encoded_gif(
        self,
        session: RecordingSession,
        options: ExportOptions,
        *,
        timeline: TimelineState | None = None,
        annotations: Sequence[Annotation] = (),
        cancel_event: threading.Event | None = None,
        on_progress: Callable[[float], None] | None = None,
    ) -> EncodeResult:
        """Gera ou reutiliza export_cache.gif na pasta da sessao conforme assinatura."""
        sig = compute_export_signature(
            session,
            options,
            timeline=timeline,
            annotations=annotations,
        )
        cache_path = session.session_dir / EXPORT_CACHE_FILENAME
        if (
            self._cache_signature == sig
            and self._cache_result is not None
            and not self._cache_result.cancelled
            and cache_path.is_file()
        ):
            if on_progress is not None:
                on_progress(1.0)
            return self._cache_result

        result = self._encoder.encode(
            session,
            cache_path,
            options,
            timeline=timeline,
            annotations=annotations,
            cancel_event=cancel_event,
            on_progress=on_progress,
        )
        if not result.cancelled:
            self._cache_signature = sig
            self._cache_result = result
        return result

    def save_gif(
        self,
        session: RecordingSession,
        destination: Path,
        options: ExportOptions,
        *,
        timeline: TimelineState | None = None,
        annotations: Sequence[Annotation] = (),
        cancel_event: threading.Event | None = None,
        on_progress: Callable[[float], None] | None = None,
    ) -> EncodeResult:
        """Salva o GIF final de forma atomica no destino escolhido e lembra a pasta."""
        final_path = ensure_gif_extension(destination)

        encoded = self.ensure_encoded_gif(
            session,
            options,
            timeline=timeline,
            annotations=annotations,
            cancel_event=cancel_event,
            on_progress=on_progress,
        )
        if encoded.cancelled or encoded.output_path is None:
            return EncodeResult(None, 0, 0, 0, 0, cancelled=True)

        size_bytes = _atomic_copy_file(encoded.output_path, final_path)

        if self._settings_store is not None and self._settings is not None:
            self._settings.last_save_dir = str(final_path.parent)
            self._settings.last_profile = options.profile_id
            try:
                self._settings_store.save(self._settings)
            except OSError:
                logger.warning("Nao foi possivel persistir last_save_dir", exc_info=True)

        return EncodeResult(
            output_path=final_path,
            size_bytes=size_bytes,
            frame_count=encoded.frame_count,
            width=encoded.width,
            height=encoded.height,
            cancelled=False,
        )

    def copy_gif(
        self,
        session: RecordingSession,
        options: ExportOptions,
        *,
        timeline: TimelineState | None = None,
        annotations: Sequence[Annotation] = (),
        cancel_event: threading.Event | None = None,
        on_progress: Callable[[float], None] | None = None,
    ) -> EncodeResult:
        """Prepara clipboard.gif na pasta da sessao e copia o arquivo para o clipboard."""
        encoded = self.ensure_encoded_gif(
            session,
            options,
            timeline=timeline,
            annotations=annotations,
            cancel_event=cancel_event,
            on_progress=on_progress,
        )
        if encoded.cancelled or encoded.output_path is None:
            return EncodeResult(None, 0, 0, 0, 0, cancelled=True)

        clip_path = session.session_dir / CLIPBOARD_GIF_FILENAME
        size_bytes = _atomic_copy_file(encoded.output_path, clip_path)
        self._clipboard_adapter.copy_file(clip_path)

        return EncodeResult(
            output_path=clip_path,
            size_bytes=size_bytes,
            frame_count=encoded.frame_count,
            width=encoded.width,
            height=encoded.height,
            cancelled=False,
        )
