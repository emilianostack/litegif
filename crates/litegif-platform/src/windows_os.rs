use std::ffi::c_void;
use std::fs;
use std::mem;
use std::path::{Path, PathBuf};
use std::ptr;
use std::thread;
use std::time::Duration;

use image::RgbaImage;
use litegif_core::errors::{LiteGifError, Result};
use litegif_core::models::CaptureRect;
use windows_sys::Win32::Foundation;
use windows_sys::Win32::Graphics::{Dwm, Gdi};
use windows_sys::Win32::System::{DataExchange, Memory};
use windows_sys::Win32::UI::{HiDpi, WindowsAndMessaging};

use crate::payloads::{
    build_dropfiles_utf16le, filter_windows, is_ignored_window_title, normalize_monitors,
    normalize_windows, strip_windows_verbatim_prefix, validate_capture_rect,
};
use crate::{
    ClipboardAdapter, MonitorInfo, PermissionChecker, ScreenCapturer, WindowInfo, WindowProvider,
};

const CF_HDROP_FORMAT: u32 = 15;
const OPEN_CLIPBOARD_MAX_ATTEMPTS: usize = 3;
const OPEN_CLIPBOARD_RETRY_MS: u64 = 20;

/// Enables Per-Monitor V2 DPI awareness on Windows 10+ with fallback to system DPI awareness.
pub fn enable_windows_dpi_awareness() {
    // SAFETY: Win32 process DPI awareness calls are safe at process startup and benign if already set.
    unsafe {
        let ok =
            HiDpi::SetProcessDpiAwarenessContext(HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if ok == 0 {
            let _ = WindowsAndMessaging::SetProcessDPIAware();
        }
    }
}

struct ScreenDcGuard(Gdi::HDC);

impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Releases the desktop DC acquired from GetDC(NULL).
            unsafe {
                let _ = Gdi::ReleaseDC(ptr::null_mut(), self.0);
            }
        }
    }
}

struct MemoryDcGuard(Gdi::HDC);

impl Drop for MemoryDcGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Deletes memory DC created by CreateCompatibleDC.
            unsafe {
                let _ = Gdi::DeleteDC(self.0);
            }
        }
    }
}

struct BitmapGuard(Gdi::HBITMAP);

impl Drop for BitmapGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Deletes GDI bitmap created by CreateCompatibleBitmap.
            unsafe {
                let _ = Gdi::DeleteObject(self.0 as Gdi::HGDIOBJ);
            }
        }
    }
}

struct SelectedObjectGuard {
    hdc: Gdi::HDC,
    previous: Gdi::HGDIOBJ,
}

impl Drop for SelectedObjectGuard {
    fn drop(&mut self) {
        if !self.hdc.is_null() && !self.previous.is_null() {
            // SAFETY: Restores original GDI object into memory DC before bitmap/DC destruction.
            unsafe {
                let _ = Gdi::SelectObject(self.hdc, self.previous);
            }
        }
    }
}

struct GlobalMemGuard {
    hmem: Foundation::HGLOBAL,
    owned: bool,
}

impl GlobalMemGuard {
    fn disarm(&mut self) {
        self.owned = false;
    }
}

impl Drop for GlobalMemGuard {
    fn drop(&mut self) {
        if self.owned && !self.hmem.is_null() {
            // SAFETY: Frees HGLOBAL only when ownership was NOT transferred to SetClipboardData.
            unsafe {
                let _ = Foundation::GlobalFree(self.hmem);
            }
        }
    }
}

struct ClipboardOpenGuard;

impl Drop for ClipboardOpenGuard {
    fn drop(&mut self) {
        // SAFETY: Balances a successful OpenClipboard call.
        unsafe {
            let _ = DataExchange::CloseClipboard();
        }
    }
}

#[derive(Default)]
struct MonitorEnumCtx {
    items: Vec<MonitorInfo>,
    next_id: u32,
}

