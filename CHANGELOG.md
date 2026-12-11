# Changelog

## [Unreleased]

### Added
- macOS: Terminal installer `curl -fsSL https://emilianostack.github.io/litegif/install.sh | bash`. It downloads the latest release for Apple Silicon or Intel, checks its SHA-256, installs `LiteGif.app` into `/Applications` and opens it without the Gatekeeper block that hits apps without a paid Apple certificate when they are downloaded with a browser (H-025).

### Fixed
- Install docs, manual and website: the macOS steps no longer rely on "right-click > Open", which macOS 15 removed; they explain the Terminal installer, `xattr` and **Open Anyway** (H-025).

## [0.4.4] - 2026-12-07

### Changed
- New default global shortcuts on macOS: `⌃⌥1` (area), `⌃⌥2` (window) and `⌃⌥3` (full screen). `⌃⇧1/2/3` clashed with default macOS shortcuts. Windows and Linux keep `Ctrl+Shift+F1/F2/F3` (H-024).

### Fixed
- macOS: the shortcuts panel and the shortcut error message showed empty boxes instead of `⌃`; they now read `Control+Option+1/2/3` (the menu bar menu keeps the symbols) (H-024).

## [0.4.3] - 2026-12-06

### Changed
- New default global shortcuts on Windows and Linux: `Ctrl+Shift+F1` (area), `Ctrl+Shift+F2` (window) and `Ctrl+Shift+F3` (full screen). `Alt+Shift+1/2/3` clashed with the Windows input-language switch (`Alt+Shift`). macOS keeps `⌃⇧1/2/3` (H-023).
- The window shortcut (`Ctrl+Shift+F2`, `⌃⇧2` on macOS) no longer guesses the window: the screen freezes, the window under the mouse lights up with its title and size, and a click picks it (`Esc` cancels). The same picker is on the capture screen as **Pick on screen** in Window mode (H-023).
- The red "● REC" frame now also surrounds a window being recorded, not only an area (H-023).

## [0.4.2] - 2026-12-05

### Added
- "Use with AI (MCP)" panel on the capture screen and `litegif --mcp-config`: copy the Claude Desktop config or the Claude Code command with the real path of this LiteGif — no more user-name placeholder in the guides (H-022).
- The recording frame now also shows up on macOS (borderless windows excluded from screen captures) and on Linux X11; Wayland does not allow apps to place such windows (H-021).

## [0.4.1] - 2026-12-05

### Added
- A red frame with a "● REC" tag and the elapsed time surrounds the area while it is being recorded (and during the countdown); it sits outside the area and is excluded from screen captures, so it never shows up in the GIF. Windows (H-020).

### Changed
- More intuitive editor: Text, Arrow and Rectangle annotation tools drawn directly on the image, color and text applied instantly, "now" buttons for the display time, an annotation list and the Space, Delete, Ctrl+Z and Esc keys. Removing a segment is now direct: drag across the timeline and use the bar that appears right below it (Remove segment / Cancel); removed segments are hatched in red and come back with a click or from the "Removed segments" list; the I and O keys mark at the playhead (H-019).

### Fixed
- Undo after dragging a trim handle only went back one tiny step; each drag is now a single step (H-019).
- Clicking the timeline or Mark start/end while the video was playing marked the wrong point; playback now pauses (H-019).
- Dragging one handle over the other made an error message flash (H-019).
- "Mark end" without a marked start cut from 0:00 even when the start had been trimmed (H-019).

## [0.4.0] - 2026-12-05

### Added
- Built-in MCP server (`litegif mcp`) for AI assistants such as Claude Desktop and Claude Code: list monitors and windows, capture the screen, record and export GIFs with cuts and annotations or copy them to the clipboard, all local and offline (H-016).
- Bilingual static LiteGif website published with GitHub Pages.
- Global shortcuts to record with LiteGif in the background: `Alt+Shift+1` (area), `Alt+Shift+2` (foreground window) and `Alt+Shift+3` (full screen) on Windows and Linux X11, `⌃⇧1/2/3` on macOS; press again to stop and open the editor. Closing the window can keep LiteGif minimized, with a tray / menu bar icon (Windows/macOS) and the `--background` option (H-018).

### Changed
- About 2x smoother recording: frames are written to disk in parallel with capture, with fast compression (1080p from ~5 to ~10 frames per second on the reference laptop) (H-017).

## [0.3.0] - 2026-12-05

