"""Testes unitarios dos adaptadores Windows, macOS e factory (H-001 T2)."""

from __future__ import annotations

import ctypes
import json
import subprocess
from ctypes import wintypes
from typing import Any

from litegif.core.models import Region
from litegif.platform.factory import create_platform_adapters
from litegif.platform.macos_os import MacOSPermissionChecker, MacOSWindowProvider
from litegif.platform.windows_os import (
    DWMWA_CLOAKED,
    DWMWA_EXTENDED_FRAME_BOUNDS,
    WindowsPermissionChecker,
    WindowsWindowProvider,
)


def _require_hwnd(hwnd: Any) -> int:
    """Garante que a chamada Win32 recebeu wintypes.HWND (evita OverflowError em x64)."""
    if not isinstance(hwnd, wintypes.HWND):
        if isinstance(hwnd, int) and hwnd > 0x7FFFFFFF:
            raise OverflowError("int too long to convert to 32-bit c_int")
        raise TypeError(f"Esperado wintypes.HWND, recebido {type(hwnd).__name__}")
    return int(hwnd.value or 0)


class _FakeUser32:
    def __init__(self, windows: dict[int, dict[str, Any]]) -> None:
        self._windows = windows

    def EnumWindows(self, callback: Any, lparam: int) -> bool:
        for hwnd in self._windows:
            if not callback(hwnd, lparam):
                break
        return True

    def IsWindowVisible(self, hwnd: Any) -> bool:
        h = _require_hwnd(hwnd)
        return bool(self._windows[h].get("visible", True))

    def IsIconic(self, hwnd: Any) -> bool:
        h = _require_hwnd(hwnd)
        return bool(self._windows[h].get("minimized", False))

    def GetWindowTextLengthW(self, hwnd: Any) -> int:
        h = _require_hwnd(hwnd)
        return len(self._windows[h].get("title", ""))

    def GetWindowTextW(self, hwnd: Any, buf: Any, max_count: int) -> int:
        h = _require_hwnd(hwnd)
        title = self._windows[h].get("title", "")[: max_count - 1]
        buf.value = title
        return len(title)

    def GetWindowRect(self, hwnd: Any, rect_ptr: Any) -> bool:
        h = _require_hwnd(hwnd)
        left, top, right, bottom = self._windows[h]["rect"]
        rect = ctypes.cast(rect_ptr, ctypes.POINTER(wintypes.RECT)).contents
        rect.left, rect.top, rect.right, rect.bottom = left, top, right, bottom
        return True


class _FakeDwmapi:
    def __init__(self, windows: dict[int, dict[str, Any]]) -> None:
        self._windows = windows

    def DwmGetWindowAttribute(self, hwnd: Any, attr: Any, ptr: Any, _size: int) -> int:
        h = int(hwnd.value if hasattr(hwnd, "value") else hwnd)
        attr_val = int(attr.value if hasattr(attr, "value") else attr)
        info = self._windows[h]
        if attr_val == DWMWA_CLOAKED:
            val = ctypes.cast(ptr, ctypes.POINTER(wintypes.DWORD)).contents
            val.value = 1 if info.get("cloaked", False) else 0
            return 0
        if attr_val == DWMWA_EXTENDED_FRAME_BOUNDS:
            if "dwm_rect" not in info:
                return 1
            left, top, right, bottom = info["dwm_rect"]
            rect = ctypes.cast(ptr, ctypes.POINTER(wintypes.RECT)).contents
            rect.left, rect.top, rect.right, rect.bottom = left, top, right, bottom
            return 0
        return 1


def test_windows_window_provider_filters_invisible_minimized_cloaked_and_small() -> None:
    fake_windows = {
        101: {
            "visible": True,
            "title": "Editor de Codigo",
            "rect": (0, 0, 1280, 720),
            "dwm_rect": (10, 20, 1210, 720),
        },
        102: {"visible": False, "title": "Oculta", "rect": (0, 0, 500, 400)},
        103: {"visible": True, "minimized": True, "title": "Minimizada", "rect": (0, 0, 500, 400)},
        104: {"visible": True, "cloaked": True, "title": "Cloaked UWP", "rect": (0, 0, 500, 400)},
        105: {"visible": True, "title": "", "rect": (0, 0, 500, 400)},
        106: {"visible": True, "title": "Program Manager", "rect": (0, 0, 1920, 1080)},
        107: {"visible": True, "title": "Minuscula", "rect": (0, 0, 10, 10)},
        108: {"visible": True, "title": "Fallback GetWindowRect", "rect": (50, 60, 450, 360)},
    }
    provider = WindowsWindowProvider(
        user32=_FakeUser32(fake_windows),
        dwmapi=_FakeDwmapi(fake_windows),
    )

    result = provider.list_windows()
    assert len(result) == 2
    assert result[0].id == 101
    assert result[0].title == "Editor de Codigo"
    assert result[0].region == Region(10, 20, 1200, 700)

    assert result[1].id == 108
    assert result[1].title == "Fallback GetWindowRect"
    assert result[1].region == Region(50, 60, 400, 300)