unsafe extern "system" fn enum_monitors_proc(
    hmonitor: Gdi::HMONITOR,
    _hdc: Gdi::HDC,
    _lprect: *mut Foundation::RECT,
    lparam: Foundation::LPARAM,
) -> Foundation::BOOL {
    if lparam == 0 {
        return 0;
    }
    let ctx = unsafe { &mut *(lparam as *mut MonitorEnumCtx) };

    let mut info: Gdi::MONITORINFOEXW = unsafe { mem::zeroed() };
    info.monitorInfo.cbSize = mem::size_of::<Gdi::MONITORINFOEXW>() as u32;

    let ok = unsafe {
        Gdi::GetMonitorInfoW(
            hmonitor,
            (&mut info as *mut Gdi::MONITORINFOEXW).cast::<Gdi::MONITORINFO>(),
        )
    };
    if ok == 0 {
        return 1;
    }

    let rc = info.monitorInfo.rcMonitor;
    let width = (i64::from(rc.right) - i64::from(rc.left)).max(0) as u32;
    let height = (i64::from(rc.bottom) - i64::from(rc.top)).max(0) as u32;
    if width == 0 || height == 0 {
        return 1;
    }

    let is_primary = (info.monitorInfo.dwFlags & WindowsAndMessaging::MONITORINFOF_PRIMARY) != 0;
    let nul_pos = info
        .szDevice
        .iter()
        .position(|&ch| ch == 0)
        .unwrap_or(info.szDevice.len());
    let raw_name = String::from_utf16_lossy(&info.szDevice[..nul_pos]);

    let mut dpi_x: u32 = 96;
    let mut dpi_y: u32 = 96;
    let dpi_hr = unsafe {
        HiDpi::GetDpiForMonitor(hmonitor, HiDpi::MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)
    };
    let scale_factor_milli = if dpi_hr == 0 && dpi_x > 0 {
        (dpi_x.saturating_mul(1000) + 48) / 96
    } else {
        1000
    };

    ctx.next_id += 1;
    let id = ctx.next_id;
    let clean_name = raw_name.trim_start_matches(r"\\.\").trim().to_string();

    ctx.items.push(MonitorInfo {
        id,
        name: if clean_name.is_empty() {
            format!("Monitor {id}")
        } else {
            clean_name
        },
        rect: CaptureRect {
            x: rc.left,
            y: rc.top,
            width,
            height,
        },
        is_primary,
        scale_factor_milli,
    });

    1
}

#[derive(Debug, Default)]
pub struct WindowsScreenCapturer;

impl WindowsScreenCapturer {
    pub fn new() -> Self {
        Self
    }
}

impl ScreenCapturer for WindowsScreenCapturer {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>> {
        let mut ctx = MonitorEnumCtx::default();
        // SAFETY: Valid stack pointer passed via LPARAM for the synchronous duration of EnumDisplayMonitors.
        let ok = unsafe {
            Gdi::EnumDisplayMonitors(
                ptr::null_mut(),
                ptr::null(),
                Some(enum_monitors_proc),
                (&mut ctx as *mut MonitorEnumCtx) as Foundation::LPARAM,
            )
        };
        if ok == 0 && ctx.items.is_empty() {
            return Err(LiteGifError::new(
                "error.capture.failed",
                "EnumDisplayMonitors failed to enumerate active displays",
            ));
        }
        Ok(normalize_monitors(ctx.items))
    }

    fn capture_rect(&mut self, rect: CaptureRect) -> Result<RgbaImage> {
        validate_capture_rect(rect)?;

        let width_i32 = i32::try_from(rect.width).map_err(|_| {
            LiteGifError::new(
                "error.capture.failed",
                "capture width overflows Win32 GDI i32",
            )
        })?;
        let height_i32 = i32::try_from(rect.height).map_err(|_| {
            LiteGifError::new(
                "error.capture.failed",
                "capture height overflows Win32 GDI i32",
            )
        })?;

        let pixel_count = (rect.width as usize)
            .checked_mul(rect.height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| {
                LiteGifError::new("error.capture.failed", "capture buffer size overflow")
            })?;

        // SAFETY: All GDI handles (screen DC, memory DC, bitmap, selected object) are wrapped in
        // RAII Drop guards in reverse acquisition order so every exit path cleans up cleanly.
        unsafe {
            let screen_dc = Gdi::GetDC(ptr::null_mut());
            if screen_dc.is_null() {
                return Err(LiteGifError::new(
                    "error.capture.failed",
                    "GetDC(NULL) returned null handle",
                ));
            }
            let _screen_dc_guard = ScreenDcGuard(screen_dc);

            let mem_dc = Gdi::CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                return Err(LiteGifError::new(
                    "error.capture.failed",
                    "CreateCompatibleDC failed",
                ));
            }
            let _mem_dc_guard = MemoryDcGuard(mem_dc);

            let hbmp = Gdi::CreateCompatibleBitmap(screen_dc, width_i32, height_i32);
            if hbmp.is_null() {
                return Err(LiteGifError::new(
                    "error.capture.failed",
                    "CreateCompatibleBitmap failed",
                ));
            }
            let _bmp_guard = BitmapGuard(hbmp);

            let prev_obj = Gdi::SelectObject(mem_dc, hbmp as Gdi::HGDIOBJ);
            if prev_obj.is_null() {
                return Err(LiteGifError::new(
                    "error.capture.failed",
                    "SelectObject failed to bind compatible bitmap",
                ));
            }
            let selected_guard = SelectedObjectGuard {
                hdc: mem_dc,
                previous: prev_obj,
            };

            let blt_ok = Gdi::BitBlt(
                mem_dc,
                0,
                0,
                width_i32,
                height_i32,
                screen_dc,
                rect.x,
                rect.y,
                Gdi::SRCCOPY,
            );
            if blt_ok == 0 {
                return Err(LiteGifError::new(
                    "error.capture.failed",
                    "GDI BitBlt failed to copy virtual desktop region",
                ));
            }

            // Deselect bitmap before GetDIBits per MSDN contract.
            drop(selected_guard);

            let mut bmi: Gdi::BITMAPINFO = mem::zeroed();
            bmi.bmiHeader.biSize = mem::size_of::<Gdi::BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = width_i32;
            bmi.bmiHeader.biHeight = -height_i32; // Negative height requests top-down scanlines.
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = Gdi::BI_RGB;

            let mut buf = vec![0_u8; pixel_count];
            let scanlines = Gdi::GetDIBits(
                mem_dc,
                hbmp,
                0,
                rect.height,
                buf.as_mut_ptr().cast::<c_void>(),
                &mut bmi,
                Gdi::DIB_RGB_COLORS,
            );
            if scanlines == 0 {
                return Err(LiteGifError::new(
                    "error.capture.failed",
                    "GDI GetDIBits failed to extract 32-bit scanlines",
                ));
            }

            // Convert BGRA -> RGBA and normalize opaque alpha channel (GDI BitBlt may leave A=0).
            for px in buf.chunks_exact_mut(4) {
                px.swap(0, 2);
                px[3] = 255;
            }

            RgbaImage::from_raw(rect.width, rect.height, buf).ok_or_else(|| {
                LiteGifError::new(
                    "error.capture.failed",
                    "failed to build RgbaImage from GDI bits",
                )
            })
        }
    }
}

