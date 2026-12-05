# ADR-010: Native installers, portable builds and CI/CD on the four platforms

## Context

Requirements RF-11, RF-12, RNF-01, RNF-02 and RNF-07 call for **LiteGif v0.3.0** to ship both as a **native installer** and as a **portable build** with real settings isolation (`portable.marker` -> `data/config.json`) for all 4 supported platforms/architectures, at zero cost (no paid certificates) and keeping the local quality gate light on the 8 GB RAM machine.

## Decision

1. **Official release artifact matrix (`dist/release/`)**:

| Platform / Rust target | Native installer | Portable build (no installation) |
| --- | --- | --- |
| Windows x64 (`x86_64-pc-windows-gnu` / `msvc`) | `LiteGif-<ver>-windows-x64-setup.exe` (Inno Setup 6, `PrivilegesRequired=lowest`, PT-BR/EN, Start menu + clean uninstaller) | `LiteGif-<ver>-windows-x64-portable.zip` (`litegif.exe` + `portable.marker` + `README-PORTABLE.txt`) |
| Linux x64 (`x86_64-unknown-linux-gnu`) | `LiteGif-<ver>-linux-x64.deb` and `LiteGif-<ver>-linux-x64.rpm` (`/usr/bin/litegif` binary, `litegif.desktop` and PNG icon) | `LiteGif-<ver>-linux-x64.AppImage` and `LiteGif-<ver>-linux-x64-portable.tar.gz` (`litegif` + `portable.marker`) |
| macOS Apple Silicon (`aarch64-apple-darwin`) | `LiteGif-<ver>-macos-arm64.dmg` (`LiteGif.app` + `/Applications` symlink, `Info.plist` with `NSScreenCaptureUsageDescription`) | `LiteGif-<ver>-macos-arm64-portable.zip` (self-contained `LiteGif.app` + `portable.marker`) |
| macOS Intel (`x86_64-apple-darwin`) | `LiteGif-<ver>-macos-x64.dmg` (`LiteGif.app` + `/Applications` symlink, `Info.plist` with `NSScreenCaptureUsageDescription`) | `LiteGif-<ver>-macos-x64-portable.zip` (self-contained `LiteGif.app` + `portable.marker`) |

2. **Portable mode with real isolation (RNF-07)**:
   - `SettingsStore::resolve` detects `--portable` or a `portable.marker` file in the executable's folder (or next to the `.app` / `$APPIMAGE` for the Linux AppImage) and writes only to `./data/config.json`, never touching `%APPDATA%`, `~/.config` or `~/Library/Application Support`.
3. **Modular Python stdlib scripts (`scripts/`) and silent verification**:
   - `scripts/cargo_gate.py`: light gate for `dev` and `qa` (`CARGO_BUILD_JOBS=4`, `fmt`, `clippy -D warnings`, `cargo test`, `cargo build` + `litegif --check`).
   - `scripts/package_windows.py` + `scripts/verify_windows_installer.py`: builds `--release`, produces `portable.zip` and `setup.exe` via Inno Setup (`packaging/windows/litegif.iss`), installs silently into a temporary folder (`/VERYSILENT /DIR=<tmp>`), checks `litegif.exe --check` and uninstalls without leaving orphaned files.
   - `scripts/package_linux.py`: assembles an FHS tree + `packaging/linux/litegif.desktop` and produces `.deb` (`dpkg-deb`), `.rpm` (`rpmbuild` / standard CI packager), `portable.tar.gz` and `.AppImage` (`AppRun` + `appimagetool`).
   - `scripts/package_macos.py`: assembles `LiteGif.app` (`Contents/MacOS/litegif`, `Contents/Resources/litegif.icns`, `Contents/Info.plist`), applies an ad-hoc signature (`codesign --force --deep -s -`) for Apple Silicon compatibility, and produces a `.dmg` (`hdiutil UDZO`) and `portable.zip`.
   - `scripts/checksums.py`: generates and verifies a consolidated `SHA256SUMS.txt` for every artifact.
4. **CI/CD automation on GitHub Actions (`.github/workflows/`)**:
   - `ci.yml`: runs on `push` and `pull_request`, executing `fmt`, `clippy -D warnings`, `cargo test` and `litegif --check` on Linux (`ubuntu-latest`), Windows (`windows-latest`) and macOS (originally `macos-14`; now `macos-15`).
   - `release.yml`: runs on `v*` tags and `workflow_dispatch`, building the 4 targets (`ubuntu-22.04` for wider glibc compatibility on Linux, `windows-latest` for Windows x64, a macOS runner for `aarch64-apple-darwin` and cross-target/runner for `x86_64-apple-darwin`), producing every installer + portable build + `SHA256SUMS.txt` and publishing them to the GitHub Release.

## Alternatives considered

1. **Ship only standalone binaries without installers (`.deb`/`.rpm`/`.exe`/`.dmg`)**: makes system menu integration, icons and uninstalling harder for non-technical users. Rejected (contradicts RF-11).
2. **Ship only installers without portable builds**: prevents immediate use on locked-down corporate machines or from a USB stick without touching system folders. Rejected (contradicts RF-12 and RNF-07).
3. **Run `--release` LTO builds and packagers inside `devtool portao --etapa dev`**: would make every development cycle slow and RAM-heavy on the 8 GB machine. Rejected.

## Consequences

- **Positive**: full native-installation and portable coverage on the 4 targets; verifiable SHA-256 checksums; a fast, safe development gate within 8 GB of RAM; automated publishing via GitHub Actions.
- **Negative / caveats**: without paid EV / Apple Developer ID certificates, the first launch shows a SmartScreen (Windows) or Gatekeeper (macOS) warning, documented step by step in EN and PT-BR in `docs/instalacao.md`.
