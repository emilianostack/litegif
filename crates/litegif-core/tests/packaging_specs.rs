//! H-015 T5: specification tests for installers, portables, CI/CD workflows and the install
//! guide. They read the repository files, so they run on every OS in the quality gate and catch
//! regressions in packaging metadata without building release artifacts.

use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("repository root")
}

fn read_raw(rel: &str) -> String {
    let path = repo_root().join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// Reads a text file normalizing CRLF (Windows checkouts) to LF.
fn read(rel: &str) -> String {
    read_raw(rel).replace(['\u{000D}'], "")
}

fn assert_contains_all(rel: &str, text: &str, needles: &[&str]) {
    for needle in needles {
        assert!(text.contains(needle), "{rel} must contain {needle:?}");
    }
}

#[test]
fn workspace_version_matches_core_version() {
    let cargo = read("Cargo.toml");
    let expected = format!("version = \"{}\"", litegif_core::VERSION);
    assert!(
        cargo.contains(&expected),
        "workspace version must match litegif_core::VERSION ({})",
        litegif_core::VERSION
    );
}

#[test]
fn windows_installer_is_per_user_bilingual_and_ships_the_rust_binary() {
    let rel = "packaging/windows/litegif.iss";
    let iss = read(rel);
    assert_contains_all(
        rel,
        &iss,
        &[
            "PrivilegesRequired=lowest",
            "ArchitecturesAllowed=x64compatible",
            "BrazilianPortuguese.isl",
            "compiler:Default.isl",
            "{app}\\litegif.exe",
            "{app}\\litegif.ico",
            "[UninstallDelete]",
        ],
    );
    assert!(
        !iss.contains("LiteGif.exe"),
        "{rel} must reference litegif.exe (Rust binary), not the legacy LiteGif.exe"
    );
    let script = read("scripts/package_windows.py");
    assert_contains_all(
        "scripts/package_windows.py",
        &script,
        &[
            "-windows-x64",
            "-setup",
            "-portable.zip",
            "write_portable_files",
        ],
    );
    let verify = read("scripts/verify_windows_installer.py");
    assert_contains_all(
        "scripts/verify_windows_installer.py",
        &verify,
        &[
            "/VERYSILENT",
            "/DIR=",
            "unins000.exe",
            "wait_for_clean_removal",
        ],
    );
}

#[test]
fn linux_desktop_entry_and_appimage_entry_point_are_valid() {
    let rel = "packaging/linux/litegif.desktop";
    let desktop = read(rel);
    assert!(desktop.starts_with("[Desktop Entry]"), "{rel} header");
    assert_contains_all(
        rel,
        &desktop,
        &[
            "Type=Application",
            "Name=LiteGif",
            "Exec=litegif",
            "Icon=litegif",
            "Terminal=false",
            "Comment[pt_BR]=",
        ],
    );
    let apprun = read_raw("packaging/linux/AppRun");
    assert!(apprun.starts_with("#!/bin/sh"), "AppRun shebang");
    assert!(
        apprun.contains("usr/bin/litegif"),
        "AppRun must exec usr/bin/litegif"
    );
    assert!(!apprun.contains('\r'), "AppRun must use LF line endings");

    let script = read("scripts/package_linux.py");
    assert_contains_all(
        "scripts/package_linux.py",
        &script,
        &[
            ".deb",
            ".rpm",
            ".AppImage",
            "-portable.tar.gz",
            "usr/bin/litegif",
        ],
    );
}

#[test]
fn macos_info_plist_declares_screen_capture_and_bundle_metadata() {
    let rel = "packaging/macos/Info.plist";
    let plist = read(rel);
    assert_contains_all(
        rel,
        &plist,
        &[
            "<key>CFBundleExecutable</key>\n\t<string>litegif</string>",
            "<key>CFBundleIdentifier</key>",
            "<key>CFBundleShortVersionString</key>\n\t<string>@VERSION@</string>",
            "<key>NSScreenCaptureUsageDescription</key>",
            "<key>NSHighResolutionCapable</key>\n\t<true/>",
            "<key>CFBundleIconFile</key>\n\t<string>litegif</string>",
        ],
    );
    let script = read("scripts/package_macos.py");
    assert_contains_all(
        "scripts/package_macos.py",
        &script,
        &[
            "aarch64-apple-darwin",
            "x86_64-apple-darwin",
            "codesign",
            "hdiutil",
            "/Applications",
            "-portable.zip",
        ],
    );
}

#[test]
fn bundled_icons_exist_for_all_platforms() {
    let root = repo_root().join("packaging/assets");
    for (name, magic) in [
        ("litegif.png", &b"\x89PNG"[..]),
        ("litegif.ico", &b"\x00\x00\x01\x00"[..]),
        ("litegif.icns", &b"icns"[..]),
    ] {
        let bytes = fs::read(root.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(bytes.starts_with(magic), "{name} has an unexpected header");
    }
}

#[test]
fn ci_workflow_validates_fmt_clippy_tests_and_check_on_three_oses() {
    let rel = ".github/workflows/ci.yml";
    let ci = read(rel);
    assert_contains_all(
        rel,
        &ci,
        &[
            "pull_request",
            "ubuntu-22.04",
            "windows-latest",
            "macos-14",
            "cargo fmt --all -- --check",
            "-D warnings",
            "cargo test --workspace",
            "litegif --check",
        ],
    );
}

#[test]
fn release_workflow_builds_four_targets_and_publishes_checksums() {
    let rel = ".github/workflows/release.yml";
    let release = read(rel);
    assert_contains_all(
        rel,
        &release,
        &[
            "tags: [\"v*\"]",
            "workflow_dispatch",
            "scripts/package_windows.py",
            "scripts/package_linux.py --require-all",
            "scripts/package_macos.py --arch",
            "arch: [arm64, x64]",
            "SHA256SUMS.txt",
            "softprops/action-gh-release",
            "contents: write",
        ],
    );
}

#[test]
fn install_guide_is_bilingual_and_covers_warnings_and_checksums() {
    let rel = "docs/instalacao.md";
    let guide = read(rel);
    assert_contains_all(
        rel,
        &guide,
        &[
            "## Portugues (Brasil)",
            "## English",
            "SmartScreen",
            "Gatekeeper",
            "Gravacao de Tela",
            "Screen Recording",
            "portable.marker",
            "SHA256SUMS.txt",
            "X11",
            "Wayland",
            "litegif --check",
        ],
    );
    for artifact in [
        "-windows-x64-setup.exe",
        "-windows-x64-portable.zip",
        "-linux-x64.deb",
        "-linux-x64.rpm",
        "-linux-x64.AppImage",
        "-linux-x64-portable.tar.gz",
        "-macos-arm64.dmg",
        "-macos-x64.dmg",
        "-macos-arm64-portable.zip",
        "-macos-x64-portable.zip",
    ] {
        assert!(guide.contains(artifact), "{rel} must list {artifact}");
    }
}