### Added
- Native installers and portable builds for Windows x64 (`setup.exe` without admin and `portable.zip`), Linux x64 (`.deb`, `.rpm`, `.AppImage` and `portable.tar.gz`) and macOS Apple Silicon and Intel (`.dmg` and `portable.zip`), with `SHA256SUMS.txt`, a bilingual installation guide and GitHub Actions CI/CD validating and packaging on the 3 systems (H-015).
- Native bilingual PT-BR/EN desktop GUI in Rust (`egui`/`eframe`): capture screen (selected area drawn over the frozen screen, specific window or full screen), recording bar, editor with a looping preview, timeline with cuts, annotations on the canvas and a quality panel with background generation, save and copy GIF; headless self-check `litegif --check [--portable]` (H-014).
- Native adapters for screen capture, window/monitor enumeration, permission checks and copying the `.gif` file to the clipboard on Windows x64, Linux (X11 and Wayland via XDG Desktop Portal + PipeWire) and macOS (ARM64 and Intel), with a `RecordingController` on a dedicated thread, deterministic recording and safe session disposal (H-013).
- Annotation renderer (`FrameRenderer`) with an embedded TrueType font, quality profiles (`Light`, `Balanced` and `High`), a streaming GIF89a engine with temporal deduplication and cooperative cancellation, and an export service (`ExportService`) with deterministic caching and atomic saving (H-012).
- Rust domain core (`litegif-core`) with persistent settings and portable mode (`portable.marker` / `--portable`), instant PT-BR/EN internationalization with a safe fallback, isolated temporary on-disk sessions protected against path traversal, a non-destructive timeline with undo/restore history and visual annotations (text, arrow and rectangle) with strict validation of finite ranges (H-011).

### Fixed
- LiteGif builds on Linux again with Rust 1.100 or newer (H-015).
- The app window now opens on graphics cards and drivers with OpenGL below 3.3 (e.g. Intel HD Graphics 3000 on Windows 10 and virtual machines) (B-016).
- Area selection shows up again and records the correct coordinates on screens scaled other than 100% (125%, 150%, Retina) and on old graphics cards (B-017).

## [0.2.0-python] - 2026-12-01

### Added
- Complete Windows packaging with an Inno Setup installer (`.exe`), a portable build (`.zip`), deterministic cross-platform icon generation (`.ico`, `.icns`, `.png`), automated silent-install verification and a `SHA256SUMS.txt` checksum file (H-009).

## [0.1.0] - 2026-11-29

### Added
- Instant interface language switching between Portuguese (Brazil) and English, with automatic system language detection and the preference saved between sessions (H-008).
- Choose the capture mode before recording: a free area drawn on screen, a specific open window or a whole monitor (H-001).
- Screen recording with a countdown, a visual recording indicator with the elapsed time, and the option to stop to edit or cancel, discarding the temporary files (H-002).
- Recording preview in the editor with play, pause, timeline navigation and the option to discard and go back to capture (H-003).
- Non-destructive cuts on the editor timeline: adjust the start and end of the recording, remove middle segments, undo cuts and restore the original recording (H-004).
- Simple annotations in the editor: add, move, edit color/text, set the time range and remove text, arrows and rectangles without changing the original recording (H-005).
- GIF quality choice (Light, Balanced and High), optional FPS and maximum-width settings, an estimate and the real size after generating the optimized file with cuts and annotations applied (H-006).
- Export the GIF to the chosen folder (remembering the last folder used) and copy the .gif file to the clipboard, ready to paste into chats, documents and e-mails (H-007).

### Fixed
- The app always opens with default settings even when the preferences file (config.json) is corrupted or invalid (B-001).
- Editor playback now pauses automatically when a frame fails to load from disk, showing an error without keeping the timer running (B-004).
- Selecting a segment on the timeline with Shift + drag keeps extending the range even if Shift is released before the mouse button (B-005).
- The annotation time fields (Start/End) reject non-finite values (such as inf, -inf, nan or extreme numbers) with a clear warning instead of an internal error (B-007).
- When an annotation gets an invalid time range, "Show on whole GIF" stays unchecked and the Start/End fields remain editable for an immediate fix (B-008).
- Editing cuts, annotations or quality options after generating the GIF now clears the previous result and shows "Estimated size" again until the next generation (B-012).
- Saving a GIF whose name contains a dot but no .gif extension (e.g. demo.v1) now appends .gif while keeping the full name (e.g. demo.v1.gif) (B-014).
