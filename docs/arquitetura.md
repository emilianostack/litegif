# Architecture: LiteGif (Rust cross-platform edition — v0.4.3)

## Overview

**LiteGif** is a native cross-platform desktop app written 100% in **Rust**, 100% offline and account-free, available for **Linux (`x86_64`)**, **Windows (`x86_64`)**, **macOS Apple Silicon (`aarch64-apple-darwin`)** and **macOS Intel (`x86_64-apple-darwin`)**, both as **native installers** and as **portable builds** (no installation, with local settings isolation).

> The previous Python implementation (`v0.1.0`..`v0.2.0`) is fully preserved on the `legacy/python-v0.2` branch (tag `v0.2.0-python`). On `main`, the whole app is compiled into a single native Rust binary with no external runtime.

The architecture is a lean **Cargo workspace** split into three decoupled crates:
- **`crates/litegif-core`**: pure, deterministic domain (settings with portable mode, embedded PT-BR/EN i18n, temporary on-disk sessions, non-destructive timeline, validated annotations, vector/typographic renderer, optimized GIF89a encoder and export service). No dependency on windowing, a specific OS or the network.
- **`crates/litegif-platform`**: operating-system contracts (`ScreenCapturer`, `WindowProvider`, `PermissionChecker`, `ClipboardAdapter`), the recording controller on a dedicated thread (`RecordingController`), the on-screen recording frame (`RecordingFrame`, Win32) and `cfg`-gated adapters for Windows, Linux (X11/Wayland) and macOS (ARM64/Intel).
- **`crates/litegif-app`**: the `litegif` desktop executable with a native immediate-mode GUI (`eframe`/`egui` + OpenGL `glow` + `rfd` dialogs), global shortcuts and tray (`hotkeys`, `tray`, `ui/background`), the MCP server (`litegif mcp`) and the headless self-check (`litegif --check [--portable]`).

## Technology stack

| Layer | Crate / Tool | Version | Rationale |
| --- | --- | --- | --- |
| Language and toolchain | Rust (`cargo`, `rustfmt`, `clippy`) | Edition 2021 (`rustc >= 1.81`, locally `1.100.1`) | Single native binary, memory safety without GC, instant cold start and first-class support for the 4 targets. |
| Desktop GUI | `eframe` + `egui` (`glow`, `default_fonts`, `x11`, `wayland`) | `0.31` (vendored `eframe` with an OpenGL 3.0/2.1 fallback) | 100% Rust (no C compiler on Windows GNU), works on old GPUs (OpenGL 2.1+ / Intel HD 3000) and suits an interactive timeline and canvas. |
| Native file dialogs | `rfd` | `0.15` | COM `IFileDialog` via `windows-sys` on Windows, XDG Portal/GTK on Linux and `NSSavePanel` on macOS. |
| Global shortcuts and tray | `global-hotkey`, `tray-icon` (Windows/macOS only) | `0.9.0` / `0.26.1` | `RegisterHotKey` / Carbon / X11 without GTK; tray icon on Windows and the macOS menu bar (ADR-012). |
| Images, quantization and GIF89a | `image` (`png`, `gif`), `gif`, `color_quant` | `0.25` / `0.14` / `1.1` | Pure Rust, fast PNG frame read/write (fast compression for temporary frames), NeuQuant / Floyd-Steinberg quantization and GIF89a LZW compression. |
| Text rendering | `ab_glyph` + `epaint_default_fonts` (`UBUNTU_LIGHT`) | `0.2` / `0.31` | Open-source TrueType font embedded in the binary, so text annotations look identical on all 3 OSes without proprietary system fonts. |
| Serialization and errors | `serde`, `serde_json`, `thiserror` | `1.0` / `2.0` | Typed, resilient persistence of `config.json` and `manifest.json`; domain errors carry translatable codes. |
| Windows platform | `windows-sys` (`Gdi`, `Dwm`, `WindowsAndMessaging`, `DataExchange`, `Shell`, `HiDpi`, `Globalization`, `LibraryLoader`) | `0.59` | GDI `BitBlt` capture, `EnumWindows` + DWM, native locale, `CF_HDROP` UTF-16LE clipboard and the recording frame window, without an external C compiler. |
| Linux and macOS platform | `xcap` (vendored, patched for Rust 1.100) + `CoreGraphics` FFI (macOS) + `wl-copy`/`xclip` (Linux) / `osascript` (macOS) | `0.0.14` | X11 and Wayland PipeWire on Linux, CoreGraphics/ScreenCaptureKit on macOS ARM64/Intel and native `.gif` file clipboard. |
| Gate and packaging automation | Python 3 stdlib (`scripts/*.py`), Inno Setup 6, `dpkg-deb`/`rpmbuild`/`appimagetool`, `hdiutil` | stdlib | Lightweight cross-platform orchestration (`CARGO_BUILD_JOBS=4`) and installers + portable packages with `SHA256SUMS.txt`. |

