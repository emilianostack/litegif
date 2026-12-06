pub mod annotations;
pub mod errors;
pub mod export_service;
pub mod gif_encoder;
pub mod i18n;
pub mod models;
pub mod playback;
pub mod profiles;
pub mod renderer;
pub mod session;
pub mod settings;
pub mod timeline;

pub use image::RgbaImage;

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use ab_glyph::FontRef;
use color_quant::NeuQuant;
use image::Rgba;

use crate::annotations::{AnnotationStore, DEFAULT_ANNOTATION_COLOR};
use crate::errors::{LiteGifError, Result};
use crate::i18n::I18nService;
use crate::models::{Language, QualityProfileId};
use crate::playback::{PlaybackController, DEFAULT_FRAME_CACHE_CAPACITY};
use crate::profiles::QualityProfile;
use crate::session::{FrameMeta, SessionManager};
use crate::settings::{SettingsEnvContext, SettingsStore, TargetOsKind};
use crate::timeline::TimelineState;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

static SELF_CHECK_SEQ: AtomicU64 = AtomicU64::new(1);

/// Structured diagnostic report returned by [`run_self_check_report`] for `litegif --check`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfCheckReport {
    pub version: &'static str,
    pub language: Language,
    pub portable: bool,
    pub key_count: usize,
}

impl SelfCheckReport {
    pub fn summary_line(&self) -> String {
        format!(
            "LiteGif {} check OK (lang={}, portable={})",
            self.version, self.language, self.portable
        )
    }
}

impl fmt::Display for SelfCheckReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.summary_line())
    }
}

/// Decodes embedded PNG bytes (such as the application icon) into `(rgba_bytes, width, height)`.
pub fn decode_png_rgba(png_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
    let dyn_img = image::load_from_memory(png_bytes)
        .map_err(|err| LiteGifError::new("error.icon.load", err.to_string()))?;
    let rgba = dyn_img.into_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((rgba.into_raw(), w, h))
}

/// Numero de chaves de traducao embutidas (PT-BR e EN com paridade): 101 ate a v0.3.0, +17 na
/// H-018 (atalhos e segundo plano), +19 na H-019 (editor mais intuitivo), +6 na H-022 (MCP) e +3 na H-023 (seletor de janela).
pub const EXPECTED_I18N_KEYS: usize = 146;

/// Runs comprehensive headless self-check validating `I18nService` (`EXPECTED_I18N_KEYS` + parity),
/// `SettingsStore` (standard + portable isolation), `QualityProfile::ALL`, `SessionManager`,
/// `PlaybackController`, embedded font assets, and the GIF89a pipeline.
pub fn run_self_check_report(
    force_portable: bool,
    detected_language: Language,
) -> Result<SelfCheckReport> {
    let store = SettingsStore::resolve(force_portable, None);
    let settings = store.load_or_default(detected_language);
    let catalog = I18nService::embedded(settings.language)?;
    catalog.validate_parity()?;

    if catalog.key_count() != EXPECTED_I18N_KEYS {
        return Err(LiteGifError::new(
            "error.check.invariants",
            format!(
                "expected {EXPECTED_I18N_KEYS} i18n keys, found {}",
                catalog.key_count()
            ),
        ));
    }

    FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT)
        .map_err(|err| LiteGifError::new("error.font.load", err.to_string()))?;

    verify_quality_profiles()?;
    verify_portable_settings_and_session()?;
    verify_gif_pipeline()?;
    verify_domain_invariants()?;

    Ok(SelfCheckReport {
        version: VERSION,
        language: settings.language,
        portable: store.is_portable(),
        key_count: catalog.key_count(),
    })
}

/// Runs headless self-check and returns the concise compatibility status line (`LiteGif <ver> check OK`).
pub fn run_self_check(force_portable: bool, detected_language: Language) -> Result<String> {
    let report = run_self_check_report(force_portable, detected_language)?;
    Ok(format!("LiteGif {} check OK", report.version))
}

fn verify_quality_profiles() -> Result<()> {
    let all = QualityProfile::ALL;
    if all.len() != 3 {
        return Err(LiteGifError::new(
            "error.check.invariants",
            "QualityProfile::ALL must expose 3 profiles",
        ));
    }

    let light = QualityProfileId::Light.spec();
    let balanced = QualityProfileId::Balanced.spec();
    let high = QualityProfileId::High.spec();
    if !(light.max_colors < balanced.max_colors && balanced.max_colors < high.max_colors) {
        return Err(LiteGifError::new(
            "error.check.invariants",
            "quality profile color hierarchy invariant failed",
        ));
    }
    if !(all[0].fps < all[1].fps && all[1].fps < all[2].fps) {
        return Err(LiteGifError::new(
            "error.check.invariants",
            "quality profile FPS hierarchy invariant failed",
        ));
    }
    Ok(())
}

