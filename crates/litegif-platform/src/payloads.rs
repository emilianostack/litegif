use std::collections::HashSet;
use std::path::Path;

use image::imageops::{self, FilterType};
use image::RgbaImage;
use litegif_core::errors::{LiteGifError, Result};
use litegif_core::models::{CaptureRect, MIN_CAPTURE_SIZE_PX};

use crate::{MonitorInfo, WindowInfo};

pub const MIN_CAPTURE_DIMENSION: u32 = MIN_CAPTURE_SIZE_PX;
pub const DROPFILES_HEADER_SIZE: u32 = 20;

/// Validates that a `CaptureRect` meets the minimum 16x16 pixel requirement.
pub fn validate_capture_rect(rect: CaptureRect) -> Result<CaptureRect> {
    if rect.width < MIN_CAPTURE_DIMENSION || rect.height < MIN_CAPTURE_DIMENSION {
        return Err(LiteGifError::new(
            "error.area.too_small",
            format!(
                "capture area {}x{} is smaller than minimum {MIN_CAPTURE_DIMENSION}x{MIN_CAPTURE_DIMENSION}",
                rect.width, rect.height
            ),
        ));
    }
    Ok(rect)
}

/// Builds a binary Win32 `DROPFILES` (`CF_HDROP`) payload encoded in UTF-16LE:
/// - 20-byte little-endian header: `pFiles = 20`, `pt = (0, 0)`, `fNC = 0`, `fWide = 1`
/// - UTF-16LE file path characters
/// - Double UTF-16LE NUL terminator (`\0\0`, 4 zero bytes)
pub fn build_dropfiles_utf16le(abs_path: &Path) -> Vec<u8> {
    let utf16_units = encode_path_utf16(abs_path);
    let mut buf = Vec::with_capacity(DROPFILES_HEADER_SIZE as usize + (utf16_units.len() + 2) * 2);

    // DROPFILES header (20 bytes, little-endian):
    // DWORD pFiles (offset to file list = 20)
    buf.extend_from_slice(&DROPFILES_HEADER_SIZE.to_le_bytes());
    // POINT pt { x = 0, y = 0 }
    buf.extend_from_slice(&0_i32.to_le_bytes());
    buf.extend_from_slice(&0_i32.to_le_bytes());
    // BOOL fNC = 0
    buf.extend_from_slice(&0_i32.to_le_bytes());
    // BOOL fWide = 1 (Unicode UTF-16LE)
    buf.extend_from_slice(&1_i32.to_le_bytes());

    for unit in utf16_units {
        if unit != 0 {
            buf.extend_from_slice(&unit.to_le_bytes());
        }
    }

    // Double NUL terminator in UTF-16LE (end of string + end of file list)
    buf.extend_from_slice(&[0, 0, 0, 0]);
    buf
}

#[cfg(windows)]
fn encode_path_utf16(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    strip_windows_verbatim_prefix(&path.to_string_lossy())
        .as_ref()
        .as_os_str_units()
        .unwrap_or_else(|| path.as_os_str().encode_wide().collect())
}

#[cfg(windows)]
trait StrUtf16Ext {
    fn as_os_str_units(&self) -> Option<Vec<u16>>;
}

#[cfg(windows)]
impl StrUtf16Ext for str {
    fn as_os_str_units(&self) -> Option<Vec<u16>> {
        Some(self.encode_utf16().collect())
    }
}

#[cfg(not(windows))]
fn encode_path_utf16(path: &Path) -> Vec<u16> {
    strip_windows_verbatim_prefix(&path.to_string_lossy())
        .encode_utf16()
        .collect()
}

