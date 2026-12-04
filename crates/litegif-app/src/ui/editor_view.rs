use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, ColorImage, FontId, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions,
    Vec2,
};
use litegif_core::annotations::{Annotation, AnnotationColor, AnnotationKind};
use litegif_core::renderer::FrameRenderer;

use crate::state::{format_mm_ss_tenths, AppState, CanvasDragMode};
use crate::ui::draw_rect_outline;
use crate::ui::export_panel::show_quality_export_panel;
use crate::ui::timeline_widget::show_timeline_widget;

const PREVIEW_BG_DARK: Color32 = Color32::from_rgb(0x11, 0x18, 0x27);
const HANDLE_SKY_BLUE: Color32 = Color32::from_rgb(0x38, 0xBD, 0xF8);
const HANDLE_HALF_PX: f32 = 4.5;

#[derive(Default)]
pub struct EditorUiCache {
    last_tick_instant: Option<Instant>,
    cached_session_id: String,
    cached_frame_index: Option<usize>,
    cached_annotations_rev: u64,
    cached_visible_sig: u64,
    pub(crate) texture: Option<TextureHandle>,
}

impl EditorUiCache {
    pub fn clear(&mut self) {
        self.last_tick_instant = None;
        self.cached_session_id.clear();
        self.cached_frame_index = None;
        self.cached_annotations_rev = 0;
        self.cached_visible_sig = 0;
        self.texture = None;
    }
}

pub fn show_editor_view(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut AppState,
    cache: &mut EditorUiCache,
) {
    // Advance playback clock using real frame delta when playing
    if state.playback.is_playing() && state.session_frame_count() > 0 {
        let now = Instant::now();
        let delta_ms = cache
            .last_tick_instant
            .map(|prev| now.saturating_duration_since(prev).as_millis() as u64)
            .unwrap_or(16)
            .clamp(1, 250);
        cache.last_tick_instant = Some(now);
        state.tick_playback(delta_ms);
        if state.playback.is_playing() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    } else {
        cache.last_tick_instant = None;
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 1. Preview Canvas + Transport Bar
            show_preview_and_canvas(ctx, ui, state, cache);
            ui.add_space(6.0);
            show_transport_bar(ui, state);
            ui.add_space(6.0);

            // 2. Custom TimelineWidget (~52 px)
            show_timeline_widget(ui, state);
            ui.add_space(8.0);

            // 3. Cuts & Annotations side-by-side (or stacked on narrower widths)
            ui.columns(2, |cols| {
                show_cuts_panel(&mut cols[0], state);
                show_annotations_panel(&mut cols[1], state);
            });

            ui.add_space(8.0);

            // 4. Quality & Export Panel
            show_quality_export_panel(ctx, ui, state);
        });

    if state.confirm_discard_open {
        show_discard_confirmation_modal(ctx, state, cache);
    }
}

