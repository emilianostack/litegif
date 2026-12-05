# ADR-008: Native Rust rewrite with a Cargo workspace and cross-platform egui/eframe

## Context

With the `v0.1.0` and `v0.2.0` Python cycles finished and preserved on the `legacy/python-v0.2` branch (tag `v0.2.0-python`), the user approved evolving **LiteGif** (`v0.3.0`) into a **100% native Rust** architecture, extending support to **Linux (`x86_64`)**, **Windows (`x86_64`)**, **macOS Apple Silicon (`aarch64-apple-darwin`)** and **macOS Intel (`x86_64-apple-darwin`)**, without depending on a Python interpreter, Electron/WebView or an external FFmpeg (RNF-01, RNF-02).

The local development machine is a Dell XPS L502X (Windows 10 x64, Intel HD 3000 Sandy Bridge GPU, 8 GB of RAM) with `rustc 1.100.1` (`stable-x86_64-pc-windows-gnu` + self-contained LLD linker, no external C compiler and no heavy Visual Studio Build Tools).

## Decision

1. **Modular Cargo workspace (`resolver = "2"`, edition `2021`, version `0.3.0`)** split into 3 crates with strict boundaries:
   - `crates/litegif-core`: pure, 100% deterministic domain — translatable errors (`thiserror`), settings with portable mode (`serde` / `serde_json`), an embedded bilingual catalog (`pt-BR.json` and `en.json` via `include_str!`), atomic management of on-disk sessions (`litegif-session-*`), a non-destructive `TimelineState` with undo/restore, `AnnotationStore`, `FrameRenderer` (with the open-source `UBUNTU_LIGHT` font via `epaint_default_fonts` + `ab_glyph`), a GIF89a `GifEncoder` (`image`, `gif`, `color_quant`) and `ExportService`. No dependency on a graphical OS or the network.
   - `crates/litegif-platform`: contracts (`ScreenCapturer`, `WindowProvider`, `PermissionChecker`, `ClipboardAdapter`), a `RecordingController` on a dedicated thread (~15 FPS) and `cfg(target_os)` implementations for Windows, Linux and macOS.
   - `crates/litegif-app` (`[[bin]] name = "litegif"`): native immediate-mode desktop UI with `eframe` + `egui` (OpenGL `glow` backend, `default_fonts`, `x11`, `wayland` features) + native file dialogs via `rfd`, plus the headless CLI mode `--check` (`--portable`).
2. **Memory protection and no external C compiler on Windows GNU**:
   - Set `.cargo/config.toml` to `[build] jobs = 4` and `CARGO_BUILD_JOBS=4` in `scripts/cargo_gate.py` to keep RAM use comfortable within 8 GB.
   - Pick 100% Rust crates on the `x86_64-pc-windows-gnu` target (`image` without C features, `gif`, `color_quant`, `ab_glyph`, `windows-sys`, `eframe`/`glow`, `rfd`), avoiding failures from a missing `gcc.exe`/`cl.exe`.
   - Use the `glow` backend (OpenGL 2.1+/ES) in `eframe` instead of `wgpu`, for compatibility with older GPUs (such as the Intel HD 3000 on Windows/Linux) and shorter build times / smaller binaries.

## Alternatives considered

1. **Tauri 2 (Rust + WebView2/WebKitGTK)**: requires an extra Node/JS frontend stack, depends on `WebView2` on Windows and the heavy `webkit2gtk` on Linux (making lean portable binaries and small `.AppImage`s hard). Rejected.
2. **iced or Slint**: `iced` uses `wgpu` by default (longer builds, more linker RAM and occasional incompatibility with pre-DX12/Vulkan GPUs such as Sandy Bridge without a fallback); `Slint` adds its own DSL and specific licensing. Rejected in favor of `egui`/`eframe` (`glow`, MIT/Apache-2.0, mature for a custom timeline and annotation canvas).
3. **Keep Python + PyInstaller and add Linux**: 30–50 MB bundles with slower cold start and a dependency on a system or bundled Tcl/Tk. Replaced by the Rust rewrite the user asked for.

## Consequences

- **Positive**: a single, light native binary (~5–12 MB stripped), instant cold start (< 0.3 s), minimal RAM use, no external runtime, identical text rendering on all 3 OSes through an embedded TrueType font, and clean builds on the `x86_64-pc-windows-gnu` toolchain.
- **Negative / caveats**: custom widgets such as the `TimelineWidget` (trim handles + drag selection), the annotation canvas and the multi-monitor area-selection overlay have to be drawn on `egui::Painter` with careful physical/logical coordinate conversion (`pixels_per_point`).
