"""Fabrica de adaptadores de plataforma conforme o sistema operacional."""

from __future__ import annotations

import sys
from dataclasses import dataclass

from litegif.platform.contracts import (
    PermissionChecker,
    PermissionStatus,
    ScreenCapturer,
    WindowInfo,
    WindowProvider,
)
from litegif.platform.macos_os import MacOSPermissionChecker, MacOSWindowProvider
from litegif.platform.screen import MssScreenCapturer, enable_dpi_awareness
from litegif.platform.windows_os import WindowsPermissionChecker, WindowsWindowProvider


class _FallbackPermissionChecker:
    def check_screen_recording(self) -> PermissionStatus:
        return PermissionStatus(granted=True, message_key="")


class _FallbackWindowProvider:
    def list_windows(self) -> list[WindowInfo]:
        return []


@dataclass(frozen=True, slots=True)
class PlatformAdapters:
    """Conjunto de adaptadores de captura, janelas e permissoes para o SO ativo."""

    screen_capturer: ScreenCapturer
    window_provider: WindowProvider
    permission_checker: PermissionChecker


def create_platform_adapters(platform_name: str | None = None) -> PlatformAdapters:
    """Seleciona os adaptadores apropriados para Windows, macOS ou fallback."""
    target = (platform_name or sys.platform).lower()
    if target == "win32":
        enable_dpi_awareness()
        return PlatformAdapters(
            screen_capturer=MssScreenCapturer(),
            window_provider=WindowsWindowProvider(),
            permission_checker=WindowsPermissionChecker(),
        )
    if target == "darwin":
        return PlatformAdapters(
            screen_capturer=MssScreenCapturer(),
            window_provider=MacOSWindowProvider(),
            permission_checker=MacOSPermissionChecker(),
        )
    return PlatformAdapters(
        screen_capturer=MssScreenCapturer(),
        window_provider=_FallbackWindowProvider(),
        permission_checker=_FallbackPermissionChecker(),
    )
