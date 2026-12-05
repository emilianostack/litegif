//! H-020: moldura que destaca na tela a area sendo gravada.
//!
//! A moldura e desenhada **por fora** da area (nunca entra no GIF), numa janela nativa sempre no
//! topo, transparente a cliques, que nao rouba o foco e pede ao sistema para ficar fora de
//! capturas de tela. Uma etiqueta ("● REC 00:05") fica colada na moldura.
//!
//! - Windows (H-020): uma janela Win32 + GDI com regiao em anel, excluida de capturas
//!   (`WDA_EXCLUDEFROMCAPTURE`).
//! - macOS (H-021): quatro faixas + etiqueta em `NSWindow`s sem borda, que ignoram o mouse, ficam
//!   em todos os espacos e saem das capturas (`sharingType = None`). Precisa da thread principal.
//! - Linux X11 (H-021): quatro faixas + etiqueta em janelas override-redirect (x11rb, sem GTK).
//!   No Wayland nao ha como posicionar janelas de app: a moldura nao aparece.

use std::sync::atomic::{AtomicBool, Ordering};

use litegif_core::models::CaptureRect;

static EXCLUDE_FROM_CAPTURE: AtomicBool = AtomicBool::new(true);

/// Diagnostico: deixa a moldura aparecer em capturas de tela (para conferir o desenho num print).
#[doc(hidden)]
pub fn debug_allow_frame_in_captures() {
    EXCLUDE_FROM_CAPTURE.store(false, Ordering::Relaxed);
}

/// Espessura da moldura em pixels fisicos (fica do lado de fora da area).
pub const FRAME_THICKNESS: i32 = 3;
/// Distancia entre a area gravada e a moldura, para o anti-serrilhado nunca invadir a area.
pub const FRAME_GAP: i32 = 1;
const LABEL_W: i32 = 132;
const LABEL_H: i32 = 24;

/// Geometria da janela da moldura: retangulo externo (x, y, w, h) da janela e, dentro dele em
/// coordenadas locais, o buraco (area gravada + folga) e a etiqueta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameGeometry {
    pub window: (i32, i32, i32, i32),
    pub hole: (i32, i32, i32, i32),
    pub label: (i32, i32, i32, i32),
}

/// Calcula a janela da moldura para uma area. A etiqueta fica acima do canto superior esquerdo;
/// se nao houver espaco acima de `min_y` (topo do desktop virtual), fica abaixo da area.
pub fn frame_geometry(area: CaptureRect, min_y: i32) -> FrameGeometry {
    let pad = FRAME_THICKNESS + FRAME_GAP;
    let w = i32::try_from(area.width).unwrap_or(i32::MAX / 4);
    let h = i32::try_from(area.height).unwrap_or(i32::MAX / 4);
    let ring = (area.x - pad, area.y - pad, w + 2 * pad, h + 2 * pad);
    let label_above = area.y - pad - LABEL_H >= min_y;
    let (win_y, ring_top_local, label_y_local) = if label_above {
        (ring.1 - LABEL_H, LABEL_H, 0)
    } else {
        (ring.1, 0, ring.3)
    };
    let win_h = ring.3 + LABEL_H;
    let win_w = ring.2.max(LABEL_W);
    FrameGeometry {
        window: (ring.0, win_y, win_w, win_h),
        hole: (
            pad - FRAME_GAP,
            ring_top_local + pad - FRAME_GAP,
            w + 2 * FRAME_GAP,
            h + 2 * FRAME_GAP,
        ),
        label: (0, label_y_local, LABEL_W, LABEL_H),
    }
}

/// Pecas da moldura em coordenadas de tela (x, y, largura, altura): quatro faixas em volta da
/// area (topo, base, esquerda, direita) e a etiqueta. Usado no macOS e no Linux, onde cada peca e
/// uma janela retangular simples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameParts {
    pub strips: [(i32, i32, i32, i32); 4],
    pub label: (i32, i32, i32, i32),
}

