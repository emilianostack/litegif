//! H-018: atalhos globais para gravar area, janela ou tela inteira com o LiteGif em segundo plano.
//!
//! Teclas padrao (ADR-012): `Alt+Shift+1/2/3` no Windows e Linux (X11) e `Ctrl+Shift+1/2/3`
//! (⌃⇧1/2/3) no macOS. Apertar uma vez inicia a gravacao; apertar de novo (qualquer um dos tres)
//! para e abre o editor.
//!
//! A logica de decisao e pura (testavel sem janela); o registro no sistema fica em
//! [`GlobalHotkeys`], que encaminha os eventos para um canal e acorda o eframe.

use std::sync::mpsc::Sender;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use litegif_core::settings::TargetOsKind;
use litegif_platform::{MonitorInfo, RecordingState, WindowInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    Area,
    Window,
    Screen,
}

impl HotkeyAction {
    pub const ALL: [Self; 3] = [Self::Area, Self::Window, Self::Screen];

    fn digit(self) -> (Code, char) {
        match self {
            Self::Area => (Code::Digit1, '1'),
            Self::Window => (Code::Digit2, '2'),
            Self::Screen => (Code::Digit3, '3'),
        }
    }

    /// Chave i18n do modo de captura correspondente.
    pub fn mode_key(self) -> &'static str {
        match self {
            Self::Area => "capture.mode.area",
            Self::Window => "capture.mode.window",
            Self::Screen => "capture.mode.screen",
        }
    }
}

/// Modificadores padrao por sistema. `Alt+Shift` evita `Ctrl+Alt` (AltGr no teclado ABNT2) e os
/// atalhos de sistema com a tecla Windows; no macOS `⌘⇧3/4/5` sao capturas de tela do sistema,
/// entao usamos `⌃⇧`.
pub fn modifiers_for(os: TargetOsKind) -> Modifiers {
    match os {
        TargetOsKind::MacOs => Modifiers::CONTROL | Modifiers::SHIFT,
        TargetOsKind::Windows | TargetOsKind::Linux => Modifiers::ALT | Modifiers::SHIFT,
    }
}

pub fn hotkey_for(action: HotkeyAction, os: TargetOsKind) -> HotKey {
    HotKey::new(Some(modifiers_for(os)), action.digit().0)
}

/// Texto do atalho como a pessoa o ve no teclado (`Alt+Shift+1` ou `⌃⇧1`).
pub fn shortcut_label(action: HotkeyAction, os: TargetOsKind) -> String {
    let digit = action.digit().1;
    match os {
        TargetOsKind::MacOs => format!("⌃⇧{digit}"),
        TargetOsKind::Windows | TargetOsKind::Linux => format!("Alt+Shift+{digit}"),
    }
}

/// Eventos vindos de fora do ciclo de desenho (atalhos globais e icone da bandeja).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundEvent {
    Hotkey(HotkeyAction),
    ShowWindow,
    Quit,
}

/// O que fazer quando um atalho e apertado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyDecision {
    StartArea,
    StartWindow,
    StartScreen,
    /// Gravando: para e abre o editor.
    Stop,
    /// Contagem regressiva (gravacao iniciada pelo botao): cancela.
    CancelCountdown,
    /// Selecao de area aberta: cancela a selecao.
    CancelAreaSelection,
    /// Gravacao agendada (janela ainda minimizando): desiste antes de comecar.
    CancelPendingStart,
    /// Exportando ou finalizando a gravacao: nada a fazer agora.
    Ignore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotkeyContext {
    pub recording: RecordingState,
    pub overlay_open: bool,
    pub exporting: bool,
    pub start_pending: bool,
}

