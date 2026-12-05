# ADR-009: Native screen capture, window, permission and file-clipboard adapters (Windows, Linux and macOS)

## Context

LiteGif needs to capture a selected area, a specific window or a whole monitor (~15 FPS) and copy the exported `.gif` file straight to the operating-system clipboard (so `Ctrl+V` / `Cmd+V` pastes it as a file in file managers, chats and browsers) on **Windows x64**, **Linux x64 (X11 and Wayland)** and **macOS (ARM64 and Intel x86_64)** (RF-01, RF-02, RF-07, RNF-01, RNF-05).

Generic clipboard crates (such as `arboard`) copy text or a raw in-memory bitmap (which pastes as a static PNG, losing the GIF animation!), not a native `.gif` file. Likewise, Windows 10 1903+-only APIs (`Windows.Graphics.Capture`) or DXGI Desktop Duplication fail on old GPUs (e.g. Intel HD 3000 on Windows 10) or in remote sessions.

## Decision

Isolate every OS integration in `crates/litegif-platform` behind the `ScreenCapturer`, `WindowProvider`, `PermissionChecker` and `ClipboardAdapter` traits, with native `cfg`-gated implementations:

1. **Windows (`cfg(windows)` via `windows-sys`, no C compiler)**:
   - **DPI and monitors**: `EnumDisplayMonitors` + `GetMonitorInfoW` (and `GetDpiForMonitor` when available) with full multi-monitor virtual coordinates (including secondary monitors at negative coordinates).
   - **Frame capture**: GDI `GetDC(NULL)` + `CreateCompatibleDC` + `CreateCompatibleBitmap` + `BitBlt(..., SRCCOPY)` + `GetDIBits`, converting BGRA to RGBA — fully compatible from old GPUs (Intel HD 3000) to modern systems, fast enough for ~15 FPS.
   - **Windows**: `EnumWindows` filtering `IsWindowVisible`, a non-empty UTF-16 title (`GetWindowTextW`), excluding cloaked windows (`DwmGetWindowAttribute` `DWMWA_CLOAKED`), using the real `DWMWA_EXTENDED_FRAME_BOUNDS` bounds (falling back to `GetWindowRect`) with a minimum size of `16x16 px`.
   - **`.gif` file clipboard**: `OpenClipboard` + `EmptyClipboard` + `GlobalAlloc(GMEM_MOVEABLE)` filling a `DROPFILES` structure (`pFiles = 20`, `fWide = 1`) followed by the absolute UTF-16LE path, double-terminated with `0x0000`, + `SetClipboardData(CF_HDROP, ...)`.

2. **Linux (`cfg(target_os = "linux")` via `xcap` + standard X11/Wayland tools)**:
   - **Monitors, windows and capture**: `xcap` (`Monitor::all()`, `Window::all()`, `capture_image()`), supporting X11 (`xcb`) and Wayland (PipeWire / XDG Desktop Portal) and cropping the validated sub-region.
   - **`.gif` file clipboard**: writes an RFC 8089 URI (`file:///encoded/path/clipboard.gif\r\n`) and a GNOME/GTK payload (`copy\nfile:///...`), safely invoking without a shell (`Command::new`, never `sh -c`) `wl-copy` on Wayland sessions (`WAYLAND_DISPLAY`) with a fallback to `xclip -selection clipboard -t text/uri-list` / `xsel` on X11, and returning a clear `LiteGifError("error.clipboard.failed", ...)` when no clipboard utility is available.

3. **macOS (`cfg(target_os = "macos")` for `aarch64` and `x86_64`)**:
   - **Screen Recording permission**: direct FFI to `CoreGraphics` (`CGPreflightScreenCaptureAccess` / `CGRequestScreenCaptureAccess`), returning a friendly `error.permission.screen_recording` when denied, without freezing the app.
   - **Monitors, windows and capture**: `xcap` over CoreGraphics / ScreenCaptureKit, honoring the Retina scale factor.
   - **`.gif` file clipboard**: `Command::new("osascript")` passing `-e "on run argv"` / `-e "set the clipboard to (POSIX file (item 1 of argv))"` / `-e "end run"` and the absolute path as a separate argument (`argv`), preventing any command injection.

4. **`clipboard.gif` lifecycle and deterministic tests**:
   - When copying, `ExportService` keeps `<session_dir>/clipboard.gif` intact while the session is open (so target apps can read the file when pasting) and removes it with the session when it ends or is discarded.
   - All buffer-building logic (UTF-16LE `DROPFILES`, percent-encoded `file://` URI, `osascript` arguments, `>= 16x16` window filtering and `RecordingController`) has pure unit tests that do not need an active graphical session.

## Alternatives considered

1. **Copy an image to the clipboard via `arboard::Clipboard::set_image`**: pastes only a single static bitmap frame (PNG/DIB), destroying the GIF89a animation. Rejected.
2. **Use `Windows.Graphics.Capture` exclusively on Windows**: requires WinRT/Direct3D11 and fails on old hardware or sessions without a full D3D11 compositor. Rejected as the primary backend in favor of GDI `BitBlt`.
3. **Embed a persistent background X11/Wayland server for the Linux clipboard**: on X11/Wayland the selection owner must stay alive serving the MIME target even if the user closes or switches screens; delegating to `wl-copy`/`xclip` (or keeping the file alive in the session) integrates natively with GNOME Files, Dolphin, Slack, Discord and browsers without blocking X11 threads.

## Consequences

- **Positive**: capture and `Ctrl+V`/`Cmd+V` of an animated `.gif` file work natively on all 4 target platforms; no C dependency on Windows; no shell-injection risk.
- **Negative / caveats**: on Linux, minimal environments without `wl-copy` (Wayland) or `xclip` (X11) show a clear message suggesting saving the GIF to disk or installing the desktop's clipboard utility (documented in `docs/instalacao.md`).