def test_windows_permission_checker_grants_access() -> None:
    status = WindowsPermissionChecker().check_screen_recording()
    assert status.granted is True
    assert status.message_key == ""


class _FakeCG:
    def __init__(self, preflight: bool, request_result: bool = True) -> None:
        self._preflight = preflight
        self._request_result = request_result

    def CGPreflightScreenCaptureAccess(self) -> bool:
        return self._preflight

    def CGRequestScreenCaptureAccess(self) -> bool:
        return self._request_result


def test_macos_permission_checker_granted_and_denied() -> None:
    ok_checker = MacOSPermissionChecker(cg_lib=_FakeCG(preflight=True))
    status_ok = ok_checker.check_screen_recording()
    assert status_ok.granted is True
    assert status_ok.message_key == ""

    denied_checker = MacOSPermissionChecker(cg_lib=_FakeCG(preflight=False, request_result=False))
    status_denied = denied_checker.check_screen_recording()
    assert status_denied.granted is False
    assert status_denied.message_key == "error.permission.screen_recording"
    assert denied_checker.request_screen_recording() is False


def test_macos_permission_checker_handles_missing_framework() -> None:
    def _missing() -> Any:
        raise OSError("CoreGraphics not found")

    checker = MacOSPermissionChecker(lib_loader=_missing)
    status = checker.check_screen_recording()
    assert status.granted is False
    assert status.message_key == "error.permission.screen_recording"


def test_macos_window_provider_uses_shell_false_and_parses_json() -> None:
    captured_calls: list[dict[str, Any]] = []
    payload = [
        {"id": 11, "title": "Safari — Docs", "left": 0, "top": 25, "width": 1200, "height": 800},
        {"id": 12, "title": "Tiny", "left": 0, "top": 0, "width": 10, "height": 10},
        {"id": 13, "title": "   ", "left": 0, "top": 0, "width": 300, "height": 200},
    ]

    def _fake_runner(cmd: list[str], **kwargs: Any) -> subprocess.CompletedProcess[str]:
        captured_calls.append({"cmd": cmd, "kwargs": kwargs})
        return subprocess.CompletedProcess(
            args=cmd,
            returncode=0,
            stdout=json.dumps(payload),
            stderr="",
        )

    provider = MacOSWindowProvider(runner=_fake_runner)
    windows = provider.list_windows()

    assert len(captured_calls) == 1
    assert captured_calls[0]["cmd"][0] == "osascript"
    assert captured_calls[0]["kwargs"]["shell"] is False
    assert len(windows) == 1
    assert windows[0].id == 11
    assert windows[0].title == "Safari — Docs"
    assert windows[0].region == Region(0, 25, 1200, 800)


def test_macos_window_provider_handles_subprocess_and_json_errors() -> None:
    def _fail_os(*_args: Any, **_kwargs: Any) -> subprocess.CompletedProcess[str]:
        raise FileNotFoundError("osascript not found")

    assert MacOSWindowProvider(runner=_fail_os).list_windows() == []

    def _bad_json(cmd: list[str], **_kwargs: Any) -> subprocess.CompletedProcess[str]:
        return subprocess.CompletedProcess(args=cmd, returncode=0, stdout="not-json", stderr="")

    assert MacOSWindowProvider(runner=_bad_json).list_windows() == []


def test_factory_selects_platform_adapters() -> None:
    win = create_platform_adapters("win32")
    assert isinstance(win.window_provider, WindowsWindowProvider)
    assert isinstance(win.permission_checker, WindowsPermissionChecker)

    mac = create_platform_adapters("darwin")
    assert isinstance(mac.window_provider, MacOSWindowProvider)
    assert isinstance(mac.permission_checker, MacOSPermissionChecker)

    other = create_platform_adapters("linux")
    assert other.window_provider.list_windows() == []
    assert other.permission_checker.check_screen_recording().granted is True


def test_windows_window_provider_handles_64bit_hwnd() -> None:
    hwnd_64 = 0x1_0000_0042  # > 0x7FFFFFFF (limite de c_int 32-bit)
    fake_windows = {
        hwnd_64: {
            "visible": True,
            "title": "Janela 64-bit",
            "rect": (10, 20, 810, 620),
            "dwm_rect": (15, 25, 815, 625),
        }
    }
    provider = WindowsWindowProvider(
        user32=_FakeUser32(fake_windows),
        dwmapi=_FakeDwmapi(fake_windows),
    )

    result = provider.list_windows()
    assert len(result) == 1
    assert result[0].id == hwnd_64
    assert result[0].title == "Janela 64-bit"
    assert result[0].region == Region(15, 25, 800, 600)
