use std::time::Duration;

use egui::{Align2, Color32, CursorIcon, FontId, Key, PointerButton, Pos2, Rect, Sense, Stroke};
use litegif_core::models::CaptureRect;
use litegif_platform::RecordingState;

use crate::state::{format_mm_ss, AppState, CaptureModeChoice};
use crate::ui::draw_rect_outline;

const COLOR_VALID_GREEN: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
const COLOR_INVALID_RED: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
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

    // Multi-monitor fullscreen AreaOverlay when active
    if state.area_overlay.is_open {
        show_area_overlay_viewport(ctx, state);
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

fn show_area_overlay_viewport(ctx: &egui::Context, state: &mut AppState) {
    let Some(bounds) = state.area_overlay.desktop_bounds else {
        state.area_overlay.is_open = false;
        return;
    };

    let viewport_id = egui::ViewportId::from_hash_of("litegif_area_overlay_viewport");
    let builder = egui::ViewportBuilder::default()
        .with_title("LiteGif Area Selection")
        .with_position([bounds.x as f32, bounds.y as f32])
        .with_inner_size([bounds.width as f32, bounds.height as f32])
        .with_decorations(false)
        .with_always_on_top()
        .with_transparent(true);

    let hint_text = state.catalog.t("capture.overlay.hint").to_owned();
    let mut cancelled = false;
    let mut finalized_rect: Option<CaptureRect> = None;

    ctx.show_viewport_immediate(viewport_id, builder, |overlay_ctx, _class| {
        overlay_ctx.set_cursor_icon(CursorIcon::Crosshair);

        let esc_pressed =
            overlay_ctx.input(|i| i.key_pressed(Key::Escape) || i.viewport().close_requested());
        if esc_pressed {
            cancelled = true;
            return;
        }

        let panel_frame = egui::Frame::NONE.fill(Color32::from_rgba_unmultiplied(15, 23, 42, 115));
        egui::CentralPanel::default()
            .frame(panel_frame)
            .show(overlay_ctx, |ui| {
                let full_rect = ui.max_rect();
                let resp = ui.allocate_rect(full_rect, Sense::click_and_drag());

                if resp.clicked_by(PointerButton::Secondary)
                    || overlay_ctx.input(|i| i.pointer.button_pressed(PointerButton::Secondary))
                {
                    cancelled = true;
                    return;
                }

                let to_virtual = |p: Pos2| -> (i32, i32) {
                    let vx = bounds
                        .x
                        .saturating_add((p.x - full_rect.min.x).round() as i32);
                    let vy = bounds
                        .y
                        .saturating_add((p.y - full_rect.min.y).round() as i32);
                    (vx, vy)
                };

                if overlay_ctx.input(|i| i.pointer.button_pressed(PointerButton::Primary)) {
                    if let Some(pos) = overlay_ctx.input(|i| i.pointer.interact_pos()) {
                        let (vx, vy) = to_virtual(pos);
                        state.area_overlay.begin_drag(vx, vy);
                    }
                } else if overlay_ctx.input(|i| i.pointer.button_down(PointerButton::Primary)) {
                    if let Some(pos) = overlay_ctx.input(|i| i.pointer.interact_pos()) {
                        let (vx, vy) = to_virtual(pos);
                        state.area_overlay.update_drag(vx, vy);
                    }
                } else if state.area_overlay.drag_anchor.is_some()
                    && overlay_ctx.input(|i| i.pointer.button_released(PointerButton::Primary))
                {
                    if let Some(pos) = overlay_ctx.input(|i| i.pointer.interact_pos()) {
                        let (vx, vy) = to_virtual(pos);
                        state.area_overlay.update_drag(vx, vy);
                    }
                    finalized_rect = state.area_overlay.finish_drag();
                }

                let painter = ui.painter();
                painter.text(
                    Pos2::new(full_rect.center().x, full_rect.min.y + 28.0),
                    Align2::CENTER_TOP,
                    &hint_text,
                    FontId::proportional(16.0),
                    Color32::WHITE,
                );

                if let Some(live) = state.area_overlay.live_rect() {
                    let local_min = Pos2::new(
                        full_rect.min.x + (live.x - bounds.x) as f32,
                        full_rect.min.y + (live.y - bounds.y) as f32,
                    );
                    let local_max = Pos2::new(
                        local_min.x + live.width as f32,
                        local_min.y + live.height as f32,
                    );
                    let draw_rect = Rect::from_min_max(local_min, local_max);
                    let is_valid = live.is_valid();
                    let stroke_color = if is_valid {
                        COLOR_VALID_GREEN
                    } else {
                        COLOR_INVALID_RED
                    };
                    let fill_color = if is_valid {
                        Color32::from_rgba_unmultiplied(0x22, 0xC5, 0x5E, 36)
                    } else {
                        Color32::from_rgba_unmultiplied(0xEF, 0x44, 0x44, 36)
                    };

                    painter.rect_filled(draw_rect, 0.0, fill_color);
                    draw_rect_outline(painter, draw_rect, Stroke::new(2.0_f32, stroke_color));

                    let dim_badge = format!("{} x {} px", live.width, live.height);
                    let label_pos = Pos2::new(
                        draw_rect.min.x.max(full_rect.min.x + 6.0),
                        (draw_rect.min.y - 22.0).max(full_rect.min.y + 6.0),
                    );
                    painter.text(
                        label_pos,
                        Align2::LEFT_TOP,
                        dim_badge,
                        FontId::monospace(13.0),
                        stroke_color,
                    );
                }
            });
    });

    if cancelled {
        state.cancel_area_overlay();
    } else if let Some(rect) = finalized_rect {
        let _ = state.confirm_area_selection(rect);
    }
}