pub fn decide(action: HotkeyAction, ctx: HotkeyContext) -> HotkeyDecision {
    match ctx.recording {
        RecordingState::Recording { .. } => return HotkeyDecision::Stop,
        RecordingState::Countdown { .. } => return HotkeyDecision::CancelCountdown,
        RecordingState::Stopping => return HotkeyDecision::Ignore,
        RecordingState::Idle => {}
    }
    if ctx.start_pending {
        return HotkeyDecision::CancelPendingStart;
    }
    if ctx.overlay_open {
        return HotkeyDecision::CancelAreaSelection;
    }
    if ctx.exporting {
        return HotkeyDecision::Ignore;
    }
    match action {
        HotkeyAction::Area => HotkeyDecision::StartArea,
        HotkeyAction::Window => HotkeyDecision::StartWindow,
        HotkeyAction::Screen => HotkeyDecision::StartScreen,
    }
}

/// Janela a gravar: a que esta em primeiro plano, se o sistema informar e nao for o LiteGif;
/// senao a primeira janela listada que nao seja o LiteGif.
pub fn pick_window(
    windows: &[WindowInfo],
    foreground: Option<u64>,
    own_title: &str,
) -> Option<usize> {
    let is_own = |w: &WindowInfo| w.title.trim() == own_title;
    if let Some(fg) = foreground {
        if let Some(idx) = windows.iter().position(|w| w.id == fg && !is_own(w)) {
            return Some(idx);
        }
    }
    windows.iter().position(|w| !is_own(w))
}

/// Monitor a gravar: o que contem o cursor; senao o principal; senao o primeiro.
pub fn pick_monitor(monitors: &[MonitorInfo], cursor: Option<(i32, i32)>) -> Option<usize> {
    if let Some((x, y)) = cursor {
        let hit = monitors.iter().position(|m| {
            let r = m.rect;
            x >= r.x
                && y >= r.y
                && i64::from(x) < i64::from(r.x) + i64::from(r.width)
                && i64::from(y) < i64::from(r.y) + i64::from(r.height)
        });
        if hit.is_some() {
            return hit;
        }
    }
    monitors
        .iter()
        .position(|m| m.is_primary)
        .or_else(|| (!monitors.is_empty()).then_some(0))
}

/// Sessao Wayland: o protocolo nao permite atalhos globais para aplicativos (o registro via
/// XWayland so funcionaria com janelas X11 em foco), entao nao registramos.
pub fn is_wayland_session(xdg_session_type: Option<&str>, wayland_display: Option<&str>) -> bool {
    let non_empty = |v: Option<&str>| v.is_some_and(|s| !s.trim().is_empty());
    xdg_session_type.is_some_and(|t| t.trim().eq_ignore_ascii_case("wayland"))
        || non_empty(wayland_display)
}

fn current_session_is_wayland() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let xdg = std::env::var("XDG_SESSION_TYPE").ok();
    let wl = std::env::var("WAYLAND_DISPLAY").ok();
    is_wayland_session(xdg.as_deref(), wl.as_deref())
}

/// Resultado do registro mostrado na interface.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum HotkeyStatus {
    #[default]
    Off,
    /// Todos os atalhos registrados, exceto os listados em `failed` (em uso por outro programa).
    Active { failed: Vec<HotkeyAction> },
    /// Wayland: atalhos globais nao suportados.
    Unsupported,
    /// Falha ao iniciar o servico de atalhos (ex.: sem servidor X).
    Error(String),
}

/// Registro dos atalhos no sistema. Criado na thread do event loop (exigencia do Windows e do
/// macOS); os eventos vao para `sender` e acordam a interface via `egui::Context::request_repaint`.
pub struct GlobalHotkeys {
    manager: Option<GlobalHotKeyManager>,
    registered: Vec<HotKey>,
    os: TargetOsKind,
    status: HotkeyStatus,
}

