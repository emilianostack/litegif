use std::time::Duration;

use egui::Color32;
use litegif_platform::RecordingState;

use litegif_core::settings::TargetOsKind;

use crate::hotkeys::{shortcut_label, HotkeyAction};
use crate::state::{format_mm_ss, AppState, CaptureModeChoice, StatusMessage};
use crate::ui::background::hotkey_status_text;

const COLOR_RECORD_DOT: Color32 = Color32::from_rgb(0xDC, 0x26, 0x26);

pub fn show_capture_view(ctx: &egui::Context, ui: &mut egui::Ui, state: &mut AppState) {
    let snap = state.recording_snapshot();
    let is_recording_busy = !matches!(snap.state, RecordingState::Idle);

    if is_recording_busy {
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    ui.add_space(6.0);

    // Capture mode & target configuration (disabled during countdown/active recording)
    ui.add_enabled_ui(!is_recording_busy, |ui| {
        ui.group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.strong(state.catalog.t("capture.mode.title"));
            ui.add_space(4.0);

            let mut mode = state.capture_mode;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .radio_value(
                        &mut mode,
                        CaptureModeChoice::Area,
                        state.catalog.t("capture.mode.area"),
                    )
                    .changed()
                {
                    state.set_capture_mode(mode);
                }
                if ui
                    .radio_value(
                        &mut mode,
                        CaptureModeChoice::Window,
                        state.catalog.t("capture.mode.window"),
                    )
                    .changed()
                {
                    state.set_capture_mode(mode);
                }
                if ui
                    .radio_value(
                        &mut mode,
                        CaptureModeChoice::Screen,
                        state.catalog.t("capture.mode.screen"),
                    )
                    .changed()
                {
                    state.set_capture_mode(mode);
                }
            });

            ui.separator();

            match state.capture_mode {
                CaptureModeChoice::Area => show_area_mode_controls(ui, state),
                CaptureModeChoice::Window => show_window_mode_controls(ui, state),
                CaptureModeChoice::Screen => show_screen_mode_controls(ui, state),
            }
        });
    });

    ui.add_space(10.0);

    // Target summary (Ref. B-003: never duplicates monitor resolution in parentheses)
    ui.label(state.rendered_target_summary());

    ui.add_space(12.0);

    // RecordingBar
    show_recording_bar(ui, state, snap.state);

    ui.add_space(12.0);
    show_hotkeys_panel(ui, state);
    ui.add_space(8.0);
    show_mcp_panel(ui, state);
}

/// H-022: copia a configuracao do MCP com o caminho real deste executavel (sem placeholder).
fn show_mcp_panel(ui: &mut egui::Ui, state: &mut AppState) {
    egui::CollapsingHeader::new(state.catalog.t("mcp.panel.title"))
        .id_salt("capture_mcp_panel")
        .default_open(false)
        .show(ui, |ui| {
            ui.label(state.catalog.t("mcp.panel.hint"));
            ui.add_space(4.0);
            let exe = std::env::current_exe().ok();
            ui.horizontal_wrapped(|ui| {
                let desktop = ui.add_enabled(
                    exe.is_some(),
                    egui::Button::new(state.catalog.t("mcp.copy_desktop")),
                );
                if desktop.clicked() {
                    if let Some(exe) = &exe {
                        ui.ctx().copy_text(crate::mcp::claude_desktop_config(exe));
                        state.status = StatusMessage::simple("mcp.copied");
                    }
                }
                let code = ui.add_enabled(
                    exe.is_some(),
                    egui::Button::new(state.catalog.t("mcp.copy_code")),
                );
                if code.clicked() {
                    if let Some(exe) = &exe {
                        ui.ctx().copy_text(crate::mcp::claude_code_command(exe));
                        state.status = StatusMessage::simple("mcp.copied");
                    }
                }
            });
            ui.add(egui::Label::new(
                egui::RichText::new(state.catalog.t("mcp.panel.cli"))
                    .small()
                    .weak(),
            ));
        });
}

