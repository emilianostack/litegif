# ADR-002: Storing temporary frames on disk per session

## Context

A 30-second screen recording at 15 fps produces 450 frames. At Full HD RGBA (~8 MB per uncompressed frame), keeping every frame in RAM would take more than 3.5 GB — impossible on an 8 GB laptop and against requirement RNF-04 (lightweight app and zero orphaned temporary files).

## Decision

Store each recording session in its own temporary folder (`<temp>/litegif-session-<uuid>/`) containing:
- `frames/000001.png`, `000002.png`, ... (fast PNG compression, level 1, while recording).
- `manifest.json` with session metadata and the frame list (`index`, `file`, `timestamp_ms`, `duration_ms`).

In the editor, the preview loads frames on demand through a small LRU cache (up to 30 frames sized for the canvas). Cleaning up the session folder is guaranteed at four points: cancelling a recording, discarding in the editor, closing the app (`WM_DELETE_WINDOW` + `atexit`) and an initial sweep of old orphaned folders when the app starts.

## Alternatives considered

1. **Keep every frame in RAM**: simple to write, but memory explodes on recordings longer than 10–15 seconds on Full HD/Retina screens. Rejected.
2. **Record a temporary MP4 via FFmpeg**: requires bundling an FFmpeg binary (~90 MB) in every package and complicates exact per-frame random access on the timeline. Rejected for the MVP.

## Consequences

- **Positive**: stable RAM use (< 120 MB even on long recordings); instant access to any frame while scrubbing the timeline; 100% non-destructive editing (undo/restore without re-recording).
- **Negative / caveats**: needs temporary disk space while editing and handling of disk-full errors (`OSError`), plus automated tests guaranteeing zero orphaned files after cancelling/discarding/closing.

> The principles carried over to the Rust edition (`litegif-core::session`).
