"""Testes unitarios do adaptador MssScreenCapturer (H-001 T1)."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any

import pytest

from litegif.core.errors import LiteGifError
from litegif.core.models import Region
from litegif.platform.screen import MssScreenCapturer, scale_region


@dataclass
class _FakeShot:
    size: tuple[int, int]
    bgra: bytes


class _FakeMss:
    def __init__(self, monitors: list[dict[str, int]], *, fail_grab: bool = False) -> None:
        self.monitors = monitors
        self.fail_grab = fail_grab
        self.grabbed_bboxes: list[dict[str, int]] = []

    def __enter__(self) -> _FakeMss:
        return self

    def __exit__(self, *_args: object) -> None:
        return None

    def grab(self, bbox: dict[str, int]) -> _FakeShot:
        if self.fail_grab:
            raise RuntimeError("GDI grab failed")
        self.grabbed_bboxes.append(bbox)
        w, h = bbox["width"], bbox["height"]
        # Pixel BGRA = (B=10, G=20, R=30, A=255) -> RGB = (30, 20, 10)
        return _FakeShot(size=(w, h), bgra=bytes([10, 20, 30, 255]) * (w * h))


def test_list_monitors_multi_monitor() -> None:
    fake = _FakeMss(
        monitors=[
            {"left": -1920, "top": 0, "width": 3840, "height": 1080},
            {"left": 0, "top": 0, "width": 1920, "height": 1080},
            {"left": -1920, "top": 0, "width": 1920, "height": 1080},
        ]
    )
    capturer = MssScreenCapturer(mss_factory=lambda: fake)
    monitors = capturer.list_monitors()

    assert len(monitors) == 2
    assert monitors[0].id == 1
    assert monitors[0].is_primary is True
    assert monitors[0].region == Region(0, 0, 1920, 1080)
    assert monitors[1].id == 2
    assert monitors[1].is_primary is False
    assert monitors[1].region == Region(-1920, 0, 1920, 1080)

    virt = capturer.virtual_desktop_region()
    assert virt == Region(-1920, 0, 3840, 1080)


def test_grab_converts_bgra_to_rgb_and_applies_dpi_scale() -> None:
    fake = _FakeMss(
        monitors=[
            {"left": 0, "top": 0, "width": 2560, "height": 1440},
            {"left": 0, "top": 0, "width": 2560, "height": 1440},
        ]
    )
    capturer = MssScreenCapturer(mss_factory=lambda: fake, dpi_scale=1.5)
    img = capturer.grab(Region(left=10, top=20, width=40, height=30))

    assert fake.grabbed_bboxes == [{"left": 15, "top": 30, "width": 60, "height": 45}]
    assert img.mode == "RGB"
    assert img.size == (60, 45)
    assert img.getpixel((0, 0)) == (30, 20, 10)


def test_grab_rejects_region_smaller_than_minimum() -> None:
    fake = _FakeMss(monitors=[{"left": 0, "top": 0, "width": 800, "height": 600}])
    capturer = MssScreenCapturer(mss_factory=lambda: fake)

    with pytest.raises(LiteGifError) as exc_info:
        capturer.grab(Region(0, 0, 15, 20))
    assert exc_info.value.code == "error.area.too_small"
    assert exc_info.value.params == {"min_px": 16}


def test_grab_wraps_backend_failure_in_litegif_error() -> None:
    fake = _FakeMss(monitors=[{"left": 0, "top": 0, "width": 800, "height": 600}], fail_grab=True)
    capturer = MssScreenCapturer(mss_factory=lambda: fake)

    with pytest.raises(LiteGifError) as exc_info:
        capturer.grab(Region(0, 0, 64, 64))
    assert exc_info.value.code == "error.capture.failed"
    assert "GDI grab failed" in str(exc_info.value.params["reason"])


def test_scale_region_and_invalid_scale() -> None:
    reg = Region(10, 20, 100, 50)
    assert scale_region(reg, 1.0) == reg
    assert scale_region(reg, 2.0) == Region(20, 40, 200, 100)
    with pytest.raises(ValueError):
        scale_region(reg, 0.0)
    with pytest.raises(ValueError):
        MssScreenCapturer(dpi_scale=-1.0)


def test_list_monitors_handles_mss_error_gracefully() -> None:
    def _boom() -> Any:
        raise OSError("display unavailable")

    capturer = MssScreenCapturer(mss_factory=_boom)
    assert capturer.list_monitors() == []