fn show_preview_and_canvas(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut AppState,
    cache: &mut EditorUiCache,
) {
    let avail_w = ui.available_width().max(240.0);
    let canvas_h = (ui.available_height() * 0.42).clamp(180.0, 320.0);
    let sense = if state.can_add_annotations() {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (canvas_rect, canvas_resp) = ui.allocate_exact_size(Vec2::new(avail_w, canvas_h), sense);
    let painter = ui.painter_at(canvas_rect);
    painter.rect_filled(canvas_rect, 6.0, PREVIEW_BG_DARK);

    if state.session_frame_count() == 0 || state.timeline.active_frame_count() == 0 {
        cache.texture = None;
        painter.text(
            canvas_rect.center(),
            Align2::CENTER_CENTER,
            state.catalog.t("editor.preview.empty"),
            FontId::proportional(14.0),
            Color32::from_rgb(0x9C, 0xA3, 0xAF),
        );
        return;
    }

    let source_ms = state.playback.source_pos_ms(&state.timeline);
    refresh_preview_texture_if_needed(ctx, state, cache, source_ms);

    let Some((src_w, src_h)) = state
        .session
        .as_ref()
        .map(|s| (s.width().max(1), s.height().max(1)))
    else {
        return;
    };

    // Maintain exact aspect ratio with `scale <= 1.0`, centered inside `#111827` background
    let pad = 8.0;
    let inner_w = (canvas_rect.width() - pad * 2.0).max(16.0);
    let inner_h = (canvas_rect.height() - pad * 2.0).max(16.0);
    let scale = (inner_w / src_w as f32)
        .min(inner_h / src_h as f32)
        .min(1.0);
    let disp_w = src_w as f32 * scale;
    let disp_h = src_h as f32 * scale;
    let img_rect = Rect::from_center_size(canvas_rect.center(), Vec2::new(disp_w, disp_h));

    if let Some(tex) = &cache.texture {
        let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
        painter.image(tex.id(), img_rect, uv, Color32::WHITE);
    }

    // Handle direct canvas interactions (select, drag-to-move, drag square handles `#38bdf8` to resize)
    if state.can_add_annotations() {
        handle_canvas_pointer_interaction(ui, state, &canvas_resp, img_rect, scale, source_ms);
    }

    // Draw selection outline & 2 square sky-blue handles (`#38bdf8`) on the selected visible annotation
    if let Some(sel_id) = state.selected_annotation_id {
        if let Some(ann) = state.annotations.get(sel_id) {
            if ann.is_visible_at_ms(source_ms) {
                draw_selected_annotation_gizmo(&painter, img_rect, scale, ann);
            }
        }
    }
}

fn refresh_preview_texture_if_needed(
    ctx: &egui::Context,
    state: &mut AppState,
    cache: &mut EditorUiCache,
    source_ms: u64,
) {
    let Some(session_clone) = state.session.clone() else {
        cache.texture = None;
        return;
    };

    let visible_sig = compute_visible_signature(&state.annotations.visible_at(source_ms));
    let expected_span = state.playback.current_span(&state.timeline);
    let expected_frame_idx = expected_span.as_ref().map(|s| s.frame_index);

    let is_up_to_date = cache.texture.is_some()
        && cache.cached_session_id == session_clone.session_id()
        && cache.cached_frame_index == expected_frame_idx
        && cache.cached_annotations_rev == state.annotations_revision
        && cache.cached_visible_sig == visible_sig;

    if is_up_to_date {
        return;
    }

    match state
        .playback
        .load_current_frame(&session_clone, &state.timeline)
    {
        Ok(Some((span, arc_frame))) => {
            let mut composed = (*arc_frame).clone();
            if !state.annotations.is_empty() {
                let renderer = FrameRenderer::new();
                let _ = renderer.render_store(
                    &mut composed,
                    (session_clone.width(), session_clone.height()),
                    &state.annotations,
                    source_ms,
                );
            }
            let size = [composed.width() as usize, composed.height() as usize];
            let color_image = ColorImage::from_rgba_unmultiplied(size, composed.as_raw());

            if let Some(existing) = &mut cache.texture {
                existing.set(color_image, TextureOptions::LINEAR);
            } else {
                cache.texture = Some(ctx.load_texture(
                    "litegif_editor_preview",
                    color_image,
                    TextureOptions::LINEAR,
                ));
            }

            cache.cached_session_id = session_clone.session_id().to_owned();
            cache.cached_frame_index = Some(span.frame_index);
            cache.cached_annotations_rev = state.annotations_revision;
            cache.cached_visible_sig = visible_sig;
        }
        Ok(None) => {
            cache.texture = None;
            cache.cached_frame_index = None;
        }
        Err(err) => {
            // Ref. B-004: PlaybackController already set `is_playing = false`!
            cache.texture = None;
            state.set_domain_error(&err);
        }
    }
}

fn compute_visible_signature(visible: &[&Annotation]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for ann in visible {
        hash ^= ann.id;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn annotation_handle_points(ann: &Annotation) -> ((i32, i32), (i32, i32)) {
    if ann.kind == AnnotationKind::Arrow {
        ann.arrow_points()
    } else {
        ((ann.x, ann.y), (ann.x2, ann.y2))
    }
}

fn draw_selected_annotation_gizmo(
    painter: &egui::Painter,
    img_rect: Rect,
    scale: f32,
    ann: &Annotation,
) {
    let to_screen = |(fx, fy): (i32, i32)| -> Pos2 {
        Pos2::new(
            img_rect.min.x + fx as f32 * scale,
            img_rect.min.y + fy as f32 * scale,
        )
    };

    let box_min = to_screen((ann.x, ann.y));
    let box_max = to_screen((ann.x2, ann.y2));
    let bbox_rect = Rect::from_min_max(box_min, box_max);
    draw_rect_outline(painter, bbox_rect, Stroke::new(1.5_f32, HANDLE_SKY_BLUE));

    let (p1, p2) = annotation_handle_points(ann);
    for pt in [to_screen(p1), to_screen(p2)] {
        let h_rect = Rect::from_center_size(pt, Vec2::splat(HANDLE_HALF_PX * 2.0));
        painter.rect_filled(h_rect, 1.0, HANDLE_SKY_BLUE);
        draw_rect_outline(painter, h_rect, Stroke::new(1.0_f32, PREVIEW_BG_DARK));
    }
}

fn handle_canvas_pointer_interaction(
    ui: &egui::Ui,
    state: &mut AppState,
    canvas_resp: &egui::Response,
    img_rect: Rect,
    scale: f32,
    source_ms: u64,
) {
    if scale <= 0.0 {
        return;
    }

    let screen_to_frame = |pos: Pos2| -> (i32, i32) {
        let fx = ((pos.x - img_rect.min.x) / scale).round() as i32;
        let fy = ((pos.y - img_rect.min.y) / scale).round() as i32;
        (fx, fy)
    };
    let frame_to_screen = |(fx, fy): (i32, i32)| -> Pos2 {
        Pos2::new(
            img_rect.min.x + fx as f32 * scale,
            img_rect.min.y + fy as f32 * scale,
        )
    };

    let primary_pressed = ui.input(|i| i.pointer.primary_pressed());
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let primary_released = ui.input(|i| i.pointer.primary_released());

    if primary_pressed && canvas_resp.hovered() {
        if let Some(pos) = canvas_resp.interact_pointer_pos() {
            let hit_radius = HANDLE_HALF_PX + 4.0;

            // 1. Check if user grabbed either resize handle of the currently selected annotation
            if let Some(sel_id) = state.selected_annotation_id {
                if let Some(sel_ann) = state.annotations.get(sel_id).cloned() {
                    if sel_ann.is_visible_at_ms(source_ms) {
                        let (p1, p2) = annotation_handle_points(&sel_ann);
                        if pos.distance(frame_to_screen(p1)) <= hit_radius {
                            state.canvas_drag = CanvasDragMode::ResizingPrimaryHandle {
                                id: sel_id,
                                fixed_opposite: p2,
                            };
                            return;
                        }
                        if pos.distance(frame_to_screen(p2)) <= hit_radius {
                            state.canvas_drag = CanvasDragMode::ResizingSecondaryHandle {
                                id: sel_id,
                                fixed_primary: p1,
                            };
                            return;
                        }
                    }
                }
            }

            // 2. Hit-test visible annotations top-down
            let (fx, fy) = screen_to_frame(pos);
            let hit_id = state
                .annotations
                .items()
                .iter()
                .rev()
                .find(|ann| {
                    ann.is_visible_at_ms(source_ms)
                        && fx >= ann.x - 4
                        && fx <= ann.x2 + 4
                        && fy >= ann.y - 4
                        && fy <= ann.y2 + 4
                })
                .map(|a| a.id);

            state.select_annotation(hit_id);
            if let Some(id) = hit_id {
                state.canvas_drag = CanvasDragMode::Moving {
                    id,
                    last_px: (fx, fy),
                };
            }
        }
    } else if primary_down && !matches!(state.canvas_drag, CanvasDragMode::None) {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            let (fx, fy) = screen_to_frame(pos);
            match state.canvas_drag {
                CanvasDragMode::None => {}
                CanvasDragMode::Moving { id, last_px } => {
                    let dx = fx - last_px.0;
                    let dy = fy - last_px.1;
                    if dx != 0 || dy != 0 {
                        let _ = state.move_annotation_by(id, dx, dy);
                        state.canvas_drag = CanvasDragMode::Moving {
                            id,
                            last_px: (fx, fy),
                        };
                    }
                }
                CanvasDragMode::ResizingPrimaryHandle { id, fixed_opposite } => {
                    let _ =
                        state.resize_annotation(id, (fx, fy, fixed_opposite.0, fixed_opposite.1));
                }
                CanvasDragMode::ResizingSecondaryHandle { id, fixed_primary } => {
                    let _ = state.resize_annotation(id, (fixed_primary.0, fixed_primary.1, fx, fy));
                }
            }
        }
    }

    if primary_released || !primary_down {
        state.canvas_drag = CanvasDragMode::None;
    }
}

fn show_transport_bar(ui: &mut egui::Ui, state: &mut AppState) {
    ui.horizontal_wrapped(|ui| {
        let has_frames = state.session_frame_count() > 0 && state.timeline.active_frame_count() > 0;
        let play_btn_label = if state.playback.is_playing() {
            format!("⏸ {}", state.catalog.t("editor.action.pause"))
        } else {
            format!("▶ {}", state.catalog.t("editor.action.play"))
        };

        if ui
            .add_enabled(has_frames, egui::Button::new(play_btn_label))
            .clicked()
        {
            state.playback.toggle_play(&state.timeline);
        }

        let cur_eff = state.playback.effective_pos_ms();
        let tot_eff = state.timeline.effective_duration_ms();
        ui.monospace(format!(
            "{} / {}",
            format_mm_ss_tenths(cur_eff),
            format_mm_ss_tenths(tot_eff)
        ));

        let (cur_idx, tot_count) = state.playback.active_frame_progress(&state.timeline);
        let cur_s = cur_idx.to_string();
        let tot_s = tot_count.to_string();
        ui.label(state.catalog.tf(
            "editor.preview.frame_info",
            &[("current", &cur_s), ("total", &tot_s)],
        ));

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(
                    !state.is_exporting(),
                    egui::Button::new(state.catalog.t("editor.action.discard")),
                )
                .clicked()
            {
                state.playback.pause();
                state.confirm_discard_open = true;
            }
        });
    });
}

