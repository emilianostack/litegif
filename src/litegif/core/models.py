"""Modelos de dominio base do LiteGif."""

from __future__ import annotations

from dataclasses import dataclass, field
from enum import StrEnum
from pathlib import Path

MIN_CAPTURE_DIMENSION = 16


class CaptureMode(StrEnum):
    AREA = "area"
    WINDOW = "window"
    SCREEN = "screen"


class RecordingState(StrEnum):
    IDLE = "idle"
    COUNTDOWN = "countdown"
    RECORDING = "recording"
    STOPPING = "stopping"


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
class CaptureTarget:
    """Alvo de captura selecionado e validado (area, janela ou monitor)."""

    mode: CaptureMode
    region: Region
    label: str = ""
    window_id: int | None = None
    monitor_id: int | None = None


@dataclass(frozen=True, slots=True)
class FrameInfo:
    """Metadados de um quadro gravado em disco."""

    index: int
    file: str
    timestamp_ms: int
    duration_ms: int
    width: int
    height: int


@dataclass(slots=True)
class RecordingSession:
    """Sessao de gravacao armazenada em disco com manifesto e quadros PNG."""

    session_id: str
    session_dir: Path
    width: int
    height: int
    created_at: str
    frames: list[FrameInfo] = field(default_factory=list)

    @property
    def frames_dir(self) -> Path:
        return self.session_dir / "frames"

    @property
    def manifest_path(self) -> Path:
        return self.session_dir / "manifest.json"

    @property
    def frame_count(self) -> int:
        return len(self.frames)

    @property
    def total_duration_ms(self) -> int:
        return sum(f.duration_ms for f in self.frames)

    def frame_path(self, frame: FrameInfo) -> Path:
        return self.session_dir / frame.file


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