## Component diagram

```
+-----------------------------------------------------------------------+
|                    crates/litegif-app (bin: litegif)                  |
|  CLI (--check / --portable / --background / mcp) | MainShell          |
|  CaptureView | AreaOverlay | EditorView | TimelineWidget              |
|  AnnotationCanvas | QualityExportPanel | Hotkeys + Tray | McpServer   |
+-------------------+-----------------------------------+---------------+
                    |                                   |
                    v                                   v
+-----------------------------------+   +-------------------------------+
|        crates/litegif-core        |   |    crates/litegif-platform    |
|  LiteGifError | AppSettings       |<--|  ScreenCapturer               |
|  I18nCatalog (pt-BR / en embed)   |   |  WindowProvider               |
|  SessionManager (disk PNGs)       |   |  PermissionChecker            |
|  TimelineState (trim/cuts/undo)   |   |  ClipboardAdapter             |
|  AnnotationStore (text/arrow/rect)|   |  RecordingController (thread) |
|  FrameRenderer (ab_glyph + shapes)|   |  RecordingFrame (Win32)       |
|  QualityProfile + GifEncoder      |   |  cfg(windows): GDI + CF_HDROP |
|  ExportService (atomic + cache)   |   |  cfg(linux/macos): xcap       |
+-----------------------------------+   +-------------------------------+
```

## Detailed responsibilities

1. **Settings and portable mode (`litegif-core::settings`)**:
   - `config.json` resolution order:
     1. `LITEGIF_CONFIG_DIR` (automated tests and an isolated `--check`).
     2. Portable mode (`--portable` or a `portable.marker` file next to the binary / `$APPIMAGE` / `.app`): writes only to `<exe_dir>/data/config.json`, never touching the user's OS folders (RNF-07).
     3. Default installed mode: `%APPDATA%\LiteGif\config.json` (Windows), `$XDG_CONFIG_HOME/litegif/config.json` or `~/.config/litegif/config.json` (Linux) and `~/Library/Application Support/LiteGif/config.json` (macOS).
   - Resilient reads (non-regression of `B-001`): invalid UTF-8, truncated JSON or a different `schema_version` fall back to default `AppSettings` with the detected OS language, without panicking. New fields (e.g. `hotkeys_enabled`, `keep_in_background`) have defaults so older files keep loading. Writes are always atomic via `.json.tmp` + `rename`.

2. **Internationalization (`litegif-core::i18n`)**:
   - `locales/pt-BR.json` and `locales/en.json` catalogs embedded at compile time (`include_str!`), validated for 100% key parity (`EXPECTED_I18N_KEYS`, currently 137), non-empty texts and matching `{...}` placeholders (RNF-06).
   - Automatic detection on first launch (`pt*` -> `pt-BR`; otherwise `en`) and live switching in the UI.

3. **Temporary sessions and capture (`litegif-core::session` + `litegif-platform::recording`)**:
   - Each recording creates `<temp>/litegif-session-<id>/` with `frames/000001.png`... and a `manifest.json` holding real timestamps and durations in milliseconds, keeping RAM use low on 8 GB machines (RNF-04).
   - Orphaned sessions are cleaned on startup (checking the `litegif-session-` prefix inside `temp_dir()` without following symlinks) and removed immediately when a recording is cancelled, discarded in the editor or the app closes.
   - `RecordingController` runs a cancellable 3 s countdown and then captures on a dedicated thread; PNG frames are written by a separate writer thread through a bounded queue (H-017), and state reaches the UI through channels/atomics.

