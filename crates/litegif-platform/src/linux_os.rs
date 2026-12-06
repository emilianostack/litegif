use std::env;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use image::RgbaImage;
use litegif_core::errors::{LiteGifError, Result};
use litegif_core::models::CaptureRect;

use crate::payloads::{
    build_gnome_copied_files_payload, build_uri_list_payload, filter_windows, normalize_monitors,
    normalize_windows, order_front_to_back, rect_intersection, stitch_monitors_region,
    validate_capture_rect,
};
use crate::{
    ClipboardAdapter, MonitorInfo, PermissionChecker, ScreenCapturer, WindowInfo, WindowProvider,
};

fn convert_xcap_image(img: xcap::image::RgbaImage) -> Result<RgbaImage> {
    let width = img.width();
    let height = img.height();
    RgbaImage::from_raw(width, height, img.into_raw()).ok_or_else(|| {
        LiteGifError::new(
            "error.capture.failed",
            "invalid RGBA frame buffer returned by Linux screen capturer",
        )
    })
}

fn monitor_info_from_xcap(mon: &xcap::Monitor) -> MonitorInfo {
    let scale = mon.scale_factor();
    let scale_milli = if scale.is_finite() && scale > 0.0 {
        (scale * 1000.0).round() as u32
    } else {
        1000
    };

    MonitorInfo {
        id: mon.id(),
        name: mon.name().to_string(),
        rect: CaptureRect {
            x: mon.x(),
            y: mon.y(),
            width: mon.width(),
            height: mon.height(),
        },
        is_primary: mon.is_primary(),
        scale_factor_milli: scale_milli.max(100),
    }
}

#[derive(Debug, Default)]
pub struct LinuxScreenCapturer;

impl LinuxScreenCapturer {
    pub fn new() -> Self {
        Self
    }
}

impl ScreenCapturer for LinuxScreenCapturer {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>> {
        let raw = xcap::Monitor::all()
            .map_err(|err| LiteGifError::new("error.capture.failed", err.to_string()))?;
        let mapped = raw.iter().map(monitor_info_from_xcap).collect();
        Ok(normalize_monitors(mapped))
    }

    fn capture_rect(&mut self, rect: CaptureRect) -> Result<RgbaImage> {
        validate_capture_rect(rect)?;
        let monitors = xcap::Monitor::all()
            .map_err(|err| LiteGifError::new("error.capture.failed", err.to_string()))?;

        let mut captures = Vec::new();
        for mon in &monitors {
            let info = monitor_info_from_xcap(mon);
            if rect_intersection(rect, info.rect).is_none() {
                continue;
            }
            let xcap_img = mon
                .capture_image()
                .map_err(|err| LiteGifError::new("error.capture.failed", err.to_string()))?;
            let img = convert_xcap_image(xcap_img)?;
            captures.push((info, img));
        }

        stitch_monitors_region(rect, &captures)
    }
}

#[derive(Debug, Default)]
pub struct LinuxWindowProvider;

impl LinuxWindowProvider {
    pub fn new() -> Self {
        Self
    }
}

/// H-023: client windows from bottom to top (`_NET_CLIENT_LIST_STACKING`), if the window manager
/// publishes it.
fn x11_stacking_order() -> Option<Vec<u32>> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};

    let (conn, screen_num) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen_num)?.root;
    let atom = conn
        .intern_atom(true, b"_NET_CLIENT_LIST_STACKING")
        .ok()?
        .reply()
        .ok()?
        .atom;
    if atom == 0 {
        return None;
    }
    let reply = conn
        .get_property(false, root, atom, AtomEnum::WINDOW, 0, u32::MAX / 4)
        .ok()?
        .reply()
        .ok()?;
    let order: Vec<u32> = reply.value32()?.collect();
    Some(order)
}

impl LinuxWindowProvider {
    fn enumerate(&self) -> Result<Vec<WindowInfo>> {
        let raw = xcap::Window::all()
            .map_err(|err| LiteGifError::new("error.capture.failed", err.to_string()))?;

        let candidates = raw
            .into_iter()
            .filter(|w| !w.is_minimized())
            .map(|w| WindowInfo {
                id: u64::from(w.id()),
                title: w.title().to_string(),
                rect: CaptureRect {
                    x: w.x(),
                    y: w.y(),
                    width: w.width(),
                    height: w.height(),
                },
            })
            .collect();

        Ok(candidates)
    }
}

