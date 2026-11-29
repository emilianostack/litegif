"""Modelo de linha do tempo nao destrutiva com trim, cortes no meio, desfazer e restaurar."""

from __future__ import annotations

from collections.abc import Iterable
from dataclasses import dataclass

from litegif.core.errors import LiteGifError
from litegif.core.models import FrameInfo, RecordingSession


@dataclass(frozen=True, slots=True)
class CutRange:
    """Intervalo de tempo removido do meio da gravacao em milissegundos [start_ms, end_ms)."""

    start_ms: int
    end_ms: int

    def __post_init__(self) -> None:
        if self.start_ms < 0:
            raise ValueError("start_ms deve ser >= 0")
        if self.end_ms < self.start_ms:
            raise ValueError("end_ms deve ser >= start_ms")

    @property
    def duration_ms(self) -> int:
        return self.end_ms - self.start_ms

    @property
    def is_empty(self) -> bool:
        return self.end_ms <= self.start_ms


def merge_cut_ranges(ranges: Iterable[CutRange]) -> tuple[CutRange, ...]:
    """Ordena e mescla intervalos de corte sobrepostos ou adjacentes."""
    valid = sorted(
        (r for r in ranges if not r.is_empty),
        key=lambda r: (r.start_ms, r.end_ms),
    )
    if not valid:
        return ()
    merged: list[CutRange] = [valid[0]]
    for current in valid[1:]:
        prev = merged[-1]
        if current.start_ms <= prev.end_ms:
            merged[-1] = CutRange(prev.start_ms, max(prev.end_ms, current.end_ms))
        else:
            merged.append(current)
    return tuple(merged)


def _subtract_cuts_duration(start_ms: int, end_ms: int, cuts: tuple[CutRange, ...]) -> int:
    """Calcula quantos milissegundos de [start_ms, end_ms) restam apos subtrair cuts."""
    if end_ms <= start_ms:
        return 0
    segments: list[tuple[int, int]] = [(start_ms, end_ms)]
    for cut in cuts:
        if cut.end_ms <= start_ms:
            continue
        if cut.start_ms >= end_ms:
            break
        next_segments: list[tuple[int, int]] = []
        for seg_start, seg_end in segments:
            if cut.end_ms <= seg_start or cut.start_ms >= seg_end:
                next_segments.append((seg_start, seg_end))
                continue
            if cut.start_ms > seg_start:
                next_segments.append((seg_start, cut.start_ms))
            if cut.end_ms < seg_end:
                next_segments.append((cut.end_ms, seg_end))
        segments = next_segments
        if not segments:
            return 0
    return sum(seg_end - seg_start for seg_start, seg_end in segments)


@dataclass(frozen=True, slots=True)
class _TimelineSnapshot:
    trim_start_ms: int
    trim_end_ms: int
    cut_ranges: tuple[CutRange, ...]


