# Product vision: LiteGif

## Problem

People who need to show how a screen works or record a quick example as a GIF — on Linux, Windows or macOS — cannot easily find a native app that is light, fast and simple to use, that allows basic edits (such as cuts and annotations) and produces truly lightweight GIF files, available both with a traditional installer and as a portable build (no installation), without requiring accounts, internet or heavy tools.

## Who it is for

Users of **Linux (x64)**, **Windows (x64)** and **macOS (Apple Silicon ARM64 and Intel x86_64)** computers in general use — product, support, engineering and education professionals, or everyday users — who record their screen to explain a flow or quickly demonstrate an example.

## Goal and expected outcome

Rewrite and evolve **LiteGif** entirely in **Rust**, delivering a native cross-platform desktop app that is ultra-light (a single compiled binary, no external runtime), 100% offline and account-free, available in Portuguese (Brazil) and English, focused on recording the screen, editing without fuss (cuts, quality and annotations) and producing lightweight GIFs ready to save to a file or copy straight into other apps — with **native installers and portable builds** for every supported platform.

How we will know it worked:
- The user records a screen (selected area, window or whole monitor), makes cuts, adds simple annotations, picks the quality and saves or copies the GIF in a few steps, with no prior setup.
- The app runs 100% natively in Rust, offline and without an account, on **Linux (x64)**, **Windows (x64)**, **macOS ARM64** and **macOS Intel (x86_64)**.
- Each platform has a **native installer** (`.exe` on Windows, `.deb`/`.rpm` on Linux, `.dmg` on macOS ARM/Intel) and a **portable build** (`.zip` with portable mode on Windows, `.AppImage` + `.tar.gz` on Linux, `.zip` with a self-contained `.app` on macOS ARM/Intel).
- The quality profiles produce demonstrably light GIF files while keeping the recorded screen readable, with native Rust encoding speed.

## Out of scope

Explicitly out of this version:
- Audio or microphone recording (the GIF format does not support audio).
- Webcam recording (picture-in-picture).
- User accounts, login, cloud, hosted links or online telemetry.
- Exporting to other video/image formats (MP4, WebM, APNG).
- Advanced editing: post-recording crop, per-segment speed control, automatic click/key highlighting, blur/redaction and complex animation layers.

## Constraints (schedule, platform, budget, technology)

- **Required language**: **Rust** (a native compiled workspace, replacing the legacy Python implementation preserved on the `legacy/python-v0.2` branch / `v0.2.0-python` tag).
- **Platforms and architectures**: Linux (`x86_64`), Windows (`x86_64`), macOS Apple Silicon (`aarch64-apple-darwin`) and macOS Intel (`x86_64-apple-darwin`).
- **Distribution**: native installers **and** portable builds for all 4 platforms/architectures, automated with GitHub Actions.
- **Operation**: 100% offline, no account and no data sent anywhere.
- **Languages**: Portuguese (Brazil) and English, switchable live in the interface.
- **Budget**: no mandatory paid services or certificates.
- **Team environment**: Dell XPS L502X laptop with 8 GB of RAM (local builds and agents run sequentially to save memory).
- **Publishing and Git**: authorized sync with the official repository `https://github.com/emilianostack/litegif.git` (no `push --force` on `main`).

## Glossary

- **Selected area (region)**: a free rectangle the user selects on screen before recording.
- **Cut (trim and segment removal)**: removing the start/end of the recording or one or more segments in the middle before exporting the GIF.
- **Annotation**: a simple visual element (text, arrow or highlight rectangle) shown over the recording for a time range or for the whole GIF.
- **Quality profile**: a simple preset (Light, Balanced, High) combining resolution, frames per second and color optimization/deduplication to control the final GIF size.
- **Portable mode**: running the app directly without installing it, storing preferences (`config.json`) locally when a portable marker (`portable.marker`) sits next to the executable.
