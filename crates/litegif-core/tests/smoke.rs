use litegif_core::i18n::I18nCatalog;
use litegif_core::models::{CaptureRect, Language, QualityProfileId};
use litegif_core::run_self_check;

#[test]
fn smoke_core_self_check_and_domain_invariants() {
    let summary = run_self_check(false, Language::En).expect("self-check must succeed");
    assert!(summary.contains("LiteGif"));
    assert!(summary.ends_with("check OK"));

    let mut catalog = I18nCatalog::embedded(Language::En).expect("embedded catalog");
    assert_eq!(catalog.t("capture.action.record"), "Record");
    catalog.set_language(Language::PtBr);
    assert_eq!(catalog.t("capture.action.record"), "Gravar");

    let valid_rect = CaptureRect {
        x: 0,
        y: 0,
        width: 16,
        height: 16,
    };
    let invalid_rect = CaptureRect {
        x: 0,
        y: 0,
        width: 15,
        height: 32,
    };
    assert!(valid_rect.is_valid());
    assert!(!invalid_rect.is_valid());

    assert_eq!(QualityProfileId::Light.spec().max_colors, 64);
    assert_eq!(QualityProfileId::Balanced.spec().max_colors, 128);
    assert_eq!(QualityProfileId::High.spec().max_colors, 256);
}