impl GlobalHotkeys {
    pub fn new(sender: Sender<BackgroundEvent>, ctx: egui::Context) -> Self {
        let os = TargetOsKind::current();
        if current_session_is_wayland() {
            return Self {
                manager: None,
                registered: Vec::new(),
                os,
                status: HotkeyStatus::Unsupported,
            };
        }
        let ids: Vec<(u32, HotkeyAction)> = HotkeyAction::ALL
            .iter()
            .map(|&a| (hotkey_for(a, os).id(), a))
            .collect();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state() != HotKeyState::Pressed {
                return;
            }
            if let Some(&(_, action)) = ids.iter().find(|(id, _)| *id == event.id()) {
                let _ = sender.send(BackgroundEvent::Hotkey(action));
                ctx.request_repaint();
            }
        }));
        match GlobalHotKeyManager::new() {
            Ok(manager) => Self {
                manager: Some(manager),
                registered: Vec::new(),
                os,
                status: HotkeyStatus::Off,
            },
            Err(err) => Self {
                manager: None,
                registered: Vec::new(),
                os,
                status: HotkeyStatus::Error(err.to_string()),
            },
        }
    }

    pub fn status(&self) -> &HotkeyStatus {
        &self.status
    }

    /// Liga ou desliga os atalhos conforme a configuracao. Idempotente.
    pub fn set_enabled(&mut self, enabled: bool) {
        let Some(manager) = &self.manager else {
            return;
        };
        if enabled && self.registered.is_empty() && matches!(self.status, HotkeyStatus::Off) {
            let mut failed = Vec::new();
            for action in HotkeyAction::ALL {
                let hotkey = hotkey_for(action, self.os);
                match manager.register(hotkey) {
                    Ok(()) => self.registered.push(hotkey),
                    Err(_) => failed.push(action),
                }
            }
            self.status = HotkeyStatus::Active { failed };
        } else if !enabled && matches!(self.status, HotkeyStatus::Active { .. }) {
            for hotkey in self.registered.drain(..) {
                let _ = manager.unregister(hotkey);
            }
            self.status = HotkeyStatus::Off;
        }
    }
}

