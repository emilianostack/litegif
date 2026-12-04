use serde::{Deserialize, Serialize};

use crate::errors::{LiteGifError, Result};
use crate::models::{QualityProfileId, MIN_CAPTURE_SIZE_PX};
use crate::timeline::TimelineState;

pub const ALLOWED_FPS_OVERRIDES: [u16; 5] = [5, 8, 10, 12, 15];
pub const ALLOWED_SCALE_OVERRIDES_PCT: [u8; 3] = [50, 75, 100];

/// Optimization parameters for each built-in GIF quality profile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QualityProfile {
    pub id: QualityProfileId,
    pub scale: f32,
    pub max_width: Option<u32>,
    pub fps: u16,
    pub max_colors: u16,
    pub dither: bool,
    pub dedup_mae_threshold: f32,
}

impl QualityProfile {
    pub const ALL: [Self; 3] = [
        Self::for_id(QualityProfileId::Light),
        Self::for_id(QualityProfileId::Balanced),
        Self::for_id(QualityProfileId::High),
    ];

    pub const fn for_id(id: QualityProfileId) -> Self {
        match id {
            QualityProfileId::Light => Self {
                id: QualityProfileId::Light,
                scale: 0.60,
                max_width: Some(800),
                fps: 8,
                max_colors: 64,
                dither: false,
                dedup_mae_threshold: 2.5,
            },
            QualityProfileId::Balanced => Self {
                id: QualityProfileId::Balanced,
                scale: 0.80,
                max_width: Some(1080),
                fps: 12,
                max_colors: 128,
                dither: false,
                dedup_mae_threshold: 0.8,
            },
            QualityProfileId::High => Self {
                id: QualityProfileId::High,
                scale: 1.00,
                max_width: None,
                fps: 15,
                max_colors: 256,
                dither: true,
                dedup_mae_threshold: 0.0,
            },
        }
    }

    pub const fn as_str(self) -> &'static str {
        self.id.as_str()
    }
}

impl QualityProfileId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Balanced => "balanced",
            Self::High => "high",
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::Light => "profile.light",
            Self::Balanced => "profile.balanced",
            Self::High => "profile.high",
        }
    }

    pub const fn profile(self) -> QualityProfile {
        QualityProfile::for_id(self)
    }
}

/// User-configurable export options combining a base quality profile with optional FPS and scale overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExportOptions {
    pub profile: QualityProfileId,
    pub fps_override: Option<u16>,
    pub scale_override_pct: Option<u8>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            profile: QualityProfileId::Balanced,
            fps_override: None,
            scale_override_pct: None,
        }
    }
}

/// Concrete resolved parameters used by the GIF89a pipeline for a specific source resolution.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedExportParams {
    pub profile: QualityProfile,
    pub target_fps: u16,
    pub min_step_ms: u64,
    pub out_width: u32,
    pub out_height: u32,
    pub max_colors: u16,
    pub dither: bool,
    pub dedup_mae_threshold: f32,
}

impl ExportOptions {
    pub const fn new(profile: QualityProfileId) -> Self {
        Self {
            profile,
            fps_override: None,
            scale_override_pct: None,
        }
    }

    pub fn with_overrides(
        profile: QualityProfileId,
        fps_override: Option<u16>,
        scale_override_pct: Option<u8>,
    ) -> Result<Self> {
        let opts = Self {
            profile,
            fps_override,
            scale_override_pct,
        };
        opts.validate()?;
        Ok(opts)
    }

    pub fn validate(&self) -> Result<()> {
        if let Some(fps) = self.fps_override {
            if !ALLOWED_FPS_OVERRIDES.contains(&fps) {
                return Err(LiteGifError::new(
                    "error.profile.invalid_fps",
                    format!("unsupported FPS override: {fps} (allowed: 5, 8, 10, 12, 15)"),
                ));
            }
        }
        if let Some(scale_pct) = self.scale_override_pct {
            if !ALLOWED_SCALE_OVERRIDES_PCT.contains(&scale_pct) {
                return Err(LiteGifError::new(
                    "error.profile.invalid_scale",
                    format!("unsupported scale override: {scale_pct}% (allowed: 50, 75, 100)"),
                ));
            }
        }
        Ok(())
    }

