"""Perfis padrao de qualidade do LiteGif (Leve, Equilibrado e Alta)."""

from __future__ import annotations

from litegif.core.models import QualityProfile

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


def get_profile(profile_id: str) -> QualityProfile:
    """Retorna o perfil solicitado ou levanta KeyError se inexistente."""
    return PROFILES[profile_id]