4. **Timeline, cuts and annotations (`litegif-core::timeline` + `annotations` + `renderer`)**:
   - `TimelineState`: `trim_start_ms`, `trim_end_ms`, sorted `cut_ranges` merged when adjacent/overlapping, an `undo` stack (a whole handle drag is squashed into one step), `restore_cut_at` and `restore_original`. Rejects cuts that would leave no active frames (`error.timeline.empty`).
   - `AnnotationStore`: `Text`, `Arrow` and `Rect` kinds, a 6-color palette (`#EF4444`, `#EAB308`, `#22C55E`, `#3B82F6`, `#FFFFFF`, `#000000`), a `[start_ms, end_ms]` range or `full_gif`. Rejects blank text and `NaN`/`Inf` (ref. `B-007`) and normalizes inverted coordinates when resizing (ref. `B-010`).
   - `FrameRenderer`: rasterizes rectangles with proportional thickness, vector arrows with a filled triangular head and high-contrast outlined text using `UBUNTU_LIGHT` (`ab_glyph`).

5. **Quality profiles, GIF89a encoder and export (`litegif-core::profiles` + `gif_encoder` + `export_service`)**:

| Profile | Default scale | Max width | Default FPS | Max palette | Dithering | Deduplication (MAE) |
| --- | --- | --- | --- | --- | --- | --- |
| `Light` | 60% | 800 px | 8 fps | 64 colors | No dither (NeuQuant) | `MAE <= 2.5` |
| `Balanced` | 80% | 1080 px | 12 fps | 128 colors | No dither (NeuQuant) | `MAE <= 0.8` |
| `High` | 100% | Original | 15 fps | 256 colors | Floyd-Steinberg | `MAE == 0.0` |

   - Optional FPS (`5, 8, 10, 12, 15`) and scale (`50%, 75%, 100%`) overrides.
   - Immediate cooperative cancellation via `Arc<AtomicBool>`, removing the partial `.tmp`.
   - `ExportService`: cache keyed by a deterministic hash of the state (`timeline + annotations + profile/overrides`), atomic writes that keep intermediate dots in the file name (`demo.v1` -> `demo.v1.gif`, ref. `B-014`), any `create_dir_all`/write failure turned into `LiteGifError("error.save.failed", ...)` (ref. `B-015`), and `<session_dir>/clipboard.gif` kept alive until the session ends.

6. **Background mode, global shortcuts and MCP (`litegif-app`)**:
   - `Ctrl+Shift+F1/F2/F3` (macOS `⌃⇧1/2/3`) start/stop area, window and full-screen recordings; "background" means a minimized window, because eframe stops calling `update()` while the window is hidden (ADR-012).
   - `litegif mcp`: JSON-RPC 2.0 server over stdio with 7 tools reusing the GUI services (ADR-011).

## Folder structure