    pub fn set_fps_override(&mut self, fps_override: Option<u16>) -> Result<()> {
        if let Some(fps) = fps_override {
            if !ALLOWED_FPS_OVERRIDES.contains(&fps) {
                return Err(LiteGifError::new(
                    "error.profile.invalid_fps",
                    format!("unsupported FPS override: {fps} (allowed: 5, 8, 10, 12, 15)"),
                ));
            }
        }
        self.fps_override = fps_override;
        Ok(())
    }

    pub fn set_scale_override_pct(&mut self, scale_override_pct: Option<u8>) -> Result<()> {
        if let Some(scale_pct) = scale_override_pct {
            if !ALLOWED_SCALE_OVERRIDES_PCT.contains(&scale_pct) {
                return Err(LiteGifError::new(
                    "error.profile.invalid_scale",
                    format!("unsupported scale override: {scale_pct}% (allowed: 50, 75, 100)"),
                ));
            }
        }
        self.scale_override_pct = scale_override_pct;
        Ok(())
    }

    pub fn effective_fps(&self) -> u16 {
        self.fps_override
            .unwrap_or_else(|| self.profile.profile().fps)
    }

    pub fn min_step_ms(&self) -> u64 {
        let fps = self.effective_fps().max(1);
        ((1000.0 / f64::from(fps)).round() as u64).max(20)
    }

    /// Computes `(out_w, out_h)` preserving aspect ratio:
    /// - When `scale_override_pct` is `Some(pct)`, ignores the profile's `max_width` and scales
    ///   directly by `pct / 100.0`.
    /// - When `scale_override_pct` is `None`, applies the profile's default `scale` and caps width
    ///   at `profile.max_width` if present while preserving aspect ratio.
    /// - Enforces minimum `16x16` output (preserving aspect ratio whenever possible) if the source
    ///   is at least `16x16`.
    pub fn output_dimensions(&self, src_w: u32, src_h: u32) -> (u32, u32) {
        let sw = src_w.max(1);
        let sh = src_h.max(1);
        let profile = self.profile.profile();

        let mut scale = if let Some(override_pct) = self.scale_override_pct {
            f64::from(override_pct) / 100.0
        } else {
            let base_scale = f64::from(self.profile.spec().default_scale_percent) / 100.0;
            if let Some(max_w) = profile.max_width {
                let max_scale = f64::from(max_w) / f64::from(sw);
                base_scale.min(max_scale)
            } else {
                base_scale
            }
        };

        let source_at_least_min = sw >= MIN_CAPTURE_SIZE_PX && sh >= MIN_CAPTURE_SIZE_PX;
        if source_at_least_min {
            let min_scale_w = f64::from(MIN_CAPTURE_SIZE_PX) / f64::from(sw);
            let min_scale_h = f64::from(MIN_CAPTURE_SIZE_PX) / f64::from(sh);
            let min_scale = min_scale_w.max(min_scale_h).min(1.0);

            if self.scale_override_pct.is_some() {
                scale = scale.max(min_scale);
            } else if let Some(max_w) = profile.max_width {
                let max_scale = f64::from(max_w) / f64::from(sw);
                scale = scale.max(min_scale).min(max_scale.max(min_scale_w));
            } else {
                scale = scale.max(min_scale);
            }
        }

        let raw_w = (f64::from(sw) * scale).round().max(1.0) as u32;
        let raw_h = (f64::from(sh) * scale).round().max(1.0) as u32;

        if source_at_least_min {
            let capped_w = if self.scale_override_pct.is_none() {
                if let Some(max_w) = profile.max_width {
                    raw_w.min(max_w.max(MIN_CAPTURE_SIZE_PX))
                } else {
                    raw_w
                }
            } else {
                raw_w
            };
            (
                capped_w.max(MIN_CAPTURE_SIZE_PX),
                raw_h.max(MIN_CAPTURE_SIZE_PX),
            )
        } else {
            (raw_w.max(1), raw_h.max(1))
        }
    }

    pub fn resolve(&self, src_w: u32, src_h: u32) -> Result<ResolvedExportParams> {
        self.validate()?;
        let profile = self.profile.profile();
        let (out_width, out_height) = self.output_dimensions(src_w, src_h);
        let target_fps = self.effective_fps();
        let min_step_ms = self.min_step_ms();

        Ok(ResolvedExportParams {
            profile,
            target_fps,
            min_step_ms,
            out_width,
            out_height,
            max_colors: profile.max_colors,
            dither: profile.dither,
            dedup_mae_threshold: profile.dedup_mae_threshold,
        })
    }
}

