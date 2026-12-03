use serde::{Deserialize, Serialize};

use crate::errors::{LiteGifError, Result};

pub const ANNOTATION_PALETTE: [&str; 6] = [
    "#ef4444", "#f59e0b", "#22c55e", "#2563eb", "#ffffff", "#111827",
];

pub const DEFAULT_ANNOTATION_COLOR: &str = "#ef4444";
pub const MIN_CREATE_WIDTH: i32 = 40;
pub const MIN_CREATE_HEIGHT: i32 = 24;
pub const MIN_SHAPE_SIZE: i32 = 8;
pub const MIN_FONT_SIZE: u16 = 8;
pub const MAX_FONT_SIZE: u16 = 96;
pub const DEFAULT_FONT_SIZE: u16 = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnnotationKind {
    Text,
    Arrow,
    Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnnotationColor {
    Red,
    Yellow,
    Green,
    Blue,
    White,
    Black,
}

impl AnnotationColor {
    pub const ALL: [Self; 6] = [
        Self::Red,
        Self::Yellow,
        Self::Green,
        Self::Blue,
        Self::White,
        Self::Black,
    ];

    pub const fn hex(self) -> &'static str {
        match self {
            Self::Red => "#ef4444",
            Self::Yellow => "#f59e0b",
            Self::Green => "#22c55e",
            Self::Blue => "#2563eb",
            Self::White => "#ffffff",
            Self::Black => "#111827",
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::Red => "editor.ann.color.red",
            Self::Yellow => "editor.ann.color.yellow",
            Self::Green => "editor.ann.color.green",
            Self::Blue => "editor.ann.color.blue",
            Self::White => "editor.ann.color.white",
            Self::Black => "editor.ann.color.black",
        }
    }

    pub const fn rgba(self) -> [u8; 4] {
        match self {
            Self::Red => [0xEF, 0x44, 0x44, 0xFF],
            Self::Yellow => [0xF5, 0x9E, 0x0B, 0xFF],
            Self::Green => [0x22, 0xC5, 0x5E, 0xFF],
            Self::Blue => [0x25, 0x63, 0xEB, 0xFF],
            Self::White => [0xFF, 0xFF, 0xFF, 0xFF],
            Self::Black => [0x11, 0x18, 0x27, 0xFF],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnotationBounds {
    pub x: i32,
    pub y: i32,
    pub x2: i32,
    pub y2: i32,
}

impl AnnotationBounds {
    pub fn width(self) -> i32 {
        self.x2 - self.x
    }

    pub fn height(self) -> i32 {
        self.y2 - self.y
    }
}

/// Visual annotation placed over recording frames.
///
/// Geometric invariant (ref. B-010):
/// - `x <= x2` and `y <= y2` ALWAYS hold for `Text`, `Arrow`, and `Rect`, so `bounds()` always
///   matches `(x, y, x2, y2)` with zero handle inversion.
/// - For `Arrow`, directional endpoints `p1 -> p2` are preserved via `arrow_flip_x` / `arrow_flip_y`
///   and retrieved through [`Annotation::arrow_points`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: u64,
    pub kind: AnnotationKind,
    pub x: i32,
    pub y: i32,
    pub x2: i32,
    pub y2: i32,
    pub color: String,
    pub text: String,
    pub font_size: u16,
    pub full_gif: bool,
    pub start_ms: u64,
    pub end_ms: u64,
    #[serde(default)]
    pub arrow_flip_x: bool,
    #[serde(default)]
    pub arrow_flip_y: bool,
}

impl Annotation {
    pub fn bounds(&self) -> AnnotationBounds {
        AnnotationBounds {
            x: self.x,
            y: self.y,
            x2: self.x2,
            y2: self.y2,
        }
    }

    pub fn width(&self) -> i32 {
        self.x2 - self.x
    }

    pub fn height(&self) -> i32 {
        self.y2 - self.y
    }

    /// Returns directional endpoints `(p1, p2)` for an `Arrow` annotation while keeping
    /// the stored bounding box normalized (`x <= x2`, `y <= y2`).
    pub fn arrow_points(&self) -> ((i32, i32), (i32, i32)) {
        let (x_start, x_end) = if self.arrow_flip_x {
            (self.x2, self.x)
        } else {
            (self.x, self.x2)
        };
        let (y_start, y_end) = if self.arrow_flip_y {
            (self.y2, self.y)
        } else {
            (self.y, self.y2)
        };
        ((x_start, y_start), (x_end, y_end))
    }

    pub fn is_visible_at(&self, timestamp_ms: u64) -> bool {
        self.is_visible_at_ms(timestamp_ms)
    }

    pub fn is_visible_at_ms(&self, timestamp_ms: u64) -> bool {
        if self.full_gif {
            true
        } else {
            timestamp_ms >= self.start_ms && timestamp_ms <= self.end_ms
        }
    }

    pub fn color_rgba(&self) -> Result<[u8; 4]> {
        parse_palette_rgba(&self.color)
    }
}

#[derive(Debug, Clone, Default)]
pub struct AnnotationStore {
    items: Vec<Annotation>,
    next_id: u64,
}

impl AnnotationStore {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            next_id: 1,
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn items(&self) -> &[Annotation] {
        &self.items
    }

    pub fn get(&self, id: u64) -> Option<&Annotation> {
        self.items.iter().find(|a| a.id == id)
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn visible_at(&self, timestamp_ms: u64) -> Vec<&Annotation> {
        self.items
            .iter()
            .filter(|ann| ann.is_visible_at_ms(timestamp_ms))
            .collect()
    }

    /// Creates a centered text annotation (`35% x 25%`, min `40x24`).
    /// Rejects empty or whitespace-only text with `error.annotation.empty_text`.
    pub fn add_text(
        &mut self,
        text: &str,
        color: &str,
        frame_w: u32,
        frame_h: u32,
    ) -> Result<Annotation> {
        let cleaned = validate_non_empty_text(text)?;
        let normalized_color = validate_palette_color(color)?;
        let (x, y, x2, y2) = centered_proportional_box(frame_w, frame_h);
        let font_size = compute_font_size_for_height(y2 - y);

        let ann = self.push_annotation(Annotation {
            id: 0,
            kind: AnnotationKind::Text,
            x,
            y,
            x2,
            y2,
            color: normalized_color,
            text: cleaned,
            font_size,
            full_gif: true,
            start_ms: 0,
            end_ms: 0,
            arrow_flip_x: false,
            arrow_flip_y: false,
        });
        Ok(ann)
    }

    /// Creates a centered arrow annotation (`35% x 25%`, min `40x24`) pointing from `(x, y)` to `(x2, y2)`.
    pub fn add_arrow(&mut self, color: &str, frame_w: u32, frame_h: u32) -> Result<Annotation> {
        let normalized_color = validate_palette_color(color)?;
        let (x, y, x2, y2) = centered_proportional_box(frame_w, frame_h);
        let ann = self.push_annotation(Annotation {
            id: 0,
            kind: AnnotationKind::Arrow,
            x,
            y,
            x2,
            y2,
            color: normalized_color,
            text: String::new(),
            font_size: DEFAULT_FONT_SIZE,
            full_gif: true,
            start_ms: 0,
            end_ms: 0,
            arrow_flip_x: false,
            arrow_flip_y: false,
        });
        Ok(ann)
    }

    /// Creates a centered highlight rectangle annotation (`35% x 25%`, min `40x24`).
    pub fn add_rect(&mut self, color: &str, frame_w: u32, frame_h: u32) -> Result<Annotation> {
        let normalized_color = validate_palette_color(color)?;
        let (x, y, x2, y2) = centered_proportional_box(frame_w, frame_h);
        let ann = self.push_annotation(Annotation {
            id: 0,
            kind: AnnotationKind::Rect,
            x,
            y,
            x2,
            y2,
            color: normalized_color,
            text: String::new(),
            font_size: DEFAULT_FONT_SIZE,
            full_gif: true,
            start_ms: 0,
            end_ms: 0,
            arrow_flip_x: false,
            arrow_flip_y: false,
        });
        Ok(ann)
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let Some(pos) = self.items.iter().position(|a| a.id == id) else {
            return false;
        };
        self.items.remove(pos);
        true
    }

    /// Moves an annotation by `(dx, dy)`, clamping within `[0, frame_w] x [0, frame_h]`
    /// while preserving width, height, and arrow direction.
    pub fn move_by(
        &mut self,
        id: u64,
        dx: i32,
        dy: i32,
        frame_w: u32,
        frame_h: u32,
    ) -> Result<Annotation> {
        let fw = i32::try_from(frame_w).unwrap_or(i32::MAX);
        let fh = i32::try_from(frame_h).unwrap_or(i32::MAX);

        let ann = self.find_mut(id)?;
        let w = (ann.x2 - ann.x).clamp(0, fw);
        let h = (ann.y2 - ann.y).clamp(0, fh);

        let max_x = (fw - w).max(0);
        let max_y = (fh - h).max(0);
        let nx = ann.x.saturating_add(dx).clamp(0, max_x);
        let ny = ann.y.saturating_add(dy).clamp(0, max_y);

        ann.x = nx;
        ann.y = ny;
        ann.x2 = (nx + w).min(fw);
        ann.y2 = (ny + h).min(fh);

        Ok(ann.clone())
    }

    /// Resizes an annotation from handle coordinates `(nx1, ny1, nx2, ny2)` within `(frame_w, frame_h)`:
    /// - Clamps to `[0, frame_w] x [0, frame_h]`.
    /// - Always normalizes inverted coordinates so `x <= x2` and `y <= y2` (ref. B-010).
    /// - For `Rect`, enforces `MIN_SHAPE_SIZE = 8` on both axes.
    /// - For `Text`, enforces minimum box size (`MIN_SHAPE_SIZE = 8`) and updates `font_size`
    ///   clamped to `8..=96`.
    /// - For `Arrow`, keeps directional `p1 -> p2` flags while enforcing minimum span `MIN_SHAPE_SIZE = 8`.
    pub fn resize(
        &mut self,
        id: u64,
        raw_coords: (i32, i32, i32, i32),
        frame_size: (u32, u32),
    ) -> Result<Annotation> {
        let (nx1, ny1, nx2, ny2) = raw_coords;
        let (frame_w, frame_h) = frame_size;
        let fw = i32::try_from(frame_w).unwrap_or(i32::MAX).max(1);
        let fh = i32::try_from(frame_h).unwrap_or(i32::MAX).max(1);

        let cx1 = nx1.clamp(0, fw);
        let cy1 = ny1.clamp(0, fh);
        let cx2 = nx2.clamp(0, fw);
        let cy2 = ny2.clamp(0, fh);

        let flip_x = cx1 > cx2;
        let flip_y = cy1 > cy2;

        let mut left = cx1.min(cx2);
        let mut right = cx1.max(cx2);
        let mut top = cy1.min(cy2);
        let mut bottom = cy1.max(cy2);

        let ann = self.find_mut(id)?;
        match ann.kind {
            AnnotationKind::Rect => {
                let min_w = MIN_SHAPE_SIZE.min(fw);
                let min_h = MIN_SHAPE_SIZE.min(fh);
                enforce_min_span(&mut left, &mut right, min_w, fw);
                enforce_min_span(&mut top, &mut bottom, min_h, fh);
                ann.x = left;
                ann.y = top;
                ann.x2 = right;
                ann.y2 = bottom;
            }
            AnnotationKind::Text => {
                let min_w = MIN_SHAPE_SIZE.min(fw);
                let min_h = MIN_SHAPE_SIZE.min(fh);
                enforce_min_span(&mut left, &mut right, min_w, fw);
                enforce_min_span(&mut top, &mut bottom, min_h, fh);
                ann.x = left;
                ann.y = top;
                ann.x2 = right;
                ann.y2 = bottom;
                ann.font_size = compute_font_size_for_height(bottom - top);
            }
            AnnotationKind::Arrow => {
                let dx = f64::from(right - left);
                let dy = f64::from(bottom - top);
                let min_len = f64::from(MIN_SHAPE_SIZE.min(fw.max(fh)));
                if dx.hypot(dy) < min_len {
                    let min_w = MIN_SHAPE_SIZE.min(fw);
                    enforce_min_span(&mut left, &mut right, min_w, fw);
                }
                ann.x = left;
                ann.y = top;
                ann.x2 = right;
                ann.y2 = bottom;
                ann.arrow_flip_x = flip_x;
                ann.arrow_flip_y = flip_y;
            }
        }

        debug_assert!(ann.x <= ann.x2 && ann.y <= ann.y2);
        Ok(ann.clone())
    }

    pub fn set_color(&mut self, id: u64, color: &str) -> Result<Annotation> {
        let normalized = validate_palette_color(color)?;
        let ann = self.find_mut(id)?;
        ann.color = normalized;
        Ok(ann.clone())
    }

    pub fn set_text(&mut self, id: u64, text: &str) -> Result<Annotation> {
        let cleaned = validate_non_empty_text(text)?;
        let ann = self.find_mut(id)?;
        if ann.kind != AnnotationKind::Text {
            return Err(LiteGifError::new(
                "error.annotation.not_text",
                "cannot set text on a non-text annotation",
            ));
        }
        ann.text = cleaned;
        Ok(ann.clone())
    }

    pub fn set_time_range(
        &mut self,
        id: u64,
        full_gif: bool,
        start_ms: u64,
        end_ms: u64,
    ) -> Result<Annotation> {
        if !full_gif && start_ms > end_ms {
            return Err(LiteGifError::new(
                "error.annotation.invalid_range",
                "annotation start_ms must be <= end_ms",
            ));
        }
        let ann = self.find_mut(id)?;
        ann.full_gif = full_gif;
        if full_gif {
            ann.start_ms = 0;
            ann.end_ms = 0;
        } else {
            ann.start_ms = start_ms;
            ann.end_ms = end_ms;
        }
        Ok(ann.clone())
    }

    /// Parses user-entered start/end strings in seconds (accepting `.` or `,`) and applies them.
    /// Rejects `NaN`, `Inf`, `-Inf`, negative values, non-numeric strings, and `start > end`
    /// with `error.annotation.invalid_range` (ref. B-007).
    pub fn set_time_range_seconds(
        &mut self,
        id: u64,
        full_gif: bool,
        start_secs_str: &str,
        end_secs_str: &str,
    ) -> Result<Annotation> {
        if full_gif {
            return self.set_time_range(id, true, 0, 0);
        }
        let (start_ms, end_ms) = parse_time_range_seconds(start_secs_str, end_secs_str)?;
        self.set_time_range(id, false, start_ms, end_ms)
    }

    fn push_annotation(&mut self, mut ann: Annotation) -> Annotation {
        if self.next_id == 0 {
            self.next_id = 1;
        }
        ann.id = self.next_id;
        self.next_id += 1;
        self.items.push(ann.clone());
        ann
    }

    fn find_mut(&mut self, id: u64) -> Result<&mut Annotation> {
        self.items.iter_mut().find(|a| a.id == id).ok_or_else(|| {
            LiteGifError::new(
                "error.annotation.not_found",
                format!("annotation id {id} not found"),
            )
        })
    }
}

pub fn validate_non_empty_text(text: &str) -> Result<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(LiteGifError::new(
            "error.annotation.empty_text",
            "text annotation requires at least one non-whitespace character",
        ));
    }
    Ok(trimmed.to_owned())
}

pub fn validate_palette_color(color: &str) -> Result<String> {
    let normalized = color.trim().to_ascii_lowercase();
    if ANNOTATION_PALETTE.contains(&normalized.as_str()) {
        Ok(normalized)
    } else {
        Err(LiteGifError::new(
            "error.annotation.invalid_color",
            format!("unsupported annotation color: {color}"),
        ))
    }
}

pub fn parse_palette_rgba(color: &str) -> Result<[u8; 4]> {
    let normalized = validate_palette_color(color)?;
    let hex = normalized.trim_start_matches('#');
    let r = u8::from_str_radix(&hex[0..2], 16)
        .map_err(|err| LiteGifError::new("error.annotation.invalid_color", err.to_string()))?;
    let g = u8::from_str_radix(&hex[2..4], 16)
        .map_err(|err| LiteGifError::new("error.annotation.invalid_color", err.to_string()))?;
    let b = u8::from_str_radix(&hex[4..6], 16)
        .map_err(|err| LiteGifError::new("error.annotation.invalid_color", err.to_string()))?;
    Ok([r, g, b, 255])
}

/// Parses a single time value in seconds (`.` or `,` decimal separator) into milliseconds.
/// Rejects empty strings, `NaN`, `Inf`, `-Inf`, negative numbers, and overflow with `error.annotation.invalid_range`.
pub fn parse_seconds_to_ms(raw: &str) -> Result<u64> {
    let normalized = raw.trim().replace(',', ".");
    if normalized.is_empty() || normalized.starts_with('-') {
        return Err(LiteGifError::new(
            "error.annotation.invalid_range",
            format!("invalid seconds input: {raw}"),
        ));
    }

    let secs: f64 = normalized.parse().map_err(|_| {
        LiteGifError::new(
            "error.annotation.invalid_range",
            format!("non-numeric seconds input: {raw}"),
        )
    })?;

    // Max safe ceiling (~100 years in seconds) avoids float-to-u64 saturation/overflow (ref. B-007).
    const MAX_SAFE_SECONDS: f64 = 3_153_600_000.0;
    if !secs.is_finite() || secs < 0.0 || secs > MAX_SAFE_SECONDS {
        return Err(LiteGifError::new(
            "error.annotation.invalid_range",
            format!("out-of-range or non-finite seconds input: {raw}"),
        ));
    }

    let ms_rounded = (secs * 1000.0).round();
    if !ms_rounded.is_finite() || ms_rounded < 0.0 {
        return Err(LiteGifError::new(
            "error.annotation.invalid_range",
            format!("invalid millisecond conversion for: {raw}"),
        ));
    }

    Ok(ms_rounded as u64)
}

/// Parses and validates `(start_seconds, end_seconds)` into `(start_ms, end_ms)` ensuring `start_ms <= end_ms`.
pub fn parse_time_range_seconds(start_str: &str, end_str: &str) -> Result<(u64, u64)> {
    let start_ms = parse_seconds_to_ms(start_str)?;
    let end_ms = parse_seconds_to_ms(end_str)?;
    if start_ms > end_ms {
        return Err(LiteGifError::new(
            "error.annotation.invalid_range",
            format!("start ({start_ms} ms) cannot exceed end ({end_ms} ms)"),
        ));
    }
    Ok((start_ms, end_ms))
}

fn centered_proportional_box(frame_w: u32, frame_h: u32) -> (i32, i32, i32, i32) {
    let fw = i32::try_from(frame_w).unwrap_or(i32::MAX).max(1);
    let fh = i32::try_from(frame_h).unwrap_or(i32::MAX).max(1);

    let prop_w = ((f64::from(fw) * 0.35).round() as i32).max(MIN_CREATE_WIDTH);
    let prop_h = ((f64::from(fh) * 0.25).round() as i32).max(MIN_CREATE_HEIGHT);

    let w = prop_w.min(fw);
    let h = prop_h.min(fh);

    let x = ((fw - w) / 2).max(0);
    let y = ((fh - h) / 2).max(0);
    let x2 = (x + w).min(fw);
    let y2 = (y + h).min(fh);

    (x, y, x2, y2)
}

fn compute_font_size_for_height(box_height: i32) -> u16 {
    let scaled = (f64::from(box_height.max(1)) * 0.45).round() as i32;
    let clamped = scaled.clamp(i32::from(MIN_FONT_SIZE), i32::from(MAX_FONT_SIZE));
    clamped as u16
}

fn enforce_min_span(low: &mut i32, high: &mut i32, min_span: i32, max_bound: i32) {
    if *high - *low >= min_span {
        return;
    }
    if *low + min_span <= max_bound {
        *high = *low + min_span;
    } else {
        *high = max_bound;
        *low = (max_bound - min_span).max(0);
    }
}
