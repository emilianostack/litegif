//! Fullscreen area selection overlay rendered inside the MAIN window.
//!
//! Earlier versions opened a second, transparent egui viewport. On older GPUs/drivers (verified
//! on Intel HD 3000 / OpenGL 3.1, Windows 10) that window is never drawn, and in many VMs
//! transparency is unavailable. Instead we:
//! 1. move the main window off-screen for a few frames (`OverlayPhase::Hiding`),
//! 2. capture a still of the whole virtual desktop,
//! 3. place the (still decorated) window so its CLIENT area covers the desktop, one pixel
//!    taller, always on top, showing the frozen, dimmed still where the person drags the
//!    selection (`Selecting`). Removing decorations or covering a monitor exactly makes such
//!    drivers stop presenting frames or draw them at the old client offset,
//! 4. restore level, position, size and maximized state afterwards.
//!
//! Known limits: on Wayland the window cannot be moved off-screen (it may appear in the frozen
//! backdrop) and the compositor decides placement; with mixed-DPI monitors the coverage is
//! approximate (selection still maps through the measured surface scale).

use std::time::Duration;

use egui::{
    Align2, Color32, ColorImage, CursorIcon, FontId, Key, PointerButton, Pos2, Rect, Sense, Stroke,
    TextureHandle, TextureOptions, Vec2,
};
use litegif_core::models::CaptureRect;

use crate::state::{AppState, OverlayPhase, SavedWindow};
use crate::ui::draw_rect_outline;

const COLOR_VALID_GREEN: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
const COLOR_INVALID_RED: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
/// Frames to wait (about 60 ms each) after moving the window away before capturing, so the
/// compositor no longer shows LiteGif in the frozen backdrop.
const HIDE_FRAMES_BEFORE_CAPTURE: u8 = 4;
const OFFSCREEN: f32 = -32000.0;

fn backdrop_texture_id() -> egui::Id {
    egui::Id::new("litegif_area_overlay_backdrop")
}

/// Renders the overlay when open. Returns `true` when it owns the whole frame (the regular
/// UI must not be drawn), `false` otherwise.
pub fn show_area_overlay(ctx: &egui::Context, state: &mut AppState) -> bool {
    if !state.area_overlay.is_open {
        restore_main_window_if_needed(ctx, state);
        return false;
    }
    let Some(bounds) = state.area_overlay.desktop_bounds else {
        state.cancel_area_overlay();
        restore_main_window_if_needed(ctx, state);
        return false;
    };

    match state.area_overlay.phase {
        OverlayPhase::Hiding => {
            if state.area_overlay.hide_frames == 0 {
                let (outer, inner, maximized) = ctx.input(|i| {
                    let vp = i.viewport();
                    (vp.outer_rect, vp.inner_rect, vp.maximized.unwrap_or(false))
                });
                if let Some(inner) = inner {
                    state.area_overlay.saved_window = Some(SavedWindow {
                        position: outer.map(|o| [o.min.x, o.min.y]),
                        inner_size: [inner.width(), inner.height()],
                        maximized,
                    });
                    state.area_overlay.frame_inset = outer
                        .map(|o| {
                            let inset = inner.min - o.min;
                            [inset.x.max(0.0), inset.y.max(0.0)]
                        })
                        .unwrap_or([0.0, 0.0]);
                }
                if maximized {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(
                    OFFSCREEN, OFFSCREEN,
                )));
            }
            egui::CentralPanel::default().show(ctx, |_ui| {});
            if state.area_overlay.hide_frames < HIDE_FRAMES_BEFORE_CAPTURE {
                state.area_overlay.hide_frames += 1;
                ctx.request_repaint_after(Duration::from_millis(60));
                return true;
            }
            if state.capture_overlay_backdrop().is_err() {
                restore_main_window_if_needed(ctx, state);
                return false;
            }
            if let Some(image) = state.area_overlay.backdrop.clone() {
                let max_side = ctx.input(|i| i.max_texture_side).max(256);
                let color = backdrop_color_image(&image, max_side);
                let tex: TextureHandle =
                    ctx.load_texture("litegif-area-backdrop", color, TextureOptions::LINEAR);
                ctx.data_mut(|d| d.insert_temp(backdrop_texture_id(), tex));
            }
            // Cover the whole virtual desktop with the CLIENT area while keeping the window
            // decorations (title bar/borders end up off-screen). Removing decorations or making a
            // borderless window exactly cover a monitor breaks presentation on older GL drivers
            // (e.g. Intel HD 3000: frozen surface or frame drawn at the old client offset).
            // ViewportCommand coordinates are logical points.
            let ppp = ctx.native_pixels_per_point().unwrap_or(1.0).max(0.25);
            let [inset_x, inset_y] = state.area_overlay.frame_inset;
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::AlwaysOnTop,
            ));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
                bounds.width as f32 / ppp,
                (bounds.height as f32 + 1.0) / ppp,
            )));
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(
                bounds.x as f32 / ppp - inset_x,
                bounds.y as f32 / ppp - inset_y,
            )));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.request_repaint();
            true
        }
        OverlayPhase::Selecting => {
            show_selection_surface(ctx, state, bounds);
            if !state.area_overlay.is_open {
                restore_main_window_if_needed(ctx, state);
            }
            true
        }
    }
}

