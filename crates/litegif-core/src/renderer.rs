use std::sync::OnceLock;

use ab_glyph::{point, Font, FontRef, OutlinedGlyph, PxScale, ScaleFont};
use image::{Rgba, RgbaImage};

use crate::annotations::{Annotation, AnnotationKind, AnnotationStore};
use crate::errors::{LiteGifError, Result};

pub const DEFAULT_STROKE_WIDTH: f32 = 3.0;
pub const BLACK_HEX: &str = "#111827";
pub const OUTLINE_DARK_RGBA: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];
pub const OUTLINE_LIGHT_RGBA: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];

static EMBEDDED_FONT: OnceLock<FontRef<'static>> = OnceLock::new();

/// Loads and caches the embedded open-source Ubuntu Light TrueType font.
pub fn embedded_font() -> Result<&'static FontRef<'static>> {
    if let Some(font) = EMBEDDED_FONT.get() {
        return Ok(font);
    }
    let parsed = FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT)
        .map_err(|err| LiteGifError::new("error.font.load", err.to_string()))?;
    let _ = EMBEDDED_FONT.set(parsed);
    EMBEDDED_FONT
        .get()
        .ok_or_else(|| LiteGifError::new("error.font.load", "failed to initialize embedded font"))
}

/// Returns the high-contrast outline color for a given text fill hex:
/// `#ffffff` when fill is Black (`#111827`), and `#000000` for all other palette colors.
pub fn text_outline_rgba(fill_hex: &str) -> [u8; 4] {
    if fill_hex.trim().eq_ignore_ascii_case(BLACK_HEX) {
        OUTLINE_LIGHT_RGBA
    } else {
        OUTLINE_DARK_RGBA
    }
}

/// Deterministic software rasterizer for visual annotations (`Rect`, `Arrow`, `Text`)
/// over original or scaled `RgbaImage` frames across Linux, Windows, and macOS.
#[derive(Debug, Clone, Copy)]
pub struct FrameRenderer {
    pub stroke_width: f32,
}

impl Default for FrameRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameRenderer {
    pub const fn new() -> Self {
        Self {
            stroke_width: DEFAULT_STROKE_WIDTH,
        }
    }

    pub const fn with_stroke_width(stroke_width: f32) -> Self {
        let clamped = if stroke_width < 1.0 {
            1.0
        } else {
            stroke_width
        };
        Self {
            stroke_width: clamped,
        }
    }

    /// Renders all annotations visible at `source_timestamp_ms` from an [`AnnotationStore`].
    pub fn render_store(
        &self,
        image: &mut RgbaImage,
        src_dimensions: (u32, u32),
        store: &AnnotationStore,
        source_timestamp_ms: u64,
    ) -> Result<()> {
        self.render_frame(image, src_dimensions, store.items(), source_timestamp_ms)
    }

    /// Renders all annotations visible at `source_timestamp_ms` onto `image`, scaling coordinates
    /// proportionally from `src_dimensions = (src_w, src_h)` to `(image.width(), image.height())`.
    pub fn render_frame(
        &self,
        image: &mut RgbaImage,
        src_dimensions: (u32, u32),
        annotations: &[Annotation],
        source_timestamp_ms: u64,
    ) -> Result<()> {
        let (src_w, src_h) = src_dimensions;
        if src_w == 0 || src_h == 0 || image.width() == 0 || image.height() == 0 {
            return Ok(());
        }

        for ann in annotations {
            if ann.is_visible_at(source_timestamp_ms) {
                self.render_annotation(image, src_dimensions, ann)?;
            }
        }
        Ok(())
    }

