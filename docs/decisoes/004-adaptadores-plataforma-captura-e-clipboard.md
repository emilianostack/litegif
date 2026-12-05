# ADR-004: Lightweight native per-OS adapters for windows, permissions and clipboard

## Context

LiteGif needs to list open windows, check the screen-recording permission (critical on macOS — RNF-05) and copy the generated `.gif` file to the clipboard so it can be pasted as a file into chats, e-mails and documents on both Windows and macOS (RF-07).

## Decision

Define contracts (`Protocol`) in `src/litegif/platform/contracts.py` (`ScreenCapturer`, `WindowProvider`, `PermissionChecker`, `ClipboardAdapter`) with per-OS implementations:
- **Screen/monitor capture**: `mss` on both platforms.
- **Windows (`windows_os.py`)**:
  - Windows: `ctypes` calling `user32.EnumWindows`, `IsWindowVisible`, `GetWindowTextW` and `dwmapi.DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` to get the real visible window coordinates.
  - Permissions: records the screen directly, with no OS permission gate (returns allowed).
  - `.gif` file clipboard: `ctypes` writing a `DROPFILES` structure in `CF_HDROP` format (UTF-16LE) to the Windows clipboard.
- **macOS (`macos_os.py`)**:
  - Permissions: `ctypes` over `/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics` calling `CGPreflightScreenCaptureAccess` and `CGRequestScreenCaptureAccess`, returning clear instructions to enable it in System Settings -> Privacy & Security -> Screen Recording when denied.
  - Windows: listed via `CoreGraphics` (`CGWindowListCopyWindowInfo`) or a safe AppleScript/JXA script (`shell=False`), without requiring `pyobjc`.
  - `.gif` file clipboard: `subprocess.run(["osascript", "-e", "on run argv\nset the clipboard to (POSIX file (item 1 of argv))\nend run", str(gif_path)], shell=False)` — safe against command injection and with zero extra dependencies.

## Alternatives considered

1. **Heavy OS-specific dependencies (`pywin32` + `pyobjc`)**: increase install and PyInstaller build complexity. Avoided by using `ctypes` and native OS utilities.
2. **Copy only the first frame as a static image**: does not keep the GIF animation when pasting into chats and documents. Rejected.

## Consequences

- **Positive**: no extra external dependencies; native paste of an animated `.gif` file on Windows and macOS; 100% testable through adapter mocks on Windows.
- **Negative / caveats**: the macOS adapters need manual validation/QA on macOS (or macOS CI) before a final macOS release.

> Extended to Linux and Rust in [ADR-009](009-captura-e-clipboard-nativos-windows-linux-macos.md).
