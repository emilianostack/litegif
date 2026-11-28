"""Contratos (Protocols) para adaptadores de sistema operacional."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
from typing import Protocol

from PIL import Image

from litegif.core.models import Region


@dataclass(frozen=True, slots=True)
class MonitorInfo:
    id: int
    name: str
    region: Region
    is_primary: bool = False


@dataclass(frozen=True, slots=True)
class WindowInfo:
    id: int
    title: str
    region: Region


@dataclass(frozen=True, slots=True)
class PermissionStatus:
    granted: bool
    message_key: str = ""


class ScreenCapturer(Protocol):
    def list_monitors(self) -> list[MonitorInfo]: ...
    def grab(self, region: Region) -> Image.Image: ...


class WindowProvider(Protocol):
    def list_windows(self) -> list[WindowInfo]: ...


class PermissionChecker(Protocol):
    def check_screen_recording(self) -> PermissionStatus: ...


class ClipboardAdapter(Protocol):
    def copy_file(self, file_path: Path) -> None: ...