impl WindowProvider for LinuxWindowProvider {
    fn list_windows(&self) -> Result<Vec<WindowInfo>> {
        Ok(normalize_windows(self.enumerate()?))
    }

    fn list_windows_front_to_back(&self) -> Result<Vec<WindowInfo>> {
        let windows = filter_windows(self.enumerate()?);
        Ok(match x11_stacking_order() {
            Some(order) => order_front_to_back(windows, &order),
            None => windows,
        })
    }

    fn window_rect(&self, window_id: u64) -> Result<CaptureRect> {
        let raw = xcap::Window::all()
            .map_err(|err| LiteGifError::new("error.capture.failed", err.to_string()))?;

        let target = raw
            .into_iter()
            .find(|w| u64::from(w.id()) == window_id && !w.is_minimized())
            .ok_or_else(|| {
                LiteGifError::new(
                    "error.capture.failed",
                    format!("window {window_id} is no longer visible"),
                )
            })?;

        validate_capture_rect(CaptureRect {
            x: target.x(),
            y: target.y(),
            width: target.width(),
            height: target.height(),
        })
    }
}

#[derive(Debug, Default)]
pub struct LinuxPermissionChecker;

impl LinuxPermissionChecker {
    pub fn new() -> Self {
        Self
    }
}

impl PermissionChecker for LinuxPermissionChecker {
    fn has_screen_recording_permission(&self) -> bool {
        true
    }
}

#[derive(Debug, Default)]
pub struct LinuxClipboardAdapter;

impl LinuxClipboardAdapter {
    pub fn new() -> Self {
        Self
    }
}

fn pipe_to_clipboard_tool(
    program: &str,
    args: &[&str],
    payload: &[u8],
) -> std::result::Result<(), String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("{program}: {err}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(payload)
            .map_err(|err| format!("{program} stdin write failed: {err}"))?;
    }

    let status = child
        .wait()
        .map_err(|err| format!("{program} wait failed: {err}"))?;

    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} exited with status {status}"))
    }
}

impl ClipboardAdapter for LinuxClipboardAdapter {
    fn copy_gif_file(&self, gif_path: &Path) -> Result<()> {
        if !gif_path.is_file() {
            return Err(LiteGifError::new(
                "error.clipboard.failed",
                format!("GIF file does not exist: {}", gif_path.display()),
            ));
        }

        let abs_path = fs::canonicalize(gif_path)
            .map_err(|err| LiteGifError::new("error.clipboard.failed", err.to_string()))?;

        let uri_list = build_uri_list_payload(&abs_path);
        let gnome_payload = build_gnome_copied_files_payload(&abs_path);
        let mut errors = Vec::new();

        let is_wayland = env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        if is_wayland {
            match pipe_to_clipboard_tool("wl-copy", &["--type", "text/uri-list"], &uri_list) {
                Ok(()) => return Ok(()),
                Err(err) => errors.push(err),
            }
        }

        if env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) || !is_wayland {
            // Populate GNOME/GTK file manager target on best-effort basis before standard URI list.
            let _ = pipe_to_clipboard_tool(
                "xclip",
                &[
                    "-selection",
                    "clipboard",
                    "-t",
                    "x-special/gnome-copied-files",
                    "-i",
                ],
                &gnome_payload,
            );

            match pipe_to_clipboard_tool(
                "xclip",
                &["-selection", "clipboard", "-t", "text/uri-list", "-i"],
                &uri_list,
            ) {
                Ok(()) => return Ok(()),
                Err(err) => errors.push(err),
            }

            match pipe_to_clipboard_tool("xsel", &["--clipboard", "--input"], &uri_list) {
                Ok(()) => return Ok(()),
                Err(err) => errors.push(err),
            }
        }

        Err(LiteGifError::new(
            "error.clipboard.failed",
            format!(
                "no working Linux clipboard tool available (install wl-copy for Wayland or xclip/xsel for X11): {}",
                errors.join("; ")
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_clipboard_rejects_missing_file_with_domain_error() {
        let adapter = LinuxClipboardAdapter::new();
        let err = adapter
            .copy_gif_file(Path::new("/nonexistent/litegif-missing-test.gif"))
            .unwrap_err();
        assert_eq!(err.code(), "error.clipboard.failed");
    }

    #[test]
    fn linux_permission_checker_returns_true() {
        let checker = LinuxPermissionChecker::new();
        assert!(checker.has_screen_recording_permission());
    }
}
