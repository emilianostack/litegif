use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use image::RgbaImage;
use litegif_core::errors::{LiteGifError, Result};
use litegif_core::models::CaptureRect;

use crate::payloads::{
    build_osascript_clipboard_args, filter_windows, normalize_monitors, normalize_windows,
    rect_intersection, stitch_monitors_region, validate_capture_rect,
};
use crate::{
    ClipboardAdapter, MonitorInfo, PermissionChecker, ScreenCapturer, WindowInfo, WindowProvider,
};

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

fn convert_xcap_image(img: xcap::image::RgbaImage) -> Result<RgbaImage> {
    let width = img.width();
    let height = img.height();
    RgbaImage::from_raw(width, height, img.into_raw()).ok_or_else(|| {
        LiteGifError::new(
            "error.capture.failed",
            "invalid RGBA frame buffer returned by macOS screen capturer",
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
pub struct MacOsScreenCapturer;

impl MacOsScreenCapturer {
    pub fn new() -> Self {
        Self
    }
}

impl ScreenCapturer for MacOsScreenCapturer {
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

        // `stitch_monitors_region` natively maps Retina physical pixel buffers (`img.width()` ==
        // `mon.width() * scale_factor`) back onto logical `CaptureRect` coordinates cleanly.
        stitch_monitors_region(rect, &captures)
    }
}

#[derive(Debug, Default)]
pub struct MacOsWindowProvider;

impl MacOsWindowProvider {
    pub fn new() -> Self {
        Self
    }
}

impl MacOsWindowProvider {
    /// `CGWindowListCopyWindowInfo` (used by xcap) reports windows front to back.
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

impl WindowProvider for MacOsWindowProvider {
    fn list_windows(&self) -> Result<Vec<WindowInfo>> {
        Ok(normalize_windows(self.enumerate()?))
    }

    fn list_windows_front_to_back(&self) -> Result<Vec<WindowInfo>> {
        Ok(filter_windows(self.enumerate()?))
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

#[derive(Debug, Clone, Copy)]
pub struct MacOsPermissionChecker {
    request_if_missing: bool,
}

impl Default for MacOsPermissionChecker {
    fn default() -> Self {
        Self::new()
    }
}

impl MacOsPermissionChecker {
    pub fn new() -> Self {
        Self {
            request_if_missing: true,
        }
    }

    pub fn preflight_only() -> Self {
        Self {
            request_if_missing: false,
        }
    }
}

impl PermissionChecker for MacOsPermissionChecker {
    fn has_screen_recording_permission(&self) -> bool {
        // SAFETY: CoreGraphics TCC permission functions take no arguments and return a plain bool
        // on both Apple Silicon (aarch64) and Intel (x86_64) macOS 10.15+.
        unsafe {
            if CGPreflightScreenCaptureAccess() {
                return true;
            }
            if self.request_if_missing {
                return CGRequestScreenCaptureAccess();
            }
            false
        }
    }
}

#[derive(Debug, Default)]
pub struct MacOsClipboardAdapter;

impl MacOsClipboardAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl ClipboardAdapter for MacOsClipboardAdapter {
    fn copy_gif_file(&self, gif_path: &Path) -> Result<()> {
        if !gif_path.is_file() {
            return Err(LiteGifError::new(
                "error.clipboard.failed",
                format!("GIF file does not exist: {}", gif_path.display()),
            ));
        }

        let abs_path = fs::canonicalize(gif_path)
            .map_err(|err| LiteGifError::new("error.clipboard.failed", err.to_string()))?;
        let args = build_osascript_clipboard_args(&abs_path);

        let output = Command::new("osascript")
            .args(&args)
            .stdin(Stdio::null())
            .output()
            .map_err(|err| LiteGifError::new("error.clipboard.failed", err.to_string()))?;

        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(LiteGifError::new(
                "error.clipboard.failed",
                format!("osascript failed ({}): {}", output.status, stderr.trim()),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_clipboard_rejects_missing_file_with_domain_error() {
        let adapter = MacOsClipboardAdapter::new();
        let err = adapter
            .copy_gif_file(Path::new("/nonexistent/litegif-missing-macos.gif"))
            .unwrap_err();
        assert_eq!(err.code(), "error.clipboard.failed");
    }

    #[test]
    fn macos_preflight_permission_call_does_not_panic() {
        let checker = MacOsPermissionChecker::preflight_only();
        let _ = checker.has_screen_recording_permission();
    }
}