```
litegif/
├── .cargo/
│   └── config.toml               # [build] jobs = 4 (protects the 8 GB machine)
├── .github/
│   └── workflows/                # CI (Linux/Win/macOS), Release (4 targets) and Pages (site/)
├── crates/
│   ├── litegif-core/
│   │   ├── locales/              # pt-BR.json and en.json (137 keys each)
│   │   ├── src/                  # Pure domain (errors, models, settings, i18n, session, timeline, ...)
│   │   └── tests/                # Domain integration and acceptance tests
│   ├── litegif-platform/
│   │   ├── src/                  # Contracts, RecordingController, RecordingFrame and Win/Linux/macOS adapters
│   │   └── examples/             # capture_bench, frame_probe (diagnostics)
│   └── litegif-app/
│       └── src/                  # litegif binary (egui/eframe, hotkeys, tray, MCP, headless --check)
├── docs/
│   ├── visao.md                  # Product vision
│   ├── requisitos.md             # Requirements
│   ├── arquitetura.md            # This document
│   ├── instalacao.md             # Installation (EN/PT-BR)
│   ├── atalhos.md                # Global shortcuts (EN/PT-BR)
│   ├── mcp.md                    # MCP server (EN/PT-BR)
│   ├── site.md                   # Website and free domain
│   └── decisoes/                 # ADRs 001..012
├── equipe/
│   ├── projeto.json              # Gate commands via scripts/cargo_gate.py
│   ├── backlog.json              # Stories and bugs
│   ├── portao/  revisoes/  qa/   # Gate results, code reviews and QA reports
├── packaging/
│   ├── assets/                   # litegif.png, litegif.ico, litegif.icns
│   ├── linux/                    # litegif.desktop and Linux metadata
│   ├── macos/                    # Info.plist template
│   └── windows/
│       └── litegif.iss           # Per-user Inno Setup 6 script (PT-BR/EN)
├── scripts/
│   ├── cargo_gate.py             # Cross-platform gate runner (CARGO_BUILD_JOBS=4)
│   ├── ci_run.py                 # Publishes the tail of a failing CI step as an annotation
│   ├── generate_icons.py         # Deterministic PNG/ICO/ICNS icon generator
│   ├── checksums.py              # SHA256SUMS.txt generation and verification
│   └── package_*.py              # Windows, Linux and macOS packaging
├── site/                         # Static website + user manual (GitHub Pages)
├── vendor/                       # Patched eframe and xcap
├── Cargo.toml
├── Cargo.lock
├── README.md / README.pt-BR.md
└── CHANGELOG.md
```

## Code, security and quality standards

- **Formatting and lint**: `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` are mandatory in the gate.
- **No `unwrap`/`expect` on I/O or user input**: every disk, JSON, capture, window and clipboard operation returns `litegif_core::errors::Result<T>` with translatable codes.
- **FFI and subprocess safety**:
  - `unsafe` blocks are limited to `crates/litegif-platform` (Win32 / CoreGraphics), always with a `// SAFETY:` comment explaining pointer invariants, buffer sizes and RAII release of handles (`ReleaseDC`, `DeleteDC`, `DeleteObject`, `CloseClipboard`).
  - Subprocesses (`osascript`, `wl-copy`, `xclip`) are only called via `std::process::Command::new(prog).arg(...)` (never `sh -c` or a path interpolated into a script).
- **Hardware constraint (8 GB RAM)**: never run concurrent Cargo builds; keep `CARGO_BUILD_JOBS=4` (or fewer) at all times.

## Run, test and package

### Development and quality gate

```powershell
# Make sure cargo is on the PATH of the PowerShell session (if needed)
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"

# Individual steps through the gate runner (applies CARGO_BUILD_JOBS=4 automatically)
python scripts/cargo_gate.py instalar
python scripts/cargo_gate.py lint
python scripts/cargo_gate.py teste
python scripts/cargo_gate.py build
python scripts/cargo_gate.py aceitacao

# Run the desktop app locally
cargo run -p litegif-app --bin litegif

# Headless self-check (also in portable mode)
cargo run -p litegif-app --bin litegif -- --check --portable

# Run the official EquipeDev gate
python C:\Users\XPS\Documents\EquipeDev\ferramentas\devtool.py portao litegif --etapa dev
```

### Release packaging (installers + portable builds)

- **Windows x64**: `python scripts/package_windows.py` -> builds `setup.exe` (Inno Setup 6) + `portable.zip` (`litegif.exe` + `portable.marker`) and silently verifies install/uninstall.
- **Linux x64**: `python3 scripts/package_linux.py` -> builds `.deb`, `.rpm`, `.AppImage` and `portable.tar.gz`.
- **macOS (`aarch64-apple-darwin` and `x86_64-apple-darwin`)**: `python3 scripts/package_macos.py --arch <arm64|x64>` -> builds a `.dmg` to drag into `/Applications` and a `portable.zip` with `LiteGif.app`.
- **Checksums**: `python scripts/checksums.py` -> generates and verifies `SHA256SUMS.txt`.