unsafe fn is_window_cloaked(hwnd: Foundation::HWND) -> bool {
    let mut cloaked: u32 = 0;
    let hr = unsafe {
        Dwm::DwmGetWindowAttribute(
            hwnd,
            Dwm::DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast::<c_void>(),
            mem::size_of::<u32>() as u32,
        )
    };
    hr == 0 && cloaked != 0
}

unsafe fn query_hwnd_rect(hwnd: Foundation::HWND) -> Option<CaptureRect> {
    let mut rc: Foundation::RECT = unsafe { mem::zeroed() };
    let dwm_hr = unsafe {
        Dwm::DwmGetWindowAttribute(
            hwnd,
            Dwm::DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut rc as *mut Foundation::RECT).cast::<c_void>(),
            mem::size_of::<Foundation::RECT>() as u32,
        )
    };
    if dwm_hr != 0 {
        let ok = unsafe { WindowsAndMessaging::GetWindowRect(hwnd, &mut rc) };
        if ok == 0 {
            return None;
        }
    }

    let width = (i64::from(rc.right) - i64::from(rc.left)).max(0) as u32;
    let height = (i64::from(rc.bottom) - i64::from(rc.top)).max(0) as u32;
    Some(CaptureRect {
        x: rc.left,
        y: rc.top,
        width,
        height,
    })
}

