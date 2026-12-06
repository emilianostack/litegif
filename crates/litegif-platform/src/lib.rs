pub mod payloads;
pub mod recording;
pub mod recording_frame;

#[cfg(windows)]
pub mod windows_os;

#[cfg(target_os = "linux")]
pub mod linux_os;

#[cfg(target_os = "macos")]
pub mod macos_os;

use std::env;
use std::path::Path;

use image::RgbaImage;
use litegif_core::errors::Result;
use litegif_core::models::{CaptureRect, Language};

pub use recording::{
    CaptureTarget, RecordingConfig, RecordingController, RecordingSnapshot, RecordingState,
};
pub use recording_frame::RecordingFrame;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    pub id: u32,
    pub name: String,
    pub rect: CaptureRect,
    pub is_primary: bool,
    pub scale_factor_milli: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: u64,
    pub title: String,
    pub rect: CaptureRect,
}

pub trait ScreenCapturer: Send {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>>;
    fn capture_rect(&mut self, rect: CaptureRect) -> Result<RgbaImage>;
}

pub trait WindowProvider: Send {
    fn list_windows(&self) -> Result<Vec<WindowInfo>>;
    fn window_rect(&self, window_id: u64) -> Result<CaptureRect>;

    /// H-023: open windows ordered front to back (the topmost first), so the window under the
    /// mouse can be found. Default: the regular list (order not guaranteed).
    fn list_windows_front_to_back(&self) -> Result<Vec<WindowInfo>> {
        self.list_windows()
    }
}

pub trait PermissionChecker: Send {
    fn has_screen_recording_permission(&self) -> bool;
}

pub trait ClipboardAdapter: Send {
    fn copy_gif_file(&self, gif_path: &Path) -> Result<()>;
}

pub type PlatformBundle = (
    Box<dyn ScreenCapturer>,
    Box<dyn WindowProvider>,
    Box<dyn PermissionChecker>,
    Box<dyn ClipboardAdapter>,
);

/// Enables high-DPI / Per-Monitor V2 coordinate awareness for the current process where required.
pub fn enable_dpi_awareness() {
    #[cfg(windows)]
    {
        windows_os::enable_windows_dpi_awareness();
    }
}

