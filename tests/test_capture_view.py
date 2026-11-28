"""Testes de integracao da CaptureView com MainWindow e i18n (H-001 T5)."""

from __future__ import annotations

import tkinter as tk
from collections.abc import Callable
from pathlib import Path
from typing import cast

from PIL import Image

from litegif.app import create_app_context
from litegif.core.capture import CaptureTargetService
from litegif.core.models import CaptureMode, Region
from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
from litegif.ui.main_window import MainWindow


class _FakeCapturer:
    def __init__(self, monitors: list[MonitorInfo]) -> None:
        self._monitors = monitors

    def list_monitors(self) -> list[MonitorInfo]:
        return list(self._monitors)

    def grab(self, region: Region) -> Image.Image:
        return Image.new("RGB", (region.width, region.height))


class _FakeWindows:
    def __init__(self, windows: list[WindowInfo]) -> None:
        self._windows = windows

    def list_windows(self) -> list[WindowInfo]:
        return list(self._windows)


class _FakePerms:
    def __init__(self, granted: bool = True) -> None:
        self.granted = granted

    def check_screen_recording(self) -> PermissionStatus:
        return PermissionStatus(
            granted=self.granted,
            message_key="" if self.granted else "error.permission.screen_recording",
        )


def _make_window(
    tk_root: tk.Tk,
    config_dir: Path,
    *,
    granted: bool = True,
    system_locale: str = "pt_BR",
) -> tuple[tk.Toplevel, MainWindow, _FakePerms]:
    host = tk.Toplevel(tk_root)
    host.withdraw()
    perms = _FakePerms(granted=granted)
    svc = CaptureTargetService(
        screen_capturer=_FakeCapturer(
            [
                MonitorInfo(1, "Monitor 1", Region(0, 0, 1920, 1080), is_primary=True),
                MonitorInfo(2, "Monitor 2", Region(1920, 0, 1280, 720), is_primary=False),
            ]
        ),
        window_provider=_FakeWindows(
            [
                WindowInfo(10, "VS Code", Region(50, 50, 1200, 800)),
                WindowInfo(20, "Terminal", Region(100, 100, 800, 500)),
            ]
        ),
        permission_checker=perms,
    )
    ctx = create_app_context(config_dir, system_locale=system_locale)
    window = MainWindow(
        root=cast(tk.Tk, host),
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        capture_service=svc,
    )
    return host, window, perms


def test_capture_view_area_window_and_screen_modes_and_retranslate(
    tk_root: tk.Tk,
    isolated_config_dir: Path,
) -> None:
    host, window, _ = _make_window(tk_root, isolated_config_dir)
    try:
        view = window.capture_view

        def _fake_overlay(
            _bounds: Region,
            on_selected: Callable[[Region], None],
            _on_cancel: Callable[[], None],
        ) -> None:
            on_selected(Region(20, 30, 400, 250))

        view._overlay_launcher = _fake_overlay
        view.open_area_selector()
        assert window.capture_service.current_target is not None
        assert window.capture_service.current_target.region == Region(20, 30, 400, 250)
        assert "400 x 250 px" in view._area_info_lbl.cget("text")
        assert "400 x 250 px" in view._target_lbl.cget("text")

        view.select_mode(CaptureMode.WINDOW)
        assert window.capture_service.current_target is not None
        assert window.capture_service.current_target.window_id == 10
        assert window.capture_service.current_target.label == "VS Code"

        view._window_combo.current(1)
        view._on_window_selected(None)
        assert window.capture_service.current_target.window_id == 20
        assert window.capture_service.current_target.label == "Terminal"

        view.select_mode(CaptureMode.SCREEN)
        assert window.capture_service.current_target is not None
        assert window.capture_service.current_target.monitor_id == 1
        assert "Principal" in view._screen_var.get()

        window.select_language("en")
        assert view._mode_frame.cget("text") == "Capture mode"
        assert view._record_btn.cget("text") == "Record"
        assert "Primary" in view._screen_var.get()

        view._screen_combo.current(1)
        view._on_monitor_selected(None)
        assert window.capture_service.current_target.monitor_id == 2
        assert window.capture_service.current_target.region == Region(1920, 0, 1280, 720)
    finally:
        host.destroy()


def test_capture_view_shows_clear_error_for_small_area_and_missing_permission(
    tk_root: tk.Tk,
    isolated_config_dir: Path,
) -> None:
    host, window, perms = _make_window(tk_root, isolated_config_dir, granted=True)
    try:
        view = window.capture_view

        view.apply_selected_area(Region(0, 0, 10, 12))
        assert "16x16 pixels" in window._error_lbl.cget("text")
        assert window.capture_service.current_target is None

        window.select_language("en")
        assert window._error_lbl.cget("text") == (
            "Please select an area of at least 16x16 pixels."
        )

        view.apply_selected_area(Region(0, 0, 200, 200))
        perms.granted = False
        result = view.start_recording()
        assert result is None
        assert "Screen Recording permission" in window._error_lbl.cget("text")

        window.select_language("pt-BR")
        assert "Permissão de gravação de tela" in window._error_lbl.cget("text")
    finally:
        host.destroy()


def test_open_area_selector_closes_previous_active_overlay(
    tk_root: tk.Tk,
    isolated_config_dir: Path,
) -> None:
    host, window, _ = _make_window(tk_root, isolated_config_dir)
    closed_calls: list[bool] = []

    class _DummyOverlay:
        def close(self) -> None:
            closed_calls.append(True)

    try:
        view = window.capture_view
        view._active_overlay = _DummyOverlay()  # type: ignore[assignment]
        view._overlay_launcher = lambda _b, _s, _c: None
        view.open_area_selector()
        assert closed_calls == [True]
        assert view._active_overlay is None
    finally:
        host.destroy()
