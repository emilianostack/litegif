//! H-018: segundo plano + atalhos globais, executado a cada quadro da interface.
//!
//! Experimento (2026-12-05, Windows): com a janela oculta (`Visible(false)`) o eframe para de
//! chamar `update()` e nem processa comandos vindos de outras threads; minimizada ou fora da tela
//! ele continua. Por isso "segundo plano" = janela **minimizada**, nunca oculta.

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use litegif_core::errors::LiteGifError;
use litegif_platform::{cursor_position, foreground_window_id};

use crate::hotkeys::{
    decide, pick_monitor, pick_window, BackgroundEvent, GlobalHotkeys, HotkeyAction, HotkeyContext,
    HotkeyDecision, HotkeyStatus,
};
use crate::state::{AppState, CaptureModeChoice, StatusMessage};
use crate::tray::Tray;

/// Espera entre minimizar a janela e iniciar a captura, para a animacao do sistema terminar e o
/// LiteGif nao aparecer no primeiro quadro.
pub const MINIMIZE_SETTLE: Duration = Duration::from_millis(400);
/// Espera entre restaurar a janela minimizada e abrir a selecao de area (ela mede a janela).
pub const RESTORE_SETTLE: Duration = Duration::from_millis(250);

#[derive(Debug, Default)]
pub struct HotkeyFlow {
    /// Atalho de area em andamento: numero de selecoes confirmadas antes de abrir a selecao.
    pub area_baseline: Option<u64>,
    pub open_overlay_at: Option<Instant>,
    pub pending_start: Option<Instant>,
    /// Gravacao iniciada por atalho: ao terminar, a janela volta com o editor.
    pub hotkey_recording: bool,
    pub quit_requested: bool,
    /// `--background`: quadros restantes ate minimizar. O eframe so torna a janela visivel depois
    /// de desenhar o primeiro quadro, o que desfaria um `Minimized(true)` enviado antes disso.
    pub minimize_in_frames: Option<u8>,
}

pub struct BackgroundRuntime {
    events: Receiver<BackgroundEvent>,
    hotkeys: Option<GlobalHotkeys>,
    tray: Option<Tray>,
    tray_language: Option<litegif_core::models::Language>,
    pub flow: HotkeyFlow,
}

impl BackgroundRuntime {
    /// Sem servicos do sistema (testes): os eventos chegam so pelo canal.
    pub fn new(events: Receiver<BackgroundEvent>) -> Self {
        Self {
            events,
            hotkeys: None,
            tray: None,
            tray_language: None,
            flow: HotkeyFlow::default(),
        }
    }

    pub fn with_services(mut self, hotkeys: Option<GlobalHotkeys>, tray: Option<Tray>) -> Self {
        self.hotkeys = hotkeys;
        self.tray = tray;
        self
    }

    pub fn start_minimized(mut self, minimized: bool) -> Self {
        self.flow.minimize_in_frames = minimized.then_some(2);
        self
    }

    pub fn quit_requested(&self) -> bool {
        self.flow.quit_requested
    }

    /// Processa eventos, temporizadores e o pedido de fechar a janela. Chamado no inicio de cada
    /// quadro, antes de desenhar a interface.
    pub fn frame(&mut self, ctx: &egui::Context, state: &mut AppState) {
        if let Some(hotkeys) = &mut self.hotkeys {
            hotkeys.set_enabled(state.settings.hotkeys_enabled);
            state.hotkey_status = hotkeys.status().clone();
        }
        state.tray_available = self.tray.is_some();
        if let Some(tray) = &self.tray {
            let lang = state.catalog.language();
            if self.tray_language != Some(lang) {
                tray.retranslate(&state.catalog);
                self.tray_language = Some(lang);
            }
        }
        if let Some(frames) = self.flow.minimize_in_frames {
            if frames == 0 {
                self.flow.minimize_in_frames = None;
                minimize(ctx);
            } else {
                self.flow.minimize_in_frames = Some(frames - 1);
                ctx.request_repaint();
            }
        }

        while let Ok(event) = self.events.try_recv() {
            self.handle_event(ctx, state, event);
        }
        self.drive_timers(ctx, state);
        self.handle_close_request(ctx, state);
    }

