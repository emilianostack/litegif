# Requirements: LiteGif (Rust cross-platform edition)

> Requirement IDs keep their original prefixes (`RF` = functional, `RNF` = non-functional) because
> the backlog and the ADRs refer to them.

## Functional requirements

| ID | Requirement | Priority | Stories |
| --- | --- | --- | --- |
| RF-01 | Let the user pick the recording mode: a selected screen area, a specific window or the full screen (choosing the monitor when there is more than one) on Linux, Windows and macOS. | Must | H-013, H-014 |
| RF-02 | Let the user start recording after a short countdown (3 s), follow the elapsed time, stop to go to the editor or cancel, deleting the temporary files immediately. | Must | H-013, H-014 |
| RF-03 | Open the finished recording in a native editing screen with a looping preview (play/pause), an interactive timeline and an option to discard (with confirmation) and record again. | Must | H-011, H-014 |
| RF-04 | Allow non-destructive cuts: adjust the start and end (trim) and remove multiple middle segments, with step-by-step undo and restore original before exporting. | Must | H-011, H-014, H-019 |
| RF-05 | Allow adding, moving, resizing, editing and removing simple annotations over the recording — text, arrow and highlight rectangle — in 6 colors, shown for a time range or for the whole GIF. | Must | H-011, H-012, H-014, H-019 |
| RF-06 | Let the user control GIF quality and size with simple profiles (Light, Balanced, High) and optional FPS (`5, 8, 10, 12, 15`) and scale (`50%, 75%, 100%`) overrides, showing the estimated size or the actual generated size with a progress bar and cancellation. | Must | H-012, H-014 |
| RF-07 | Let the user save the final GIF to a chosen folder and name (remembering the last folder and keeping intermediate dots in the name) and copy the GIF file to the system clipboard on Windows (`CF_HDROP`), macOS (`POSIX file`) and Linux (`text/uri-list` / GNOME/KDE). | Must | H-012, H-013, H-014 |
| RF-08 | Provide the whole interface in Portuguese (Brazil) and English, starting in the system language (falling back to English), with an immediate live manual switch persisted between sessions. | Must | H-011, H-014 |
| RF-09 | Pause and resume an ongoing recording and use global keyboard shortcuts to start/stop. | Should | H-018 (global shortcuts) |
| RF-10 | Post-recording crop, speed adjustment, mouse click highlighting, blur tool and MP4/WebM export. | Not now | — |
| RF-11 | Provide **native installers** for Linux (`.deb` and `.rpm`), Windows x64 (`setup.exe` via Inno Setup, no admin required) and macOS (`.dmg` for Apple Silicon `arm64` and Intel `x86_64`). | Must | H-015 |
| RF-12 | Provide **portable builds** for Linux (`.AppImage` and `portable.tar.gz`), Windows x64 (`portable.zip` with a single executable and `portable.marker` keeping settings locally) and macOS (`arm64` and `x86_64` `portable.zip` with a self-contained `LiteGif.app`), built automatically in CI (GitHub Actions) with `SHA256SUMS.txt`. | Must | H-011, H-015 |

## Non-functional requirements

| ID | Requirement | How to measure |
| --- | --- | --- |
| RNF-01 | 100% native Rust rewrite, cross-platform: Linux (`x86_64`), Windows (`x86_64`), macOS ARM64 (`aarch64-apple-darwin`) and macOS Intel (`x86_64-apple-darwin`). | The Cargo workspace builds without warnings (`clippy -D warnings`) and the CI pipeline produces valid installers and portable packages for the 4 targets. |
| RNF-02 | 100% offline operation, no account and no external runtime (no Python, Node, Electron or external FFmpeg). | The Rust binary runs `--check` and the full flow disconnected from the network, without any installed interpreter. |
| RNF-03 | Lightweight GIF output: effective size optimization while keeping screen interfaces readable. | An automated test on a reference recording shows the `Light` profile produces a valid GIF89a file `<= 50%` the size of the `High` profile. |
| RNF-04 | Low memory and disk use: recorded frames kept in a temporary on-disk session (`litegif-session-*`), a small LRU cache in the player and guaranteed cleanup. | Startup `< 1 s` on the reference machine (8 GB RAM); zero orphaned temporary folders after cancelling, discarding or restarting the app. |
| RNF-05 | Clear, resilient handling of permissions, disk errors and corrupted settings (including non-regression of `B-001` to `B-015`). | An automated suite of unit and acceptance tests covers every error and edge case without panics (`unwrap` forbidden on user I/O). |
| RNF-06 | Complete internationalization coverage in Portuguese (Brazil) and English. | An automated test checks 100% key parity and matching `{...}` placeholders between `pt-BR.json` and `en.json`. |
| RNF-07 | Real isolation in portable mode. | When `portable.marker` sits next to the binary (or `--portable` is passed), `config.json` is written to the local `data/config.json` subfolder without creating files in `%APPDATA%`, `~/.config` or `~/Library`. |

## Open questions

None — the scope of the Rust rewrite, keeping the Python version on `legacy/python-v0.2`, installing the GNU toolchain and publishing on GitHub were approved by the user on 2026-12-01.
