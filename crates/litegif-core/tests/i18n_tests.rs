use litegif_core::i18n::{extract_placeholders, I18nCatalog, I18nService};
use litegif_core::models::Language;

#[test]
fn embedded_catalogs_have_100_percent_parity_and_at_least_101_keys() {
    let mut service = I18nService::embedded(Language::PtBr).expect("embedded catalogs must load");
    assert!(service.key_count() >= 101);
    assert!(service.has_key("app.title"));
    assert!(service.has_key("error.recording.empty"));
    assert!(service.has_key("error.timeline.empty"));
    assert!(service.has_key("error.timeline.invalid_selection"));
    assert!(service.has_key("error.annotation.empty_text"));
    assert!(service.has_key("error.annotation.invalid_range"));

    let all_keys: Vec<String> = service.keys().map(str::to_owned).collect();
    assert_eq!(all_keys.len(), service.key_count());

    for key in &all_keys {
        service.set_language(Language::PtBr);
        let pt_text = service.t(key).to_owned();
        service.set_language(Language::En);
        let en_text = service.t(key).to_owned();

        assert!(!pt_text.trim().is_empty(), "empty pt-BR value for {key}");
        assert!(!en_text.trim().is_empty(), "empty en value for {key}");
        assert_eq!(
            extract_placeholders(&pt_text),
            extract_placeholders(&en_text),
            "placeholder mismatch for {key}"
        );
    }
}

#[test]
fn dynamic_language_switch_and_placeholder_formatting_work_safely() {
    let mut service = I18nCatalog::embedded(Language::PtBr).expect("load catalog");
    assert_eq!(service.language(), Language::PtBr);
    assert_eq!(service.t("capture.action.record"), "Gravar");

    let pt_saved = service.tf(
        "editor.export.saved",
        &[("filename", "demo_{size}.gif"), ("size", "42 KB")],
    );
    // Single-pass replacement must NOT corrupt literal `{size}` inside `filename` parameter value.
    assert_eq!(pt_saved, "GIF salvo em demo_{size}.gif (42 KB)");

    service.set_language(Language::En);
    assert_eq!(service.language(), Language::En);
    assert_eq!(service.t("capture.action.record"), "Record");

    let en_saved = service.tf(
        "editor.export.saved",
        &[("filename", "demo_{size}.gif"), ("size", "42 KB")],
    );
    assert_eq!(en_saved, "GIF saved to demo_{size}.gif (42 KB)");

    // Missing key gracefully returns the key itself without panic.
    assert_eq!(service.t("unknown.missing.key"), "unknown.missing.key");
}

#[test]
fn locale_detection_maps_portuguese_variants_and_falls_back_to_english() {
    for pt_tag in [
        "pt",
        "PT",
        "pt-BR",
        "pt_BR.UTF-8",
        "pt-PT",
        "pt.UTF-8",
        "Portuguese_Brazil.1252",
        "portuguese",
        "  pt-br  ",
    ] {
        assert_eq!(
            I18nService::detect_language(pt_tag),
            Language::PtBr,
            "expected PtBr for tag {pt_tag:?}"
        );
    }

    for other_tag in [
        "",
        "   ",
        "en",
        "en-US",
        "en_GB.UTF-8",
        "es-ES",
        "fr_FR",
        "C",
        "POSIX",
        "ptx-invalid",
    ] {
        assert_eq!(
            I18nService::detect_language(other_tag),
            Language::En,
            "expected En fallback for tag {other_tag:?}"
        );
    }
}

#[test]
fn parity_validation_rejects_missing_keys_empty_values_and_mismatched_placeholders() {
    let missing_pt = I18nCatalog::from_json_strs(
        r#"{"a": "Ola"}"#,
        r#"{"a": "Hello", "b": "World"}"#,
        Language::En,
    );
    assert_eq!(missing_pt.unwrap_err().code, "error.i18n.parity");

    let extra_pt = I18nCatalog::from_json_strs(
        r#"{"a": "Ola", "extra": "Valor"}"#,
        r#"{"a": "Hello"}"#,
        Language::En,
    );
    assert_eq!(extra_pt.unwrap_err().code, "error.i18n.parity");

    let same_len_disjoint_keys = I18nCatalog::from_json_strs(
        r#"{"a": "Ola", "b": "Mundo"}"#,
        r#"{"a": "Hello", "c": "World"}"#,
        Language::En,
    );
    assert_eq!(
        same_len_disjoint_keys.unwrap_err().code,
        "error.i18n.parity"
    );

    let empty_val =
        I18nCatalog::from_json_strs(r#"{"a": "   "}"#, r#"{"a": "Hello"}"#, Language::En);
    assert_eq!(empty_val.unwrap_err().code, "error.i18n.parity");

    let mismatched_placeholder = I18nCatalog::from_json_strs(
        r#"{"a": "Tamanho {tam}"}"#,
        r#"{"a": "Size {size}"}"#,
        Language::En,
    );
    assert_eq!(
        mismatched_placeholder.unwrap_err().code,
        "error.i18n.parity"
    );
}