    /// Renders a single annotation unconditionally onto `image`.
    pub fn render_annotation(
        &self,
        image: &mut RgbaImage,
        src_dimensions: (u32, u32),
        ann: &Annotation,
    ) -> Result<()> {
        let (src_w, src_h) = src_dimensions;
        let out_w = image.width();
        let out_h = image.height();
        if src_w == 0 || src_h == 0 || out_w == 0 || out_h == 0 {
            return Ok(());
        }

        let sx = out_w as f32 / src_w as f32;
        let sy = out_h as f32 / src_h as f32;
        let avg_scale = (sx + sy) * 0.5;
        let color = ann.color_rgba()?;

        match ann.kind {
            AnnotationKind::Rect => {
                let thickness = (self.stroke_width * avg_scale).round().max(1.0) as i32;
                draw_hollow_rect(image, ann, sx, sy, thickness, color);
            }
            AnnotationKind::Arrow => {
                let thickness = (self.stroke_width * avg_scale).round().max(1.0);
                draw_arrow(image, ann, sx, sy, avg_scale, thickness, color);
            }
            AnnotationKind::Text => {
                let font = embedded_font()?;
                let scaled_px = (f32::from(ann.font_size) * sy).clamp(8.0, 192.0);
                let outline = text_outline_rgba(&ann.color);
                draw_outlined_text(image, font, ann, sx, sy, scaled_px, color, outline);
            }
        }
        Ok(())
    }
}

fn draw_hollow_rect(
    image: &mut RgbaImage,
    ann: &Annotation,
    sx: f32,
    sy: f32,
    thickness: i32,
    color: [u8; 4],
) {
    let max_x = image.width() as i32 - 1;
    let max_y = image.height() as i32 - 1;
    if max_x < 0 || max_y < 0 {
        return;
    }

    let x1 = (ann.x as f32 * sx).round() as i32;
    let y1 = (ann.y as f32 * sy).round() as i32;
    let x2 = (ann.x2 as f32 * sx).round() as i32;
    let y2 = (ann.y2 as f32 * sy).round() as i32;

    let left = x1.min(x2).clamp(0, max_x);
    let right = x1.max(x2).clamp(0, max_x);
    let top = y1.min(y2).clamp(0, max_y);
    let bottom = y1.max(y2).clamp(0, max_y);
    let t = thickness.max(1);
    let px_rgba = Rgba(color);

    let top_band_end = (top + t - 1).min(bottom);
    for py in top..=top_band_end {
        for px in left..=right {
            image.put_pixel(px as u32, py as u32, px_rgba);
        }
    }

    let bottom_band_start = (bottom - t + 1).max(top);
    for py in bottom_band_start..=bottom {
        for px in left..=right {
            image.put_pixel(px as u32, py as u32, px_rgba);
        }
    }

    let left_band_end = (left + t - 1).min(right);
    for py in top..=bottom {
        for px in left..=left_band_end {
            image.put_pixel(px as u32, py as u32, px_rgba);
        }
    }

    let right_band_start = (right - t + 1).max(left);
    for py in top..=bottom {
        for px in right_band_start..=right {
            image.put_pixel(px as u32, py as u32, px_rgba);
        }
    }
}

fn draw_arrow(
    image: &mut RgbaImage,
    ann: &Annotation,
    sx: f32,
    sy: f32,
    avg_scale: f32,
    thickness: f32,
    color: [u8; 4],
) {
    let ((p1x, p1y), (p2x, p2y)) = ann.arrow_points();
    let x1 = p1x as f32 * sx;
    let y1 = p1y as f32 * sy;
    let x2 = p2x as f32 * sx;
    let y2 = p2y as f32 * sy;

    let dx = x2 - x1;
    let dy = y2 - y1;
    let len = dx.hypot(dy);
    if len < 0.5 {
        draw_thick_segment(image, (x1, y1), (x2, y2), (thickness * 0.5).max(0.7), color);
        return;
    }

    let ux = dx / len;
    let uy = dy / len;
    let head_len = (thickness * 4.5)
        .max(8.0 * avg_scale)
        .max(5.0)
        .min(len * 0.78);
    let head_half_width = (head_len * 0.58).max(thickness * 1.5);

    let shaft_end_x = x2 - ux * (head_len * 0.65);
    let shaft_end_y = y2 - uy * (head_len * 0.65);
    draw_thick_segment(
        image,
        (x1, y1),
        (shaft_end_x, shaft_end_y),
        (thickness * 0.5).max(0.7),
        color,
    );

    let base_x = x2 - ux * head_len;
    let base_y = y2 - uy * head_len;
    let wing_left = (base_x - uy * head_half_width, base_y + ux * head_half_width);
    let wing_right = (base_x + uy * head_half_width, base_y - ux * head_half_width);
    draw_filled_triangle(image, (x2, y2), wing_left, wing_right, color);
}

