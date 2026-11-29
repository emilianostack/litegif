"""Testes unitarios dos adaptadores de clipboard Windows e macOS (H-007 T1)."""

from __future__ import annotations

import struct
import subprocess
from pathlib import Path
from typing import Any

import pytest

from litegif.core.errors import LiteGifError
from litegif.platform.factory import create_platform_adapters
from litegif.platform.macos_os import MacOSClipboardAdapter
from litegif.platform.windows_os import (
    CF_HDROP,
    DROPFILES_HEADER_SIZE,
    WindowsClipboardAdapter,
    build_dropfiles_payload,
)


def test_build_dropfiles_payload_structure_and_utf16_double_nul(tmp_path: Path) -> None:
    gif = tmp_path / "demo com espaco.gif"
    gif.write_bytes(b"GIF89a")

    payload = build_dropfiles_payload(gif)
    p_files, pt_x, pt_y, f_nc, f_wide = struct.unpack("<IiiII", payload[:DROPFILES_HEADER_SIZE])
    assert p_files == 20
    assert (pt_x, pt_y, f_nc, f_wide) == (0, 0, 0, 1)

    body = payload[DROPFILES_HEADER_SIZE:]
    assert body.endswith(b"\x00\x00\x00\x00")
    decoded = body[:-4].decode("utf-16le")
    assert decoded == str(gif.resolve())


class _FakeKernel32:
    def __init__(self, *, handle: int = 0x1_0000_0100, fail_lock: bool = False) -> None:
        self.handle = handle
        self.fail_lock = fail_lock
        self.alloc_sizes: list[int] = []
        self.freed: list[int] = []
        self.unlocked: list[int] = []

    def GlobalAlloc(self, _flags: int, size: int) -> int:
        self.alloc_sizes.append(size)
        return self.handle

    def GlobalLock(self, _handle: int) -> int:
        return 0 if self.fail_lock else 0x2_0000_0200

    def GlobalUnlock(self, handle: int) -> int:
        self.unlocked.append(handle)
        return 1

    def GlobalFree(self, handle: int) -> int:
        self.freed.append(handle)
        return 0


class _FakeUser32:
    def __init__(self, *, fail_open: bool = False, fail_set: bool = False) -> None:
        self.fail_open = fail_open
        self.fail_set = fail_set
        self.set_calls: list[tuple[int, int]] = []
        self.emptied = False
        self.closed = False

    def OpenClipboard(self, _hwnd: Any) -> int:
        return 0 if self.fail_open else 1

    def EmptyClipboard(self) -> int:
        self.emptied = True
        return 1

    def SetClipboardData(self, fmt: int, handle: int) -> int:
        self.set_calls.append((fmt, handle))
        return 0 if self.fail_set else handle

    def CloseClipboard(self) -> int:
        self.closed = True
        return 1


def test_windows_clipboard_copies_file_via_cf_hdrop_and_transfers_ownership(tmp_path: Path) -> None:
    gif = tmp_path / "sample.gif"
    gif.write_bytes(b"GIF89a")
    copied_buffers: list[bytes] = []

    def _fake_memmove(_dst: int, src: bytes, size: int) -> None:
        copied_buffers.append(src[:size])

    k32 = _FakeKernel32()
    u32 = _FakeUser32()
    adapter = WindowsClipboardAdapter(user32=u32, kernel32=k32, memmove_fn=_fake_memmove)

    adapter.copy_file(gif)

    assert u32.emptied is True
    assert u32.closed is True
    assert u32.set_calls == [(CF_HDROP, k32.handle)]
    assert k32.unlocked == [k32.handle]
    assert k32.freed == []  # propriedade transferida para o SO apos SetClipboardData OK
    assert copied_buffers == [build_dropfiles_payload(gif)]


def test_windows_clipboard_frees_memory_and_closes_on_failure(tmp_path: Path) -> None:
    gif = tmp_path / "sample.gif"
    gif.write_bytes(b"GIF89a")

    k32 = _FakeKernel32()
    u32 = _FakeUser32(fail_set=True)
    adapter = WindowsClipboardAdapter(
        user32=u32, kernel32=k32, memmove_fn=lambda _d, _s, _n: None
    )

    with pytest.raises(LiteGifError) as exc_info:
        adapter.copy_file(gif)
    assert exc_info.value.code == "error.clipboard.failed"
    assert u32.closed is True
    assert k32.freed == [k32.handle]

    with pytest.raises(LiteGifError):
        adapter.copy_file(tmp_path / "missing.gif")


def test_macos_clipboard_uses_osascript_shell_false_and_argv(tmp_path: Path) -> None:
    gif = tmp_path / "demo 'quote' $(test).gif"
    gif.write_bytes(b"GIF89a")
    calls: list[dict[str, Any]] = []

    def _fake_runner(cmd: list[str], **kwargs: Any) -> subprocess.CompletedProcess[str]:
        calls.append({"cmd": cmd, "kwargs": kwargs})
        return subprocess.CompletedProcess(args=cmd, returncode=0, stdout="", stderr="")

    adapter = MacOSClipboardAdapter(runner=_fake_runner)
    adapter.copy_file(gif)

    assert len(calls) == 1
    cmd = calls[0]["cmd"]
    assert cmd[0] == "osascript"
    assert cmd[1] == "-e"
    assert "POSIX file (item 1 of argv)" in cmd[2]
    assert cmd[3] == str(gif.resolve())
    assert calls[0]["kwargs"]["shell"] is False


def test_macos_clipboard_reports_subprocess_error(tmp_path: Path) -> None:
    gif = tmp_path / "sample.gif"
    gif.write_bytes(b"GIF89a")

    def _fail_runner(cmd: list[str], **_kwargs: Any) -> subprocess.CompletedProcess[str]:
        return subprocess.CompletedProcess(args=cmd, returncode=1, stdout="", stderr="denied")

    with pytest.raises(LiteGifError) as exc_info:
        MacOSClipboardAdapter(runner=_fail_runner).copy_file(gif)
    assert exc_info.value.code == "error.clipboard.failed"
    assert "denied" in str(exc_info.value.params["reason"])


def test_factory_provides_platform_clipboard_adapters() -> None:
    assert isinstance(create_platform_adapters("win32").clipboard_adapter, WindowsClipboardAdapter)
    assert isinstance(create_platform_adapters("darwin").clipboard_adapter, MacOSClipboardAdapter)
