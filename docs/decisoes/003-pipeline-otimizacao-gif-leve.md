# ADR-003: Lightweight GIF generation and optimization pipeline in Pillow

## Context

LiteGif's key differentiator is producing light GIF files while keeping screens and interfaces readable (RF-06, RNF-03: the Light profile at <= 50% the size of the High profile), working 100% offline on Windows and macOS (ARM64/Intel) without external services and without bloating the installer.

## Decision

Implement the `GifEncoder` engine on **Pillow (`PIL`)** as a pipeline of deterministic steps with cooperative cancellation (`threading.Event`):
1. **Select the active frames** from `TimelineState` (honoring the trim and removed segments).
2. **Temporal resampling (FPS)** per the profile or a manual override (5 to 15 fps).
3. **Proportional resizing (`LANCZOS`)** per the profile's scale/maximum width.
4. **Render annotations** (`FrameRenderer`) only on frames inside each annotation's range.
5. **Deduplicate consecutive frames**: identical frames, or frames whose mean per-pixel difference is below the profile tolerance, are merged by adding up their durations in milliseconds (very effective on screen recordings with pauses).
6. **Adaptive palette quantization** (`64` colors without dithering for **Light**; `128` colors without dithering for **Balanced**; `256` colors with `FLOYDSTEINBERG` for **High**).
7. **Optimized LZW GIF writing** (`save_all=True, optimize=True, loop=0, disposal=2`).

## Alternatives considered

1. **Bundled FFmpeg (`palettegen` + `paletteuse`)**: excellent compression, but bundling FFmpeg adds ~70–100 MB per platform and requires separate binaries for Windows x64, macOS arm64 and macOS x86_64 (plus LGPL/GPL licensing care). Rejected as a mandatory MVP dependency.
2. **Bundled gifsicle**: an excellent post-optimizer (~300 KB), but requires building/shipping separate native binaries per platform and architecture. Left as a possible future improvement behind the same `GifEncoder` interface.
3. **Plain Pillow without deduplication or palette control**: produces GIFs that are too large and does not meet RNF-03. Rejected.

## Consequences

- **Positive**: 100% bundled via Pillow (already installed, with official wheels for Win x64, macOS arm64 and x86_64); deterministic in automated tests; a proven >= 50% reduction from High to Light on screen recordings; safe cancellation between frames.
- **Negative / caveats**: the frame-difference and quantization algorithm must stay simple (Pillow/downsampled diff) so exports are not slow on older CPUs such as the XPS L502X.

> Profiles and pipeline were ported to Rust (`litegif-core::profiles`, `gif_encoder`).