/// Strips Win32 extended-length verbatim prefixes (`\\?\UNC\server\share` -> `\\server\share`,
/// `\\?\C:\...` -> `C:\...`) so shell/clipboard consumers receive standard paths.
pub fn strip_windows_verbatim_prefix(raw: &str) -> std::borrow::Cow<'_, str> {
    if let Some(unc_rest) = raw.strip_prefix(r"\\?\UNC\") {
        std::borrow::Cow::Owned(format!(r"\\{unc_rest}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        std::borrow::Cow::Borrowed(rest)
    } else {
        std::borrow::Cow::Borrowed(raw)
    }
}

/// Builds an RFC 8089 `file://` URI with safe RFC 3986 percent-encoding of spaces,
/// accented UTF-8 characters, `#`, `%`, `?`, quotes, and other reserved symbols.
pub fn build_file_uri(abs_path: &Path) -> String {
    let raw = abs_path.to_string_lossy();
    let cleaned = strip_windows_verbatim_prefix(&raw);
    let normalized = cleaned.replace('\\', "/");

    // Detect Windows drive letter prefix like "C:/..."
    let bytes = normalized.as_bytes();
    let has_drive_letter = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';

    let mut uri = String::with_capacity(normalized.len() + 16);
    uri.push_str("file://");

    if has_drive_letter {
        uri.push('/');
        uri.push(char::from(bytes[0]));
        uri.push(':');
        let rest = &normalized[2..];
        if !rest.starts_with('/') {
            uri.push('/');
        }
        percent_encode_uri_path(rest, &mut uri);
    } else if let Some(unc) = normalized.strip_prefix("//") {
        // UNC network path //server/share/file -> file://server/share/file
        percent_encode_uri_path(unc, &mut uri);
    } else {
        if !normalized.starts_with('/') {
            uri.push('/');
        }
        percent_encode_uri_path(&normalized, &mut uri);
    }

    uri
}

fn percent_encode_uri_path(input: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in input.as_bytes() {
        let is_unreserved_or_slash =
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/');
        if is_unreserved_or_slash {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(char::from(HEX[(b >> 4) as usize]));
            out.push(char::from(HEX[(b & 0x0F) as usize]));
        }
    }
}

/// Builds a `text/uri-list` clipboard payload (`file:///...\r\n`).
pub fn build_uri_list_payload(abs_path: &Path) -> Vec<u8> {
    let mut uri = build_file_uri(abs_path);
    uri.push_str("\r\n");
    uri.into_bytes()
}

/// Builds a GNOME/GTK `x-special/gnome-copied-files` payload (`copy\nfile:///...`).
pub fn build_gnome_copied_files_payload(abs_path: &Path) -> Vec<u8> {
    format!("copy\n{}", build_file_uri(abs_path)).into_bytes()
}

/// Builds safe argv arguments for `osascript` to place a POSIX file reference on the macOS
/// pasteboard without any shell or AppleScript string interpolation.
pub fn build_osascript_clipboard_args(abs_path: &Path) -> Vec<String> {
    vec![
        "-e".to_string(),
        "on run argv\nset the clipboard to (POSIX file (item 1 of argv))\nend run".to_string(),
        abs_path.to_string_lossy().into_owned(),
    ]
}

/// Returns `true` if a window title is empty or a known desktop shell pseudo-window.
pub fn is_ignored_window_title(title: &str) -> bool {
    let trimmed = title.trim();
    trimmed.is_empty() || trimmed.eq_ignore_ascii_case("Program Manager")
}

/// Filters out invalid/system windows (`< 16x16`, empty/`Program Manager` titles, duplicate IDs)
/// and returns a deterministically sorted list.
/// H-023: same filters as [`normalize_windows`] but keeps the input order (e.g. front to back).
pub fn filter_windows(candidates: Vec<WindowInfo>) -> Vec<WindowInfo> {
    let mut seen_ids = HashSet::with_capacity(candidates.len());
    let mut out = Vec::with_capacity(candidates.len());
    for mut win in candidates {
        if is_ignored_window_title(&win.title) || !win.rect.is_valid() {
            continue;
        }
        if !seen_ids.insert(win.id) {
            continue;
        }
        win.title = win.title.trim().to_string();
        out.push(win);
    }
    out
}

/// H-023: the window under a point. `windows` must be ordered front to back, so the first hit is
/// the visible one.
pub fn window_at(windows: &[WindowInfo], x: i32, y: i32) -> Option<usize> {
    windows.iter().position(|w| {
        let r = w.rect;
        x >= r.x
            && y >= r.y
            && i64::from(x) < i64::from(r.x) + i64::from(r.width)
            && i64::from(y) < i64::from(r.y) + i64::from(r.height)
    })
}

/// H-023: orders windows front to back from a bottom-to-top stacking list (X11
/// `_NET_CLIENT_LIST_STACKING`); windows missing from the list go last, in their original order.
pub fn order_front_to_back(mut windows: Vec<WindowInfo>, bottom_to_top: &[u32]) -> Vec<WindowInfo> {
    let rank = |w: &WindowInfo| {
        bottom_to_top
            .iter()
            .position(|&id| u64::from(id) == w.id)
            .map_or(usize::MAX, |pos| bottom_to_top.len() - pos)
    };
    windows.sort_by_key(rank);
    windows
}

pub fn normalize_windows(candidates: Vec<WindowInfo>) -> Vec<WindowInfo> {
    let mut out = filter_windows(candidates);
    out.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// Normalizes monitors: drops zero-area entries, ensures at least one monitor is marked primary,
/// fills empty names/scale factors, and orders the primary monitor first followed by `(x, y, id)`.
pub fn normalize_monitors(candidates: Vec<MonitorInfo>) -> Vec<MonitorInfo> {
    let mut seen_ids = HashSet::with_capacity(candidates.len());
    let mut out: Vec<MonitorInfo> = candidates
        .into_iter()
        .filter(|m| m.rect.width > 0 && m.rect.height > 0 && seen_ids.insert(m.id))
        .map(|mut m| {
            if m.scale_factor_milli == 0 {
                m.scale_factor_milli = 1000;
            }
            if m.name.trim().is_empty() {
                m.name = format!("Monitor {}", m.id);
            } else {
                m.name = m.name.trim().to_string();
            }
            m
        })
        .collect();

    if out.is_empty() {
        return out;
    }

    out.sort_by(|a, b| {
        a.rect
            .x
            .cmp(&b.rect.x)
            .then_with(|| a.rect.y.cmp(&b.rect.y))
            .then_with(|| a.id.cmp(&b.id))
    });

    if !out.iter().any(|m| m.is_primary) {
        out[0].is_primary = true;
    } else {
        // Ensure at most one primary flag if OS reported duplicates.
        let mut found_primary = false;
        for m in &mut out {
            if m.is_primary {
                if found_primary {
                    m.is_primary = false;
                } else {
                    found_primary = true;
                }
            }
        }
    }

    out.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.rect.x.cmp(&b.rect.x))
            .then_with(|| a.rect.y.cmp(&b.rect.y))
            .then_with(|| a.id.cmp(&b.id))
    });

    out
}