fn show_cuts_panel(ui: &mut egui::Ui, state: &mut AppState) {
    ui.group(|ui| {
        ui.set_min_width(ui.available_width());
        ui.strong(state.catalog.t("editor.cut.section"));
        ui.add_space(4.0);

        // Ref. B-006: disable cut buttons when `frame_count == 0`
        let can_cut = state.can_edit_cuts();
        ui.add_enabled_ui(can_cut, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(state.catalog.t("editor.cut.mark_start"))
                    .clicked()
                {
                    state.mark_cut_start_at_playhead();
                }
                if ui.button(state.catalog.t("editor.cut.mark_end")).clicked() {
                    state.mark_cut_end_at_playhead();
                }
                if ui
                    .button(state.catalog.t("editor.action.remove_segment"))
                    .clicked()
                {
                    let _ = state.remove_selected_cut();
                }
            });

            ui.horizontal_wrapped(|ui| {
                let can_undo = can_cut && state.timeline.can_undo();
                if ui
                    .add_enabled(
                        can_undo,
                        egui::Button::new(state.catalog.t("editor.action.undo")),
                    )
                    .clicked()
                {
                    state.undo_cut();
                }
                let can_restore = can_cut && state.timeline.is_modified();
                if ui
                    .add_enabled(
                        can_restore,
                        egui::Button::new(state.catalog.t("editor.action.restore")),
                    )
                    .clicked()
                {
                    state.restore_original_cuts();
                }
            });
        });

        ui.add_space(4.0);

        let selection_text = if let Some((s, e)) = state.cut_selection {
            let (lo, hi) = if s <= e { (s, e) } else { (e, s) };
            let s_lbl = format_mm_ss_tenths(lo);
            let e_lbl = format_mm_ss_tenths(hi);
            state.catalog.tf(
                "editor.cut.selection_range",
                &[("start", &s_lbl), ("end", &e_lbl)],
            )
        } else {
            state.catalog.t("editor.cut.selection_none").to_owned()
        };
        ui.label(selection_text);

        let trim_s = format_mm_ss_tenths(state.timeline.trim_start_ms());
        let trim_e = format_mm_ss_tenths(state.timeline.trim_end_ms());
        ui.label(state.catalog.tf(
            "editor.cut.trim_info",
            &[("start", &trim_s), ("end", &trim_e)],
        ));
    });
}

