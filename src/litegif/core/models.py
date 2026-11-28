"""Modelos de dominio base do LiteGif."""

from __future__ import annotations

from dataclasses import dataclass
from enum import StrEnum

MIN_CAPTURE_DIMENSION = 16


class CaptureMode(StrEnum):
    AREA = "area"
    WINDOW = "window"
    SCREEN = "screen"


@dataclass(frozen=True, slots=True)
class Region:
    """Regiao retangular na tela em pixels."""

    left: int
    top: int
    width: int
    height: int

    def is_valid(self) -> bool:
        return self.width >= MIN_CAPTURE_DIMENSION and self.height >= MIN_CAPTURE_DIMENSION


@dataclass(frozen=True, slots=True)
class QualityProfile:
    """Predefinicao de qualidade para geracao de GIF leve."""

    id: str
    scale: float
    max_width: int | None
    fps: int
    max_colors: int
    dither: bool
    dedup_mae_threshold: float