/// Instantiates the native OS adapters (`ScreenCapturer`, `WindowProvider`, `PermissionChecker`,
/// and `ClipboardAdapter`) for the target platform (Windows, Linux, or macOS ARM64/Intel).
pub fn create_platform_bundle() -> PlatformBundle {
    #[cfg(windows)]
    {
        (
            Box::new(windows_os::WindowsScreenCapturer::new()),
            Box::new(windows_os::WindowsWindowProvider::new()),
            Box::new(windows_os::WindowsPermissionChecker::new()),
            Box::new(windows_os::WindowsClipboardAdapter::new()),
        )
    }

    #[cfg(target_os = "linux")]
    {
        (
            Box::new(linux_os::LinuxScreenCapturer::new()),
            Box::new(linux_os::LinuxWindowProvider::new()),
            Box::new(linux_os::LinuxPermissionChecker::new()),
            Box::new(linux_os::LinuxClipboardAdapter::new()),
        )
    }

    #[cfg(target_os = "macos")]
    {
        (
            Box::new(macos_os::MacOsScreenCapturer::new()),
            Box::new(macos_os::MacOsWindowProvider::new()),
            Box::new(macos_os::MacOsPermissionChecker::new()),
            Box::new(macos_os::MacOsClipboardAdapter::new()),
        )
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        (
            Box::new(UnsupportedPlatformAdapter),
            Box::new(UnsupportedPlatformAdapter),
            Box::new(UnsupportedPlatformAdapter),
            Box::new(UnsupportedPlatformAdapter),
        )
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
struct UnsupportedPlatformAdapter;

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
impl ScreenCapturer for UnsupportedPlatformAdapter {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>> {
        Err(litegif_core::errors::LiteGifError::new(
            "error.capture.failed",
            "unsupported operating system",
        ))
    }

    fn capture_rect(&mut self, _rect: CaptureRect) -> Result<RgbaImage> {
        Err(litegif_core::errors::LiteGifError::new(
            "error.capture.failed",
            "unsupported operating system",
        ))
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
impl WindowProvider for UnsupportedPlatformAdapter {
    fn list_windows(&self) -> Result<Vec<WindowInfo>> {
        Err(litegif_core::errors::LiteGifError::new(
            "error.capture.failed",
            "unsupported operating system",
        ))
    }

    fn window_rect(&self, _window_id: u64) -> Result<CaptureRect> {
        Err(litegif_core::errors::LiteGifError::new(
            "error.capture.failed",
            "unsupported operating system",
        ))
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
impl PermissionChecker for UnsupportedPlatformAdapter {
    fn has_screen_recording_permission(&self) -> bool {
        false
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
impl ClipboardAdapter for UnsupportedPlatformAdapter {
    fn copy_gif_file(&self, _gif_path: &Path) -> Result<()> {
        Err(litegif_core::errors::LiteGifError::new(
            "error.clipboard.failed",
            "unsupported operating system",
        ))
    }
}

pub fn detect_system_language() -> Language {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = env::var(key) {
            if !val.trim().is_empty() {
                return Language::from_locale_tag(&val);
            }
        }
    }

    #[cfg(windows)]
    {
        if let Some(tag) = detect_windows_ui_locale() {
            return Language::from_locale_tag(&tag);
        }
    }

    Language::En
}

#[cfg(windows)]
fn detect_windows_ui_locale() -> Option<String> {
    use windows_sys::Win32::Globalization;

    let mut buf = [0_u16; 85];
    // SAFETY: Pass valid writable UTF-16 buffer and exact capacity to Win32 GetUserDefaultLocaleName.
    let written = unsafe { Globalization::GetUserDefaultLocaleName(buf.as_mut_ptr(), 85) };
    if written <= 1 {
        return None;
    }
    let len = (written as usize).saturating_sub(1);
    String::from_utf16(&buf[..len]).ok()
}

/// H-018: id (mesmo formato de [`WindowInfo::id`]) da janela em primeiro plano, quando o sistema
/// informa. Hoje so no Windows (`GetForegroundWindow`); nos demais devolve `None` e o chamador usa
/// a primeira janela listada que nao seja o LiteGif.
pub fn foreground_window_id() -> Option<u64> {
    #[cfg(windows)]
    {
        // SAFETY: GetForegroundWindow nao recebe argumentos e apenas le o estado do sistema.
        let hwnd = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        if hwnd.is_null() {
            None
        } else {
            Some(hwnd as usize as u64)
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// H-018: posicao do cursor em pixels fisicos do desktop virtual (Windows, processo DPI-aware).
/// Nos demais sistemas devolve `None` e o chamador usa o monitor principal.
pub fn cursor_position() -> Option<(i32, i32)> {
    #[cfg(windows)]
    {
        let mut point = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        // SAFETY: passa um POINT valido e gravavel para GetCursorPos.
        let ok = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) };
        (ok != 0).then_some((point.x, point.y))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn ensure_console_for_cli() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console;
        // SAFETY: Attach to parent console only when stdout handle is absent in GUI subsystem builds.
        unsafe {
            if Console::GetStdHandle(Console::STD_OUTPUT_HANDLE).is_null() {
                let _ = Console::AttachConsole(Console::ATTACH_PARENT_PROCESS);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_detection_maps_pt_variants_and_defaults_to_en() {
        assert_eq!(Language::from_locale_tag("pt_BR.UTF-8"), Language::PtBr);
        assert_eq!(Language::from_locale_tag("pt-PT"), Language::PtBr);
        assert_eq!(Language::from_locale_tag("en_US.UTF-8"), Language::En);
        assert_eq!(Language::from_locale_tag("es-ES"), Language::En);
        let detected = detect_system_language();
        assert!(matches!(detected, Language::PtBr | Language::En));
    }

    #[test]
    fn create_platform_bundle_instantiates_all_four_adapters() {
        enable_dpi_awareness();
        let (_cap, _win, _perm, _clip) = create_platform_bundle();
    }
}