unsafe extern "system" fn enum_windows_proc(
    hwnd: Foundation::HWND,
    lparam: Foundation::LPARAM,
) -> Foundation::BOOL {
    if lparam == 0 {
        return 0;
    }
    let out = unsafe { &mut *(lparam as *mut Vec<WindowInfo>) };

    unsafe {
        if WindowsAndMessaging::IsWindowVisible(hwnd) == 0
            || WindowsAndMessaging::IsIconic(hwnd) != 0
            || is_window_cloaked(hwnd)
        {
            return 1;
        }

        let len = WindowsAndMessaging::GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }

        let cap = (len as usize) + 1;
        let mut wide = vec![0_u16; cap];
        let copied = WindowsAndMessaging::GetWindowTextW(hwnd, wide.as_mut_ptr(), cap as i32);
        if copied <= 0 {
            return 1;
        }

        let title = String::from_utf16_lossy(&wide[..copied as usize]);
        if is_ignored_window_title(&title) {
            return 1;
        }

        let Some(rect) = query_hwnd_rect(hwnd) else {
            return 1;
        };
        if !rect.is_valid() {
            return 1;
        }

        out.push(WindowInfo {
            id: (hwnd as usize) as u64,
            title,
            rect,
        });
    }

    1
}

#[derive(Debug, Default)]
pub struct WindowsWindowProvider;

impl WindowsWindowProvider {
    pub fn new() -> Self {
        Self
    }
}

impl WindowsWindowProvider {
    /// `EnumWindows` reports top-level windows in z-order, the topmost first.
    fn enumerate(&self) -> Result<Vec<WindowInfo>> {
        let mut raw: Vec<WindowInfo> = Vec::new();
        // SAFETY: Synchronous callback writes into stack-allocated `Vec<WindowInfo>`.
        let ok = unsafe {
            WindowsAndMessaging::EnumWindows(
                Some(enum_windows_proc),
                (&mut raw as *mut Vec<WindowInfo>) as Foundation::LPARAM,
            )
        };
        if ok == 0 && raw.is_empty() {
            return Err(LiteGifError::new(
                "error.capture.failed",
                "EnumWindows failed to inspect open windows",
            ));
        }
        Ok(raw)
    }
}

impl WindowProvider for WindowsWindowProvider {
    fn list_windows(&self) -> Result<Vec<WindowInfo>> {
        Ok(normalize_windows(self.enumerate()?))
    }

    fn list_windows_front_to_back(&self) -> Result<Vec<WindowInfo>> {
        Ok(filter_windows(self.enumerate()?))
    }

    fn window_rect(&self, window_id: u64) -> Result<CaptureRect> {
        let hwnd = (window_id as usize) as Foundation::HWND;
        if hwnd.is_null() {
            return Err(LiteGifError::new(
                "error.capture.failed",
                "invalid null window handle",
            ));
        }

        // SAFETY: Read-only Win32 window state queries on HWND.
        unsafe {
            if WindowsAndMessaging::IsWindowVisible(hwnd) == 0
                || WindowsAndMessaging::IsIconic(hwnd) != 0
            {
                return Err(LiteGifError::new(
                    "error.capture.failed",
                    format!("window {window_id} is minimized or closed"),
                ));
            }

            let rect = query_hwnd_rect(hwnd).ok_or_else(|| {
                LiteGifError::new(
                    "error.capture.failed",
                    format!("could not read bounds for window {window_id}"),
                )
            })?;
            validate_capture_rect(rect)
        }
    }
}

#[derive(Debug, Default)]
pub struct WindowsPermissionChecker;

impl WindowsPermissionChecker {
    pub fn new() -> Self {
        Self
    }
}

impl PermissionChecker for WindowsPermissionChecker {
    fn has_screen_recording_permission(&self) -> bool {
        true
    }
}

#[derive(Debug, Default)]
pub struct WindowsClipboardAdapter;

impl WindowsClipboardAdapter {
    pub fn new() -> Self {
        Self
    }
}

fn clean_canonical_windows_path(path: &Path) -> Result<PathBuf> {
    let canon = fs::canonicalize(path)
        .map_err(|err| LiteGifError::new("error.clipboard.failed", err.to_string()))?;
    let clean = strip_windows_verbatim_prefix(&canon.to_string_lossy()).into_owned();
    Ok(PathBuf::from(clean))
}

