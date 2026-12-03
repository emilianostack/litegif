use std::env;
use std::path::Path;

use image::RgbaImage;
use litegif_core::errors::Result;
use litegif_core::models::{CaptureRect, Language};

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
}

pub trait PermissionChecker: Send {
    fn has_screen_recording_permission(&self) -> bool;
}

pub trait ClipboardAdapter: Send {
    fn copy_gif_file(&self, gif_path: &Path) -> Result<()>;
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
}