fn draw_thick_segment(
    image: &mut RgbaImage,
    p1: (f32, f32),
    p2: (f32, f32),
    radius: f32,
    color: [u8; 4],
) {
    let max_x = image.width() as i32 - 1;
    let max_y = image.height() as i32 - 1;
    if max_x < 0 || max_y < 0 {
        return;
    }

    let pad = radius.ceil() as i32 + 1;
    let min_px = (p1.0.min(p2.0).floor() as i32 - pad).clamp(0, max_x);
    let max_px = (p1.0.max(p2.0).ceil() as i32 + pad).clamp(0, max_x);
    let min_py = (p1.1.min(p2.1).floor() as i32 - pad).clamp(0, max_y);
    let max_py = (p1.1.max(p2.1).ceil() as i32 + pad).clamp(0, max_y);

    let vx = p2.0 - p1.0;
    let vy = p2.1 - p1.1;
    let seg_len_sq = vx * vx + vy * vy;
    let r_sq = radius * radius;
    let px_rgba = Rgba(color);

    for py in min_py..=max_py {
        let cy = py as f32 + 0.5;
        for px in min_px..=max_px {
            let cx = px as f32 + 0.5;
            let t = if seg_len_sq > 1e-6 {
                (((cx - p1.0) * vx + (cy - p1.1) * vy) / seg_len_sq).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let proj_x = p1.0 + t * vx;
            let proj_y = p1.1 + t * vy;
            let dist_sq = (cx - proj_x).powi(2) + (cy - proj_y).powi(2);
            if dist_sq <= r_sq {
                image.put_pixel(px as u32, py as u32, px_rgba);
            }
        }
    }
}

fn edge_function(a: (f32, f32), b: (f32, f32), p: (f32, f32)) -> f32 {
    (p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)
}

fn draw_filled_triangle(
    image: &mut RgbaImage,
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
    color: [u8; 4],
) {
    let max_x = image.width() as i32 - 1;
    let max_y = image.height() as i32 - 1;
    if max_x < 0 || max_y < 0 {
        return;
    }

    let area = edge_function(a, b, c);
    if area.abs() <= 1e-5 {
        return;
    }

    let min_px = (a.0.min(b.0).min(c.0).floor() as i32).clamp(0, max_x);
    let max_px = (a.0.max(b.0).max(c.0).ceil() as i32).clamp(0, max_x);
    let min_py = (a.1.min(b.1).min(c.1).floor() as i32).clamp(0, max_y);
    let max_py = (a.1.max(b.1).max(c.1).ceil() as i32).clamp(0, max_y);
    let px_rgba = Rgba(color);

    for py in min_py..=max_py {
        let cy = py as f32 + 0.5;
        for px in min_px..=max_px {
            let p = (px as f32 + 0.5, cy);
            let w0 = edge_function(b, c, p);
            let w1 = edge_function(c, a, p);
            let w2 = edge_function(a, b, p);
            let inside = if area > 0.0 {
                w0 >= -0.01 && w1 >= -0.01 && w2 >= -0.01
            } else {
                w0 <= 0.01 && w1 <= 0.01 && w2 <= 0.01
            };
            if inside {
                image.put_pixel(px as u32, py as u32, px_rgba);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_outlined_text(
    image: &mut RgbaImage,
    font: &FontRef<'static>,
    ann: &Annotation,
    sx: f32,
    sy: f32,
    scaled_px: f32,
    fill_rgba: [u8; 4],
    outline_rgba: [u8; 4],
) {
    let px_scale = PxScale::from(scaled_px);
    let scaled_font = font.as_scaled(px_scale);

    let ascent = scaled_font.ascent();
    let descent = scaled_font.descent();
    let line_gap = scaled_font.line_gap();
    let line_height = (ascent - descent + line_gap).max(scaled_px * 1.15);

    let origin_x = ann.x as f32 * sx + (4.0 * sx).max(2.0);
    let origin_y = ann.y as f32 * sy + (2.0 * sy).max(1.0);

    let mut outlined_glyphs: Vec<OutlinedGlyph> = Vec::with_capacity(ann.text.len());
    for (line_idx, raw_line) in ann.text.split('\n').enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let baseline_y = origin_y + ascent + (line_idx as f32) * line_height;
        let mut caret_x = origin_x;
        let mut prev_id = None;

        for ch in line.chars() {
            if ch == '\t' {
                let space_id = scaled_font.glyph_id(' ');
                caret_x += scaled_font.h_advance(space_id) * 4.0;
                prev_id = None;
                continue;
            }
            let glyph_id = scaled_font.glyph_id(ch);
            if let Some(prev) = prev_id {
                caret_x += scaled_font.kern(prev, glyph_id);
            }
            let glyph = glyph_id.with_scale_and_position(px_scale, point(caret_x, baseline_y));
            caret_x += scaled_font.h_advance(glyph_id);
            prev_id = Some(glyph_id);

            if let Some(outlined) = scaled_font.outline_glyph(glyph) {
                outlined_glyphs.push(outlined);
            }
        }
    }

    let img_w = image.width() as i32;
    let img_h = image.height() as i32;
    let outline_radius = (scaled_px * 0.08).round().clamp(1.0, 4.0) as i32;
    let r_limit = outline_radius * outline_radius + 1;
    let outline_px = Rgba(outline_rgba);

    // Pass 1: high-contrast outline halo around every glyph.
    for outlined in &outlined_glyphs {
        let bounds = outlined.px_bounds();
        let base_x = bounds.min.x as i32;
        let base_y = bounds.min.y as i32;
        outlined.draw(|gx, gy, coverage| {
            if coverage < 0.25 {
                return;
            }
            let cx = base_x + gx as i32;
            let cy = base_y + gy as i32;
            for oy in -outline_radius..=outline_radius {
                let py = cy + oy;
                if py < 0 || py >= img_h {
                    continue;
                }
                for ox in -outline_radius..=outline_radius {
                    if ox * ox + oy * oy > r_limit {
                        continue;
                    }
                    let px = cx + ox;
                    if px >= 0 && px < img_w {
                        image.put_pixel(px as u32, py as u32, outline_px);
                    }
                }
            }
        });
    }

    // Pass 2: crisp interior fill over the outline.
    let fill_px = Rgba(fill_rgba);
    for outlined in &outlined_glyphs {
        let bounds = outlined.px_bounds();
        let base_x = bounds.min.x as i32;
        let base_y = bounds.min.y as i32;
        outlined.draw(|gx, gy, coverage| {
            if coverage < 0.20 {
                return;
            }
            let px = base_x + gx as i32;
            let py = base_y + gy as i32;
            if px < 0 || px >= img_w || py < 0 || py >= img_h {
                return;
            }
            if coverage >= 0.55 {
                image.put_pixel(px as u32, py as u32, fill_px);
            } else {
                let dst = image.get_pixel(px as u32, py as u32).0;
                let blended = blend_rgba_over(dst, fill_rgba, coverage);
                image.put_pixel(px as u32, py as u32, Rgba(blended));
            }
        });
    }
}

fn blend_rgba_over(dst: [u8; 4], src: [u8; 4], alpha: f32) -> [u8; 4] {
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    let r = (f32::from(src[0]) * a + f32::from(dst[0]) * inv).round() as u8;
    let g = (f32::from(src[1]) * a + f32::from(dst[1]) * inv).round() as u8;
    let b = (f32::from(src[2]) * a + f32::from(dst[2]) * inv).round() as u8;
    [r, g, b, 255]
}