/// Computes the bounding `CaptureRect` spanning all provided monitors (supporting negative virtual coordinates).
pub fn virtual_desktop_bounds(monitors: &[MonitorInfo]) -> Option<CaptureRect> {
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    let mut any = false;

    for m in monitors {
        if m.rect.width == 0 || m.rect.height == 0 {
            continue;
        }
        let left = i64::from(m.rect.x);
        let top = i64::from(m.rect.y);
        let right = left + i64::from(m.rect.width);
        let bottom = top + i64::from(m.rect.height);

        min_x = min_x.min(left);
        min_y = min_y.min(top);
        max_x = max_x.max(right);
        max_y = max_y.max(bottom);
        any = true;
    }

    if !any || max_x <= min_x || max_y <= min_y {
        return None;
    }

    let width = u32::try_from(max_x - min_x).ok()?;
    let height = u32::try_from(max_y - min_y).ok()?;
    let x = i32::try_from(min_x).ok()?;
    let y = i32::try_from(min_y).ok()?;

    Some(CaptureRect {
        x,
        y,
        width,
        height,
    })
}

/// Computes the non-empty intersection of two `CaptureRect` values without `i32` overflow.
pub fn rect_intersection(a: CaptureRect, b: CaptureRect) -> Option<CaptureRect> {
    let a_left = i64::from(a.x);
    let a_top = i64::from(a.y);
    let a_right = a_left + i64::from(a.width);
    let a_bottom = a_top + i64::from(a.height);

    let b_left = i64::from(b.x);
    let b_top = i64::from(b.y);
    let b_right = b_left + i64::from(b.width);
    let b_bottom = b_top + i64::from(b.height);

    let left = a_left.max(b_left);
    let top = a_top.max(b_top);
    let right = a_right.min(b_right);
    let bottom = a_bottom.min(b_bottom);

    if right <= left || bottom <= top {
        return None;
    }

    Some(CaptureRect {
        x: i32::try_from(left).ok()?,
        y: i32::try_from(top).ok()?,
        width: u32::try_from(right - left).ok()?,
        height: u32::try_from(bottom - top).ok()?,
    })
}

