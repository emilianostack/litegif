# LiteGif

**English** · [Português (Brasil)](README.pt-BR.md)

**Website: [emilianostack.github.io/litegif](https://emilianostack.github.io/litegif/)** · [User manual](https://emilianostack.github.io/litegif/manual.html) · [Releases](https://github.com/emilianostack/litegif/releases)

A native, ultra-light, free and **100% offline** desktop app written in **Rust** to record your screen (a selected area, a window or a whole monitor), make non-destructive cuts, add simple annotations (text, arrow and rectangle) and export truly lightweight GIFs — with **native installers and portable builds** for **Linux (x64)**, **Windows (x64)**, **macOS Apple Silicon (ARM64)** and **macOS Intel (x86_64)**.

> The legacy Python implementation (`v0.2.0`) is preserved on the `legacy/python-v0.2` branch (tag `v0.2.0-python`).

## Features

- **Flexible capture**: selected area (drawn over a frozen screen), a specific window or the full screen — multi-monitor and HiDPI aware.
- **Fast, non-destructive editing**: trim the start and end with the green handles, drag across the timeline to remove a middle segment and click a removed segment to bring it back; Undo and Restore original.
- **Built-in annotations**: outlined, readable text, arrows and rectangles in 6 colors, drawn directly on the image and shown for a time range or the whole GIF.
- **Truly light GIFs**: **Light**, **Balanced** and **High** profiles with adaptive quantization, temporal deduplication and a size estimate before exporting.
- **Save or copy the GIF file**: save to disk or put the `.gif` file straight on the system clipboard (`Ctrl+V` / `Cmd+V`).
- **Global shortcuts and background mode**: `Ctrl+Shift+F1/F2/F3` (macOS `⌃⌥1/2/3`) record an area, a window or the full screen while LiteGif is minimized; press again to stop and open the editor ([docs/atalhos.md](docs/atalhos.md)).
- **Recording frame**: a "● REC" frame marks the area being recorded on screen and never shows up in the GIF (Windows, macOS and Linux X11).
- **AI integration (MCP)**: `litegif mcp` exposes tools so Claude Desktop, Claude Code and other MCP clients can list windows, see the screen, record and export GIFs ([docs/mcp.md](docs/mcp.md)).
- **Bilingual at runtime**: English and Portuguese (Brazil) built into a single binary.
- **Installed or portable**: native installers (`.exe`, `.deb`, `.rpm`, `.dmg`) and portable packages (`.zip`, `.AppImage`, `.tar.gz`) where `portable.marker` keeps settings in `./data/config.json`.

## Download and install

Get the installer or the portable build for your platform (Windows x64, Linux x64, macOS Apple Silicon or Intel) from the [website](https://emilianostack.github.io/litegif/) or the [Releases](https://github.com/emilianostack/litegif/releases) page, and check it against `SHA256SUMS.txt`. Step-by-step instructions in English and Portuguese — including the SmartScreen/Gatekeeper warnings and the macOS Screen Recording permission — are in [docs/instalacao.md](docs/instalacao.md) and in the [user manual](https://emilianostack.github.io/litegif/manual.html).

On macOS, the easiest way is the Terminal installer (it avoids the Gatekeeper block on apps without a paid Apple certificate):

```sh
curl -fsSL https://emilianostack.github.io/litegif/install.sh | bash
```

## Command line

| Command | What it does |
| --- | --- |
| `litegif` | Opens the app. |
| `litegif --background` | Starts minimized with the global shortcuts active. |
| `litegif --portable` | Keeps settings in `./data/config.json` next to the executable. |
| `litegif --check [--portable]` | Headless self-check (prints `LiteGif <version> check OK`). |
| `litegif --version` | Prints the version. |
| `litegif mcp` | Starts the MCP server over stdio for AI assistants. |
| `litegif --mcp-config` | Prints the ready-made Claude Desktop config and Claude Code command for this executable. |

## Rust workspace layout

- `crates/litegif-core`: pure domain core (settings, portable mode, PT-BR/EN i18n, on-disk sessions, timeline, annotations, renderer and GIF89a encoder).
- `crates/litegif-platform`: native capture, window, permission and clipboard adapters per OS (Windows Win32/GDI, Linux X11/Wayland, macOS CoreGraphics), plus the recording frame.
- `crates/litegif-app`: the `litegif` desktop executable (`eframe`/`egui`, global shortcuts, tray, MCP server and headless `--check`).

## Build, test and run

Development requirements: **Rust** (`rustup` stable, `rustc >= 1.81`) and **Python 3** (standard library only, used by the gate and packaging helper scripts).

```powershell
# Run the desktop app
cargo run -p litegif-app --bin litegif

# Quick headless check (also in portable mode)
cargo run -p litegif-app --bin litegif -- --check --portable

# Quality gate steps (with CARGO_BUILD_JOBS=4)
python scripts/cargo_gate.py instalar
python scripts/cargo_gate.py lint
python scripts/cargo_gate.py teste
python scripts/cargo_gate.py build
python scripts/cargo_gate.py aceitacao
```

## Packaging (installers + portable builds)

```powershell
python scripts/package_windows.py               # Windows: setup.exe (Inno Setup 6) + portable.zip, with silent verification
python3 scripts/package_linux.py                # Linux: .deb, .rpm, .AppImage and portable.tar.gz
python3 scripts/package_macos.py --arch arm64   # macOS: .dmg + portable.zip (use --arch x64 for Intel)
```

Artifacts are written to `dist/release/`. On GitHub Actions, `.github/workflows/ci.yml` validates every push/PR on Linux, Windows and macOS, and `.github/workflows/release.yml` builds and publishes every package when a `v*` tag is pushed.

## Documentation

User-facing guides are bilingual (English first, then Portuguese); project documents are in English.

- [User manual (website, EN/PT-BR)](https://emilianostack.github.io/litegif/manual.html)
- [Installation (EN/PT-BR)](docs/instalacao.md)
- [Global shortcuts and background mode (EN/PT-BR)](docs/atalhos.md)
- [MCP server for AI assistants (EN/PT-BR)](docs/mcp.md)
- [Product vision](docs/visao.md) · [Requirements](docs/requisitos.md) · [Architecture](docs/arquitetura.md)
- [Architecture decision records (ADRs)](docs/decisoes/README.md) · [Website and free domain](docs/site.md)

## License

MIT
