"""Modelos e armazenamento nao destrutivo de anotacoes (texto, seta e retangulo)."""

from __future__ import annotations

import re
import uuid
from dataclasses import dataclass
from enum import StrEnum

from litegif.core.errors import LiteGifError

HEX_COLOR_RE = re.compile(r"^#[0-9a-fA-F]{6}$")

DEFAULT_ANNOTATION_COLOR = "#ef4444"
DEFAULT_STROKE_WIDTH = 3
DEFAULT_FONT_SIZE = 18
MIN_FONT_SIZE = 8
MAX_FONT_SIZE = 96
MIN_SHAPE_SIZE = 8

COLOR_PALETTE: tuple[tuple[str, str], ...] = (
    ("#ef4444", "editor.ann.color.red"),
    ("#f59e0b", "editor.ann.color.yellow"),
    ("#22c55e", "editor.ann.color.green"),
    ("#2563eb", "editor.ann.color.blue"),
    ("#ffffff", "editor.ann.color.white"),
    ("#111827", "editor.ann.color.black"),
)


class AnnotationKind(StrEnum):
    TEXT = "text"
    ARROW = "arrow"
    RECT = "rect"


def validate_hex_color(color: str) -> str:
    """Valida cor hexadecimal #RRGGBB."""
    cleaned = color.strip()
    if not HEX_COLOR_RE.match(cleaned):
        raise LiteGifError("error.annotation.invalid_color")
    return cleaned.lower()


def validate_annotation_text(text: str) -> str:
    """Rejeita texto vazio ou composto apenas de espacos."""
    cleaned = text.strip()
    if not cleaned:
        raise LiteGifError("error.annotation.empty_text")
    return cleaned


def validate_time_range(
    start_ms: int,
    end_ms: int,
    *,
    max_duration_ms: int | None = None,
) -> tuple[int, int]:
    """Valida intervalo de exibicao [start_ms, end_ms] em milissegundos."""
    s = int(start_ms)
    e = int(end_ms)
    if s < 0 or e < s:
        raise LiteGifError("error.annotation.invalid_range")
    if max_duration_ms is not None and max_duration_ms >= 0:
        limit = int(max_duration_ms)
        s = min(s, limit)
        e = min(e, limit)
        if e < s:
            raise LiteGifError("error.annotation.invalid_range")
    return (s, e)


@dataclass(frozen=True, slots=True)
class Annotation:
    """Anotacao vetorial em coordenadas da gravacao original."""

    id: str
    kind: AnnotationKind
    x: int
    y: int
    x2: int
    y2: int
    color: str = DEFAULT_ANNOTATION_COLOR
    stroke_width: int = DEFAULT_STROKE_WIDTH
    text: str = ""
    font_size: int = DEFAULT_FONT_SIZE
    full_gif: bool = True
    start_ms: int = 0
    end_ms: int = 0

    def bounds(self) -> tuple[int, int, int, int]:
        """Retorna caixa delimitadora (left, top, right, bottom) em pixels originais."""
        if self.kind == AnnotationKind.TEXT:
            est_w = max(24, int(len(self.text) * self.font_size * 0.62) + 12)
            est_h = max(20, int(self.font_size * 1.45) + 6)
            return (self.x, self.y, max(self.x2, self.x + est_w), max(self.y2, self.y + est_h))
        return (
            min(self.x, self.x2),
            min(self.y, self.y2),
            max(self.x, self.x2),
            max(self.y, self.y2),
        )

    def is_visible_at(self, timestamp_ms: int) -> bool:
        """Indica se a anotacao deve ser exibida no instante informado."""
        if self.full_gif:
            return True
        ts = int(timestamp_ms)
        return self.start_ms <= ts <= self.end_ms

    def contains_point(self, px: int, py: int, tolerance: int = 8) -> bool:
        """Verifica se um ponto (em pixels originais) atinge a anotacao."""
        left, top, right, bottom = self.bounds()
        return (
            left - tolerance <= px <= right + tolerance
            and top - tolerance <= py <= bottom + tolerance
        )


