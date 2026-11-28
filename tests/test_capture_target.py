"""Testes unitarios do servico CaptureTargetService (H-001 T3)."""

from __future__ import annotations

import pytest
from PIL import Image

from litegif.core.capture import CaptureTargetService, validate_region
from litegif.core.errors import LiteGifError
from litegif.core.models import CaptureMode, Region
from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo


class _StubCapturer:
    def __init__(self, monitors: list[MonitorInfo]) -> None:
        self._monitors = monitors

    def list_monitors(self) -> list[MonitorInfo]:
        return list(self._monitors)

    def grab(self, region: Region) -> Image.Image:
        return Image.new("RGB", (region.width, region.height))


class _StubWindowProvider:
    def __init__(self, windows: list[WindowInfo]) -> None:
        self._windows = windows

    def list_windows(self) -> list[WindowInfo]:
        return list(self._windows)


class _StubPermissionChecker:
    def __init__(self, *, granted: bool = True, message_key: str = "") -> None:
        self._status = PermissionStatus(granted=granted, message_key=message_key)

    def check_screen_recording(self) -> PermissionStatus:
        return self._status


def _make_service(
    *,
    granted: bool = True,
    message_key: str = "",
    monitors: list[MonitorInfo] | None = None,
    windows: list[WindowInfo] | None = None,
) -> CaptureTargetService:
    default_monitors = [
        MonitorInfo(id=1, name="Monitor 1", region=Region(0, 0, 1920, 1080), is_primary=True),
        MonitorInfo(id=2, name="Monitor 2", region=Region(1920, 0, 1280, 1024), is_primary=False),
    ]
    default_windows = [
        WindowInfo(id=42, title="Navegador — Docs", region=Region(100, 50, 1024, 768)),
    ]
    return CaptureTargetService(
        screen_capturer=_StubCapturer(default_monitors if monitors is None else monitors),
        window_provider=_StubWindowProvider(default_windows if windows is None else windows),
        permission_checker=_StubPermissionChecker(granted=granted, message_key=message_key),
    )


def test_select_area_valid_and_boundary_16x16() -> None:
    svc = _make_service()
    target = svc.select_area(Region(10, 20, 16, 16))
    assert target.mode == CaptureMode.AREA
    assert target.region == Region(10, 20, 16, 16)
    assert target.label == "16x16"
    assert svc.validate_ready_to_record() == target


@pytest.mark.parametrize(
    "bad_region",
    [
        Region(0, 0, 0, 0),
        Region(0, 0, 15, 16),
        Region(0, 0, 16, 15),
        Region(0, 0, -10, 100),
    ],
)
def test_select_area_rejects_below_minimum(bad_region: Region) -> None:
    svc = _make_service()
    with pytest.raises(LiteGifError) as exc_info:
        svc.select_area(bad_region)
    assert exc_info.value.code == "error.area.too_small"
    assert exc_info.value.params == {"min_px": 16}
    assert svc.current_target is None


def test_select_window_defines_target() -> None:
    svc = _make_service()
    windows = svc.list_windows()
    assert len(windows) == 1

    target = svc.select_window(windows[0])
    assert target.mode == CaptureMode.WINDOW
    assert target.window_id == 42
    assert target.label == "Navegador — Docs"
    assert target.region == Region(100, 50, 1024, 768)
    assert svc.validate_ready_to_record() == target


def test_select_monitor_single_and_multi_monitor() -> None:
    svc = _make_service()
    monitors = svc.list_monitors()
    assert len(monitors) == 2

    target = svc.select_monitor(monitors[1])
    assert target.mode == CaptureMode.SCREEN
    assert target.monitor_id == 2
    assert target.region == Region(1920, 0, 1280, 1024)
    assert svc.validate_ready_to_record() == target

    # Desktop virtual combina os dois monitores
    assert svc.virtual_desktop_bounds() == Region(0, 0, 3200, 1080)


def test_missing_permission_blocks_recording_with_translatable_error() -> None:
    svc = _make_service(granted=False, message_key="error.permission.screen_recording")
    svc.select_area(Region(0, 0, 300, 200))

    with pytest.raises(LiteGifError) as exc_info:
        svc.validate_ready_to_record()
    assert exc_info.value.code == "error.permission.screen_recording"


def test_validate_ready_without_target_raises_clear_error() -> None:
    svc = _make_service()
    with pytest.raises(LiteGifError) as exc_info:
        svc.validate_ready_to_record()
    assert exc_info.value.code == "error.capture.no_target"


def test_switching_mode_clears_previous_target() -> None:
    svc = _make_service()
    svc.select_area(Region(0, 0, 200, 200))
    assert svc.current_target is not None

    svc.set_mode(CaptureMode.WINDOW)
    assert svc.mode == CaptureMode.WINDOW
    assert svc.current_target is None


def test_validate_region_helper() -> None:
    reg = Region(5, 5, 100, 80)
    assert validate_region(reg) == reg