/// Fast (< 1 ms, zero disk I/O) heuristic estimator for final GIF89a size in bytes.
pub fn estimate_gif_size_bytes(
    src_w: u32,
    src_h: u32,
    effective_duration_ms: u64,
    active_frame_count: usize,
    options: &ExportOptions,
) -> u64 {
    if src_w == 0 || src_h == 0 || effective_duration_ms == 0 || active_frame_count == 0 {
        return 0;
    }

    let profile = options.profile.profile();
    let (out_w, out_h) = options.output_dimensions(src_w, src_h);
    let pixels_per_frame = f64::from(out_w) * f64::from(out_h);

    let fps = f64::from(options.effective_fps().max(1));
    let duration_secs = effective_duration_ms as f64 / 1000.0;
    let resampled_frames = (duration_secs * fps)
        .ceil()
        .max(1.0)
        .min(active_frame_count as f64);

    let dedup_keep_ratio = if profile.dedup_mae_threshold >= 2.0 {
        0.58
    } else if profile.dedup_mae_threshold >= 0.5 {
        0.76
    } else {
        0.96
    };
    let expected_frames = (resampled_frames * dedup_keep_ratio).max(1.0);

    let color_bits = f64::from(profile.max_colors.max(2)).log2();
    let base_bpp = if profile.dither { 0.28 } else { 0.14 };
    let bytes_per_pixel = base_bpp * (color_bits / 8.0);

    let palette_bytes = 3.0 * f64::from(profile.max_colors);
    let per_frame_bytes = (pixels_per_frame * bytes_per_pixel) + palette_bytes + 24.0;
    let header_bytes = 64.0 + palette_bytes;

    (header_bytes + expected_frames * per_frame_bytes).round() as u64
}

/// Estimates GIF89a size directly from a [`TimelineState`] and source frame dimensions.
pub fn estimate_timeline_gif_size_bytes(
    timeline: &TimelineState,
    src_w: u32,
    src_h: u32,
    options: &ExportOptions,
) -> u64 {
    let spans = timeline.active_frame_spans();
    let eff_ms: u64 = spans.iter().map(|s| s.duration_ms).sum();
    estimate_gif_size_bytes(src_w, src_h, eff_ms, spans.len(), options)
}

