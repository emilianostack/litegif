# ADR-006: Light local quality gate and cross-platform packaging strategy

## Context

The project needs to:
1. Run the quality gate (`instalar`, `lint`, `teste`, `build`, `aceitacao`) quickly on a Dell XPS L502X laptop with 8 GB of RAM (Windows 10).
2. Ship native packages for **Windows x64**, **macOS Apple Silicon (ARM64)** and **macOS Intel (x86_64)** (RNF-01).
3. Respect the constraint, at the time, of not creating a remote repository or publishing without explicit authorization.

## Decision

Split the build process into two complementary levels:
1. **Gate verification build (`scripts/build_check.py`)**: runs on every `devtool portao --etapa dev|qa|release`. Compiles all bytecode (`compileall`), checks that resources are packaged (`locales/*.json`), verifies the package imports cleanly and smoke-tests the entry point (`python -m litegif --check`). Runs in < 3 seconds and uses very little RAM.
2. **Native release packaging (`packaging/litegif.spec` + `scripts/build_bundle.py` via PyInstaller)**:
   - **Windows x64**: run locally on the Windows machine after installing the light extra `pip install -e ".[packaging]"` (~3 MB), producing `dist/LiteGif/LiteGif.exe`.
   - **macOS ARM64 and Intel x86_64**: `PyInstaller` does not cross-compile from Windows to macOS (Mach-O binaries and the Tcl/Tk/CoreGraphics frameworks are macOS-native). The same `scripts/build_bundle.py` and `packaging/litegif.spec` produce `dist/LiteGif.app` natively when run on:
     - an Apple Silicon Mac (`arm64`) and an Intel Mac (`x86_64`) with the official Python 3.12 (Universal2), **or**
     - free CI runners (e.g. GitHub Actions `macos-14` for ARM64 and `macos-13`/`macos-15-intel` for Intel x86_64), if the user later authorizes a remote repository/CI.

## Alternatives considered

1. **Run PyInstaller on every `devtool portao --etapa dev`**: slow (~30–60 s) and heavy on disk/RAM for every small story on the 8 GB laptop. Rejected.
2. **Try an unofficial Windows -> macOS cross-compile**: fragile, does not produce a valid `.app` nor Tcl/Tk frameworks that can be ad-hoc signed for Apple Silicon. Rejected.

## Consequences

- **Positive**: an extremely fast development cycle and gate (< 5 s on the 8 GB XPS); a single packaging spec ready for Windows and macOS.
- **Negative / caveats**: the Release Engineer and the user know from the start that physically building the macOS `.app`/`.dmg` binaries (ARM64 and Intel) requires a macOS environment (local, or free CI after authorization).

> **Evolution (v0.2.0)**: see [ADR-007](007-instaladores-windows-macos-e-workflow-release.md) for the native installers (Inno Setup `.exe`, portable `.zip`, macOS `.dmg`), reproducible icons and the `.github/workflows/release-installers.yml` workflow. Evolved again in [ADR-010](010-instaladores-e-portables-quatro-plataformas.md) for the Rust edition.