/// H-018: atalhos globais (teclas por sistema), estado do registro e opcoes de segundo plano.
fn show_hotkeys_panel(ui: &mut egui::Ui, state: &mut AppState) {
    let os = TargetOsKind::current();
    egui::CollapsingHeader::new(state.catalog.t("hotkeys.title"))
        .id_salt("capture_hotkeys_panel")
        .default_open(true)
        .show(ui, |ui| {
            ui.label(state.catalog.t("hotkeys.hint"));
            ui.add_space(4.0);
            for action in HotkeyAction::ALL {
                let shortcut = shortcut_label(action, os);
                let line = state.catalog.tf(
                    "hotkeys.item",
                    &[
                        ("shortcut", &shortcut),
                        ("mode", state.catalog.t(action.mode_key())),
                    ],
                );
                ui.monospace(line);
            }
            ui.add_space(4.0);
            ui.small(hotkey_status_text(state));
            ui.add_space(4.0);

            let mut enabled = state.settings.hotkeys_enabled;
            let enabled_label = state.catalog.t("hotkeys.enabled").to_owned();
            if ui.checkbox(&mut enabled, enabled_label).changed() {
                state.settings.hotkeys_enabled = enabled;
                persist_settings(state);
            }
            let mut keep = state.settings.keep_in_background;
            let keep_label = state.catalog.t("hotkeys.keep_background").to_owned();
            if ui.checkbox(&mut keep, keep_label).changed() {
                state.settings.keep_in_background = keep;
                persist_settings(state);
            }
            if state.settings.keep_in_background {
                let hint = if state.tray_available {
                    "hotkeys.keep_background.tray"
                } else {
                    "hotkeys.keep_background.no_tray"
                };
                ui.small(state.catalog.t(hint));
            }
        });
}

fn persist_settings(state: &mut AppState) {
    if let Err(err) = state.settings_store.save_atomic(&state.settings) {
        state.set_domain_error(&err);
    }
}

fn show_area_mode_controls(ui: &mut egui::Ui, state: &mut AppState) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(state.catalog.t("capture.area.select_btn"))
            .clicked()
        {
            let _ = state.open_area_overlay();
        }

        let summary = if let Some(rect) = state.selected_area {
            let w = rect.width.to_string();
            let h = rect.height.to_string();
            let left = rect.x.to_string();
            let top = rect.y.to_string();
            state.catalog.tf(
                "capture.area.selected",
                &[
                    ("width", &w),
                    ("height", &h),
                    ("left", &left),
                    ("top", &top),
                ],
            )
        } else {
            state.catalog.t("capture.area.none").to_owned()
        };
        ui.label(summary);
    });
}

fn show_window_mode_controls(ui: &mut egui::Ui, state: &mut AppState) {
    ui.horizontal_wrapped(|ui| {
        // H-023: escolher a janela clicando nela na tela (mesmo seletor do atalho).
        if ui
            .button(state.catalog.t("capture.window.pick_btn"))
            .clicked()
        {
            let _ = state.open_window_picker();
        }
        ui.label(state.catalog.t("capture.window.label"));

        if state.windows.is_empty() {
            ui.label(state.catalog.t("capture.window.empty"));
        } else {
            let current_idx = state
                .selected_window_idx
                .unwrap_or(0)
                .min(state.windows.len() - 1);
            let selected_text = format!(
                "{} ({}x{})",
                state.windows[current_idx].title,
                state.windows[current_idx].rect.width,
                state.windows[current_idx].rect.height
            );

            let mut next_idx = current_idx;
            egui::ComboBox::from_id_salt("capture_window_combo")
                .selected_text(selected_text)
                .width(340.0)
                .show_ui(ui, |ui| {
                    for (idx, win) in state.windows.iter().enumerate() {
                        let item_label =
                            format!("{} ({}x{})", win.title, win.rect.width, win.rect.height);
                        ui.selectable_value(&mut next_idx, idx, item_label);
                    }
                });

            if Some(next_idx) != state.selected_window_idx {
                state.selected_window_idx = Some(next_idx);
                state.update_ready_status_for_target();
            }
        }

        if ui
            .button(state.catalog.t("capture.action.refresh"))
            .clicked()
        {
            state.refresh_windows();
            state.update_ready_status_for_target();
        }
    });
}

