use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use image::{Rgba, RgbaImage};
use litegif_core::models::{Language, QualityProfileId};
use litegif_core::session::{
    RecordingSession, SessionManager, DEFAULT_FRAME_DURATION_MS, SESSION_DIR_PREFIX,
};
use litegif_core::settings::{
    AppSettings, SettingsEnvContext, SettingsStore, TargetOsKind, PORTABLE_MARKER_NAME,
};

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

fn make_temp_sandbox(label: &str) -> PathBuf {
    let pid = std::process::id();
    let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
    let path = env::temp_dir().join(format!("litegif-it-session-{label}-{pid}-{id}"));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create test sandbox");
    path
}

fn solid_frame(w: u32, h: u32, r: u8, g: u8, b: u8) -> RgbaImage {
    RgbaImage::from_pixel(w, h, Rgba([r, g, b, 255]))
}

#[test]
fn session_records_png_frames_computes_real_durations_and_writes_atomic_manifest() {
    let sandbox = make_temp_sandbox("lifecycle");
    let mgr = SessionManager::new(&sandbox).expect("init session manager");

    let mut session = mgr.create_session().expect("create session");
    let dir_name = session
        .root_dir()
        .file_name()
        .and_then(|s| s.to_str())
        .expect("utf8 dir name");
    assert!(dir_name.starts_with(SESSION_DIR_PREFIX));
    assert!(session.frames_dir().is_dir());

    // Frame 0 at t=0, Frame 1 at t=80 (delta=80), Frame 2 at t=80 (duplicate timestamp -> delta clamped to 1)
    session
        .add_frame(&solid_frame(32, 24, 255, 0, 0), 0)
        .expect("frame 1");
    session
        .add_frame(&solid_frame(32, 24, 0, 255, 0), 80)
        .expect("frame 2");
    session
        .add_frame(&solid_frame(32, 24, 0, 0, 255), 80)
        .expect("frame 3");

    assert_eq!(session.frame_count(), 3);
    assert!(session.frames_dir().join("000001.png").is_file());
    assert!(session.frames_dir().join("000002.png").is_file());
    assert!(session.frames_dir().join("000003.png").is_file());

    let manifest = session.finalize().expect("finalize session");
    assert!(session.is_finalized());
    assert!(session.manifest_path().is_file());
    assert_eq!(manifest.width, 32);
    assert_eq!(manifest.height, 24);
    assert_eq!(manifest.frames[0].duration_ms, 80);
    assert_eq!(manifest.frames[1].duration_ms, 1);
    assert_eq!(manifest.frames[2].duration_ms, DEFAULT_FRAME_DURATION_MS);
    assert_eq!(
        manifest.total_duration_ms,
        80 + 1 + DEFAULT_FRAME_DURATION_MS
    );

    // Reload session from disk and decode PNG frames
    let reopened = RecordingSession::load_from_dir(session.root_dir()).expect("reload session");
    assert_eq!(reopened.frame_count(), 3);
    let img0 = reopened.load_frame(0).expect("load frame 0");
    assert_eq!(img0.get_pixel(0, 0), &Rgba([255, 0, 0, 255]));

    assert!(mgr.discard_session(&reopened).expect("cleanup session"));
    assert!(!session.root_dir().exists());

    let _ = fs::remove_dir_all(&sandbox);
}

#[test]
fn finalize_with_zero_frames_cleans_up_directory_and_returns_empty_error() {
    let sandbox = make_temp_sandbox("empty-finalize");
    let mgr = SessionManager::new(&sandbox).expect("session manager");
    let mut session = mgr.create_session().expect("create session");
    let session_dir = session.root_dir().to_path_buf();
    assert!(session_dir.is_dir());

    let err = session.finalize().expect_err("empty session must fail");
    assert_eq!(err.code, "error.recording.empty");
    assert!(
        !session_dir.exists(),
        "empty session directory must be removed automatically"
    );

    let _ = fs::remove_dir_all(&sandbox);
}