/// Stitches an arbitrary `CaptureRect` across one or more captured monitors.
/// Automatically handles Retina/HiDPI monitors whose `RgbaImage` dimensions are scaled relative
/// to `MonitorInfo.rect` logical coordinates, producing a crisp `target.width x target.height` image.
pub fn stitch_monitors_region(
    target: CaptureRect,
    captures: &[(MonitorInfo, RgbaImage)],
) -> Result<RgbaImage> {
    validate_capture_rect(target)?;

    let mut canvas =
        RgbaImage::from_pixel(target.width, target.height, image::Rgba([0, 0, 0, 255]));
    let mut intersected_any = false;

    for (mon, img) in captures {
        if mon.rect.width == 0 || mon.rect.height == 0 || img.width() == 0 || img.height() == 0 {
            continue;
        }
        let Some(inter) = rect_intersection(target, mon.rect) else {
            continue;
        };
        intersected_any = true;

        let dst_x = (i64::from(inter.x) - i64::from(target.x)) as u32;
        let dst_y = (i64::from(inter.y) - i64::from(target.y)) as u32;
        let rel_x = (i64::from(inter.x) - i64::from(mon.rect.x)) as u32;
        let rel_y = (i64::from(inter.y) - i64::from(mon.rect.y)) as u32;

        if img.width() == mon.rect.width && img.height() == mon.rect.height {
            blit_rgba_subregion(
                &mut canvas,
                dst_x,
                dst_y,
                img,
                rel_x,
                rel_y,
                inter.width,
                inter.height,
            );
        } else {
            let scale_x = f64::from(img.width()) / f64::from(mon.rect.width);
            let scale_y = f64::from(img.height()) / f64::from(mon.rect.height);

            let src_x =
                ((f64::from(rel_x) * scale_x).round() as u32).min(img.width().saturating_sub(1));
            let src_y =
                ((f64::from(rel_y) * scale_y).round() as u32).min(img.height().saturating_sub(1));
            let src_w = ((f64::from(inter.width) * scale_x).round() as u32)
                .max(1)
                .min(img.width().saturating_sub(src_x));
            let src_h = ((f64::from(inter.height) * scale_y).round() as u32)
                .max(1)
                .min(img.height().saturating_sub(src_y));

            let cropped = imageops::crop_imm(img, src_x, src_y, src_w, src_h).to_image();
            let scaled = if cropped.width() == inter.width && cropped.height() == inter.height {
                cropped
            } else {
                imageops::resize(&cropped, inter.width, inter.height, FilterType::Triangle)
            };
            blit_rgba_subregion(
                &mut canvas,
                dst_x,
                dst_y,
                &scaled,
                0,
                0,
                inter.width,
                inter.height,
            );
        }
    }

    if !intersected_any {
        return Err(LiteGifError::new(
            "error.capture.failed",
            "capture region does not intersect any active monitor",
        ));
    }

    Ok(canvas)
}