pub fn frame_parts(area: CaptureRect, min_y: i32) -> FrameParts {
    let g = frame_geometry(area, min_y);
    let (wx, wy, _, _) = g.window;
    let (hx, hy, hw, hh) = g.hole;
    let t = FRAME_THICKNESS;
    let (ox, oy, ow, oh) = (wx + hx - t, wy + hy - t, hw + 2 * t, hh + 2 * t);
    let (lx, ly, lw, lh) = g.label;
    FrameParts {
        strips: [
            (ox, oy, ow, t),
            (ox, oy + oh - t, ow, t),
            (ox, oy + t, t, oh - 2 * t),
            (ox + ow - t, oy + t, t, oh - 2 * t),
        ],
        label: (wx + lx, wy + ly, lw, lh),
    }
}

#[cfg(windows)]
type NativeFrame = imp::FrameWindow;
#[cfg(target_os = "macos")]
type NativeFrame = mac::FrameWindows;
#[cfg(target_os = "linux")]
type NativeFrame = x11::FrameWindows;

/// Moldura de gravacao. `show` abre (ou move) a moldura; `set_label` troca o texto; `hide` fecha.
#[derive(Default)]
pub struct RecordingFrame {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    window: Option<NativeFrame>,
    shown: Option<CaptureRect>,
    label: String,
}

impl RecordingFrame {
    pub fn new() -> Self {
        Self::default()
    }

    pub const fn is_supported() -> bool {
        cfg!(any(windows, target_os = "macos", target_os = "linux"))
    }

    pub fn is_visible(&self) -> bool {
        self.shown.is_some()
    }

