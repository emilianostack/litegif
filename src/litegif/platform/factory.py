"""Fabrica de adaptadores de plataforma conforme o sistema operacional."""

from __future__ import annotations

import sys
from dataclasses import dataclass, field
from pathlib import Path

from litegif.core.errors import LiteGifError
from litegif.platform.contracts import (
    ClipboardAdapter,
    PermissionChecker,
    PermissionStatus,
    ScreenCapturer,
    WindowInfo,
    WindowProvider,
)
from litegif.platform.macos_os import (
    MacOSClipboardAdapter,
    MacOSPermissionChecker,
    MacOSWindowProvider,
)
from litegif.platform.screen import MssScreenCapturer, enable_dpi_awareness
from litegif.platform.windows_os import (
    WindowsClipboardAdapter,
    WindowsPermissionChecker,
    WindowsWindowProvider,
)


class _FallbackPermissionChecker:
    def check_screen_recording(self) -> PermissionStatus:
        return PermissionStatus(granted=True, message_key="")


class _FallbackWindowProvider:
    def list_windows(self) -> list[WindowInfo]:
        return []


class _FallbackClipboardAdapter:
    def copy_file(self, file_path: Path) -> None:
        raise LiteGifError(
            "error.clipboard.failed",
            reason=f"unsupported platform: {file_path.name}",
        )


@dataclass(frozen=True, slots=True)
class PlatformAdapters:
    """Conjunto de adaptadores de captura, janelas, permissoes e clipboard para o SO ativo."""

    screen_capturer: ScreenCapturer
    window_provider: WindowProvider
    permission_checker: PermissionChecker
    clipboard_adapter: ClipboardAdapter = field(default_factory=_FallbackClipboardAdapter)


def create_platform_adapters(platform_name: str | None = None) -> PlatformAdapters:
    """Seleciona os adaptadores apropriados para Windows, macOS ou fallback."""
    target = (platform_name or sys.platform).lower()
    if target == "win32":
        enable_dpi_awareness()
        return PlatformAdapters(
            screen_capturer=MssScreenCapturer(),
            window_provider=WindowsWindowProvider(),
            permission_checker=WindowsPermissionChecker(),
            clipboard_adapter=WindowsClipboardAdapter(),
        )
    if target == "darwin":
        return PlatformAdapters(
            screen_capturer=MssScreenCapturer(),
            window_provider=MacOSWindowProvider(),
            permission_checker=MacOSPermissionChecker(),
            clipboard_adapter=MacOSClipboardAdapter(),
        )
    return PlatformAdapters(
        screen_capturer=MssScreenCapturer(),
        window_provider=_FallbackWindowProvider(),
        permission_checker=_FallbackPermissionChecker(),
        clipboard_adapter=_FallbackClipboardAdapter(),
    )