impl Drop for GlobalHotkeys {
    fn drop(&mut self) {
        if let Some(manager) = &self.manager {
            for hotkey in self.registered.drain(..) {
                let _ = manager.unregister(hotkey);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litegif_core::models::CaptureRect;

    fn idle() -> HotkeyContext {
        HotkeyContext {
            recording: RecordingState::Idle,
            overlay_open: false,
            exporting: false,
            start_pending: false,
        }
    }

    #[test]
    fn default_shortcuts_avoid_os_conflicts() {
        for os in [TargetOsKind::Windows, TargetOsKind::Linux] {
            let mods = modifiers_for(os);
            assert_eq!(mods, Modifiers::ALT | Modifiers::SHIFT);
            assert!(
                !mods.contains(Modifiers::CONTROL),
                "Ctrl+Alt = AltGr (ABNT2)"
            );
            assert!(
                !mods.contains(Modifiers::META),
                "Win+... reservado pelo sistema"
            );
            assert_eq!(shortcut_label(HotkeyAction::Window, os), "Alt+Shift+2");
        }
        let mac = modifiers_for(TargetOsKind::MacOs);
        assert!(
            !mac.contains(Modifiers::META),
            "Cmd+Shift+3/4/5 sao do macOS"
        );
        assert_eq!(
            shortcut_label(HotkeyAction::Screen, TargetOsKind::MacOs),
            "⌃⇧3"
        );

        let ids: Vec<u32> = HotkeyAction::ALL
            .iter()
            .map(|&a| hotkey_for(a, TargetOsKind::Windows).id())
            .collect();
        assert_ne!(ids[0], ids[1]);
        assert_ne!(ids[1], ids[2]);
    }

    #[test]
    fn press_once_starts_and_press_again_stops() {
        assert_eq!(
            decide(HotkeyAction::Area, idle()),
            HotkeyDecision::StartArea
        );
        assert_eq!(
            decide(HotkeyAction::Window, idle()),
            HotkeyDecision::StartWindow
        );
        assert_eq!(
            decide(HotkeyAction::Screen, idle()),
            HotkeyDecision::StartScreen
        );

        let recording = HotkeyContext {
            recording: RecordingState::Recording {
                elapsed_ms: 900,
                frames_captured: 9,
            },
            ..idle()
        };
        for action in HotkeyAction::ALL {
            assert_eq!(decide(action, recording), HotkeyDecision::Stop);
        }

        let countdown = HotkeyContext {
            recording: RecordingState::Countdown { remaining_secs: 2 },
            ..idle()
        };
        assert_eq!(
            decide(HotkeyAction::Area, countdown),
            HotkeyDecision::CancelCountdown
        );
        let stopping = HotkeyContext {
            recording: RecordingState::Stopping,
            ..idle()
        };
        assert_eq!(decide(HotkeyAction::Area, stopping), HotkeyDecision::Ignore);
    }

    #[test]
    fn second_press_cancels_selection_or_pending_start_and_export_blocks_new_recordings() {
        let overlay = HotkeyContext {
            overlay_open: true,
            ..idle()
        };
        assert_eq!(
            decide(HotkeyAction::Area, overlay),
            HotkeyDecision::CancelAreaSelection
        );
        let pending = HotkeyContext {
            start_pending: true,
            ..idle()
        };
        assert_eq!(
            decide(HotkeyAction::Screen, pending),
            HotkeyDecision::CancelPendingStart
        );
        let exporting = HotkeyContext {
            exporting: true,
            ..idle()
        };
        assert_eq!(
            decide(HotkeyAction::Screen, exporting),
            HotkeyDecision::Ignore
        );
    }

    fn win(id: u64, title: &str) -> WindowInfo {
        WindowInfo {
            id,
            title: title.into(),
            rect: CaptureRect {
                x: 0,
                y: 0,
                width: 400,
                height: 300,
            },
        }
    }

    #[test]
    fn picks_foreground_window_but_never_litegif_itself() {
        let windows = vec![win(1, "LiteGif"), win(2, "Navegador"), win(3, "Editor")];
        assert_eq!(pick_window(&windows, Some(3), "LiteGif"), Some(2));
        assert_eq!(pick_window(&windows, Some(1), "LiteGif"), Some(1));
        assert_eq!(pick_window(&windows, Some(99), "LiteGif"), Some(1));
        assert_eq!(pick_window(&windows, None, "LiteGif"), Some(1));
        assert_eq!(pick_window(&[win(1, "LiteGif")], None, "LiteGif"), None);
        assert_eq!(pick_window(&[], Some(1), "LiteGif"), None);
    }

    fn mon(id: u32, x: i32, primary: bool) -> MonitorInfo {
        MonitorInfo {
            id,
            name: format!("M{id}"),
            rect: CaptureRect {
                x,
                y: 0,
                width: 1920,
                height: 1080,
            },
            is_primary: primary,
            scale_factor_milli: 1000,
        }
    }

    #[test]
    fn picks_monitor_under_cursor_then_primary() {
        let monitors = vec![mon(1, -1920, false), mon(2, 0, true)];
        assert_eq!(pick_monitor(&monitors, Some((-10, 500))), Some(0));
        assert_eq!(pick_monitor(&monitors, Some((0, 0))), Some(1));
        assert_eq!(
            pick_monitor(&monitors, Some((1920, 0))),
            Some(1),
            "fora: principal"
        );
        assert_eq!(pick_monitor(&monitors, None), Some(1));
        assert_eq!(pick_monitor(&[mon(5, 0, false)], None), Some(0));
        assert_eq!(pick_monitor(&[], None), None);
    }

    #[test]
    fn detects_wayland_sessions() {
        assert!(is_wayland_session(Some("wayland"), None));
        assert!(is_wayland_session(Some("x11"), Some("wayland-0")));
        assert!(!is_wayland_session(Some("x11"), None));
        assert!(!is_wayland_session(None, Some("  ")));
        assert!(!is_wayland_session(None, None));
    }
}