/// Formats a byte size using human-friendly `B`, `KB`, or `MB` units.
pub fn format_file_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;

    if bytes < KB {
        format!("{bytes} B")
    } else if bytes < MB {
        let kb = bytes as f64 / KB as f64;
        format!("{kb:.1} KB")
    } else {
        let mb = bytes as f64 / MB as f64;
        format!("{mb:.2} MB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_specs_match_exact_contract() {
        let light = QualityProfileId::Light.profile();
        assert_eq!(light.as_str(), "light");
        assert!((light.scale - 0.60).abs() < f32::EPSILON);
        assert_eq!(light.max_width, Some(800));
        assert_eq!(light.fps, 8);
        assert_eq!(light.max_colors, 64);
        assert!(!light.dither);
        assert!((light.dedup_mae_threshold - 2.5).abs() < f32::EPSILON);

        let balanced = QualityProfileId::Balanced.profile();
        assert_eq!(balanced.as_str(), "balanced");
        assert!((balanced.scale - 0.80).abs() < f32::EPSILON);
        assert_eq!(balanced.max_width, Some(1080));
        assert_eq!(balanced.fps, 12);
        assert_eq!(balanced.max_colors, 128);
        assert!(!balanced.dither);
        assert!((balanced.dedup_mae_threshold - 0.8).abs() < f32::EPSILON);

        let high = QualityProfileId::High.profile();
        assert_eq!(high.as_str(), "high");
        assert!((high.scale - 1.00).abs() < f32::EPSILON);
        assert_eq!(high.max_width, None);
        assert_eq!(high.fps, 15);
        assert_eq!(high.max_colors, 256);
        assert!(high.dither);
        assert!((high.dedup_mae_threshold - 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn validates_allowed_and_rejected_fps_and_scale_overrides() {
        for fps in ALLOWED_FPS_OVERRIDES {
            let opts = ExportOptions::with_overrides(QualityProfileId::Balanced, Some(fps), None)
                .expect("valid fps override");
            assert_eq!(opts.effective_fps(), fps);
        }

        for bad_fps in [0_u16, 4, 7, 14, 16, 30, 60] {
            let err =
                ExportOptions::with_overrides(QualityProfileId::Balanced, Some(bad_fps), None)
                    .expect_err("must reject unsupported fps override");
            assert_eq!(err.code(), "error.profile.invalid_fps");
        }

        for pct in ALLOWED_SCALE_OVERRIDES_PCT {
            let opts = ExportOptions::with_overrides(QualityProfileId::Light, None, Some(pct))
                .expect("valid scale override");
            assert_eq!(opts.scale_override_pct, Some(pct));
        }

        for bad_pct in [0_u8, 25, 60, 80, 120, 200] {
            let err = ExportOptions::with_overrides(QualityProfileId::Light, None, Some(bad_pct))
                .expect_err("must reject unsupported scale override");
            assert_eq!(err.code(), "error.profile.invalid_scale");
        }
    }

    #[test]
    fn output_dimensions_respect_max_width_aspect_ratio_and_scale_override() {
        // 1920x1080 in Light: 60% would be 1152x648 -> capped at max_width=800 -> 800x450
        let light_auto = ExportOptions::new(QualityProfileId::Light);
        assert_eq!(light_auto.output_dimensions(1920, 1080), (800, 450));
        assert_eq!(light_auto.output_dimensions(1000, 600), (600, 360));

        // 1920x1080 in Balanced: 80% would be 1536x864 -> capped at max_width=1080 -> 1080x608
        let balanced_auto = ExportOptions::new(QualityProfileId::Balanced);
        assert_eq!(balanced_auto.output_dimensions(1920, 1080), (1080, 608));

        // 1920x1080 in High: 100% without max_width -> 1920x1080
        let high_auto = ExportOptions::new(QualityProfileId::High);
        assert_eq!(high_auto.output_dimensions(1920, 1080), (1920, 1080));

        // Explicit scale_override_pct ignores profile max_width!
        let light_75 =
            ExportOptions::with_overrides(QualityProfileId::Light, None, Some(75)).unwrap();
        assert_eq!(light_75.output_dimensions(1920, 1080), (1440, 810));

        let light_100 =
            ExportOptions::with_overrides(QualityProfileId::Light, None, Some(100)).unwrap();
        assert_eq!(light_100.output_dimensions(1920, 1080), (1920, 1080));

        let high_50 =
            ExportOptions::with_overrides(QualityProfileId::High, None, Some(50)).unwrap();
        assert_eq!(high_50.output_dimensions(1920, 1080), (960, 540));
    }

    #[test]
    fn output_dimensions_enforce_minimum_16x16_preserving_proportion() {
        let opts_50 =
            ExportOptions::with_overrides(QualityProfileId::Light, None, Some(50)).unwrap();
        assert_eq!(opts_50.output_dimensions(20, 20), (16, 16));

        // 40x20 (2:1) at 50% would be 20x10 -> lifted proportionally to 32x16 (still 2:1!)
        let (w, h) = opts_50.output_dimensions(40, 20);
        assert!(w >= 16 && h >= 16);
        assert_eq!((w, h), (32, 16));
    }

    #[test]
    fn estimator_and_formatter_behave_monotonically_and_satisfy_rnf03_ratio() {
        let light_est = estimate_gif_size_bytes(
            1280,
            720,
            4_000,
            60,
            &ExportOptions::new(QualityProfileId::Light),
        );
        let balanced_est = estimate_gif_size_bytes(
            1280,
            720,
            4_000,
            60,
            &ExportOptions::new(QualityProfileId::Balanced),
        );
        let high_est = estimate_gif_size_bytes(
            1280,
            720,
            4_000,
            60,
            &ExportOptions::new(QualityProfileId::High),
        );

        assert!(light_est > 0);
        assert!(light_est < balanced_est);
        assert!(balanced_est < high_est);
        assert!(
            light_est * 2 <= high_est,
            "Light estimate ({light_est}) must be <= 50% of High ({high_est})"
        );

        assert_eq!(
            estimate_gif_size_bytes(1280, 720, 0, 0, &ExportOptions::default()),
            0
        );
        assert_eq!(format_file_size(0), "0 B");
        assert_eq!(format_file_size(980), "980 B");
        assert_eq!(format_file_size(2048), "2.0 KB");
        assert_eq!(format_file_size(1_572_864), "1.50 MB");
    }
}
