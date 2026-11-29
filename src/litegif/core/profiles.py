"""Perfis de qualidade do LiteGif (Leve, Equilibrado, Alta), overrides e estimador."""

from __future__ import annotations

import math
from dataclasses import dataclass

from litegif.core.models import MIN_CAPTURE_DIMENSION, QualityProfile

PROFILES: dict[str, QualityProfile] = {
    "light": QualityProfile(
        id="light",
        scale=0.60,
        max_width=800,
        fps=8,
        max_colors=64,
        dither=False,
        dedup_mae_threshold=2.5,
    ),
    "balanced": QualityProfile(
        id="balanced",
        scale=0.80,
        max_width=1080,
        fps=12,
        max_colors=128,
        dither=False,
        dedup_mae_threshold=0.8,
    ),
    "high": QualityProfile(
        id="high",
        scale=1.00,
        max_width=None,
        fps=15,
        max_colors=256,
        dither=True,
        dedup_mae_threshold=0.0,
    ),
}

DEFAULT_PROFILE_ID = "balanced"
ALLOWED_FPS_OVERRIDES: tuple[int, ...] = (5, 8, 10, 12, 15)
ALLOWED_SCALE_OVERRIDES: tuple[float, ...] = (0.50, 0.75, 1.00)


def get_profile(profile_id: str) -> QualityProfile:
    """Retorna o perfil solicitado ou levanta KeyError se inexistente."""
    return PROFILES[profile_id]


@dataclass(frozen=True, slots=True)
class ExportOptions:
    """Opcoes de exportacao selecionadas pelo usuario (perfil + overrides opcionais)."""

    profile_id: str = DEFAULT_PROFILE_ID
    fps_override: int | None = None
    scale_override: float | None = None


@dataclass(frozen=True, slots=True)
class ResolvedExportSettings:
    """Parametros efetivos de codificacao GIF ja resolvidos."""

    profile: QualityProfile
    fps: int
    scale: float
    max_width: int | None
    max_colors: int
    dither: bool
    dedup_mae_threshold: float

    def target_dimensions(self, src_width: int, src_height: int) -> tuple[int, int]:
        """Calcula dimensoes finais proporcionais com minimo seguro."""
        if src_width <= 0 or src_height <= 0:
            return (1, 1)
        out_w = round(src_width * self.scale)
        out_h = round(src_height * self.scale)
        if self.max_width is not None and out_w > self.max_width:
            ratio = self.max_width / out_w
            out_w = self.max_width
            out_h = round(out_h * ratio)
        min_dim = (
            MIN_CAPTURE_DIMENSION if min(src_width, src_height) >= MIN_CAPTURE_DIMENSION else 1
        )
        out_w = max(min_dim, out_w)
        out_h = max(min_dim, out_h)
        return (out_w, out_h)


def resolve_export_settings(options: ExportOptions | None = None) -> ResolvedExportSettings:
    """Resolve perfil base combinando overrides opcionais de FPS e escala."""
    opts = options or ExportOptions()
    if opts.profile_id not in PROFILES:
        raise ValueError(f"Perfil de qualidade desconhecido: {opts.profile_id}")

    profile = PROFILES[opts.profile_id]

    if opts.fps_override is not None:
        if opts.fps_override not in ALLOWED_FPS_OVERRIDES:
            raise ValueError(f"FPS nao permitido: {opts.fps_override}")
        fps = opts.fps_override
    else:
        fps = profile.fps

    if opts.scale_override is not None:
        if opts.scale_override not in ALLOWED_SCALE_OVERRIDES:
            raise ValueError(f"Escala nao permitida: {opts.scale_override}")
        scale = opts.scale_override
        max_width = None
    else:
        scale = profile.scale
        max_width = profile.max_width

    return ResolvedExportSettings(
        profile=profile,
        fps=fps,
        scale=scale,
        max_width=max_width,
        max_colors=profile.max_colors,
        dither=profile.dither,
        dedup_mae_threshold=profile.dedup_mae_threshold,
    )


def estimate_gif_size_bytes(
    width: int,
    height: int,
    duration_ms: int,
    settings: ResolvedExportSettings,
    *,
    frame_count: int | None = None,
) -> int:
    """Estima rapidamente o tamanho aproximado do GIF em bytes sem codificar."""
    if width <= 0 or height <= 0 or duration_ms <= 0:
        return 0

    out_w, out_h = settings.target_dimensions(width, height)
    target_frames = max(1, round((duration_ms / 1000.0) * settings.fps))
    if frame_count is not None and frame_count > 0:
        effective_frames = min(frame_count, target_frames)
    else:
        effective_frames = target_frames

    # Fator de compressao LZW empirico para capturas de tela conforme paleta, dither e dedup
    color_bits = math.log2(max(2, settings.max_colors))
    dither_factor = 1.75 if settings.dither else 0.72
    dedup_factor = 0.78 if settings.dedup_mae_threshold >= 2.0 else (
        0.88 if settings.dedup_mae_threshold > 0.0 else 1.0
    )
    bytes_per_pixel = (color_bits / 8.0) * 0.11 * dither_factor
    header_overhead = 800 + settings.max_colors * 3
    per_frame_bytes = max(180.0, out_w * out_h * bytes_per_pixel)
    estimated = header_overhead + (per_frame_bytes * effective_frames * dedup_factor)
    return max(512, round(estimated))


def format_file_size(size_bytes: int) -> str:
    """Formata tamanho de arquivo em B, KB ou MB."""
    size = max(0, int(size_bytes))
    if size < 1024:
        return f"{size} B"
    if size < 1024 * 1024:
        return f"{size / 1024:.1f} KB"
    return f"{size / (1024 * 1024):.2f} MB"