#[test]
fn cleanup_session_enforces_prefix_canonical_containment_and_blocks_symlinks() {
    let sandbox = make_temp_sandbox("security");
    let base_temp = sandbox.join("temp_root");
    let outside_dir = sandbox.join("outside_secret").join("litegif-session-9999");
    fs::create_dir_all(&outside_dir).expect("create outside dir");
    let outside_sentinel = outside_dir.join("keep.txt");
    fs::write(&outside_sentinel, b"precious").expect("write sentinel");

    let mgr = SessionManager::new(&base_temp).expect("session manager");

    // 1. Non-existent directory returns Ok(false) idempotently.
    assert!(!mgr
        .cleanup_session(&base_temp.join("litegif-session-missing"))
        .expect("missing cleanup"));

    // 2. Directory inside base_temp WITHOUT `litegif-session-` prefix must be rejected.
    let unrelated = base_temp.join("user-important-folder");
    fs::create_dir_all(&unrelated).expect("unrelated dir");
    let err_prefix = mgr
        .cleanup_session(&unrelated)
        .expect_err("must reject invalid prefix");
    assert_eq!(err_prefix.code, "error.session.unsafe_path");
    assert!(unrelated.exists());

    // 3. Directory with valid prefix OUTSIDE base_temp must be rejected.
    let err_outside = mgr
        .cleanup_session(&outside_dir)
        .expect_err("must reject outside path");
    assert_eq!(err_outside.code, "error.session.unsafe_path");
    assert!(outside_sentinel.is_file());

    // 4. Path traversal `base_temp/../outside_secret/litegif-session-9999` must be rejected.
    let traversal = base_temp
        .join("..")
        .join("outside_secret")
        .join("litegif-session-9999");
    let err_traversal = mgr
        .cleanup_session(&traversal)
        .expect_err("must reject traversal");
    assert_eq!(err_traversal.code, "error.session.unsafe_path");
    assert!(outside_sentinel.is_file());

    // 5. Symlink / junction inside base_temp pointing to outside_dir must NOT be followed!
    let symlink_path = base_temp.join("litegif-session-symlink01");
    if create_dir_link(&outside_dir, &symlink_path) {
        let err_link = mgr
            .cleanup_session(&symlink_path)
            .expect_err("must refuse symlink root");
        assert_eq!(err_link.code, "error.session.unsafe_path");
        assert!(
            outside_sentinel.is_file(),
            "symlink target contents must remain untouched"
        );
    }

    let _ = fs::remove_dir_all(&sandbox);
}

#[test]
fn cleanup_orphans_removes_stale_sessions_preserving_active_and_unrelated_entries() {
    let sandbox = make_temp_sandbox("orphans");
    let mgr = SessionManager::new(&sandbox).expect("session manager");

    let orphan_1 = mgr.create_session().expect("orphan 1");
    let orphan_2 = mgr.create_session().expect("orphan 2");
    let active = mgr.create_session().expect("active");

    let unrelated_dir = sandbox.join("other-cache");
    fs::create_dir_all(&unrelated_dir).expect("unrelated");
    let unrelated_file = sandbox.join("litegif-session-notadir");
    fs::write(&unrelated_file, b"plain file").expect("plain file");

    let protected_target = sandbox.join("protected_target");
    fs::create_dir_all(&protected_target).expect("protected target");
    let protected_file = protected_target.join("data.bin");
    fs::write(&protected_file, b"keep").expect("keep");
    let symlink_orphan = sandbox.join("litegif-session-linkorphan");
    let link_created = create_dir_link(&protected_target, &symlink_orphan);

    let removed = mgr
        .cleanup_orphans_older_than(Duration::ZERO, Some(active.root_dir()))
        .expect("cleanup orphans excluding active");
    assert_eq!(removed, 2);
    assert!(!orphan_1.root_dir().exists());
    assert!(!orphan_2.root_dir().exists());
    assert!(active.root_dir().exists());
    assert!(unrelated_dir.exists());
    assert!(unrelated_file.is_file());
    if link_created {
        assert!(protected_file.is_file());
    }

    let removed_all = mgr.cleanup_orphans().expect("cleanup remaining orphans");
    assert_eq!(removed_all, 1);
    assert!(!active.root_dir().exists());

    let _ = fs::remove_dir_all(&sandbox);
}

#[test]
fn portable_settings_and_corrupt_config_recovery_integration() {
    let sandbox = make_temp_sandbox("portable-settings");
    let portable_dir = sandbox.join("portable_app");
    let os_appdata = sandbox.join("os_appdata");
    fs::create_dir_all(&portable_dir).expect("portable dir");
    fs::write(portable_dir.join(PORTABLE_MARKER_NAME), b"").expect("marker");

    let ctx = SettingsEnvContext {
        appdata: Some(os_appdata.clone()),
        ..SettingsEnvContext::default()
    };
    let store =
        SettingsStore::resolve_with_context(false, &portable_dir, TargetOsKind::Windows, &ctx);
    assert!(store.is_portable());

    let settings = AppSettings {
        schema_version: 1,
        language: Language::PtBr,
        last_save_dir: sandbox.to_string_lossy().into_owned(),
        last_profile: QualityProfileId::High,
        ..AppSettings::default()
    };
    store.save_atomic(&settings).expect("save settings");
    assert!(!os_appdata.exists());
    assert_eq!(store.load_or_default(Language::En), settings);

    // Corrupt with UTF-16 BOM / invalid UTF-8 bytes (ref. B-001)
    fs::write(store.config_file(), [0xFF_u8, 0xFE_u8, 0xFD_u8]).expect("corrupt config");
    let fallback = store.load_or_default(Language::PtBr);
    assert_eq!(fallback.language, Language::PtBr);
    assert_eq!(fallback.last_profile, QualityProfileId::Balanced);

    let _ = fs::remove_dir_all(&sandbox);
}

fn create_dir_link(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(target, link).is_ok() {
            return true;
        }
        // Fallback to directory junction on Windows machines without Developer Mode privilege.
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}
