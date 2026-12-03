pub mod annotations;
pub mod errors;
pub mod export_service;
pub mod gif_encoder;
pub mod i18n;
pub mod models;
pub mod profiles;
pub mod renderer;
pub mod session;
pub mod settings;
pub mod timeline;

use ab_glyph::FontRef;
use color_quant::NeuQuant;
use image::{Rgba, RgbaImage};

use crate::annotations::{AnnotationStore, DEFAULT_ANNOTATION_COLOR};
use crate::errors::{LiteGifError, Result};
use crate::i18n::I18nCatalog;
use crate::models::{Language, QualityProfileId};
use crate::session::FrameMeta;
use crate::settings::SettingsStore;
use crate::timeline::TimelineState;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Runs headless self-check validating embedded i18n catalogs, font assets, domain invariants, and GIF89a pipeline.
pub fn run_self_check(force_portable: bool, detected_language: Language) -> Result<String> {
    let store = SettingsStore::resolve(force_portable, None);
    let settings = store.load_or_default(detected_language);
    let catalog = I18nCatalog::embedded(settings.language)?;

    FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT)
        .map_err(|err| LiteGifError::new("error.font.load", err.to_string()))?;

    verify_gif_pipeline()?;
    verify_domain_invariants()?;

    let light = QualityProfileId::Light.spec();
    let high = QualityProfileId::High.spec();
    if light.max_colors >= high.max_colors || catalog.key_count() < 101 {
        return Err(LiteGifError::new(
            "error.check.invariants",
            "profile or catalog invariants failed",
        ));
    }

    Ok(format!("LiteGif {VERSION} check OK"))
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
    fn embedded_catalog_has_full_parity_and_101_keys() {
        let catalog = I18nCatalog::embedded(Language::PtBr).expect("catalog should load");
        assert_eq!(catalog.key_count(), 101);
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
}
