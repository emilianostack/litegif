"""Cache LRU de quadros e controlador de pre-visualizacao integrado a TimelineState."""

from __future__ import annotations

import logging
from collections import OrderedDict

from PIL import Image

from litegif.core.errors import LiteGifError
from litegif.core.models import FrameInfo, RecordingSession
from litegif.core.timeline import TimelineState

logger = logging.getLogger(__name__)

DEFAULT_CACHE_MAX_FRAMES = 30
MIN_FRAME_DELAY_MS = 16


def compute_fit_size(
    src_width: int,
    src_height: int,
    max_width: int,
    max_height: int,
) -> tuple[int, int]:
    """Calcula dimensoes proporcionais que cabem em (max_width, max_height) sem ampliar."""
    if src_width <= 0 or src_height <= 0:
        return (1, 1)
    if max_width <= 0 or max_height <= 0:
        return (src_width, src_height)
    scale = min(1.0, max_width / src_width, max_height / src_height)
    return (max(1, round(src_width * scale)), max(1, round(src_height * scale)))


class FrameCache:
    """Cache LRU limitado de quadros carregados sob demanda do disco (ADR-002)."""

    def __init__(self, max_entries: int = DEFAULT_CACHE_MAX_FRAMES) -> None:
        if max_entries < 1:
            raise ValueError("max_entries deve ser >= 1")
        self._max_entries = max_entries
        self._entries: OrderedDict[tuple[int, int, int], Image.Image] = OrderedDict()

    @property
    def max_entries(self) -> int:
        return self._max_entries

    @property
    def size(self) -> int:
        return len(self._entries)

    def get_frame(
        self,
        session: RecordingSession,
        frame: FrameInfo,
        *,
        max_size: tuple[int, int] | None = None,
    ) -> Image.Image:
        """Carrega quadro do disco com redimensionamento opcional e politica LRU."""
        if max_size is not None:
            target_w, target_h = compute_fit_size(
                frame.width,
                frame.height,
                max_size[0],
                max_size[1],
            )
        else:
            target_w, target_h = frame.width, frame.height

        cache_key = (frame.index, target_w, target_h)
        cached = self._entries.get(cache_key)
        if cached is not None:
            self._entries.move_to_end(cache_key)
            return cached

        frame_path = session.frame_path(frame)
        try:
            with Image.open(frame_path) as src:
                img = src.convert("RGB")
        except OSError as exc:
            logger.warning("Erro ao carregar quadro %s: %s", frame_path, exc)
            raise LiteGifError("error.editor.frame_load_failed", reason=str(exc)) from exc

        if img.size != (target_w, target_h):
            resized = img.resize((target_w, target_h), Image.Resampling.BILINEAR)
            img.close()
            img = resized

        self._entries[cache_key] = img
        self._entries.move_to_end(cache_key)
        while len(self._entries) > self._max_entries:
            _, evicted = self._entries.popitem(last=False)
            evicted.close()
        return img

    def clear(self) -> None:
        """Fecha todas as imagens em cache e libera memoria."""
        while self._entries:
            _, img = self._entries.popitem(last=False)
            img.close()