    fn handle_event(&mut self, ctx: &egui::Context, state: &mut AppState, event: BackgroundEvent) {
        match event {
            BackgroundEvent::ShowWindow => restore(ctx),
            BackgroundEvent::Quit => {
                self.flow.quit_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            BackgroundEvent::Hotkey(action) => self.handle_hotkey(ctx, state, action),
        }
    }

    fn handle_hotkey(&mut self, ctx: &egui::Context, state: &mut AppState, action: HotkeyAction) {
        let snapshot = state.recording_snapshot();
        let decision = decide(
            action,
            HotkeyContext {
                recording: snapshot.state,
                overlay_open: state.area_overlay.is_open || self.flow.open_overlay_at.is_some(),
                exporting: state.is_exporting(),
                start_pending: self.flow.pending_start.is_some(),
            },
        );
        match decision {
            HotkeyDecision::Stop => {
                let _ = state.stop_recording();
                self.flow.hotkey_recording = false;
                restore(ctx);
            }
            HotkeyDecision::CancelCountdown => {
                let _ = state.cancel_recording();
            }
            HotkeyDecision::CancelAreaSelection => {
                self.flow.open_overlay_at = None;
                self.flow.area_baseline = None;
                if state.area_overlay.is_open {
                    state.cancel_area_overlay();
                }
            }
            HotkeyDecision::CancelPendingStart => {
                self.flow.pending_start = None;
                self.flow.hotkey_recording = false;
                restore(ctx);
                state.update_ready_status_for_target();
            }
            HotkeyDecision::Ignore => {}
            HotkeyDecision::StartArea => {
                state.prepare_hotkey_capture();
                self.flow.area_baseline = Some(state.area_confirmations);
                if state.window_minimized {
                    restore(ctx);
                    self.flow.open_overlay_at = Some(Instant::now() + RESTORE_SETTLE);
                } else if state.open_area_overlay().is_err() {
                    self.flow.area_baseline = None;
                }
            }
            HotkeyDecision::StartWindow => {
                // Le a janela em primeiro plano antes de qualquer mudanca de foco.
                let foreground = foreground_window_id();
                state.prepare_hotkey_capture();
                state.refresh_windows();
                let own_title = state.catalog.t("app.title").to_owned();
                match pick_window(&state.windows, foreground, &own_title) {
                    Some(idx) => {
                        state.capture_mode = CaptureModeChoice::Window;
                        state.selected_window_idx = Some(idx);
                        self.schedule_start(ctx, state);
                    }
                    None => {
                        state.set_domain_error(&LiteGifError::new(
                            "error.hotkey.no_window",
                            "no window available for the window shortcut",
                        ));
                        restore(ctx);
                    }
                }
            }
            HotkeyDecision::StartScreen => {
                let cursor = cursor_position();
                state.prepare_hotkey_capture();
                state.refresh_monitors();
                match pick_monitor(&state.monitors, cursor) {
                    Some(idx) => {
                        state.capture_mode = CaptureModeChoice::Screen;
                        state.selected_monitor_idx = Some(idx);
                        self.schedule_start(ctx, state);
                    }
                    None => {
                        state.set_domain_error(&LiteGifError::new(
                            "error.capture.failed",
                            "no active monitors detected",
                        ));
                        restore(ctx);
                    }
                }
            }
        }
    }

    /// Minimiza o LiteGif (para nao aparecer na gravacao) e agenda o inicio sem contagem.
    fn schedule_start(&mut self, ctx: &egui::Context, state: &mut AppState) {
        state.update_ready_status_for_target();
        self.flow.hotkey_recording = true;
        if state.window_minimized {
            self.flow.pending_start = Some(Instant::now());
        } else {
            minimize(ctx);
            self.flow.pending_start = Some(Instant::now() + MINIMIZE_SETTLE);
        }
        ctx.request_repaint();
    }

    fn drive_timers(&mut self, ctx: &egui::Context, state: &mut AppState) {
        let now = Instant::now();

        if let Some(at) = self.flow.open_overlay_at {
            if now >= at {
                self.flow.open_overlay_at = None;
                if state.open_area_overlay().is_err() {
                    self.flow.area_baseline = None;
                }
            } else {
                ctx.request_repaint_after(at - now);
            }
        }

        // Selecao de area terminou (e a janela ja foi restaurada pela selecao): grava se confirmou.
        if let Some(baseline) = self.flow.area_baseline {
            let overlay_done = self.flow.open_overlay_at.is_none()
                && !state.area_overlay.is_open
                && state.area_overlay.saved_window.is_none();
            if overlay_done {
                self.flow.area_baseline = None;
                if state.area_confirmations > baseline {
                    self.schedule_start(ctx, state);
                }
            }
        }

        if let Some(at) = self.flow.pending_start {
            if now >= at {
                self.flow.pending_start = None;
                if state.start_recording_without_countdown().is_err() {
                    self.flow.hotkey_recording = false;
                    restore(ctx);
                }
            } else {
                ctx.request_repaint_after(at - now);
            }
        }

        // Gravacao por atalho terminou sozinha (ex.: a janela gravada foi fechada): mostra o editor.
        if self.flow.hotkey_recording
            && self.flow.pending_start.is_none()
            && !state.recording_controller.is_active()
        {
            let _ = state.recording_snapshot();
            self.flow.hotkey_recording = false;
            restore(ctx);
        }
    }

    fn handle_close_request(&mut self, ctx: &egui::Context, state: &mut AppState) {
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if close_requested && state.settings.keep_in_background && !self.flow.quit_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            minimize(ctx);
            state.status = StatusMessage::simple("background.status.hidden");
        }
    }
}

fn minimize(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
}

fn restore(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

/// Texto de estado dos atalhos para a tela de captura.
pub fn hotkey_status_text(state: &AppState) -> String {
    let catalog = &state.catalog;
    match &state.hotkey_status {
        HotkeyStatus::Off => catalog.t("hotkeys.status.off").to_owned(),
        HotkeyStatus::Active { failed } if failed.is_empty() => {
            catalog.t("hotkeys.status.active").to_owned()
        }
        HotkeyStatus::Active { failed } => {
            let os = litegif_core::settings::TargetOsKind::current();
            let list = failed
                .iter()
                .map(|&a| crate::hotkeys::shortcut_label(a, os))
                .collect::<Vec<_>>()
                .join(", ");
            catalog.tf("hotkeys.status.failed", &[("shortcuts", &list)])
        }
        HotkeyStatus::Unsupported => catalog.t("hotkeys.status.unsupported").to_owned(),
        HotkeyStatus::Error(details) => catalog.tf("hotkeys.status.error", &[("details", details)]),
    }
}
