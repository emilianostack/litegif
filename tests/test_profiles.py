"""Testes unitarios de perfis de qualidade, overrides e estimador (H-006 T1)."""

from __future__ import annotations

import pytest

from litegif.core.profiles import (
    ALLOWED_FPS_OVERRIDES,
    ALLOWED_SCALE_OVERRIDES,
    ExportOptions,
    estimate_gif_size_bytes,
    format_file_size,
    resolve_export_settings,
)


def test_resolve_export_settings_profiles_and_overrides() -> None:
    light = resolve_export_settings(ExportOptions("light"))
    balanced = resolve_export_settings(ExportOptions("balanced"))
    high = resolve_export_settings(ExportOptions("high"))

    assert light.fps == 8 and light.scale == 0.60 and light.max_colors == 64 and not light.dither
    assert balanced.fps == 12 and balanced.scale == 0.80 and balanced.max_colors == 128
    assert high.fps == 15 and high.scale == 1.00 and high.max_colors == 256 and high.dither

    # Override explicito de FPS e escala (50%, 75%, 100%)
    for fps in ALLOWED_FPS_OVERRIDES:
        for scale in ALLOWED_SCALE_OVERRIDES:
            resolved = resolve_export_settings(
                ExportOptions(profile_id="light", fps_override=fps, scale_override=scale)
            )
            assert resolved.fps == fps
            assert resolved.scale == scale
            assert resolved.max_width is None

    # Dimensoes respeitando max_width do perfil quando sem override
    assert light.target_dimensions(1920, 1080) == (800, 450)
    custom_100 = resolve_export_settings(ExportOptions("light", scale_override=1.0))
    assert custom_100.target_dimensions(1920, 1080) == (1920, 1080)


def test_resolve_export_settings_rejects_invalid_values() -> None:
    with pytest.raises(ValueError):
        resolve_export_settings(ExportOptions(profile_id="ultra"))
    with pytest.raises(ValueError):
        resolve_export_settings(ExportOptions(profile_id="light", fps_override=60))
    with pytest.raises(ValueError):
        resolve_export_settings(ExportOptions(profile_id="light", scale_override=2.0))


def test_estimate_gif_size_orders_profiles_and_reacts_to_overrides() -> None:
    light = resolve_export_settings(ExportOptions("light"))
    balanced = resolve_export_settings(ExportOptions("balanced"))
    high = resolve_export_settings(ExportOptions("high"))

    est_light = estimate_gif_size_bytes(1280, 720, 3000, light)
    est_balanced = estimate_gif_size_bytes(1280, 720, 3000, balanced)
    est_high = estimate_gif_size_bytes(1280, 720, 3000, high)

    assert 0 < est_light < est_balanced < est_high

    est_50 = estimate_gif_size_bytes(
        1280, 720, 3000, resolve_export_settings(ExportOptions("balanced", scale_override=0.5))
    )
    est_100 = estimate_gif_size_bytes(
        1280, 720, 3000, resolve_export_settings(ExportOptions("balanced", scale_override=1.0))
    )
    assert est_50 < est_100
    assert estimate_gif_size_bytes(0, 100, 1000, light) == 0


def test_format_file_size() -> None:
    assert format_file_size(512) == "512 B"
    assert format_file_size(2048) == "2.0 KB"
    assert format_file_size(2 * 1024 * 1024) == "2.00 MB"