fn verify_portable_settings_and_session() -> Result<()> {
    let pid = std::process::id();
    let seq = SELF_CHECK_SEQ.fetch_add(1, Ordering::Relaxed);
    let probe_root = std::env::temp_dir().join(format!("litegif-selfcheck-{pid}-{seq}"));
    let result = (|| -> Result<()> {
        let portable_exe_dir = probe_root.join("portable_bin");
        std::fs::create_dir_all(&portable_exe_dir)
            .map_err(|err| LiteGifError::new("error.check.invariants", err.to_string()))?;

        let isolated_ctx = SettingsEnvContext {
            appdata: Some(probe_root.join("UntouchedAppData")),
            home: Some(probe_root.join("UntouchedHome")),
            ..SettingsEnvContext::default()
        };
        let portable_store = SettingsStore::resolve_with_context(
            true,
            &portable_exe_dir,
            TargetOsKind::current(),
            &isolated_ctx,
        );
        if !portable_store.is_portable()
            || portable_store.config_file() != portable_exe_dir.join("data").join("config.json")
        {
            return Err(LiteGifError::new(
                "error.check.invariants",
                "portable SettingsStore resolution invariant failed",
            ));
        }

        let session_mgr = SessionManager::new(probe_root.join("sessions"))?;
        let session = session_mgr.create_session()?;
        let session_dir = session.root_dir().to_path_buf();
        if !session_dir.is_dir() {
            return Err(LiteGifError::new(
                "error.check.invariants",
                "SessionManager failed to create session directory",
            ));
        }
        let removed = session_mgr.discard_session(&session)?;
        if !removed || session_dir.exists() {
            return Err(LiteGifError::new(
                "error.check.invariants",
                "SessionManager failed to clean up probe session",
            ));
        }
        Ok(())
    })();

    let _ = std::fs::remove_dir_all(&probe_root);
    result
}

fn verify_domain_invariants() -> Result<()> {
    let frames = vec![
        FrameMeta {
            index: 0,
            filename: "000001.png".to_owned(),
            timestamp_ms: 0,
            duration_ms: 100,
        },
        FrameMeta {
            index: 1,
            filename: "000002.png".to_owned(),
            timestamp_ms: 100,
            duration_ms: 100,
        },
    ];
    let mut timeline = TimelineState::new(&frames);
    timeline.add_cut_range(50, 150)?;
    if timeline.effective_duration_ms() != 100 {
        return Err(LiteGifError::new(
            "error.check.invariants",
            "timeline effective duration invariant failed",
        ));
    }

    let mut playback = PlaybackController::new();
    if playback.cache().capacity() != DEFAULT_FRAME_CACHE_CAPACITY {
        return Err(LiteGifError::new(
            "error.check.invariants",
            "playback default LRU capacity invariant failed",
        ));
    }
    playback.seek_source_ms(&timeline, 160);
    if playback.effective_pos_ms() != 60 {
        return Err(LiteGifError::new(
            "error.check.invariants",
            "playback source-to-effective seek invariant failed",
        ));
    }

    let mut annotations = AnnotationStore::new();
    let ann = annotations.add_text("OK", DEFAULT_ANNOTATION_COLOR, 320, 240)?;
    let resized = annotations.resize(ann.id, (200, 180, 40, 20), (320, 240))?;
    if resized.x > resized.x2 || resized.y > resized.y2 {
        return Err(LiteGifError::new(
            "error.check.invariants",
            "annotation bounds normalization failed",
        ));
    }
    Ok(())
}

fn verify_gif_pipeline() -> Result<()> {
    let probe = RgbaImage::from_pixel(16, 16, Rgba([15, 23, 42, 255]));
    let quant = NeuQuant::new(10, 64, probe.as_raw());
    let palette = quant.color_map_rgb();
    let mut gif_bytes = Vec::with_capacity(128);
    {
        let mut encoder = gif::Encoder::new(&mut gif_bytes, 16, 16, &palette)
            .map_err(|err| LiteGifError::new("error.gif.check", err.to_string()))?;
        encoder
            .set_repeat(gif::Repeat::Infinite)
            .map_err(|err| LiteGifError::new("error.gif.check", err.to_string()))?;
    }
    if !gif_bytes.starts_with(b"GIF89a") {
        return Err(LiteGifError::new(
            "error.gif.check",
            "invalid GIF89a header on self-check",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalog_has_full_parity_and_expected_keys() {
        let catalog = I18nService::embedded(Language::PtBr).expect("catalog should load");
        assert_eq!(catalog.key_count(), EXPECTED_I18N_KEYS);
        assert_eq!(catalog.t("app.title"), "LiteGif");
    }

    #[test]
    fn corrupt_settings_file_recovers_defaults() {
        let pid = std::process::id();
        let temp_dir = std::env::temp_dir().join(format!("litegif-unit-settings-{pid}"));
        let _ = std::fs::create_dir_all(&temp_dir);
        let cfg_path = temp_dir.join("config.json");
        std::fs::write(&cfg_path, [0xFF_u8, 0xFE_u8, 0x00_u8]).expect("write invalid utf8");

        let store = SettingsStore::from_file(cfg_path, true);
        let loaded = store.load_or_default(Language::PtBr);
        assert_eq!(loaded.language, Language::PtBr);
        assert_eq!(loaded.last_profile, QualityProfileId::Balanced);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn self_check_report_validates_portable_and_standard_modes() {
        let report_std = run_self_check_report(false, Language::PtBr).expect("std check");
        assert_eq!(report_std.key_count, EXPECTED_I18N_KEYS);
        assert!(report_std
            .summary_line()
            .contains(&format!("LiteGif {VERSION} check OK")));

        let report_port = run_self_check_report(true, Language::En).expect("portable check");
        assert_eq!(report_port.key_count, EXPECTED_I18N_KEYS);
        assert!(report_port.summary_line().contains("portable=true"));
    }
}
