"""Adaptadores nativos para Windows (Win32 EnumWindows/DWM e permissoes)."""

from __future__ import annotations

import ctypes
import logging
import sys
from ctypes import wintypes
from typing import Any

from litegif.core.models import Region
from litegif.platform.contracts import PermissionStatus, WindowInfo

logger = logging.getLogger(__name__)

DWMWA_EXTENDED_FRAME_BOUNDS = 9
DWMWA_CLOAKED = 14


def _configure_win32_prototypes(user32: Any, dwmapi: Any | None) -> None:
    """Configura argtypes/restype para chamadas ctypes 64-bit seguras em WinDLL reais."""
    if not isinstance(user32, ctypes.CDLL):
        return
    user32.IsWindowVisible.argtypes = [wintypes.HWND]
    user32.IsWindowVisible.restype = wintypes.BOOL
    if hasattr(user32, "IsIconic"):
        user32.IsIconic.argtypes = [wintypes.HWND]
        user32.IsIconic.restype = wintypes.BOOL
    user32.GetWindowTextLengthW.argtypes = [wintypes.HWND]
    user32.GetWindowTextLengthW.restype = ctypes.c_int
    user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    user32.GetWindowTextW.restype = ctypes.c_int
    user32.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
    user32.GetWindowRect.restype = wintypes.BOOL
    if dwmapi is not None and isinstance(dwmapi, ctypes.CDLL):
        dwmapi.DwmGetWindowAttribute.argtypes = [
            wintypes.HWND,
            wintypes.DWORD,
            ctypes.c_void_p,
            wintypes.DWORD,
        ]
        dwmapi.DwmGetWindowAttribute.restype = ctypes.c_long


class WindowsPermissionChecker:
    """No Windows, a captura GDI/mss nao requer autorizacao previa de privacidade."""

    def check_screen_recording(self) -> PermissionStatus:
        return PermissionStatus(granted=True, message_key="")


class WindowsWindowProvider:
    """Lista janelas visiveis no Windows usando Win32 EnumWindows e DWM."""

    def __init__(
        self,
        *,
        user32: Any | None = None,
        dwmapi: Any | None = None,
        exclude_titles: set[str] | None = None,
    ) -> None:
        self._user32 = user32
        self._dwmapi = dwmapi
        self._exclude_titles = exclude_titles or {"Program Manager"}

    def _get_libs(self) -> tuple[Any, Any | None]:
        if self._user32 is not None:
            return self._user32, self._dwmapi
        if sys.platform != "win32":
            return None, None
        user32 = ctypes.windll.user32
        dwmapi = getattr(ctypes.windll, "dwmapi", None)
        _configure_win32_prototypes(user32, dwmapi)
        return user32, dwmapi

    def _is_cloaked(self, dwmapi: Any | None, hwnd: int) -> bool:
        if dwmapi is None:
            return False
        cloaked = wintypes.DWORD(0)
        try:
            hr = dwmapi.DwmGetWindowAttribute(
                wintypes.HWND(hwnd),
                wintypes.DWORD(DWMWA_CLOAKED),
                ctypes.byref(cloaked),
                ctypes.sizeof(cloaked),
            )
            return hr == 0 and cloaked.value != 0
        except Exception:
            return False

    def _get_window_region(self, user32: Any, dwmapi: Any | None, hwnd: int) -> Region | None:
        rect = wintypes.RECT()
        got_rect = False
        if dwmapi is not None:
            try:
                hr = dwmapi.DwmGetWindowAttribute(
                    wintypes.HWND(hwnd),
                    wintypes.DWORD(DWMWA_EXTENDED_FRAME_BOUNDS),
                    ctypes.byref(rect),
                    ctypes.sizeof(rect),
                )
                got_rect = hr == 0
            except Exception:
                got_rect = False

        if not got_rect:
            try:
                got_rect = bool(user32.GetWindowRect(wintypes.HWND(hwnd), ctypes.byref(rect)))
            except Exception:
                return None

        if not got_rect:
            return None

        region = Region(
            left=int(rect.left),
            top=int(rect.top),
            width=int(rect.right - rect.left),
            height=int(rect.bottom - rect.top),
        )
        return region if region.is_valid() else None

    def list_windows(self) -> list[WindowInfo]:
        user32, dwmapi = self._get_libs()
        if user32 is None:
            return []

        windows: list[WindowInfo] = []
        enum_proc_type = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

        def _callback(hwnd: int, _lparam: int) -> bool:
            try:
                hwnd_arg = wintypes.HWND(hwnd)
                if not user32.IsWindowVisible(hwnd_arg):
                    return True
                if hasattr(user32, "IsIconic") and user32.IsIconic(hwnd_arg):
                    return True
                length = int(user32.GetWindowTextLengthW(hwnd_arg))
                if length <= 0:
                    return True
                buf = ctypes.create_unicode_buffer(length + 1)
                user32.GetWindowTextW(hwnd_arg, buf, length + 1)
                title = buf.value.strip()
                if not title or title in self._exclude_titles:
                    return True
                if self._is_cloaked(dwmapi, hwnd):
                    return True
                region = self._get_window_region(user32, dwmapi, hwnd)
                if region is None:
                    return True
                windows.append(WindowInfo(id=int(hwnd), title=title, region=region))
            except Exception:
                logger.debug("Ignorando janela %s por erro ao consultar Win32", hwnd, exc_info=True)
            return True

        try:
            cb = enum_proc_type(_callback)
            user32.EnumWindows(cb, 0)
        except Exception:
            logger.warning("Falha ao enumerar janelas no Windows", exc_info=True)
            return []

        return windows
