# ADR-007: Native Windows/macOS installers, reproducible icons and release CI (v0.2.0)

## Context

With the v0.1.0 MVP delivered, requirement RF-11 (stories `H-009` and `H-010`, approved by the user on 2026-11-29) calls for shipping LiteGif as installable apps that do not need Python on the end-user machine:
- **Windows x64**: an `.exe` installer (Inno Setup, per user, bilingual PT-BR/EN, Start menu shortcut, clean uninstaller) and a portable `.zip`, built and verified locally on this Windows PC.
- **macOS (Apple Silicon ARM64 and Intel x86_64)**: an `.app` bundle with a complete `Info.plist` and a `.dmg` image to drag into `/Applications`, plus a GitHub Actions workflow to build and package Windows and macOS automatically.
- **Constraints**: zero cost (no paid code signing in v0.2.0), keep the local quality gate fast (< 5 s on the 8 GB Dell XPS) and no opaque icon binaries without a source.

## Decision

1. **Icons reproducible from code (`scripts/generate_icons.py`)**:
   - Generate `packaging/assets/litegif.png` (1024x1024), `packaging/assets/litegif.ico` (multi-resolution: 16, 24, 32, 48, 64, 128, 256 px) and `packaging/assets/litegif.icns` deterministically with Pillow, without an external graphics editor or opaque binaries.
2. **Windows x64 packaging (`H-009`)**:
   - **Bundle**: `PyInstaller` (the `.[packaging]` extra in `.venv`) using `packaging/litegif.spec` with the `.ico` icon, the version read from `litegif.__version__` and the `pt-BR.json`/`en.json` translations embedded. Validated right away with a `LiteGif.exe --check` smoke test in an isolated Python environment.
   - **Inno Setup installer (`packaging/windows/litegif.iss`)**:
     - `PrivilegesRequired=lowest` (installs to `{autopf}\LiteGif` per user, no UAC/administrator).
     - `BrazilianPortuguese` and `English` languages.
     - Start menu shortcut (`{autoprograms}\LiteGif`), optional Desktop shortcut (unchecked by default) and a clean uninstaller (`unins000.exe`).
   - **Portable package**: `LiteGif-<version>-windows-x64-portable.zip` built with `zipfile` (stdlib) from `dist/LiteGif/`.
   - **Integrity**: `scripts/checksums.py` writes `dist/release/SHA256SUMS.txt`.
   - **Automated local verification**: `scripts/verify_windows_installer.py` runs a silent install (`/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR=<tmp>`), checks `<tmp>\LiteGif.exe --check`, runs a silent uninstall (`unins000.exe /VERYSILENT`) and proves no orphaned files remain.
3. **macOS packaging and cross-platform CI (`H-010`)**:
   - **`.app` + `.dmg` bundle (`scripts/build_macos_dmg.py`)**: `packaging/litegif.spec` embeds `litegif.icns`, `CFBundleShortVersionString`, `CFBundleVersion`, `NSHighResolutionCapable=True` and `NSScreenCaptureUsageDescription`. The script stages `LiteGif.app` with an `Applications -> /Applications` symlink and produces `LiteGif-<version>-macos-<arch>.dmg` via `hdiutil create -format UDZO` (`arm64` and `x86_64`), with `SHA256SUMS.txt`.
   - **GitHub Actions workflow (`.github/workflows/release-installers.yml`)**: triggered by `workflow_dispatch` and `v*` tags, running isolated jobs (`windows-latest` for the x64 `.exe` + `.zip`; a macOS matrix with `macos-14` for `arm64` and an Intel runner `macos-13`/`macos-15-intel` for `x86_64`) and collecting the 4 artifacts + `SHA256SUMS.txt`.
   - **Guide without paid signing (`docs/instalacao.md`)**: clear PT-BR and EN instructions for SmartScreen (Windows), Gatekeeper and the Screen Recording permission (macOS), SHA-256 verification and building the `.dmg` locally on a Mac.
4. **Light quality gate preserved**:
   - `equipe/projeto.json` keeps `lint` (`ruff`), `teste` (`pytest`), `build` (`scripts/build_check.py`) and `aceitacao` light (< 5 s on the 8 GB XPS).
   - The `pytest` tests validate `generate_icons.py`, `checksums.py`, the `.iss` template, the `Info.plist` block, the workflow YAML structure and `.zip` packaging in `tmp_path`, without running PyInstaller/Inno Setup on every gate run.

## Alternatives considered

1. **NSIS or WiX Toolset on Windows**: more verbose (WiX needs an extra .NET/SDK; NSIS syntax is less readable than Inno Setup for bilingual PT-BR/EN and per-user installs). Rejected in favor of Inno Setup 6 (free, light and already approved by the user).
2. **Paid code signing (EV Code Signing / Apple Developer ID)**: requires a paid yearly investment, outside the v0.2.0 budget. Replaced by SHA-256 checksums and clear PT-BR/EN first-launch documentation.
3. **Run PyInstaller and Inno Setup inside `devtool portao --etapa dev`**: would make every dev/QA round slow (1–3 min) and heavy on disk/RAM on the 8 GB laptop. Rejected.

## Consequences

- **Positive**: one-click install on Windows without admin and drag-and-drop on macOS; 100% free and reproducible; the development gate stays fast (< 5 s); a workflow ready to build the 4 artifacts as soon as the user authorizes a remote repository/release.
- **Negative / caveats**: without a paid certificate, Windows SmartScreen and macOS Gatekeeper show a warning on first launch (mitigated by `docs/instalacao.md` and `SHA256SUMS.txt`); Intel macOS runners on GitHub Actions have a deprecation cycle (`macos-13` -> `macos-15-intel`) that must be checked/adjusted when CI is enabled.

> Expanded to 4 platforms + portable builds in [ADR-010](010-instaladores-e-portables-quatro-plataformas.md).
