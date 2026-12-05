# ADR-001: Choosing the Python 3.12 + Tkinter/ttk + Pillow + mss stack

## Context

LiteGif needs to run natively on Windows (x64) and macOS (Apple Silicon ARM64 and Intel x86_64), work 100% offline, start in at most 3 seconds, use few resources and produce lightweight GIFs. The team machine is a Dell XPS L502X (Windows 10, 7.9 GB RAM) that already has Python 3.12.10, Tkinter, Pillow 13.0.0 and Git installed, and has no Rust, .NET, C/C++ compilers or heavy SDKs. Large installs or paid tools also require prior approval.

## Decision

Adopt **Python 3.12 + Tkinter (`ttk` and `tk.Canvas`) + `Pillow` + `mss`**, with `ruff` for lint and `pytest` for tests in a local virtual environment (`.venv`).

## Alternatives considered

1. **Tauri (Rust + Web)**: produces very small executables, but requires installing the Rust toolchain and the MSVC C++ Build Tools (~5–6 GB) on Windows, plus WebView and native crates for capture/clipboard. Rejected because of the install weight and the complexity for the MVP.
2. **Electron (Node.js + Chromium)**: makes a web UI easy, but uses 250–500 MB of RAM at runtime, produces 150–250 MB installers (contradicting the lightweight goal) and needs native modules or extra binaries for window capture and file clipboard. Rejected.
3. **Python + PySide6 (Qt 6)**: great visual quality and a native clipboard, but `PySide6` is a ~150–200 MB download (~450 MB installed) and yields 100–150 MB packages, heavier on the 8 GB laptop. Rejected for the MVP (could be reconsidered in v2 if the user wants).

## Consequences

- **Positive**: startup in < 0.5 s; typical RAM use of 40–70 MB; total development and runtime dependencies ~16 MB; 100% free and offline; domain logic fully testable in pure Python; small final package (~25–35 MB).
- **Negative / caveats**: the `ttk` UI needs care with theme and spacing (`ui/theme.py`) to look clean on Windows and macOS; window, permission and clipboard adapters have to be written per OS (`platform/`), keeping clear, testable contracts.

> Superseded by [ADR-008](008-reescrita-rust-workspace-egui-multiplataforma.md) (native Rust rewrite).