fn show_selection_surface(ctx: &egui::Context, state: &mut AppState, bounds: CaptureRect) {
    ctx.set_cursor_icon(CursorIcon::Crosshair);
    let hint_text = state.catalog.t("capture.overlay.hint").to_owned();
    let texture: Option<TextureHandle> = ctx.data(|d| d.get_temp(backdrop_texture_id()));

    let cancel_requested = ctx.input(|i| {
        i.key_pressed(Key::Escape) || i.pointer.button_pressed(PointerButton::Secondary)
    });
    if cancel_requested {
        state.cancel_area_overlay();
        return;
    }

    let mut finalized_rect: Option<CaptureRect> = None;
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(Color32::BLACK))
        .show(ctx, |ui| {
            let full_rect = ui.max_rect();
            let _resp = ui.allocate_rect(full_rect, Sense::click_and_drag());
            let painter = ui.painter();

            // Desktop pixels per UI point, measured from the actual surface so that the mapping
            // stays right even before the window finished resizing or with mixed-DPI monitors.
            // Square pixels: the surface is one pixel taller than the desktop (see above).
            let sx = bounds.width as f32 / full_rect.width().max(1.0);
            let sy = sx;
            let desktop_rect = Rect::from_min_size(
                full_rect.min,
                Vec2::new(full_rect.width(), bounds.height as f32 / sy),
            );
            if let Some(tex) = &texture {
                painter.image(
                    tex.id(),
                    desktop_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            painter.rect_filled(full_rect, 0.0, Color32::from_black_alpha(110));

            let to_virtual = |p: Pos2| -> (i32, i32) {
                let vx = bounds
                    .x
                    .saturating_add(((p.x - full_rect.min.x) * sx).round() as i32);
                let vy = bounds
                    .y
                    .saturating_add(((p.y - full_rect.min.y) * sy).round() as i32);
                (vx, vy)
            };

            let (pressed, down, released, pos) = ctx.input(|i| {
                (
                    i.pointer.button_pressed(PointerButton::Primary),
                    i.pointer.button_down(PointerButton::Primary),
                    i.pointer.button_released(PointerButton::Primary),
                    i.pointer.interact_pos(),
                )
            });
            if let Some(pos) = pos {
                let (vx, vy) = to_virtual(pos);
                if pressed {
                    state.area_overlay.begin_drag(vx, vy);
                } else if down {
                    state.area_overlay.update_drag(vx, vy);
                } else if released && state.area_overlay.drag_anchor.is_some() {
                    state.area_overlay.update_drag(vx, vy);
                    finalized_rect = state.area_overlay.finish_drag();
                }
            }

            painter.text(
                Pos2::new(full_rect.center().x, full_rect.min.y + 28.0),
                Align2::CENTER_TOP,
                &hint_text,
                FontId::proportional(18.0),
                Color32::WHITE,
            );

            if let Some(live) = state.area_overlay.live_rect() {
                let min = Pos2::new(
                    full_rect.min.x + (live.x - bounds.x) as f32 / sx,
                    full_rect.min.y + (live.y - bounds.y) as f32 / sy,
                );
                let max = Pos2::new(
                    min.x + live.width as f32 / sx,
                    min.y + live.height as f32 / sy,
                );
                let draw_rect = Rect::from_min_max(min, max);
                // Show the selected region undimmed.
                if let Some(tex) = &texture {
                    let uv = Rect::from_min_max(
                        Pos2::new(
                            (min.x - desktop_rect.min.x) / desktop_rect.width(),
                            (min.y - desktop_rect.min.y) / desktop_rect.height(),
                        ),
                        Pos2::new(
                            (max.x - desktop_rect.min.x) / desktop_rect.width(),
                            (max.y - desktop_rect.min.y) / desktop_rect.height(),
                        ),
                    );
                    painter.image(tex.id(), draw_rect, uv, Color32::WHITE);
                }
                let color = if live.is_valid() {
                    COLOR_VALID_GREEN
                } else {
                    COLOR_INVALID_RED
                };
                draw_rect_outline(painter, draw_rect, Stroke::new(2.0_f32, color));
                let label_pos = Pos2::new(
                    draw_rect.min.x.max(full_rect.min.x + 6.0),
                    (draw_rect.min.y - 22.0).max(full_rect.min.y + 6.0),
                );
                painter.text(
                    label_pos,
                    Align2::LEFT_TOP,
                    format!("{} x {} px", live.width, live.height),
                    FontId::monospace(14.0),
                    color,
                );
            }
        });

    if let Some(rect) = finalized_rect {
        let _ = state.confirm_area_selection(rect);
    }
}

/// Restores the main window (decorations, level, position, size) after the overlay closes and
/// frees the backdrop texture.
fn restore_main_window_if_needed(ctx: &egui::Context, state: &mut AppState) {
    ctx.data_mut(|d| d.remove::<TextureHandle>(backdrop_texture_id()));
    let Some(saved) = state.area_overlay.saved_window.take() else {
        return;
    };
    ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
        egui::WindowLevel::Normal,
    ));
    let [w, h] = saved.inner_size;
    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(w, h)));
    if let Some([x, y]) = saved.position {
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(x, y)));
    }
    if saved.maximized {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

/// Converts the desktop still into an egui image, downscaling (nearest neighbour) when the
/// virtual desktop is larger than the GPU's maximum texture side (e.g. several 4K monitors).
/// Only the displayed backdrop is reduced; selection coordinates stay in physical pixels.
fn backdrop_color_image(image: &litegif_core::RgbaImage, max_side: usize) -> ColorImage {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let scale = (max_side as f64 / w.max(h).max(1) as f64).min(1.0);
    if scale >= 1.0 {
        return ColorImage::from_rgba_unmultiplied([w, h], image.as_raw());
    }
    let nw = ((w as f64 * scale).floor() as usize).max(1);
    let nh = ((h as f64 * scale).floor() as usize).max(1);
    let raw = image.as_raw();
    let mut pixels = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        let sy = (y * h / nh).min(h - 1);
        for x in 0..nw {
            let sx = (x * w / nw).min(w - 1);
            let i = (sy * w + sx) * 4;
            pixels.push(Color32::from_rgba_unmultiplied(
                raw[i],
                raw[i + 1],
                raw[i + 2],
                raw[i + 3],
            ));
        }
    }
    ColorImage {
        size: [nw, nh],
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::backdrop_color_image;

    #[test]
    fn backdrop_is_downscaled_to_fit_max_texture_side() {
        let img = litegif_core::RgbaImage::new(3840, 1080);
        let small = backdrop_color_image(&img, 2048);
        assert_eq!(small.size, [2048, 576]);
        let same = backdrop_color_image(&img, 8192);
        assert_eq!(same.size, [3840, 1080]);
    }
}
