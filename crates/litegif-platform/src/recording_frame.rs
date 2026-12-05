//! H-020: moldura que destaca na tela a area sendo gravada.
//!
//! A moldura e desenhada **por fora** da area (nunca entra no GIF), numa janela nativa sempre no
//! topo, transparente a cliques, que nao rouba o foco e pede ao sistema para ficar fora de
//! capturas de tela. Uma etiqueta ("● REC 00:05") fica colada na moldura.
//!
//! Implementada no Windows (Win32 + GDI). Nos demais sistemas [`RecordingFrame`] nao faz nada
//! (`is_supported() == false`).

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

/// Moldura de gravacao. `show` abre (ou move) a moldura; `set_label` troca o texto; `hide` fecha.
#[derive(Default)]
pub struct RecordingFrame {
    #[cfg(windows)]
    window: Option<imp::FrameWindow>,
    shown: Option<CaptureRect>,
    label: String,
}

impl RecordingFrame {
    pub fn new() -> Self {
        Self::default()
    }

    pub const fn is_supported() -> bool {
        cfg!(windows)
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
        #[cfg(not(windows))]
        let _ = min_y;
        self.shown = Some(area);
    }

    pub fn set_label(&mut self, text: &str) {
        if self.label == text {
            return;
        }
        self.label = text.to_owned();
        #[cfg(windows)]
        if let Some(window) = &self.window {
            window.set_label(text);
        }
    }

    pub fn hide(&mut self) {
        #[cfg(windows)]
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
}