class TimelineState:
    """Gerencia cortes nao destrutivos (trim inicio/fim e trechos do meio) com Undo/Restore."""

    def __init__(self, session: RecordingSession) -> None:
        self._session = session
        self._frame_spans: list[tuple[FrameInfo, int, int]] = []
        cursor = 0
        for frame in session.frames:
            dur = max(1, int(frame.duration_ms))
            self._frame_spans.append((frame, cursor, cursor + dur))
            cursor += dur

        self._original_duration_ms: int = cursor
        self._trim_start_ms: int = 0
        self._trim_end_ms: int = self._original_duration_ms
        self._cut_ranges: tuple[CutRange, ...] = ()
        self._undo_stack: list[_TimelineSnapshot] = []

    @property
    def session(self) -> RecordingSession:
        return self._session

    @property
    def original_duration_ms(self) -> int:
        return self._original_duration_ms

    @property
    def trim_start_ms(self) -> int:
        return self._trim_start_ms

    @property
    def trim_end_ms(self) -> int:
        return self._trim_end_ms

    @property
    def cut_ranges(self) -> tuple[CutRange, ...]:
        return self._cut_ranges

    @property
    def can_undo(self) -> bool:
        return bool(self._undo_stack)

    @property
    def has_edits(self) -> bool:
        return (
            self._trim_start_ms > 0
            or self._trim_end_ms < self._original_duration_ms
            or bool(self._cut_ranges)
        )

    def _compute_active_spans(
        self,
        trim_start_ms: int,
        trim_end_ms: int,
        cut_ranges: tuple[CutRange, ...],
    ) -> list[tuple[FrameInfo, int, int]]:
        if trim_end_ms <= trim_start_ms or not self._frame_spans:
            return []
        result: list[tuple[FrameInfo, int, int]] = []
        for frame, f_start, f_end in self._frame_spans:
            kept_start = max(f_start, trim_start_ms)
            kept_end = min(f_end, trim_end_ms)
            if kept_end <= kept_start:
                continue
            kept_ms = _subtract_cuts_duration(kept_start, kept_end, cut_ranges)
            if kept_ms <= 0:
                continue
            if kept_ms == frame.duration_ms:
                eff_frame = frame
            else:
                eff_frame = FrameInfo(
                    index=frame.index,
                    file=frame.file,
                    timestamp_ms=frame.timestamp_ms,
                    duration_ms=kept_ms,
                    width=frame.width,
                    height=frame.height,
                )
            result.append((eff_frame, kept_start, kept_end))
        return result

    def active_frame_spans(self) -> list[tuple[FrameInfo, int, int]]:
        """Retorna lista de (FrameInfo efetivo, orig_start_ms, orig_end_ms) dos quadros ativos."""
        return self._compute_active_spans(
            self._trim_start_ms,
            self._trim_end_ms,
            self._cut_ranges,
        )

    def active_frames(self) -> list[FrameInfo]:
        """Retorna os quadros ativos em ordem para pre-visualizacao e exportacao."""
        return [frame for frame, _, _ in self.active_frame_spans()]

    @property
    def effective_duration_ms(self) -> int:
        return sum(frame.duration_ms for frame, _, _ in self.active_frame_spans())

    @property
    def active_frame_count(self) -> int:
        return len(self.active_frame_spans())

    def _snapshot(self) -> _TimelineSnapshot:
        return _TimelineSnapshot(
            trim_start_ms=self._trim_start_ms,
            trim_end_ms=self._trim_end_ms,
            cut_ranges=self._cut_ranges,
        )

    def _validate_candidate(
        self,
        trim_start_ms: int,
        trim_end_ms: int,
        cut_ranges: tuple[CutRange, ...],
    ) -> None:
        spans = self._compute_active_spans(trim_start_ms, trim_end_ms, cut_ranges)
        total_ms = sum(frame.duration_ms for frame, _, _ in spans)
        if not spans or total_ms <= 0:
            raise LiteGifError("error.timeline.empty")

    def set_trim(self, start_ms: int, end_ms: int) -> None:
        """Define marcadores de inicio e fim (trim), bloqueando duracao/quadros zero."""
        clamped_start = min(max(0, int(start_ms)), self._original_duration_ms)
        clamped_end = min(max(0, int(end_ms)), self._original_duration_ms)
        if clamped_end <= clamped_start:
            raise LiteGifError("error.timeline.empty")

        # Mantem apenas cortes dentro da nova janela de trim
        clipped_cuts = merge_cut_ranges(
            CutRange(max(c.start_ms, clamped_start), min(c.end_ms, clamped_end))
            for c in self._cut_ranges
            if min(c.end_ms, clamped_end) > max(c.start_ms, clamped_start)
        )
        self._validate_candidate(clamped_start, clamped_end, clipped_cuts)

        if (
            clamped_start == self._trim_start_ms
            and clamped_end == self._trim_end_ms
            and clipped_cuts == self._cut_ranges
        ):
            return

        self._undo_stack.append(self._snapshot())
        self._trim_start_ms = clamped_start
        self._trim_end_ms = clamped_end
        self._cut_ranges = clipped_cuts

    def set_trim_start(self, start_ms: int) -> None:
        self.set_trim(start_ms, self._trim_end_ms)

    def set_trim_end(self, end_ms: int) -> None:
        self.set_trim(self._trim_start_ms, end_ms)

    def add_cut_range(self, start_ms: int, end_ms: int) -> CutRange:
        """Remove um trecho intermediario [start_ms, end_ms), mesclando sobreposicoes."""
        raw_start, raw_end = int(start_ms), int(end_ms)
        if raw_end < raw_start:
            raw_start, raw_end = raw_end, raw_start

        clamped_start = max(self._trim_start_ms, min(raw_start, self._trim_end_ms))
        clamped_end = max(self._trim_start_ms, min(raw_end, self._trim_end_ms))
        if clamped_end <= clamped_start:
            raise LiteGifError("error.timeline.invalid_selection")

        new_cut = CutRange(clamped_start, clamped_end)
        merged = merge_cut_ranges((*self._cut_ranges, new_cut))
        self._validate_candidate(self._trim_start_ms, self._trim_end_ms, merged)

        if merged == self._cut_ranges:
            return new_cut

        self._undo_stack.append(self._snapshot())
        self._cut_ranges = merged
        return new_cut

    def undo(self) -> bool:
        """Desfaz o ultimo corte ou restauracao aplicada."""
        if not self._undo_stack:
            return False
        prev = self._undo_stack.pop()
        self._trim_start_ms = prev.trim_start_ms
        self._trim_end_ms = prev.trim_end_ms
        self._cut_ranges = prev.cut_ranges
        return True

    def restore_original(self) -> bool:
        """Restaura todos os quadros originais sem precisar regravar."""
        if not self.has_edits:
            return False
        self._undo_stack.append(self._snapshot())
        self._trim_start_ms = 0
        self._trim_end_ms = self._original_duration_ms
        self._cut_ranges = ()
        return True
