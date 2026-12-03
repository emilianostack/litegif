use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use image::{Rgba, RgbaImage};
use litegif_core::annotations::{AnnotationColor, AnnotationStore};
use litegif_core::export_service::{
    compute_export_signature, ensure_gif_extension, ExportService, CLIPBOARD_STAGE_FILENAME,
    EXPORT_CACHE_FILENAME,
};
use litegif_core::models::{Language, QualityProfileId};
use litegif_core::profiles::ExportOptions;
use litegif_core::session::{RecordingSession, SessionManager};
use litegif_core::settings::{AppSettings, SettingsStore};
use litegif_core::timeline::TimelineState;

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_test_dir(tag: &str) -> PathBuf {
    let pid = std::process::id();
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = env::temp_dir().join(format!("litegif-export-{tag}-{pid}-{seq}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create test dir");
    dir
}

fn create_sample_session(root: &Path) -> RecordingSession {
    let mgr = SessionManager::new(root.join("sessions")).expect("session manager");
    let mut session = mgr.create_session().expect("create session");
    for idx in 0..6_u32 {
        let mut frame = RgbaImage::from_pixel(96, 64, Rgba([24, 36, 58, 255]));
        for x in (10 + idx * 8)..(26 + idx * 8) {
            for y in 20..40 {
                frame.put_pixel(x, y, Rgba([59, 130, 246, 255]));
            }
        }
        session
            .add_frame(&frame, u64::from(idx) * 80)
            .expect("add frame");
    }
    session.finalize().expect("finalize");
    session
}

#[test]
fn ensure_gif_extension_preserves_intermediate_dots_without_duplicating_b014() {
    assert_eq!(
        ensure_gif_extension(Path::new("demo.v1")),
        PathBuf::from("demo.v1.gif")
    );
    assert_eq!(
        ensure_gif_extension(Path::new("exports/relatorio.2026.final")),
        PathBuf::from("exports/relatorio.2026.final.gif")
    );
    assert_eq!(
        ensure_gif_extension(Path::new("captura")),
        PathBuf::from("captura.gif")
    );
    assert_eq!(
        ensure_gif_extension(Path::new("already.gif")),
        PathBuf::from("already.gif")
    );
    assert_eq!(
        ensure_gif_extension(Path::new("UPPERCASE.GIF")),
        PathBuf::from("UPPERCASE.GIF")
    );
    assert_eq!(
        ensure_gif_extension(Path::new("Mixed.Case.GiF")),
        PathBuf::from("Mixed.Case.GiF")
    );
    assert_eq!(ensure_gif_extension(Path::new("")), PathBuf::new());
}

#[test]
fn export_service_caches_by_deterministic_signature_and_stages_clipboard_gif() {
    let root = unique_test_dir("cache-sig");
    let session = create_sample_session(&root);
    let mut timeline = TimelineState::new(session.frames());
    let mut annotations = AnnotationStore::new();
    let opts_balanced = ExportOptions::new(QualityProfileId::Balanced);

    let sig_a1 = compute_export_signature(&session, &timeline, annotations.items(), &opts_balanced);
    let sig_a2 = compute_export_signature(&session, &timeline, annotations.items(), &opts_balanced);
    assert_eq!(sig_a1, sig_a2, "signature must be 100% deterministic");

    let mut service = ExportService::new();

    // 1st call: cache miss -> encodes <session_dir>/export_cache.gif
    let dest_v1 = root.join("nested_out").join("demo.v1");
    let saved_v1 = service
        .save_gif(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            &dest_v1,
            None,
            None,
            |_| {},
        )
        .expect("save demo.v1");

    assert!(!saved_v1.cache_hit);
    assert_eq!(service.generation_count(), 1);
    assert_eq!(saved_v1.path, root.join("nested_out").join("demo.v1.gif"));
    assert!(
        !root.join("nested_out").join("demo.gif").exists(),
        "B-014 regression check: must never overwrite .v1 suffix"
    );
    assert!(saved_v1.path.is_file());
    assert!(session.root_dir().join(EXPORT_CACHE_FILENAME).is_file());
    assert!(fs::read(&saved_v1.path)
        .expect("read saved gif")
        .starts_with(b"GIF89a"));

    // 2nd call (stage_clipboard_gif with identical state): cache HIT!
    let staged = service
        .stage_clipboard_gif(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            None,
            |_| {},
        )
        .expect("stage clipboard gif");
    assert!(staged.cache_hit, "must reuse cached export_cache.gif");
    assert_eq!(service.generation_count(), 1);
    assert_eq!(
        staged.path,
        session.root_dir().join(CLIPBOARD_STAGE_FILENAME)
    );
    assert_eq!(staged.byte_size, saved_v1.byte_size);
    assert!(fs::read(&staged.path)
        .expect("read clipboard gif")
        .starts_with(b"GIF89a"));

    // 3rd call: modifying annotations invalidates signature -> regenerates cache
    annotations
        .add_text("Novo rótulo", AnnotationColor::Red.hex(), 96, 64)
        .expect("add annotation");
    let sig_after_ann =
        compute_export_signature(&session, &timeline, annotations.items(), &opts_balanced);
    assert_ne!(sig_a1, sig_after_ann);

    let dest_report = root.join("relatorio.2026.final");
    let saved_report = service
        .save_gif(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            &dest_report,
            None,
            None,
            |_| {},
        )
        .expect("save relatorio.2026.final");
    assert!(!saved_report.cache_hit);
    assert_eq!(service.generation_count(), 2);
    assert_eq!(saved_report.path, root.join("relatorio.2026.final.gif"));

    // 4th call: modifying timeline cut invalidates signature -> regenerates cache
    timeline.add_cut_range(80, 160).expect("cut segment");
    let sig_after_cut =
        compute_export_signature(&session, &timeline, annotations.items(), &opts_balanced);
    assert_ne!(sig_after_ann, sig_after_cut);

    let regen_after_cut = service
        .generate_or_reuse(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            None,
            |_| {},
        )
        .expect("regenerate after cut");
    assert!(!regen_after_cut.cache_hit);
    assert_eq!(service.generation_count(), 3);

    // 5th call: corrupted cache on disk is detected and safely regenerated
    fs::write(session.root_dir().join(EXPORT_CACHE_FILENAME), b"NOT_A_GIF").expect("corrupt cache");
    let recovered = service
        .generate_or_reuse(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            None,
            |_| {},
        )
        .expect("recover from corrupted cache");
    assert!(!recovered.cache_hit);
    assert_eq!(service.generation_count(), 4);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn save_gif_converts_io_and_mkdir_failures_to_domain_error_and_updates_settings_b015() {
    let root = unique_test_dir("save-errors-b015");
    let session = create_sample_session(&root);
    let timeline = TimelineState::new(session.frames());
    let opts_light = ExportOptions::new(QualityProfileId::Light);
    let mut service = ExportService::new();

    // Case 1 (B-015): Parent path is an existing regular file -> create_dir_all / parent check fails
    let blocker_file = root.join("not_a_directory");
    fs::write(&blocker_file, b"regular file blocking mkdir").expect("create blocker file");
    let impossible_dest = blocker_file.join("subdir").join("demo.v1");

    let err = service
        .save_gif(
            &session,
            &timeline,
            &[],
            &opts_light,
            &impossible_dest,
            None,
            None,
            |_| {},
        )
        .expect_err("must return domain error when parent mkdir is impossible");
    assert_eq!(err.code(), "error.save.failed");

    // Case 2: Destination points to an existing directory
    let existing_dir = root.join("already_a_dir.gif");
    fs::create_dir_all(&existing_dir).expect("create dir named .gif");
    let dir_err = service
        .save_gif(
            &session,
            &timeline,
            &[],
            &opts_light,
            &existing_dir,
            None,
            None,
            |_| {},
        )
        .expect_err("must reject directory destination");
    assert_eq!(dir_err.code(), "error.save.failed");

    // Case 3: Empty destination path
    let empty_err = service
        .save_gif(
            &session,
            &timeline,
            &[],
            &opts_light,
            Path::new(""),
            None,
            None,
            |_| {},
        )
        .expect_err("must reject empty destination");
    assert_eq!(empty_err.code(), "error.save.failed");

    // Case 4: Valid destination updates last_save_dir and last_profile in SettingsStore
    let cfg_store = SettingsStore::from_file(root.join("config.json"), true);
    let mut settings = AppSettings {
        language: Language::PtBr,
        ..AppSettings::default()
    };
    let target_dir = root.join("exports").join("sprint2");
    let valid_dest = target_dir.join("entrega.v2");

    let saved = service
        .save_gif(
            &session,
            &timeline,
            &[],
            &opts_light,
            &valid_dest,
            Some((&cfg_store, &mut settings)),
            None,
            |_| {},
        )
        .expect("save valid gif and persist settings");

    assert_eq!(saved.path, target_dir.join("entrega.v2.gif"));
    assert_eq!(settings.last_profile, QualityProfileId::Light);
    assert_eq!(PathBuf::from(&settings.last_save_dir), target_dir);

    let reloaded = cfg_store.load_or_default(Language::En);
    assert_eq!(reloaded.last_profile, QualityProfileId::Light);
    assert_eq!(PathBuf::from(reloaded.last_save_dir), target_dir);

    let _ = fs::remove_dir_all(&root);
}