#[allow(clippy::too_many_arguments)]
fn blit_rgba_subregion(
    dst: &mut RgbaImage,
    dst_x: u32,
    dst_y: u32,
    src: &RgbaImage,
    src_x: u32,
    src_y: u32,
    width: u32,
    height: u32,
) {
    let copy_w = width
        .min(dst.width().saturating_sub(dst_x))
        .min(src.width().saturating_sub(src_x));
    let copy_h = height
        .min(dst.height().saturating_sub(dst_y))
        .min(src.height().saturating_sub(src_y));
    if copy_w == 0 || copy_h == 0 {
        return;
    }

    let dst_stride = (dst.width() as usize) * 4;
    let src_stride = (src.width() as usize) * 4;
    let row_bytes = (copy_w as usize) * 4;
    let dst_raw = dst.as_mut();
    let src_raw = src.as_raw();

    for row in 0..(copy_h as usize) {
        let d_off = (dst_y as usize + row) * dst_stride + (dst_x as usize) * 4;
        let s_off = (src_y as usize + row) * src_stride + (src_x as usize) * 4;
        dst_raw[d_off..d_off + row_bytes].copy_from_slice(&src_raw[s_off..s_off + row_bytes]);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn dropfiles_utf16le_has_valid_20_byte_header_and_double_nul() {
        let p = Path::new(r"C:\Temp\demo_ação.gif");
        let bytes = build_dropfiles_utf16le(p);

        assert!(bytes.len() > 24);
        assert_eq!(bytes.len() % 2, 0);
        // pFiles = 20
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 20);
        // pt.x = 0, pt.y = 0, fNC = 0
        assert_eq!(&bytes[4..16], &[0_u8; 12]);
        // fWide = 1
        assert_eq!(i32::from_le_bytes(bytes[16..20].try_into().unwrap()), 1);
        // Ends with double UTF-16LE NUL (4 zero bytes)
        assert_eq!(&bytes[bytes.len() - 4..], &[0, 0, 0, 0]);

        // Decode UTF-16 payload back to string
        let body = &bytes[20..bytes.len() - 4];
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(
            String::from_utf16(&units).unwrap(),
            r"C:\Temp\demo_ação.gif"
        );
    }

    #[test]
    fn file_uri_and_gnome_payload_percent_encode_spaces_accents_and_symbols() {
        let posix_path = Path::new("/tmp/Gravação #1 (final) 100%.gif");
        let uri = build_file_uri(posix_path);
        assert_eq!(
            uri,
            "file:///tmp/Grava%C3%A7%C3%A3o%20%231%20%28final%29%20100%25.gif"
        );

        let gnome = build_gnome_copied_files_payload(posix_path);
        assert_eq!(String::from_utf8(gnome).unwrap(), format!("copy\n{uri}"));

        let uri_list = build_uri_list_payload(posix_path);
        assert_eq!(String::from_utf8(uri_list).unwrap(), format!("{uri}\r\n"));

        let win_verbatim = PathBuf::from(r"\\?\C:\Users\João Silva\clip #2.gif");
        assert_eq!(
            build_file_uri(&win_verbatim),
            "file:///C:/Users/Jo%C3%A3o%20Silva/clip%20%232.gif"
        );
    }

    #[test]
    fn osascript_args_pass_path_via_argv_without_interpolation() {
        let tricky = Path::new("/Users/test/My \"Quoted\" 'Clip' $(uname).gif");
        let args = build_osascript_clipboard_args(tricky);
        assert_eq!(args.len(), 3);
        assert_eq!(args[0], "-e");
        assert_eq!(
            args[1],
            "on run argv\nset the clipboard to (POSIX file (item 1 of argv))\nend run"
        );
        assert_eq!(args[2], "/Users/test/My \"Quoted\" 'Clip' $(uname).gif");
        assert!(!args[1].contains("Quoted"));
    }

    #[test]
    fn validate_capture_rect_rejects_under_16px() {
        let err = validate_capture_rect(CaptureRect {
            x: 0,
            y: 0,
            width: 15,
            height: 100,
        })
        .unwrap_err();
        assert_eq!(err.code(), "error.area.too_small");

        let err_h = validate_capture_rect(CaptureRect {
            x: -50,
            y: -50,
            width: 16,
            height: 15,
        })
        .unwrap_err();
        assert_eq!(err_h.code(), "error.area.too_small");

        assert!(validate_capture_rect(CaptureRect {
            x: -100,
            y: -100,
            width: 16,
            height: 16,
        })
        .is_ok());
    }

    #[test]
    fn front_to_back_helpers_keep_z_order_and_find_the_window_under_a_point() {
        let w = |id: u64, x: i32, title: &str| WindowInfo {
            id,
            title: title.into(),
            rect: CaptureRect {
                x,
                y: 0,
                width: 400,
                height: 300,
            },
        };
        let filtered = filter_windows(vec![
            w(9, 0, "Zeta"),
            w(1, 100, "Alpha"),
            w(9, 0, "dup"),
            w(5, 0, "Program Manager"),
        ]);
        let ids: Vec<u64> = filtered.iter().map(|x| x.id).collect();
        assert_eq!(
            ids,
            vec![9, 1],
            "keeps input order, drops duplicates and shell windows"
        );

        // 9 is on top of 1; both cover x=150.
        assert_eq!(window_at(&filtered, 150, 10), Some(0));
        assert_eq!(window_at(&filtered, 450, 10), Some(1));
        assert_eq!(window_at(&filtered, 500, 10), None);
        assert_eq!(
            window_at(&filtered, 150, 300),
            None,
            "bottom edge is exclusive"
        );

        let ordered = order_front_to_back(
            vec![w(1, 0, "a"), w(2, 0, "b"), w(3, 0, "c"), w(4, 0, "d")],
            &[3, 1, 2],
        );
        let ids: Vec<u64> = ordered.iter().map(|x| x.id).collect();
        assert_eq!(
            ids,
            vec![2, 1, 3, 4],
            "top of the stack first, unknown last"
        );
    }

    #[test]
    fn normalize_windows_and_monitors_enforce_filters_and_ordering() {
        let windows = normalize_windows(vec![
            WindowInfo {
                id: 1,
                title: "   ".into(),
                rect: CaptureRect {
                    x: 0,
                    y: 0,
                    width: 800,
                    height: 600,
                },
            },
            WindowInfo {
                id: 2,
                title: "Program Manager".into(),
                rect: CaptureRect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
            },
            WindowInfo {
                id: 3,
                title: "Tiny".into(),
                rect: CaptureRect {
                    x: 0,
                    y: 0,
                    width: 12,
                    height: 40,
                },
            },
            WindowInfo {
                id: 4,
                title: "  Terminal  ".into(),
                rect: CaptureRect {
                    x: 20,
                    y: 20,
                    width: 640,
                    height: 480,
                },
            },
            WindowInfo {
                id: 5,
                title: "Browser".into(),
                rect: CaptureRect {
                    x: 0,
                    y: 0,
                    width: 1024,
                    height: 768,
                },
            },
        ]);
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].title, "Browser");
        assert_eq!(windows[1].title, "Terminal");

        let monitors = normalize_monitors(vec![
            MonitorInfo {
                id: 20,
                name: "Secondary Left".into(),
                rect: CaptureRect {
                    x: -1920,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
                is_primary: false,
                scale_factor_milli: 1000,
            },
            MonitorInfo {
                id: 10,
                name: "".into(),
                rect: CaptureRect {
                    x: 0,
                    y: 0,
                    width: 2560,
                    height: 1440,
                },
                is_primary: true,
                scale_factor_milli: 0,
            },
        ]);
        assert_eq!(monitors.len(), 2);
        assert_eq!(monitors[0].id, 10);
        assert!(monitors[0].is_primary);
        assert_eq!(monitors[0].name, "Monitor 10");
        assert_eq!(monitors[0].scale_factor_milli, 1000);
        assert_eq!(monitors[1].id, 20);

        let bounds = virtual_desktop_bounds(&monitors).unwrap();
        assert_eq!(
            bounds,
            CaptureRect {
                x: -1920,
                y: 0,
                width: 4480,
                height: 1440,
            }
        );
    }

    #[test]
    fn stitch_monitors_region_supports_negative_multi_monitor_and_retina_scaling() {
        let left_mon = MonitorInfo {
            id: 1,
            name: "Left".into(),
            rect: CaptureRect {
                x: -100,
                y: 0,
                width: 100,
                height: 100,
            },
            is_primary: false,
            scale_factor_milli: 1000,
        };
        let right_mon = MonitorInfo {
            id: 2,
            name: "Right Retina".into(),
            rect: CaptureRect {
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            },
            is_primary: true,
            scale_factor_milli: 2000,
        };

        let left_img = RgbaImage::from_pixel(100, 100, image::Rgba([255, 0, 0, 255]));
        // Right monitor has 2x physical Retina buffer (200x200 for 100x100 logical rect)
        let right_img = RgbaImage::from_pixel(200, 200, image::Rgba([0, 255, 0, 255]));

        let target = CaptureRect {
            x: -20,
            y: 10,
            width: 40,
            height: 30,
        };
        let stitched =
            stitch_monitors_region(target, &[(left_mon, left_img), (right_mon, right_img)])
                .unwrap();

        assert_eq!(stitched.dimensions(), (40, 30));
        assert_eq!(*stitched.get_pixel(5, 5), image::Rgba([255, 0, 0, 255]));
        assert_eq!(*stitched.get_pixel(35, 5), image::Rgba([0, 255, 0, 255]));
    }
}