    /// Mostra a moldura em volta de `area` (pixels fisicos do desktop virtual).
    pub fn show(&mut self, area: CaptureRect, min_y: i32) {
        if self.shown == Some(area) {
            return;
        }
        self.hide();
        #[cfg(windows)]
        {
            self.window = imp::FrameWindow::open(frame_geometry(area, min_y), &self.label);
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            self.window = NativeFrame::open(frame_parts(area, min_y), &self.label);
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let _ = min_y;
        self.shown = Some(area);
    }

    pub fn set_label(&mut self, text: &str) {
        if self.label == text {
            return;
        }
        self.label = text.to_owned();
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if let Some(window) = &self.window {
            window.set_label(text);
        }
    }

    pub fn hide(&mut self) {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        {
            self.window = None;
        }
        self.shown = None;
    }
}

impl Drop for RecordingFrame {
    fn drop(&mut self) {
        self.hide();
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::mpsc;
    use std::thread::JoinHandle;

    use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CombineRgn, CreateRectRgn, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
        FillRect, InvalidateRect, SetBkMode, SetTextColor, SetWindowRgn, DT_LEFT, DT_SINGLELINE,
        DT_VCENTER, PAINTSTRUCT, RGN_DIFF, RGN_OR, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        GetWindowLongPtrW, GetWindowTextW, PostMessageW, PostQuitMessage, RegisterClassW,
        SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowTextW,
        ShowWindow, TranslateMessage, GWLP_USERDATA, HTTRANSPARENT, LWA_ALPHA, MSG,
        SW_SHOWNOACTIVATE, WM_CLOSE, WM_DESTROY, WM_NCHITTEST, WM_PAINT, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    use super::FrameGeometry;

    /// Excluir a janela de capturas de tela (Windows 10 2004+; ignorado se nao suportado).
    const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;
    const RED: COLORREF = 0x0026_26DC; // BGR de #DC2626
    const WHITE: COLORREF = 0x00FF_FFFF;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub struct FrameWindow {
        hwnd: isize,
        thread: Option<JoinHandle<()>>,
    }

    impl FrameWindow {
        pub fn open(geometry: FrameGeometry, label: &str) -> Option<Self> {
            let (tx, rx) = mpsc::channel::<isize>();
            let label = label.to_owned();
            let thread = std::thread::Builder::new()
                .name("litegif-recording-frame".into())
                .spawn(move || run_window(geometry, &label, &tx))
                .ok()?;
            match rx.recv() {
                Ok(hwnd) if hwnd != 0 => Some(Self {
                    hwnd,
                    thread: Some(thread),
                }),
                _ => {
                    let _ = thread.join();
                    None
                }
            }
        }

        pub fn set_label(&self, text: &str) {
            let w = wide(text);
            let hwnd = self.hwnd as HWND;
            // SAFETY: hwnd e uma janela viva deste processo (fechada so no Drop); SetWindowTextW
            // envia WM_SETTEXT de forma sincrona para a thread dona da janela.
            unsafe {
                SetWindowTextW(hwnd, w.as_ptr());
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
        }
    }

    impl Drop for FrameWindow {
        fn drop(&mut self) {
            // SAFETY: pede para a propria thread da janela fecha-la; a thread sai do loop no WM_QUIT.
            unsafe {
                PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn run_window(geometry: FrameGeometry, label: &str, tx: &mpsc::Sender<isize>) {
        let class_name = wide("LiteGifRecordingFrame");
        let title = wide(label);
        let (x, y, w, h) = geometry.window;
        // SAFETY: chamadas Win32 com buffers UTF-16 terminados em zero que vivem ate o fim da
        // funcao; a janela e criada, usada e destruida nesta mesma thread.
        unsafe {
            let hinstance = GetModuleHandleW(std::ptr::null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance,
                lpszClassName: class_name.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&class); // falha se ja registrada: tudo bem
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                x,
                y,
                w,
                h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                let _ = tx.send(0);
                return;
            }
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
            // Topo (y local) da faixa da etiqueta, lido no WM_PAINT.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, geometry.label.1 as isize);
            if super::EXCLUDE_FROM_CAPTURE.load(super::Ordering::Relaxed) {
                SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            }

            // Forma: (janela inteira menos o buraco) recortada ao anel + etiqueta.
            let (hx, hy, hw, hh) = geometry.hole;
            let t = super::FRAME_THICKNESS;
            let ring = CreateRectRgn(hx - t, hy - t, hx + hw + t, hy + hh + t);
            let hole = CreateRectRgn(hx, hy, hx + hw, hy + hh);
            CombineRgn(ring, ring, hole, RGN_DIFF);
            let (lx, ly, lw, lh) = geometry.label;
            let label_rgn = CreateRectRgn(lx, ly, lx + lw, ly + lh);
            CombineRgn(ring, ring, label_rgn, RGN_OR);
            DeleteObject(hole);
            DeleteObject(label_rgn);
            SetWindowRgn(hwnd, ring, 1); // o sistema passa a ser dono da regiao

            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = tx.send(hwnd as isize);

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCHITTEST => HTTRANSPARENT as LRESULT,
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let brush = CreateSolidBrush(RED);
                FillRect(hdc, &ps.rcPaint, brush);
                DeleteObject(brush);
                let mut buf = [0u16; 64];
                let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                if len > 0 {
                    SetBkMode(hdc, TRANSPARENT as i32);
                    SetTextColor(hdc, WHITE);
                    let label_top = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as i32;
                    let mut rect = RECT {
                        left: 8,
                        top: label_top,
                        right: super::LABEL_W,
                        bottom: label_top + super::LABEL_H,
                    };
                    DrawTextW(
                        hdc,
                        buf.as_ptr(),
                        len,
                        &mut rect,
                        DT_LEFT | DT_SINGLELINE | DT_VCENTER,
                    );
                }
                EndPaint(hwnd, &ps);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSBackingStoreType, NSColor, NSFont, NSScreen, NSStatusWindowLevel, NSTextField, NSWindow,
        NSWindowCollectionBehavior, NSWindowSharingType, NSWindowStyleMask,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

    use super::FrameParts;

    /// Janelas AppKit da moldura (so existem na thread principal).
    pub struct FrameWindows {
        windows: Vec<Retained<NSWindow>>,
        label: Retained<NSTextField>,
    }

    fn red() -> Retained<NSColor> {
        NSColor::colorWithSRGBRed_green_blue_alpha(0.862, 0.149, 0.149, 1.0)
    }

    /// Converte (x, y topo-esquerda, w, h) em pontos para o retangulo do Cocoa (origem embaixo).
    fn cocoa_rect(primary_height: f64, (x, y, w, h): (i32, i32, i32, i32)) -> NSRect {
        let (x, y, w, h) = (f64::from(x), f64::from(y), f64::from(w), f64::from(h));
        NSRect::new(NSPoint::new(x, primary_height - y - h), NSSize::new(w, h))
    }

    fn overlay_window(mtm: MainThreadMarker, rect: NSRect) -> Retained<NSWindow> {
        // SAFETY: inicializador padrao do NSWindow com estilo sem borda, chamado na thread principal.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: mantemos a posse com `Retained`; a janela nao deve se liberar sozinha ao fechar.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setBackgroundColor(Some(&red()));
        window.setOpaque(true);
        window.setHasShadow(false);
        window.setIgnoresMouseEvents(true);
        window.setLevel(NSStatusWindowLevel);
        if super::EXCLUDE_FROM_CAPTURE.load(super::Ordering::Relaxed) {
            window.setSharingType(NSWindowSharingType::None);
        }
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        window.orderFrontRegardless();
        window
    }

    impl FrameWindows {
        pub fn open(parts: FrameParts, label: &str) -> Option<Self> {
            let mtm = MainThreadMarker::new()?;
            let primary_height = NSScreen::screens(mtm).firstObject()?.frame().size.height;
            let windows: Vec<Retained<NSWindow>> = parts
                .strips
                .iter()
                .chain(std::iter::once(&parts.label))
                .map(|&r| overlay_window(mtm, cocoa_rect(primary_height, r)))
                .collect();
            let text = NSTextField::labelWithString(&NSString::from_str(label), mtm);
            text.setTextColor(Some(&NSColor::whiteColor()));
            text.setDrawsBackground(false);
            text.setFont(Some(&NSFont::boldSystemFontOfSize(12.0)));
            windows.last()?.setContentView(Some(&text));
            Some(Self {
                windows,
                label: text,
            })
        }

        pub fn set_label(&self, text: &str) {
            self.label.setStringValue(&NSString::from_str(text));
        }
    }

    impl Drop for FrameWindows {
        fn drop(&mut self) {
            for window in &self.windows {
                window.orderOut(None);
                window.close();
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        Arc, ConfigureWindowAux, ConnectionExt, CreateGCAux, CreateWindowAux, StackMode,
        WindowClass,
    };
    use x11rb::rust_connection::RustConnection;

    use super::FrameParts;

    /// Janelas X11 override-redirect da moldura (4 faixas + etiqueta).
    pub struct FrameWindows {
        conn: RustConnection,
        windows: Vec<u32>,
        gc: u32,
        font: u32,
        label_size: (u16, u16),
    }

    fn wayland_session() -> bool {
        std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t.eq_ignore_ascii_case("wayland"))
            || std::env::var("WAYLAND_DISPLAY").is_ok_and(|v| !v.trim().is_empty())
    }

    impl FrameWindows {
        pub fn open(parts: FrameParts, label: &str) -> Option<Self> {
            // No Wayland as coordenadas do XWayland nao batem com a captura do portal.
            if wayland_session() {
                return None;
            }
            let (conn, screen_num) = x11rb::connect(None).ok()?;
            let screen = conn.setup().roots.get(screen_num)?.clone();
            let red = conn
                .alloc_color(screen.default_colormap, 0xDCDC, 0x2626, 0x2626)
                .ok()?
                .reply()
                .ok()?
                .pixel;
            let mut windows = Vec::new();
            for &(x, y, w, h) in parts.strips.iter().chain(std::iter::once(&parts.label)) {
                let wid = conn.generate_id().ok()?;
                conn.create_window(
                    x11rb::COPY_DEPTH_FROM_PARENT,
                    wid,
                    screen.root,
                    i16::try_from(x).ok()?,
                    i16::try_from(y).ok()?,
                    u16::try_from(w.max(1)).ok()?,
                    u16::try_from(h.max(1)).ok()?,
                    0,
                    WindowClass::INPUT_OUTPUT,
                    x11rb::COPY_FROM_PARENT,
                    &CreateWindowAux::new()
                        .background_pixel(red)
                        .override_redirect(1),
                )
                .ok()?;
                conn.map_window(wid).ok()?;
                conn.configure_window(wid, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))
                    .ok()?;
                windows.push(wid);
            }
            let label_win = *windows.last()?;
            let font = conn.generate_id().ok()?;
            conn.open_font(font, b"fixed").ok()?;
            let gc = conn.generate_id().ok()?;
            conn.create_gc(
                gc,
                label_win,
                &CreateGCAux::new()
                    .foreground(screen.white_pixel)
                    .background(red)
                    .font(font),
            )
            .ok()?;
            let (_, _, lw, lh) = parts.label;
            let frame = Self {
                conn,
                windows,
                gc,
                font,
                label_size: (u16::try_from(lw).ok()?, u16::try_from(lh).ok()?),
            };
            frame.set_label(label);
            Some(frame)
        }

        /// Fontes X "fixed" so tem Latin-1: o "●" vira um circulo desenhado.
        pub fn set_label(&self, text: &str) {
            let Some(&win) = self.windows.last() else {
                return;
            };
            let (w, h) = self.label_size;
            let rest = text.trim_start_matches('●').trim();
            let bytes: Vec<u8> = rest
                .chars()
                .map(|c| if c.is_ascii() { c as u8 } else { b'?' })
                .collect();
            let _ = self.conn.clear_area(false, win, 0, 0, w, h);
            let mid = i16::try_from(h / 2).unwrap_or(12);
            if text.starts_with('●') {
                let _ = self.conn.poly_fill_arc(
                    win,
                    self.gc,
                    &[Arc {
                        x: 8,
                        y: mid - 4,
                        width: 8,
                        height: 8,
                        angle1: 0,
                        angle2: 360 * 64,
                    }],
                );
            }
            let _ = self.conn.image_text8(win, self.gc, 22, mid + 4, &bytes);
            let _ = self.conn.flush();
        }
    }

    impl Drop for FrameWindows {
        fn drop(&mut self) {
            for &wid in &self.windows {
                let _ = self.conn.destroy_window(wid);
            }
            let _ = self.conn.free_gc(self.gc);
            let _ = self.conn.close_font(self.font);
            let _ = self.conn.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: i32, y: i32, w: u32, h: u32) -> CaptureRect {
        CaptureRect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn frame_stays_outside_the_recorded_area() {
        let g = frame_geometry(area(200, 300, 640, 360), 0);
        let (wx, wy, ww, wh) = g.window;
        let (hx, hy, hw, hh) = g.hole;
        // O buraco (em coordenadas de tela) contem a area inteira, com folga.
        let hole_screen = (wx + hx, wy + hy, hw, hh);
        assert!(hole_screen.0 <= 200 && hole_screen.1 <= 300);
        assert!(hole_screen.0 + hole_screen.2 >= 840 && hole_screen.1 + hole_screen.3 >= 660);
        // A moldura (fora do buraco) cabe na janela.
        assert!(hx >= FRAME_THICKNESS && hy >= FRAME_THICKNESS);
        assert!(hx + hw + FRAME_THICKNESS <= ww && hy + hh + FRAME_THICKNESS <= wh);
        // Etiqueta acima do canto superior esquerdo.
        assert_eq!(g.label.1, 0);
        assert!(wy < 300 - FRAME_THICKNESS);
    }

    #[test]
    fn label_goes_below_when_the_area_touches_the_top_of_the_desktop() {
        let g = frame_geometry(area(0, 0, 400, 300), 0);
        assert!(g.label.1 > g.hole.1 + g.hole.3, "etiqueta embaixo da area");
        let (_, wy, _, _) = g.window;
        assert_eq!(wy, -(FRAME_THICKNESS + FRAME_GAP));
    }

    #[test]
    fn small_areas_still_fit_the_label() {
        let g = frame_geometry(area(500, 500, 40, 30), 0);
        assert!(g.window.2 >= LABEL_W);
    }

    #[test]
    fn strips_surround_the_area_without_touching_it() {
        let a = area(200, 300, 640, 360);
        let parts = frame_parts(a, 0);
        let [top, bottom, left, right] = parts.strips;
        let t = FRAME_THICKNESS;
        // Topo e base ficam acima/abaixo da area; laterais a esquerda/direita.
        assert!(top.1 + top.3 <= a.y && bottom.1 >= a.y + 360);
        assert!(left.0 + left.2 <= a.x && right.0 >= a.x + 640);
        assert_eq!((top.3, bottom.3, left.2, right.2), (t, t, t, t));
        // Juntas fecham o anel (laterais entre topo e base).
        assert_eq!(left.1, top.1 + t);
        assert_eq!(left.1 + left.3, bottom.1);
        assert_eq!(top.0 + top.2, right.0 + right.2);
        // Etiqueta acima do canto superior esquerdo, encostada no anel.
        assert_eq!(parts.label.1 + parts.label.3, top.1);
        assert_eq!(parts.label.0, top.0);
    }
}
