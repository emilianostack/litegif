use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};

use crate::state::{AppState, TimelineMoveAction};
use crate::ui::draw_rect_outline;

const TIMELINE_HEIGHT: f32 = 52.0;
const TRIM_HANDLE_HALF_W: f32 = 6.0;

const COLOR_TRACK_BG: Color32 = Color32::from_rgb(0x1F, 0x29, 0x37);
const COLOR_TRIMMED_OUT: Color32 = Color32::from_rgba_premultiplied(0x3D, 0x41, 0x48, 145);
const COLOR_PROGRESS_BLUE: Color32 = Color32::from_rgba_premultiplied(0x16, 0x3A, 0x8A, 150);
const COLOR_CUT_RED: Color32 = Color32::from_rgba_premultiplied(0xAC, 0x31, 0x31, 185);
const COLOR_SELECTION_AMBER: Color32 = Color32::from_rgba_premultiplied(0xA8, 0x6C, 0x08, 175);
const COLOR_TRIM_GREEN: Color32 = Color32::from_rgb(0x16, 0xA3, 0x4A);
const COLOR_PLAYHEAD: Color32 = Color32::from_rgb(0xF8, 0xFA, 0xFC);

/// Custom interactive timeline widget (~52 px height) supporting start/end green trim handles,
/// middle cut range visualization (`#ef4444`), amber selection (`#f59e0b`), seek scrub, and
/// `Shift + primary drag` preserving anchor even if `Shift` is released mid-drag (ref. B-005).
pub fn show_timeline_widget(ui: &mut egui::Ui, state: &mut AppState) {
    let desired = Vec2::new(ui.available_width().max(120.0), TIMELINE_HEIGHT);
    let sense = if state.can_edit_cuts() {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(desired, sense);
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 6.0, COLOR_TRACK_BG);

    let raw_dur = state.timeline.raw_duration_ms();
    if raw_dur == 0 || state.session_frame_count() == 0 {
        draw_rect_outline(
            &painter,
            rect,
            Stroke::new(1.0_f32, Color32::from_rgb(0x37, 0x41, 0x51)),
        );
        return;
    }

    let track_min_x = rect.min.x + TRIM_HANDLE_HALF_W;
    let track_max_x = (rect.max.x - TRIM_HANDLE_HALF_W).max(track_min_x + 1.0);
    let track_w = track_max_x - track_min_x;

    let ms_to_x = |ms: u64| -> f32 {
        let ratio = (ms.min(raw_dur) as f64 / raw_dur as f64) as f32;
        track_min_x + ratio * track_w
    };
    let x_to_ms = |x: f32| -> u64 {
        let clamped_x = x.clamp(track_min_x, track_max_x);
        let ratio = f64::from(clamped_x - track_min_x) / f64::from(track_w);
        ((ratio * raw_dur as f64).round() as u64).min(raw_dur)
    };

    let trim_start_x = ms_to_x(state.timeline.trim_start_ms());
    let trim_end_x = ms_to_x(state.timeline.trim_end_ms());

    // Interacao (so com quadros, ref. B-006). H-019: clique posiciona a agulha; arrastar no trilho
    // seleciona um trecho (Shift continua valendo); arrastar a agulha faz scrub; alcas verdes aparam.
    // Qualquer interacao pausa a reproducao e um arrasto inteiro vira um unico passo de desfazer.
    if state.can_edit_cuts() {
        let px_to_ms = raw_dur as f64 / f64::from(track_w.max(1.0));
        state.timeline_interaction.drag_threshold_ms = (5.0 * px_to_ms).round() as u64;

        let shift_held = ui.input(|i| i.modifiers.shift);
        let primary_pressed = ui.input(|i| i.pointer.primary_pressed());
        let primary_down = ui.input(|i| i.pointer.primary_down());
        let primary_released = ui.input(|i| i.pointer.primary_released());
        let playhead_x = ms_to_x(state.playback.source_pos_ms(&state.timeline));
        let hit_pad = TRIM_HANDLE_HALF_W + 4.0;

        if let Some(pos) = response.hover_pos() {
            let near_handle =
                (pos.x - trim_start_x).abs() <= hit_pad || (pos.x - trim_end_x).abs() <= hit_pad;
            let over_cut = state.timeline.cut_index_at(x_to_ms(pos.x)).is_some();
            if over_cut && !near_handle && !state.timeline_interaction.is_dragging() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                response
                    .clone()
                    .on_hover_text_at_pointer(state.catalog.t("editor.cut.restore_hint"));
            } else if near_handle && !shift_held {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            } else if (pos.x - playhead_x).abs() <= 6.0 {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            } else {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
        }

        if primary_pressed && response.hovered() {
            if let Some(pos) = response.interact_pointer_pos() {
                state.begin_timeline_drag();
                if (pos.x - trim_start_x).abs() <= hit_pad && !shift_held {
                    state.timeline_interaction.begin_trim_start();
                } else if (pos.x - trim_end_x).abs() <= hit_pad && !shift_held {
                    state.timeline_interaction.begin_trim_end();
                } else if (pos.x - playhead_x).abs() <= 6.0 && !shift_held {
                    let action = state.timeline_interaction.begin_scrub(x_to_ms(pos.x));
                    apply_timeline_action(state, action);
                } else {
                    let target_ms = x_to_ms(pos.x);
                    let action = state
                        .timeline_interaction
                        .begin_track_press(target_ms, shift_held);
                    apply_timeline_action(state, action);
                }
            }
        } else if primary_down && state.timeline_interaction.is_dragging() {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let target_ms = x_to_ms(pos.x);
                let action = state
                    .timeline_interaction
                    .update_pointer_move(target_ms, shift_held);
                apply_timeline_action(state, action);
            }
        }

        if state.timeline_interaction.is_dragging() && (primary_released || !primary_down) {
            state.finish_timeline_drag();
        }
    }

    // Recompute visual X positions after potential drag updates
    let trim_start_x = ms_to_x(state.timeline.trim_start_ms());
    let trim_end_x = ms_to_x(state.timeline.trim_end_ms());
    let playhead_x = ms_to_x(state.playback.source_pos_ms(&state.timeline));

    // 1. Active playback progress bar inside trimmed region
    if playhead_x > trim_start_x {
        let prog_rect = Rect::from_min_max(
            Pos2::new(trim_start_x, rect.min.y + 4.0),
            Pos2::new(playhead_x.min(trim_end_x), rect.max.y - 4.0),
        );
        painter.rect_filled(prog_rect, 2.0, COLOR_PROGRESS_BLUE);
    }

    // 2. Middle cut ranges in red (#ef4444)
    for cut in state.timeline.cut_ranges() {
        let cx1 = ms_to_x(cut.start_ms);
        let cx2 = ms_to_x(cut.end_ms).max(cx1 + 2.0);
        let cut_rect = Rect::from_min_max(
            Pos2::new(cx1, rect.min.y + 4.0),
            Pos2::new(cx2, rect.max.y - 4.0),
        );
        painter.rect_filled(cut_rect, 2.0, COLOR_CUT_RED);
        // Riscado diagonal: "isto saiu do GIF".
        let hatch = Stroke::new(
            1.0_f32,
            Color32::from_rgba_premultiplied(0xFE, 0xCA, 0xCA, 120),
        );
        let h = cut_rect.height();
        let mut x0 = cut_rect.min.x - h;
        while x0 < cut_rect.max.x {
            // segmento da diagonal x = x0 + t, y = max.y - t, recortado ao retangulo
            let t_start = (cut_rect.min.x - x0).max(0.0);
            let t_end = (cut_rect.max.x - x0).min(h);
            if t_end > t_start {
                let a = Pos2::new(x0 + t_start, cut_rect.max.y - t_start);
                let b = Pos2::new(x0 + t_end, cut_rect.max.y - t_end);
                painter.line_segment([a, b], hatch);
            }
            x0 += 8.0;
        }
        if cut_rect.width() > 18.0 {
            painter.text(
                cut_rect.center(),
                egui::Align2::CENTER_CENTER,
                "↺",
                egui::FontId::proportional(14.0),
                Color32::WHITE,
            );
        }
    }

    // 3. Active cut selection in amber (#f59e0b)
    if let Some((sel_s, sel_e)) = state.cut_selection {
        let (lo, hi) = if sel_s <= sel_e {
            (sel_s, sel_e)
        } else {
            (sel_e, sel_s)
        };
        let sx1 = ms_to_x(lo);
        let sx2 = ms_to_x(hi).max(sx1 + 2.0);
        let sel_rect = Rect::from_min_max(
            Pos2::new(sx1, rect.min.y + 6.0),
            Pos2::new(sx2, rect.max.y - 6.0),
        );
        painter.rect_filled(sel_rect, 2.0, COLOR_SELECTION_AMBER);
        let secs = format!("{:.1} s", (hi - lo) as f64 / 1000.0);
        if sx2 - sx1 > 44.0 {
            painter.text(
                sel_rect.center(),
                egui::Align2::CENTER_CENTER,
                secs,
                egui::FontId::proportional(12.0),
                Color32::WHITE,
            );
        }
    }

    // 4. Trimmed-out extremes shaded gray
    if trim_start_x > rect.min.x {
        let left_shade = Rect::from_min_max(rect.min, Pos2::new(trim_start_x, rect.max.y));
        painter.rect_filled(left_shade, 4.0, COLOR_TRIMMED_OUT);
    }
    if trim_end_x < rect.max.x {
        let right_shade = Rect::from_min_max(Pos2::new(trim_end_x, rect.min.y), rect.max);
        painter.rect_filled(right_shade, 4.0, COLOR_TRIMMED_OUT);
    }

    // 5. Two draggable green trim handles (#16a34a)
    let left_handle = Rect::from_min_max(
        Pos2::new(trim_start_x - TRIM_HANDLE_HALF_W, rect.min.y + 2.0),
        Pos2::new(trim_start_x + TRIM_HANDLE_HALF_W, rect.max.y - 2.0),
    );
    let right_handle = Rect::from_min_max(
        Pos2::new(trim_end_x - TRIM_HANDLE_HALF_W, rect.min.y + 2.0),
        Pos2::new(trim_end_x + TRIM_HANDLE_HALF_W, rect.max.y - 2.0),
    );
    painter.rect_filled(left_handle, 3.0, COLOR_TRIM_GREEN);
    painter.rect_filled(right_handle, 3.0, COLOR_TRIM_GREEN);

    // 6. Vertical playhead seek cursor
    painter.line_segment(
        [
            Pos2::new(playhead_x, rect.min.y + 1.0),
            Pos2::new(playhead_x, rect.max.y - 1.0),
        ],
        Stroke::new(2.0_f32, COLOR_PLAYHEAD),
    );

    draw_rect_outline(
        &painter,
        rect,
        Stroke::new(1.0_f32, Color32::from_rgb(0x4B, 0x55, 0x63)),
    );
}

fn apply_timeline_action(state: &mut AppState, action: TimelineMoveAction) {
    match action {
        TimelineMoveAction::None => {}
        TimelineMoveAction::TrimStart(ms) => state.drag_timeline_trim(Some(ms), None),
        TimelineMoveAction::TrimEnd(ms) => state.drag_timeline_trim(None, Some(ms)),
        TimelineMoveAction::SeekSource(ms) => {
            state.playback.seek_source_ms(&state.timeline, ms);
        }
        TimelineMoveAction::SelectRange(start_ms, end_ms) => {
            state.cut_selection = Some((start_ms, end_ms));
            state.playback.seek_source_ms(&state.timeline, end_ms);
        }
    }
}