fn show_screen_mode_controls(ui: &mut egui::Ui, state: &mut AppState) {
    ui.horizontal_wrapped(|ui| {
        ui.label(state.catalog.t("capture.screen.label"));

        if state.monitors.is_empty() {
            ui.label(state.catalog.t("capture.screen.empty"));
        } else {
            let current_idx = state
                .selected_monitor_idx
                .unwrap_or(0)
                .min(state.monitors.len() - 1);
            let combo_labels: Vec<String> = state
                .monitors
                .iter()
                .map(|m| state.format_monitor_combo_item(m))
                .collect();

            let mut next_idx = current_idx;
            egui::ComboBox::from_id_salt("capture_monitor_combo")
                .selected_text(&combo_labels[current_idx])
                .width(320.0)
                .show_ui(ui, |ui| {
                    for (idx, label) in combo_labels.iter().enumerate() {
                        ui.selectable_value(&mut next_idx, idx, label);
                    }
                });

            if Some(next_idx) != state.selected_monitor_idx {
                state.selected_monitor_idx = Some(next_idx);
                state.update_ready_status_for_target();
            }
        }

        if ui
            .button(state.catalog.t("capture.action.refresh"))
            .clicked()
        {
            state.refresh_monitors();
            state.update_ready_status_for_target();
        }
    });
}

fn show_recording_bar(ui: &mut egui::Ui, state: &mut AppState, rec_state: RecordingState) {
    ui.group(|ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| match rec_state {
            RecordingState::Idle => {
                let record_label = format!("⏺ {}", state.catalog.t("capture.action.record"));
                if ui.button(record_label).clicked() {
                    let _ = state.start_recording();
                }
            }
            RecordingState::Countdown { remaining_secs } => {
                let secs_s = remaining_secs.to_string();
                let countdown_msg = state
                    .catalog
                    .tf("capture.recording.countdown", &[("seconds", &secs_s)]);
                ui.strong(countdown_msg);
                ui.add_space(12.0);
                // Stop disabled during countdown; Cancel enabled
                ui.add_enabled(
                    false,
                    egui::Button::new(state.catalog.t("capture.action.stop")),
                );
                if ui
                    .button(state.catalog.t("capture.action.cancel"))
                    .clicked()
                {
                    let _ = state.cancel_recording();
                }
            }
            RecordingState::Recording { elapsed_ms, .. } => {
                ui.colored_label(
                    COLOR_RECORD_DOT,
                    format!("● {}", state.catalog.t("capture.recording.active")),
                );
                let mm_ss = format_mm_ss(elapsed_ms);
                let elapsed_text = state
                    .catalog
                    .tf("capture.recording.elapsed", &[("elapsed", &mm_ss)]);
                ui.monospace(elapsed_text);
                ui.add_space(12.0);

                if ui.button(state.catalog.t("capture.action.stop")).clicked() {
                    let _ = state.stop_recording();
                }
                if ui
                    .button(state.catalog.t("capture.action.cancel"))
                    .clicked()
                {
                    let _ = state.cancel_recording();
                }
            }
            RecordingState::Stopping => {
                ui.spinner();
                ui.add_enabled(
                    false,
                    egui::Button::new(state.catalog.t("capture.action.stop")),
                );
                ui.add_enabled(
                    false,
                    egui::Button::new(state.catalog.t("capture.action.cancel")),
                );
            }
        });
    });
}