class AnnotationStore:
    """Gerencia criacao, edicao, movimentacao, redimensionamento e remocao de anotacoes."""

    def __init__(self) -> None:
        self._items: list[Annotation] = []

    @property
    def items(self) -> tuple[Annotation, ...]:
        return tuple(self._items)

    @property
    def count(self) -> int:
        return len(self._items)

    def get(self, annotation_id: str) -> Annotation | None:
        for ann in self._items:
            if ann.id == annotation_id:
                return ann
        return None

    def active_at(self, timestamp_ms: int) -> list[Annotation]:
        """Retorna anotacoes visiveis no timestamp informado, preservando ordem."""
        return [ann for ann in self._items if ann.is_visible_at(timestamp_ms)]

    def add(
        self,
        kind: AnnotationKind,
        *,
        x: int,
        y: int,
        x2: int,
        y2: int,
        color: str = DEFAULT_ANNOTATION_COLOR,
        stroke_width: int = DEFAULT_STROKE_WIDTH,
        text: str = "",
        font_size: int = DEFAULT_FONT_SIZE,
        full_gif: bool = True,
        start_ms: int = 0,
        end_ms: int = 0,
        max_duration_ms: int | None = None,
    ) -> Annotation:
        valid_color = validate_hex_color(color)
        valid_text = validate_annotation_text(text) if kind == AnnotationKind.TEXT else ""
        if full_gif:
            valid_start = max(0, int(start_ms))
            valid_end = max(valid_start, int(end_ms))
        else:
            valid_start, valid_end = validate_time_range(
                start_ms, end_ms, max_duration_ms=max_duration_ms
            )

        ann = Annotation(
            id=uuid.uuid4().hex[:8],
            kind=kind,
            x=int(x),
            y=int(y),
            x2=int(x2),
            y2=int(y2),
            color=valid_color,
            stroke_width=max(1, int(stroke_width)),
            text=valid_text,
            font_size=min(MAX_FONT_SIZE, max(MIN_FONT_SIZE, int(font_size))),
            full_gif=bool(full_gif),
            start_ms=valid_start,
            end_ms=valid_end,
        )
        self._items.append(ann)
        return ann

    def _replace(self, updated: Annotation) -> Annotation:
        for idx, current in enumerate(self._items):
            if current.id == updated.id:
                self._items[idx] = updated
                return updated
        raise KeyError(f"Anotacao nao encontrada: {updated.id}")

    def update(
        self,
        annotation_id: str,
        *,
        color: str | None = None,
        text: str | None = None,
        font_size: int | None = None,
        stroke_width: int | None = None,
        full_gif: bool | None = None,
        start_ms: int | None = None,
        end_ms: int | None = None,
        max_duration_ms: int | None = None,
    ) -> Annotation:
        current = self.get(annotation_id)
        if current is None:
            raise KeyError(f"Anotacao nao encontrada: {annotation_id}")

        new_color = validate_hex_color(color) if color is not None else current.color
        if current.kind == AnnotationKind.TEXT:
            new_text = validate_annotation_text(text) if text is not None else current.text
        else:
            new_text = ""

        new_full = current.full_gif if full_gif is None else bool(full_gif)
        raw_start = current.start_ms if start_ms is None else int(start_ms)
        raw_end = current.end_ms if end_ms is None else int(end_ms)
        if new_full:
            new_start = max(0, raw_start)
            new_end = max(new_start, raw_end)
        else:
            new_start, new_end = validate_time_range(
                raw_start, raw_end, max_duration_ms=max_duration_ms
            )

        updated = Annotation(
            id=current.id,
            kind=current.kind,
            x=current.x,
            y=current.y,
            x2=current.x2,
            y2=current.y2,
            color=new_color,
            stroke_width=(
                max(1, int(stroke_width)) if stroke_width is not None else current.stroke_width
            ),
            text=new_text,
            font_size=(
                min(MAX_FONT_SIZE, max(MIN_FONT_SIZE, int(font_size)))
                if font_size is not None
                else current.font_size
            ),
            full_gif=new_full,
            start_ms=new_start,
            end_ms=new_end,
        )
        return self._replace(updated)

    def move(
        self,
        annotation_id: str,
        dx: int,
        dy: int,
        *,
        frame_width: int | None = None,
        frame_height: int | None = None,
    ) -> Annotation:
        current = self.get(annotation_id)
        if current is None:
            raise KeyError(f"Anotacao nao encontrada: {annotation_id}")

        nx, ny = current.x + int(dx), current.y + int(dy)
        nx2, ny2 = current.x2 + int(dx), current.y2 + int(dy)

        if frame_width is not None and frame_width > 0:
            min_x = min(nx, nx2)
            max_x = max(nx, nx2)
            if min_x < 0:
                shift = -min_x
                nx += shift
                nx2 += shift
            elif max_x > frame_width:
                shift = frame_width - max_x
                nx += shift
                nx2 += shift
        if frame_height is not None and frame_height > 0:
            min_y = min(ny, ny2)
            max_y = max(ny, ny2)
            if min_y < 0:
                shift = -min_y
                ny += shift
                ny2 += shift
            elif max_y > frame_height:
                shift = frame_height - max_y
                ny += shift
                ny2 += shift

        updated = Annotation(
            id=current.id,
            kind=current.kind,
            x=nx,
            y=ny,
            x2=nx2,
            y2=ny2,
            color=current.color,
            stroke_width=current.stroke_width,
            text=current.text,
            font_size=current.font_size,
            full_gif=current.full_gif,
            start_ms=current.start_ms,
            end_ms=current.end_ms,
        )
        return self._replace(updated)

    def resize(
        self,
        annotation_id: str,
        *,
        x: int,
        y: int,
        x2: int,
        y2: int,
    ) -> Annotation:
        current = self.get(annotation_id)
        if current is None:
            raise KeyError(f"Anotacao nao encontrada: {annotation_id}")

        nx, ny, nx2, ny2 = int(x), int(y), int(x2), int(y2)
        new_font_size = current.font_size
        if current.kind == AnnotationKind.RECT:
            if abs(nx2 - nx) < MIN_SHAPE_SIZE:
                nx2 = nx + MIN_SHAPE_SIZE
            if abs(ny2 - ny) < MIN_SHAPE_SIZE:
                ny2 = ny + MIN_SHAPE_SIZE
        elif current.kind == AnnotationKind.TEXT:
            height = max(MIN_FONT_SIZE, abs(ny2 - ny))
            new_font_size = min(MAX_FONT_SIZE, max(MIN_FONT_SIZE, round(height * 0.65)))

        updated = Annotation(
            id=current.id,
            kind=current.kind,
            x=nx,
            y=ny,
            x2=nx2,
            y2=ny2,
            color=current.color,
            stroke_width=current.stroke_width,
            text=current.text,
            font_size=new_font_size,
            full_gif=current.full_gif,
            start_ms=current.start_ms,
            end_ms=current.end_ms,
        )
        return self._replace(updated)

    def remove(self, annotation_id: str) -> bool:
        for idx, ann in enumerate(self._items):
            if ann.id == annotation_id:
                del self._items[idx]
                return True
        return False

    def clear(self) -> None:
        self._items.clear()