fn show_annotations_panel(ui: &mut egui::Ui, state: &mut AppState) {
    ui.group(|ui| {
        ui.set_min_width(ui.available_width());
        ui.strong(state.catalog.t("editor.ann.section"));
        ui.add_space(4.0);

        // Ref. B-011: disable `+ Texto`, `+ Seta`, `+ Retângulo` when `frame_count == 0`
        let can_annotate = state.can_add_annotations();
        ui.add_enabled_ui(can_annotate, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(state.catalog.t("editor.ann.text_label"));
                ui.add(
                    egui::TextEdit::singleline(&mut state.ann_draft.text_input)
                        .desired_width(150.0),
                );
            });

            ui.horizontal_wrapped(|ui| {
                if ui.button(state.catalog.t("editor.ann.add_text")).clicked() {
                    let _ = state.add_text_annotation();
                }
                if ui.button(state.catalog.t("editor.ann.add_arrow")).clicked() {
                    let _ = state.add_arrow_annotation();
                }
                if ui.button(state.catalog.t("editor.ann.add_rect")).clicked() {
                    let _ = state.add_rect_annotation();
                }
            });

            ui.horizontal_wrapped(|ui| {
                ui.label(state.catalog.t("editor.ann.color_label"));
                for color_opt in AnnotationColor::ALL {
                    let [r, g, b, _] = color_opt.rgba();
                    let swatch = Color32::from_rgb(r, g, b);
                    let color_name = state.catalog.t(color_opt.i18n_key()).to_owned();
                    let is_selected = state.ann_draft.color == color_opt;
                    let btn = egui::Button::new(if is_selected { "●" } else { " " })
                        .fill(swatch)
                        .min_size(Vec2::new(22.0, 20.0));
                    if ui.add(btn).on_hover_text(color_name).clicked() {
                        state.ann_draft.color = color_opt;
                    }
                }
            });

            let has_selection = state.selected_annotation_id.is_some();
            ui.add_enabled_ui(has_selection, |ui| {
                ui.checkbox(
                    &mut state.ann_draft.full_gif,
                    state.catalog.t("editor.ann.full_gif"),
                );

                // Ref. B-008: time inputs stay enabled when `!ann_draft.full_gif` and keep user text on error
                ui.add_enabled_ui(!state.ann_draft.full_gif, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(state.catalog.t("editor.ann.start_label"));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.ann_draft.start_secs)
                                .desired_width(58.0),
                        );
                        ui.label(state.catalog.t("editor.ann.end_label"));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.ann_draft.end_secs)
                                .desired_width(58.0),
                        );
                    });
                });

                ui.horizontal_wrapped(|ui| {
                    if ui.button(state.catalog.t("editor.ann.apply")).clicked() {
                        let _ = state.apply_selected_annotation();
                    }
                    if ui.button(state.catalog.t("editor.ann.remove")).clicked() {
                        state.remove_selected_annotation();
                    }
                });
            });
        });
    });
}

fn show_discard_confirmation_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    cache: &mut EditorUiCache,
) {
    let title = state.catalog.t("editor.discard.confirm_title").to_owned();
    let msg = state.catalog.t("editor.discard.confirm_message").to_owned();
    let confirm_lbl = state.catalog.t("editor.action.discard").to_owned();
    let cancel_lbl = state.catalog.t("capture.action.cancel").to_owned();

    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.label(msg);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button(confirm_lbl).clicked() {
                    cache.clear();
                    let _ = state.discard_current_session();
                }
                if ui.button(cancel_lbl).clicked() {
                    state.confirm_discard_open = false;
                }
            });
        });
}
