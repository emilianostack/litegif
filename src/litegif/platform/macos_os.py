"""Adaptadores nativos para macOS (CoreGraphics permissoes e lista de janelas)."""

from __future__ import annotations

import ctypes
import json
import logging
import subprocess
from collections.abc import Callable
from pathlib import Path
from typing import Any

from litegif.core.errors import LiteGifError
from litegif.core.models import Region
from litegif.platform.contracts import PermissionStatus, WindowInfo

logger = logging.getLogger(__name__)

CORE_GRAPHICS_PATH = "/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics"
PERMISSION_ERROR_KEY = "error.permission.screen_recording"

_JXA_LIST_WINDOWS_SCRIPT = """
ObjC.import('CoreGraphics');
var opts = $.kCGWindowListOptionOnScreenOnly | $.kCGWindowListExcludeDesktopElements;
var arr = ObjC.deepUnwrap($.CGWindowListCopyWindowInfo(opts, $.kCGNullWindowID)) || [];
var result = [];
for (var i = 0; i < arr.length; i++) {
  var w = arr[i];
  var layer = w.kCGWindowLayer || 0;
  var bounds = w.kCGWindowBounds || {};
  var owner = w.kCGWindowOwnerName || '';
  var name = w.kCGWindowName || '';
  var title = name ? (owner ? owner + ' — ' + name : name) : owner;
  if (layer === 0 && title) {
    result.push({
      id: w.kCGWindowNumber || 0,
      title: title,
      left: Math.round(bounds.X || 0),
      top: Math.round(bounds.Y || 0),
      width: Math.round(bounds.Width || 0),
      height: Math.round(bounds.Height || 0)
    });
  }
}
JSON.stringify(result);
""".strip()


def _load_core_graphics() -> Any:
    return ctypes.CDLL(CORE_GRAPHICS_PATH)


class MacOSPermissionChecker:
    """Verifica permissao de Gravacao de Tela no macOS via CoreGraphics."""

    def __init__(
        self,
        *,
        cg_lib: Any | None = None,
        lib_loader: Callable[[], Any] = _load_core_graphics,
    ) -> None:
        self._cg_lib = cg_lib
        self._lib_loader = lib_loader

    def _get_cg(self) -> Any | None:
        if self._cg_lib is not None:
            return self._cg_lib
        try:
            self._cg_lib = self._lib_loader()
            return self._cg_lib
        except OSError:
            logger.warning("Nao foi possivel carregar CoreGraphics no macOS", exc_info=True)
            return None

    def check_screen_recording(self) -> PermissionStatus:
        cg = self._get_cg()
        if cg is None or not hasattr(cg, "CGPreflightScreenCaptureAccess"):
            return PermissionStatus(granted=False, message_key=PERMISSION_ERROR_KEY)
        try:
            func = cg.CGPreflightScreenCaptureAccess
            if hasattr(func, "restype"):
                func.restype = ctypes.c_bool
            granted = bool(func())
        except Exception:
            logger.warning("Erro ao consultar CGPreflightScreenCaptureAccess", exc_info=True)
            return PermissionStatus(granted=False, message_key=PERMISSION_ERROR_KEY)

        if granted:
            return PermissionStatus(granted=True, message_key="")
        return PermissionStatus(granted=False, message_key=PERMISSION_ERROR_KEY)

    def request_screen_recording(self) -> bool:
        """Dispara solicitacao nativa de permissao de Gravacao de Tela no macOS."""
        cg = self._get_cg()
        if cg is None or not hasattr(cg, "CGRequestScreenCaptureAccess"):
            return False
        try:
            func = cg.CGRequestScreenCaptureAccess
            if hasattr(func, "restype"):
                func.restype = ctypes.c_bool
            return bool(func())
        except Exception:
            logger.warning("Erro ao solicitar CGRequestScreenCaptureAccess", exc_info=True)
            return False


class MacOSWindowProvider:
    """Lista janelas visiveis no macOS via JXA/CoreGraphics (shell=False, sem pyobjc)."""

    def __init__(
        self,
        *,
        runner: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
        timeout_seconds: float = 5.0,
    ) -> None:
        self._runner = runner
        self._timeout_seconds = timeout_seconds

    def list_windows(self) -> list[WindowInfo]:
        cmd = ["osascript", "-l", "JavaScript", "-e", _JXA_LIST_WINDOWS_SCRIPT]
        try:
            completed = self._runner(
                cmd,
                shell=False,
                capture_output=True,
                text=True,
                timeout=self._timeout_seconds,
                check=False,
            )
        except (OSError, subprocess.SubprocessError):
            logger.warning(
                "Falha ao executar osascript para listar janelas no macOS", exc_info=True
            )
            return []

        if completed.returncode != 0 or not completed.stdout.strip():
            return []

        try:
            raw_items = json.loads(completed.stdout)
        except json.JSONDecodeError:
            logger.warning("Saida JSON invalida ao listar janelas no macOS")
            return []

        if not isinstance(raw_items, list):
            return []

        windows: list[WindowInfo] = []
        for entry in raw_items:
            if not isinstance(entry, dict):
                continue
            title = str(entry.get("title", "")).strip()
            if not title:
                continue
            try:
                window_id = int(entry.get("id", 0))
                region = Region(
                    left=int(entry["left"]),
                    top=int(entry["top"]),
                    width=int(entry["width"]),
                    height=int(entry["height"]),
                )
            except (KeyError, TypeError, ValueError):
                continue
            if not region.is_valid():
                continue
            windows.append(WindowInfo(id=window_id, title=title, region=region))
        return windows


_APPLESCRIPT_COPY_FILE = (
    "on run argv\n"
    "set the clipboard to (POSIX file (item 1 of argv))\n"
    "end run"
)


class MacOSClipboardAdapter:
    """Copia um arquivo .gif no macOS via osascript com shell=False e POSIX file via argv."""

    def __init__(
        self,
        *,
        runner: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
        timeout_seconds: float = 5.0,
    ) -> None:
        self._runner = runner
        self._timeout_seconds = timeout_seconds

    def copy_file(self, file_path: Path) -> None:
        if not file_path.is_file():
            raise LiteGifError("error.clipboard.failed", reason=f"file not found: {file_path.name}")

        cmd = ["osascript", "-e", _APPLESCRIPT_COPY_FILE, str(file_path.resolve())]
        try:
            completed = self._runner(
                cmd,
                shell=False,
                capture_output=True,
                text=True,
                timeout=self._timeout_seconds,
                check=False,
            )
        except (OSError, subprocess.SubprocessError) as exc:
            logger.warning("Falha ao executar osascript para clipboard no macOS: %s", exc)
            raise LiteGifError("error.clipboard.failed", reason=str(exc)) from exc

        if completed.returncode != 0:
            reason = (completed.stderr or "").strip() or f"osascript exited {completed.returncode}"
            raise LiteGifError("error.clipboard.failed", reason=reason)
