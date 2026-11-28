"""Testes de normalizacao de retangulo e overlay de selecao de area (H-001 T4)."""

from __future__ import annotations

import tkinter as tk

import pytest

from litegif.core.i18n import I18nService
from litegif.core.models import Region
from litegif.ui.area_overlay import (
    AreaSelectionOverlay,
    format_dimensions,
    format_tk_geometry,
    normalize_drag_rectangle,
)


@pytest.mark.parametrize(
    ("start_x", "start_y", "end_x", "end_y", "expected"),
    [
        (10, 20, 210, 120, Region(10, 20, 200, 100)),
        (210, 120, 10, 20, Region(10, 20, 200, 100)),
        (210, 20, 10, 120, Region(10, 20, 200, 100)),
        (10, 120, 210, 20, Region(10, 20, 200, 100)),
        (50, 50, 50, 50, Region(50, 50, 0, 0)),
    ],
)
def test_normalize_drag_rectangle_all_directions(
    start_x: int,
    start_y: int,
    end_x: int,
    end_y: int,
    expected: Region,
) -> None:
    assert normalize_drag_rectangle(start_x, start_y, end_x, end_y) == expected


def test_normalize_drag_rectangle_with_multimonitor_offset_and_dpi() -> None:
    reg = normalize_drag_rectangle(
        100,
        50,
        300,
        150,
        offset_x=-1920,
        offset_y=0,
        scale_factor=1.5,
    )
    assert reg == Region(left=-2730, top=75, width=300, height=150)

    with pytest.raises(ValueError):
        normalize_drag_rectangle(0, 0, 20, 20, scale_factor=0.0)


def test_format_dimensions() -> None:
    assert format_dimensions(Region(0, 0, 640, 360)) == "640 x 360 px"


def test_area_overlay_drag_and_cancel_with_esc(tk_root: tk.Tk) -> None:
    i18n = I18nService(initial_language="pt-BR")
    selected: list[Region] = []
    cancelled: list[bool] = []

    overlay = AreaSelectionOverlay(
        tk_root,
        bounds=Region(0, 0, 800, 600),
        i18n=i18n,
        on_selected=selected.append,
        on_cancelled=lambda: cancelled.append(True),
    )
    overlay.start_drag(100, 100)
    mid = overlay.update_drag(340, 280)
    assert mid == Region(100, 100, 240, 180)
    finished = overlay.finish_drag(340, 280)
    assert finished == Region(100, 100, 240, 180)
    assert selected == [Region(100, 100, 240, 180)]
    assert cancelled == []

    overlay_cancel = AreaSelectionOverlay(
        tk_root,
        bounds=Region(0, 0, 800, 600),
        i18n=i18n,
        on_selected=selected.append,
        on_cancelled=lambda: cancelled.append(True),
    )
    overlay_cancel.cancel()
    assert cancelled == [True]
    assert len(selected) == 1


def test_format_tk_geometry_preserves_negative_multimonitor_origin() -> None:
    assert format_tk_geometry(Region(0, 0, 1920, 1080)) == "1920x1080+0+0"
    assert format_tk_geometry(Region(-1920, 0, 3840, 1080)) == "3840x1080+-1920+0"
    assert format_tk_geometry(Region(-500, -120, 200, 100)) == "200x100+-500+-120"


def test_area_overlay_positions_accurately_with_negative_origin(tk_root: tk.Tk) -> None:
    i18n = I18nService(initial_language="pt-BR")
    overlay = AreaSelectionOverlay(
        tk_root,
        bounds=Region(left=-500, top=-120, width=200, height=100),
        i18n=i18n,
        on_selected=lambda _r: None,
    )
    try:
        overlay.window.update_idletasks()
        assert overlay.window.winfo_x() == -500
        assert overlay.window.winfo_y() == -120
    finally:
        overlay.close()
