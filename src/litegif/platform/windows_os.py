"""Adaptadores nativos para Windows (Win32 EnumWindows/DWM e permissoes)."""

from __future__ import annotations

import ctypes
import logging
import struct
import sys
import time
from ctypes import wintypes
from pathlib import Path
from typing import Any

from litegif.core.errors import LiteGifError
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


CF_HDROP = 15
GMEM_MOVEABLE = 0x0002
GMEM_ZEROINIT = 0x0040
DROPFILES_HEADER_SIZE = 20


def build_dropfiles_payload(file_path: Path) -> bytes:
    """Constroi buffer Win32 DROPFILES (UTF-16LE com duplo NUL) para CF_HDROP."""
    header = struct.pack("<IiiII", DROPFILES_HEADER_SIZE, 0, 0, 0, 1)
    encoded_path = str(file_path.resolve()).encode("utf-16le") + b"\x00\x00\x00\x00"
    return header + encoded_path


def _configure_clipboard_prototypes(user32: Any, kernel32: Any) -> None:
    """Configura argtypes/restype 64-bit seguros para chamadas Win32 de clipboard."""
    if isinstance(kernel32, ctypes.CDLL):
        kernel32.GlobalAlloc.argtypes = [wintypes.UINT, ctypes.c_size_t]
        kernel32.GlobalAlloc.restype = wintypes.HGLOBAL
        kernel32.GlobalLock.argtypes = [wintypes.HGLOBAL]
        kernel32.GlobalLock.restype = ctypes.c_void_p
        kernel32.GlobalUnlock.argtypes = [wintypes.HGLOBAL]
        kernel32.GlobalUnlock.restype = wintypes.BOOL
        kernel32.GlobalFree.argtypes = [wintypes.HGLOBAL]
        kernel32.GlobalFree.restype = wintypes.HGLOBAL
    if isinstance(user32, ctypes.CDLL):
        user32.OpenClipboard.argtypes = [wintypes.HWND]
        user32.OpenClipboard.restype = wintypes.BOOL
        user32.EmptyClipboard.argtypes = []
        user32.EmptyClipboard.restype = wintypes.BOOL
        user32.SetClipboardData.argtypes = [wintypes.UINT, wintypes.HANDLE]
        user32.SetClipboardData.restype = wintypes.HANDLE
        user32.CloseClipboard.argtypes = []
        user32.CloseClipboard.restype = wintypes.BOOL


class WindowsClipboardAdapter:
    """Copia um arquivo .gif para o clipboard do Windows via CF_HDROP/DROPFILES."""

    def __init__(
        self,
        *,
        user32: Any | None = None,
        kernel32: Any | None = None,
        memmove_fn: Any | None = None,
    ) -> None:
        self._user32 = user32
        self._kernel32 = kernel32
        self._memmove = memmove_fn or ctypes.memmove

    def _get_libs(self) -> tuple[Any, Any]:
        if self._user32 is not None and self._kernel32 is not None:
            return self._user32, self._kernel32
        if sys.platform != "win32":
            raise LiteGifError("error.clipboard.failed", reason="Windows clipboard unavailable")
        user32 = ctypes.windll.user32
        kernel32 = ctypes.windll.kernel32
        _configure_clipboard_prototypes(user32, kernel32)
        return user32, kernel32

    def copy_file(self, file_path: Path) -> None:
        if not file_path.is_file():
            raise LiteGifError("error.clipboard.failed", reason=f"file not found: {file_path.name}")

        user32, kernel32 = self._get_libs()
        payload = build_dropfiles_payload(file_path)

        hglobal = kernel32.GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, len(payload))
        if not hglobal:
            raise LiteGifError("error.clipboard.failed", reason="GlobalAlloc failed")

        ownership_transferred = False
        clipboard_opened = False
        try:
            ptr = kernel32.GlobalLock(hglobal)
            if not ptr:
                raise LiteGifError("error.clipboard.failed", reason="GlobalLock failed")
            try:
                self._memmove(ptr, payload, len(payload))
            finally:
                kernel32.GlobalUnlock(hglobal)

            for attempt in range(3):
                if user32.OpenClipboard(None):
                    clipboard_opened = True
                    break
                if attempt < 2:
                    time.sleep(0.02)

            if not clipboard_opened:
                raise LiteGifError("error.clipboard.failed", reason="OpenClipboard failed")

            if not user32.EmptyClipboard():
                raise LiteGifError("error.clipboard.failed", reason="EmptyClipboard failed")

            handle = user32.SetClipboardData(CF_HDROP, hglobal)
            if not handle:
                raise LiteGifError("error.clipboard.failed", reason="SetClipboardData failed")
            ownership_transferred = True
        except LiteGifError:
            raise
        except Exception as exc:
            logger.warning("Erro inesperado ao copiar arquivo no Windows: %s", exc, exc_info=True)
            raise LiteGifError("error.clipboard.failed", reason=str(exc)) from exc
        finally:
            if clipboard_opened:
                try:
                    user32.CloseClipboard()
                except Exception:
                    pass
            if not ownership_transferred:
                try:
                    kernel32.GlobalFree(hglobal)
                except Exception:
                    pass