class PlaybackController:
    """Controla reproducao, pausa, seek e cortes nao destrutivos da pre-visualizacao."""

    def __init__(
        self,
        session: RecordingSession,
        *,
        timeline: TimelineState | None = None,
        frame_cache: FrameCache | None = None,
        loop: bool = True,
    ) -> None:
        self._session = session
        self._timeline = timeline or TimelineState(session)
        self._frame_cache = frame_cache or FrameCache()
        self._loop = loop
        self._current_index: int = 0
        self._is_playing: bool = False

    @property
    def session(self) -> RecordingSession:
        return self._session

    @property
    def timeline(self) -> TimelineState:
        return self._timeline

    @property
    def frame_cache(self) -> FrameCache:
        return self._frame_cache

    @property
    def frames(self) -> list[FrameInfo]:
        return self._timeline.active_frames()

    @property
    def frame_count(self) -> int:
        return len(self.frames)

    @property
    def total_duration_ms(self) -> int:
        return self._timeline.effective_duration_ms

    @property
    def original_duration_ms(self) -> int:
        return self._timeline.original_duration_ms

    @property
    def is_playing(self) -> bool:
        return self._is_playing

    @property
    def current_index(self) -> int:
        return self._current_index

    @property
    def current_frame(self) -> FrameInfo | None:
        frames = self.frames
        if not frames:
            return None
        idx = min(max(0, self._current_index), len(frames) - 1)
        return frames[idx]

    @property
    def current_time_ms(self) -> int:
        frames = self.frames
        if not frames:
            return 0
        idx = min(max(0, self._current_index), len(frames) - 1)
        return sum(f.duration_ms for f in frames[:idx])

    @property
    def current_original_time_ms(self) -> int:
        """Instante do quadro atual na linha do tempo original (para posicionar o cursor)."""
        spans = self._timeline.active_frame_spans()
        if not spans:
            return 0
        idx = min(max(0, self._current_index), len(spans) - 1)
        return spans[idx][1]

    @property
    def progress_ratio(self) -> float:
        count = self.frame_count
        if count <= 1:
            return 0.0
        total = self.total_duration_ms
        if total <= 0:
            return self._current_index / (count - 1)
        if self._current_index >= count - 1:
            return 1.0
        return min(1.0, max(0.0, self.current_time_ms / total))

    @property
    def original_progress_ratio(self) -> float:
        """Posicao normalizada do cursor sobre a barra original [0.0, 1.0]."""
        spans = self._timeline.active_frame_spans()
        if len(spans) <= 1:
            if not spans or self.original_duration_ms <= 0:
                return 0.0
            return min(1.0, max(0.0, spans[0][1] / self.original_duration_ms))
        orig_total = self.original_duration_ms
        if orig_total <= 0:
            return 0.0
        idx = min(max(0, self._current_index), len(spans) - 1)
        if not self._timeline.has_edits and idx == len(spans) - 1:
            return 1.0
        if idx == len(spans) - 1:
            return min(1.0, max(0.0, self._timeline.trim_end_ms / orig_total))
        return min(1.0, max(0.0, spans[idx][1] / orig_total))

    def sync_to_timeline(self) -> None:
        """Mantem o indice atual valido apos aplicar, desfazer ou restaurar cortes."""
        count = self.frame_count
        if count == 0:
            self._current_index = 0
            self._is_playing = False
            return
        if self._current_index >= count:
            self._current_index = count - 1
        elif self._current_index < 0:
            self._current_index = 0

    def play(self) -> bool:
        if self.frame_count == 0:
            self._is_playing = False
            return False
        if not self._loop and self._current_index >= self.frame_count - 1:
            self._current_index = 0
        self._is_playing = True
        return True

    def pause(self) -> None:
        self._is_playing = False

    def toggle_play(self) -> bool:
        if self._is_playing:
            self.pause()
            return False
        return self.play()

    def seek_index(self, index: int) -> FrameInfo | None:
        frames = self.frames
        if not frames:
            self._current_index = 0
            return None
        self._current_index = min(max(0, int(index)), len(frames) - 1)
        return frames[self._current_index]

    def seek_time_ms(self, time_ms: int) -> FrameInfo | None:
        frames = self.frames
        if not frames:
            self._current_index = 0
            return None
        clamped = min(max(0, int(time_ms)), self.total_duration_ms)
        if clamped >= self.total_duration_ms:
            self._current_index = len(frames) - 1
            return frames[self._current_index]

        acc = 0
        for idx, frame in enumerate(frames):
            acc += frame.duration_ms
            if clamped < acc:
                self._current_index = idx
                return frame
        self._current_index = len(frames) - 1
        return frames[self._current_index]

    def seek_ratio(self, ratio: float) -> FrameInfo | None:
        frames = self.frames
        if not frames:
            self._current_index = 0
            return None
        clamped = min(1.0, max(0.0, float(ratio)))
        if clamped <= 0.0:
            return self.seek_index(0)
        if clamped >= 1.0:
            return self.seek_index(len(frames) - 1)
        return self.seek_time_ms(round(clamped * self.total_duration_ms))

    def seek_original_ratio(self, ratio: float) -> FrameInfo | None:
        """Faz seek usando coordenada da barra original, pulando trechos removidos/trim."""
        if not self._timeline.has_edits:
            return self.seek_ratio(ratio)
        spans = self._timeline.active_frame_spans()
        if not spans:
            self._current_index = 0
            return None
        clamped = min(1.0, max(0.0, float(ratio)))
        target_ms = round(clamped * self.original_duration_ms)
        if target_ms <= self._timeline.trim_start_ms:
            return self.seek_index(0)
        if target_ms >= self._timeline.trim_end_ms:
            return self.seek_index(len(spans) - 1)
        for idx, (_frame, f_start, f_end) in enumerate(spans):
            if f_start <= target_ms < f_end:
                return self.seek_index(idx)
            if f_start > target_ms:
                # Caiu dentro de um corte no meio: pula para o proximo quadro ativo
                return self.seek_index(idx)
        return self.seek_index(len(spans) - 1)

    def advance_frame(self) -> tuple[FrameInfo | None, int]:
        """Avanca para o proximo quadro ativo durante reproducao e retorna (frame, delay_ms)."""
        frames = self.frames
        if not frames:
            self._is_playing = False
            return (None, 0)
        if len(frames) == 1:
            self._current_index = 0
            if not self._loop:
                self._is_playing = False
            return (frames[0], max(MIN_FRAME_DELAY_MS, frames[0].duration_ms))

        next_idx = self._current_index + 1
        if next_idx >= len(frames):
            if self._loop:
                next_idx = 0
            else:
                self._is_playing = False
                return (frames[-1], 0)
        self._current_index = next_idx
        frame = frames[next_idx]
        return (frame, max(MIN_FRAME_DELAY_MS, frame.duration_ms))

    def current_frame_delay_ms(self) -> int:
        frame = self.current_frame
        if frame is None:
            return MIN_FRAME_DELAY_MS
        return max(MIN_FRAME_DELAY_MS, frame.duration_ms)

    def get_current_image(
        self,
        *,
        max_size: tuple[int, int] | None = None,
    ) -> Image.Image | None:
        frame = self.current_frame
        if frame is None:
            return None
        return self._frame_cache.get_frame(self._session, frame, max_size=max_size)

    def close(self) -> None:
        self.pause()
        self._frame_cache.clear()