impl ClipboardAdapter for WindowsClipboardAdapter {
    fn copy_gif_file(&self, gif_path: &Path) -> Result<()> {
        if !gif_path.is_file() {
            return Err(LiteGifError::new(
                "error.clipboard.failed",
                format!("GIF file does not exist: {}", gif_path.display()),
            ));
        }

        let abs_path = clean_canonical_windows_path(gif_path)?;
        let payload = build_dropfiles_utf16le(&abs_path);

        // SAFETY: GlobalAlloc memory is managed via GlobalMemGuard; GlobalLock is paired with
        // GlobalUnlock before clipboard submission; OpenClipboard is paired with ClipboardOpenGuard;
        // GlobalMemGuard is disarmed ONLY after SetClipboardData takes ownership of `hmem`.
        unsafe {
            let hmem =
                Memory::GlobalAlloc(Memory::GMEM_MOVEABLE | Memory::GMEM_ZEROINIT, payload.len());
            if hmem.is_null() {
                return Err(LiteGifError::new(
                    "error.clipboard.failed",
                    "GlobalAlloc failed for CF_HDROP payload",
                ));
            }
            let mut mem_guard = GlobalMemGuard { hmem, owned: true };

            let locked_ptr = Memory::GlobalLock(hmem);
            if locked_ptr.is_null() {
                return Err(LiteGifError::new(
                    "error.clipboard.failed",
                    "GlobalLock failed for CF_HDROP payload",
                ));
            }

            ptr::copy_nonoverlapping(payload.as_ptr(), locked_ptr.cast::<u8>(), payload.len());
            let _ = Memory::GlobalUnlock(hmem);

            let mut opened = false;
            for attempt in 0..OPEN_CLIPBOARD_MAX_ATTEMPTS {
                if DataExchange::OpenClipboard(ptr::null_mut()) != 0 {
                    opened = true;
                    break;
                }
                if attempt + 1 < OPEN_CLIPBOARD_MAX_ATTEMPTS {
                    thread::sleep(Duration::from_millis(OPEN_CLIPBOARD_RETRY_MS));
                }
            }

            if !opened {
                return Err(LiteGifError::new(
                    "error.clipboard.failed",
                    "OpenClipboard failed after retry attempts",
                ));
            }
            let _clip_guard = ClipboardOpenGuard;

            if DataExchange::EmptyClipboard() == 0 {
                return Err(LiteGifError::new(
                    "error.clipboard.failed",
                    "EmptyClipboard failed",
                ));
            }

            let placed = DataExchange::SetClipboardData(CF_HDROP_FORMAT, hmem);
            if placed.is_null() {
                return Err(LiteGifError::new(
                    "error.clipboard.failed",
                    "SetClipboardData(CF_HDROP) failed",
                ));
            }

            // Ownership of `hmem` now belongs to the OS clipboard — do not GlobalFree.
            mem_guard.disarm();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_dpi_and_permission_helpers_are_safe() {
        enable_windows_dpi_awareness();
        let checker = WindowsPermissionChecker::new();
        assert!(checker.has_screen_recording_permission());
    }

    #[test]
    fn windows_clipboard_rejects_missing_file_with_domain_error() {
        let adapter = WindowsClipboardAdapter::new();
        let err = adapter
            .copy_gif_file(Path::new(r"C:\nonexistent\litegif_missing_test_file.gif"))
            .unwrap_err();
        assert_eq!(err.code(), "error.clipboard.failed");
    }

    #[test]
    fn windows_monitor_and_window_enumeration_contract() {
        let mut capturer = WindowsScreenCapturer::new();
        if let Ok(monitors) = capturer.list_monitors() {
            if let Some(first) = monitors.first() {
                assert!(first.is_primary);
                assert!(first.rect.width > 0 && first.rect.height > 0);
                // Capture a small 32x32 region inside the primary monitor if interactive desktop is active.
                if first.rect.width >= 32 && first.rect.height >= 32 {
                    let sample = CaptureRect {
                        x: first.rect.x,
                        y: first.rect.y,
                        width: 32,
                        height: 32,
                    };
                    if let Ok(img) = capturer.capture_rect(sample) {
                        assert_eq!(img.dimensions(), (32, 32));
                        assert_eq!(img.get_pixel(0, 0).0[3], 255);
                    }
                }
            }
        }

        let win_provider = WindowsWindowProvider::new();
        if let Ok(windows) = win_provider.list_windows() {
            for w in &windows {
                assert!(w.rect.is_valid());
                assert!(!is_ignored_window_title(&w.title));
            }
        }
    }
}
