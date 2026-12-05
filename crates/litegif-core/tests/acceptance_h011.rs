use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use image::{Rgba, RgbaImage};
use litegif_core::annotations::{
    AnnotationColor, AnnotationKind, AnnotationStore, ANNOTATION_PALETTE, MAX_FONT_SIZE,
    MIN_FONT_SIZE, MIN_SHAPE_SIZE,
};
use litegif_core::i18n::{extract_placeholders, I18nCatalog};
use litegif_core::models::{Language, QualityProfileId};
use litegif_core::run_self_check;
use litegif_core::session::{
    RecordingSession, SessionManager, DEFAULT_FRAME_DURATION_MS, SESSION_DIR_PREFIX,
};
use litegif_core::settings::{
    AppSettings, SettingsEnvContext, SettingsStore, TargetOsKind, PORTABLE_MARKER_NAME,
    SETTINGS_SCHEMA_VERSION,
};
use litegif_core::timeline::{CutRange, TimelineState};

static SANDBOX_SEQ: AtomicU64 = AtomicU64::new(1);

struct SandboxGuard {
    path: PathBuf,
}

impl SandboxGuard {
    fn new(label: &str) -> Self {
        let pid = std::process::id();
        let seq = SANDBOX_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("litegif-qa-h011-{label}-{pid}-{seq}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create QA sandbox directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SandboxGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn solid_rgba(width: u32, height: u32, r: u8, g: u8, b: u8) -> RgbaImage {
    RgbaImage::from_pixel(width, height, Rgba([r, g, b, 255]))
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
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    }
}

/// CT-H-011-01: Modo portatil isolado (RNF-07) + escrita atomica + recuperacao resiliente B-001.
#[test]
fn test_ct_h011_01_portable_mode_isolation_and_b001_corrupt_recovery() {
    let sandbox = SandboxGuard::new("ct01-portable-b001");
    let root = sandbox.path();

    let fake_appdata = root.join("WinAppData");
    let fake_local_appdata = root.join("WinLocalAppData");
    let fake_home = root.join("UserHome");
    let fake_xdg = root.join("XdgConfig");

    // 1. Portable via `portable.marker` beside Windows executable
    let win_usb_dir = root.join("usb_win");
    fs::create_dir_all(&win_usb_dir).expect("create win usb dir");
    fs::write(win_usb_dir.join(PORTABLE_MARKER_NAME), b"").expect("create portable.marker");

    let base_ctx = SettingsEnvContext {
        config_dir_override: None,
        appimage_path: None,
        appdata: Some(fake_appdata.clone()),
        local_appdata: Some(fake_local_appdata.clone()),
        xdg_config_home: Some(fake_xdg.clone()),
        home: Some(fake_home.clone()),
        temp_dir: Some(root.join("FallbackTemp")),
    };

    let win_portable =
        SettingsStore::resolve_with_context(false, &win_usb_dir, TargetOsKind::Windows, &base_ctx);
    assert!(win_portable.is_portable());
    assert_eq!(
        win_portable.config_file(),
        win_usb_dir.join("data").join("config.json")
    );

    let saved_prefs = AppSettings {
        schema_version: SETTINGS_SCHEMA_VERSION,
        language: Language::PtBr,
        last_save_dir: root.join("Exports").to_string_lossy().into_owned(),
        last_profile: QualityProfileId::Light,
        ..AppSettings::default()
    };
    win_portable
        .save_atomic(&saved_prefs)
        .expect("atomic save in portable mode");

    assert!(win_portable.config_file().is_file());
    assert_eq!(win_portable.load_or_default(Language::En), saved_prefs);
    assert!(!fake_appdata.exists(), "must never touch %APPDATA%");
    assert!(
        !fake_local_appdata.exists(),
        "must never touch %LOCALAPPDATA%"
    );
    assert!(!fake_home.exists(), "must never touch HOME");
    assert!(!fake_xdg.exists(), "must never touch XDG_CONFIG_HOME");

    // Ensure zero leftover `.tmp` files in `<portable>/data/`
    let data_entries: Vec<String> = fs::read_dir(win_usb_dir.join("data"))
        .expect("read data dir")
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(data_entries, vec!["config.json".to_owned()]);

    // 2. Portable via `--portable` flag on Linux `$APPIMAGE` (outside FUSE mount) and macOS `.app`
    let fuse_ro_bin = root.join("fuse_mount").join("usr").join("bin");
    let appimage_outer = root.join("linux_pendrive");
    fs::create_dir_all(&fuse_ro_bin).expect("create fuse bin");
    fs::create_dir_all(&appimage_outer).expect("create appimage outer");

    let linux_ctx = SettingsEnvContext {
        appimage_path: Some(appimage_outer.join("LiteGif-0.3.0-x86_64.AppImage")),
        ..base_ctx.clone()
    };
    let linux_portable =
        SettingsStore::resolve_with_context(true, &fuse_ro_bin, TargetOsKind::Linux, &linux_ctx);
    assert!(linux_portable.is_portable());
    assert_eq!(
        linux_portable.config_file(),
        appimage_outer.join("data").join("config.json")
    );

    let mac_usb = root.join("mac_dmg_usb");
    let mac_exe = mac_usb.join("LiteGif.app").join("Contents").join("MacOS");
    fs::create_dir_all(&mac_exe).expect("create mac bundle");
    let mac_portable =
        SettingsStore::resolve_with_context(true, &mac_exe, TargetOsKind::MacOs, &base_ctx);
    assert!(mac_portable.is_portable());
    assert_eq!(
        mac_portable.config_file(),
        mac_usb.join("data").join("config.json")
    );

    // 3. Explicit `LITEGIF_CONFIG_DIR` takes highest precedence over `portable.marker`
    let override_dir = root.join("explicit_override");
    let override_ctx = SettingsEnvContext {
        config_dir_override: Some(override_dir.clone()),
        ..base_ctx.clone()
    };
    let override_store = SettingsStore::resolve_with_context(
        false,
        &win_usb_dir,
        TargetOsKind::Windows,
        &override_ctx,
    );
    assert!(!override_store.is_portable());
    assert_eq!(
        override_store.config_file(),
        override_dir.join("config.json")
    );

    // 4. Standard per-OS paths when neither override nor portable applies
    let installed_bin = root.join("program_files_bin");
    fs::create_dir_all(&installed_bin).expect("create installed bin");
    let std_win = SettingsStore::resolve_with_context(
        false,
        &installed_bin,
        TargetOsKind::Windows,
        &base_ctx,
    );
    assert!(!std_win.is_portable());
    assert_eq!(
        std_win.config_file(),
        fake_appdata.join("LiteGif").join("config.json")
    );

    // 5. Regression B-001: corrupt UTF-8 bytes, truncated JSON, non-object, and invalid `schema_version`
    let b001_payloads: &[&[u8]] = &[
        &[0xFF, 0xFE, 0x00, 0x61],
        &[0x80, 0x81, 0xFE],
        b"{broken json",
        b"[\"not\", \"an\", \"object\"]",
        b"null",
        b"42",
        b"{}",
        b"{\"schema_version\": true, \"language\": \"en\"}",
        b"{\"schema_version\": false, \"language\": \"en\"}",
        b"{\"schema_version\": \"1\", \"language\": \"en\"}",
        b"{\"schema_version\": \"abc\", \"language\": \"en\"}",
        b"{\"schema_version\": null, \"language\": \"en\"}",
        b"{\"schema_version\": 0, \"language\": \"en\"}",
        b"{\"schema_version\": 2, \"language\": \"en\"}",
        b"{\"schema_version\": -1, \"language\": \"en\"}",
        b"{\"schema_version\": 1.5, \"language\": \"en\"}",
    ];

    for payload in b001_payloads {
        fs::write(win_portable.config_file(), payload).expect("write corrupt config payload");
        let recovered = win_portable.load_or_default(Language::PtBr);
        assert_eq!(recovered.schema_version, SETTINGS_SCHEMA_VERSION);
        assert_eq!(recovered.language, Language::PtBr);
        assert_eq!(recovered.last_save_dir, "");
        assert_eq!(recovered.last_profile, QualityProfileId::Balanced);
    }

    // Valid schema_version with invalid `language` or `last_profile` falls back field-by-field safely
    fs::write(
        win_portable.config_file(),
        br#"{"schema_version": 1, "language": "es-ES", "last_save_dir": "C:/Clips", "last_profile": "ultra"}"#,
    )
    .expect("write partial invalid fields");
    let partial = win_portable.load_or_default(Language::PtBr);
    assert_eq!(partial.language, Language::PtBr);
    assert_eq!(partial.last_save_dir, "C:/Clips");
    assert_eq!(partial.last_profile, QualityProfileId::Balanced);

    // Subsequent atomic save heals the corrupted file cleanly
    win_portable
        .save_atomic(&saved_prefs)
        .expect("heal corrupted config atomically");
    assert_eq!(win_portable.load_or_default(Language::En), saved_prefs);
}

/// CT-H-011-02: Paridade 100% das 101 chaves PT-BR/EN, deteccao de locale e troca em tempo real.
#[test]
fn test_ct_h011_02_i18n_101_keys_parity_locale_detection_and_live_switch() {
    let mut catalog = I18nCatalog::embedded(Language::PtBr).expect("load embedded catalogs");
    let en_catalog = I18nCatalog::embedded(Language::En).expect("load embedded en catalog");

    assert_eq!(catalog.key_count(), litegif_core::EXPECTED_I18N_KEYS);
    assert_eq!(en_catalog.key_count(), litegif_core::EXPECTED_I18N_KEYS);
    catalog.validate_parity().expect("100% parity must pass");

    for key in en_catalog.keys() {
        let pt_text = catalog.t(key);
        let en_text = en_catalog.t(key);
        assert!(!pt_text.trim().is_empty(), "empty pt-BR value for {key}");
        assert!(!en_text.trim().is_empty(), "empty en value for {key}");
        assert_eq!(
            extract_placeholders(pt_text),
            extract_placeholders(en_text),
            "placeholder mismatch on key {key}"
        );
    }

    // Initial locale detection: `pt*` and `Portuguese*` -> PtBr, everything else -> En
    for pt_locale in [
        "pt",
        "pt-BR",
        "pt_BR.UTF-8",
        "pt-PT",
        "pt.UTF-8",
        "Portuguese_Brazil.1252",
        "português (Brasil)",
        "  PT_br  ",
    ] {
        assert_eq!(
            I18nCatalog::detect_language(pt_locale),
            Language::PtBr,
            "expected PtBr for {pt_locale}"
        );
    }
    for other_locale in [
        "en",
        "en-US",
        "es-ES",
        "fr_FR.UTF-8",
        "de-DE",
        "C",
        "POSIX",
        "",
    ] {
        assert_eq!(
            I18nCatalog::detect_language(other_locale),
            Language::En,
            "expected En fallback for {other_locale}"
        );
    }

    // Live language switching + single-pass placeholder substitution without re-expanding `{size}`
    let pt_msg = catalog.tf(
        "editor.export.saved",
        &[("filename", "demo_{size}.gif"), ("size", "420 KB")],
    );
    assert!(pt_msg.contains("demo_{size}.gif"));
    assert!(pt_msg.contains("420 KB"));

    catalog.set_language(Language::En);
    assert_eq!(catalog.language(), Language::En);
    let en_msg = catalog.tf(
        "editor.export.saved",
        &[("filename", "demo_{size}.gif"), ("size", "420 KB")],
    );
    assert!(en_msg.contains("demo_{size}.gif"));
    assert!(en_msg.contains("420 KB"));
    assert_ne!(pt_msg, en_msg);

    // Missing key falls back to the key literal without panicking
    assert_eq!(
        catalog.t("nonexistent.custom.key"),
        "nonexistent.custom.key"
    );

    // Parity validator rejects missing keys, empty translations, and mismatched placeholders
    let err_missing = I18nCatalog::from_json_strs(
        r#"{"a": "Ola", "b": "Mundo"}"#,
        r#"{"a": "Hello"}"#,
        Language::PtBr,
    )
    .expect_err("must reject missing key");
    assert_eq!(err_missing.code(), "error.i18n.parity");

    let err_empty =
        I18nCatalog::from_json_strs(r#"{"a": "   "}"#, r#"{"a": "Hello"}"#, Language::PtBr)
            .expect_err("must reject whitespace-only translation");
    assert_eq!(err_empty.code(), "error.i18n.parity");

    let err_placeholder = I18nCatalog::from_json_strs(
        r#"{"a": "Arquivo {name}"}"#,
        r#"{"a": "File {filename}"}"#,
        Language::PtBr,
    )
    .expect_err("must reject placeholder mismatch");
    assert_eq!(err_placeholder.code(), "error.i18n.parity");
}

/// CT-H-011-03: Ciclo de sessao temporaria, escrita atomica e limpeza segura de orfaos/symlinks.
#[test]
fn test_ct_h011_03_session_lifecycle_atomic_manifest_and_safe_orphan_symlink_cleanup() {
    let sandbox = SandboxGuard::new("ct03-session-safety");
    let base_temp = sandbox.path().join("temp_sessions");
    let mgr = SessionManager::new(&base_temp).expect("init SessionManager");

    // 1. Empty session finalize removes its own folder and returns `error.recording.empty`
    let mut empty_session = mgr.create_session().expect("create empty session");
    let empty_dir = empty_session.root_dir().to_path_buf();
    assert!(empty_dir.is_dir());
    let empty_err = empty_session
        .finalize()
        .expect_err("zero-frame session must fail finalize");
    assert_eq!(empty_err.code(), "error.recording.empty");
    assert!(!empty_dir.exists(), "empty session folder must be cleaned");

    // 2. Active session writes atomic PNGs, real frame deltas, and atomic `manifest.json`
    let mut session = mgr.create_session().expect("create recording session");
    let session_dir = session.root_dir().to_path_buf();
    let dir_name = session_dir
        .file_name()
        .and_then(|n| n.to_str())
        .expect("utf8 session dir name");
    assert!(dir_name.starts_with(SESSION_DIR_PREFIX));

    // Reject zero-sized frame before any frame is added
    let zero_img = RgbaImage::new(0, 24);
    let zero_err = session
        .add_frame(&zero_img, 0)
        .expect_err("zero-width frame must fail");
    assert_eq!(zero_err.code(), "error.recording.disk_failed");

    session
        .add_frame(&solid_rgba(48, 32, 220, 40, 40), 0)
        .expect("frame 0");
    session
        .add_frame(&solid_rgba(48, 32, 40, 220, 40), 95)
        .expect("frame 1");
    session
        .add_frame(&solid_rgba(48, 32, 40, 40, 220), 95)
        .expect("frame 2 with identical timestamp clamps delta to 1 ms");

    // Dimension mismatch mid-recording is rejected without corrupting captured frames
    let mismatch_err = session
        .add_frame(&solid_rgba(64, 64, 0, 0, 0), 200)
        .expect_err("mismatched dimensions must fail");
    assert_eq!(mismatch_err.code(), "error.recording.disk_failed");
    assert_eq!(session.frame_count(), 3);

    let manifest = session.finalize().expect("finalize valid session");
    assert!(session.is_finalized());
    assert_eq!(manifest.frames[0].duration_ms, 95);
    assert_eq!(manifest.frames[1].duration_ms, 1);
    assert_eq!(manifest.frames[2].duration_ms, DEFAULT_FRAME_DURATION_MS);
    assert_eq!(
        manifest.total_duration_ms,
        95 + 1 + DEFAULT_FRAME_DURATION_MS
    );

    // Adding frames after finalize is rejected
    let post_finalize_err = session
        .add_frame(&solid_rgba(48, 32, 10, 10, 10), 300)
        .expect_err("cannot add frame after finalize");
    assert_eq!(post_finalize_err.code(), "error.recording.disk_failed");

    // Reopen from disk and verify decoded pixel fidelity
    let reopened = RecordingSession::load_from_dir(&session_dir).expect("reload finalized session");
    assert_eq!(reopened.frame_count(), 3);
    assert_eq!(
        reopened
            .load_frame(1)
            .expect("decode frame 1")
            .get_pixel(0, 0),
        &Rgba([40, 220, 40, 255])
    );

    // Path traversal inside tampered `manifest.json` must be rejected by `load_from_dir`
    let tampered_session = mgr.create_session().expect("create tampered session");
    let tampered_dir = tampered_session.root_dir().to_path_buf();
    fs::write(
        tampered_dir.join("manifest.json"),
        r#"{
            "schema_version": 1,
            "session_id": "bad",
            "width": 16,
            "height": 16,
            "default_frame_ms": 67,
            "total_duration_ms": 67,
            "frames": [{"index": 0, "filename": "../secret.png", "timestamp_ms": 0, "duration_ms": 67}]
        }"#,
    )
    .expect("write tampered manifest");
    let traversal_err = RecordingSession::load_from_dir(&tampered_dir)
        .expect_err("must reject path traversal filename in manifest");
    assert_eq!(traversal_err.code(), "error.recording.disk_failed");

    // 3. Safe orphan cleanup: preserves active session, third-party folders/files, and symlink targets
    let orphan_session = mgr.create_session().expect("create orphan session");
    let orphan_dir = orphan_session.root_dir().to_path_buf();

    let third_party_dir = base_temp.join("other-user-folder");
    fs::create_dir_all(&third_party_dir).expect("create third party dir");
    let plain_prefixed_file = base_temp.join("litegif-session-plainfile.txt");
    fs::write(&plain_prefixed_file, b"keep").expect("write plain file");

    let external_vault = sandbox.path().join("external_vault");
    fs::create_dir_all(&external_vault).expect("create external vault");
    let sentinel_file = external_vault.join("precious.txt");
    fs::write(&sentinel_file, b"do not delete").expect("write sentinel");

    // Refuses direct `cleanup_session` outside `base_temp` or without `litegif-session-*` prefix
    assert_eq!(
        mgr.cleanup_session(&third_party_dir)
            .expect_err("must reject non-prefixed dir")
            .code(),
        "error.session.unsafe_path"
    );
    let outside_prefixed = sandbox.path().join("litegif-session-outside123");
    fs::create_dir_all(&outside_prefixed).expect("create outside prefixed");
    assert_eq!(
        mgr.cleanup_session(&outside_prefixed)
            .expect_err("must reject dir outside base_temp")
            .code(),
        "error.session.unsafe_path"
    );

    let symlink_session = base_temp.join("litegif-session-evil_link");
    let link_ok = create_dir_link(&external_vault, &symlink_session);
    if link_ok {
        assert_eq!(
            mgr.cleanup_session(&symlink_session)
                .expect_err("must refuse symlink/junction at session root")
                .code(),
            "error.session.unsafe_path"
        );
        assert!(sentinel_file.is_file(), "external vault must stay intact");
    }

    // `cleanup_orphans_older_than` removes `tampered_dir` + `orphan_dir` while sparing `session_dir`
    let cleaned = mgr
        .cleanup_orphans_older_than(Duration::ZERO, Some(&session_dir))
        .expect("cleanup orphans excluding active session");
    assert_eq!(cleaned, 2);
    assert!(!orphan_dir.exists());
    assert!(!tampered_dir.exists());
    assert!(session_dir.exists());
    assert!(third_party_dir.exists());
    assert!(plain_prefixed_file.is_file());
    assert!(sentinel_file.is_file());

    // Explicit discard removes the active session cleanly
    assert!(mgr
        .discard_session(&reopened)
        .expect("discard active session"));
    assert!(!session_dir.exists());
}

/// CT-H-011-04: TimelineState (trim, multiplos cortes fundidos, undo, restore_original e bloqueio de corte total).
#[test]
fn test_ct_h011_04_timeline_trim_merged_cuts_undo_restore_and_empty_block() {
    let sandbox = SandboxGuard::new("ct04-timeline");
    let mgr = SessionManager::new(sandbox.path())
        .expect("session manager")
        .with_default_frame_ms(100);
    let mut session = mgr.create_session().expect("create session");

    // 6 frames of 100 ms each -> total 600 ms (0..600)
    for idx in 0..6_u64 {
        let shade = u8::try_from(idx * 40).unwrap_or(255);
        session
            .add_frame(&solid_rgba(40, 30, shade, 100, 150), idx * 100)
            .expect("add frame");
    }
    session.finalize().expect("finalize 6-frame session");

    let original_png_bytes: Vec<Vec<u8>> = (0..6)
        .map(|i| fs::read(session.frame_path(i).expect("frame path")).expect("read png bytes"))
        .collect();

    let mut timeline = TimelineState::new(session.frames());
    assert_eq!(timeline.raw_frame_count(), 6);
    assert_eq!(timeline.raw_duration_ms(), 600);
    assert_eq!(timeline.effective_duration_ms(), 600);
    assert!(!timeline.is_modified());
    assert!(!timeline.can_undo());

    // 1. Trim start=50 ms, end=550 ms -> effective 500 ms (clips frame 0 and frame 5 to 50 ms each)
    timeline.set_trim(50, 550).expect("apply trim 50..550");
    assert!(timeline.is_modified());
    assert_eq!(timeline.effective_duration_ms(), 500);
    assert_eq!(timeline.undo_depth(), 1);
    let spans_after_trim = timeline.active_frame_spans();
    assert_eq!(spans_after_trim.len(), 6);
    assert_eq!(spans_after_trim[0].duration_ms, 50);
    assert_eq!(spans_after_trim[5].duration_ms, 50);

    // 2. Add multiple cuts: inverted (250..150 -> 150..250), adjacent (250..320), overlapping (300..400),
    // plus a disjoint cut (450..500) -> merged into [150..400, 450..500]
    timeline
        .add_cut_range(250, 150)
        .expect("inverted cut normalized to 150..250");
    timeline
        .add_cut_range(250, 320)
        .expect("adjacent cut merges into 150..320");
    timeline
        .add_cut_range(300, 400)
        .expect("overlapping cut merges into 150..400");
    timeline
        .add_cut_range(450, 500)
        .expect("disjoint cut 450..500");

    assert_eq!(
        timeline.cut_ranges(),
        &[
            CutRange {
                start_ms: 150,
                end_ms: 400
            },
            CutRange {
                start_ms: 450,
                end_ms: 500
            },
        ]
    );
    // Remaining intervals inside [50, 550]: [50..150] (100ms) + [400..450] (50ms) + [500..550] (50ms) = 200ms
    assert_eq!(timeline.effective_duration_ms(), 200);
    assert_eq!(timeline.undo_depth(), 5);

    // Bidirectional timestamp mapping skips trimmed/cut segments accurately
    assert_eq!(timeline.effective_to_source_ms(0), Some(50));
    assert_eq!(timeline.effective_to_source_ms(99), Some(149));
    assert_eq!(timeline.effective_to_source_ms(100), Some(400));
    assert_eq!(timeline.effective_to_source_ms(150), Some(500));
    assert_eq!(timeline.source_to_effective_ms(250), Some(100));

    // 3. Invalid selections and total-wipe cuts are blocked without polluting `undo_stack`
    let depth_before_errors = timeline.undo_depth();
    assert_eq!(
        timeline
            .add_cut_range(200, 200)
            .expect_err("zero-length selection must fail")
            .code(),
        "error.timeline.invalid_selection"
    );
    assert_eq!(
        timeline
            .set_trim(300, 200)
            .expect_err("crossed trim must fail")
            .code(),
        "error.timeline.empty"
    );
    assert_eq!(
        timeline
            .set_trim(160, 390)
            .expect_err("trim lying completely inside cut 150..400 must fail")
            .code(),
        "error.timeline.empty"
    );
    assert_eq!(
        timeline
            .add_cut_range(0, 600)
            .expect_err("total wipe cut must fail")
            .code(),
        "error.timeline.empty"
    );
    assert_eq!(timeline.undo_depth(), depth_before_errors);
    assert_eq!(timeline.effective_duration_ms(), 200);

    // 4. `restore_original` resets to 600 ms and is itself undoable
    assert!(timeline.restore_original());
    assert!(!timeline.is_modified());
    assert_eq!(timeline.effective_duration_ms(), 600);
    assert!(!timeline.restore_original(), "second restore is a no-op");

    assert!(timeline.undo(), "undoing restore_original recovers edits");
    assert_eq!(timeline.effective_duration_ms(), 200);

    // Pop remaining undo history all the way back to initial untouched timeline
    while timeline.can_undo() {
        assert!(timeline.undo());
    }
    assert!(!timeline.is_modified());
    assert_eq!(timeline.effective_duration_ms(), 600);

    // Non-destructive guarantee: all PNG files on disk match original bytes bit-for-bit
    for (idx, expected) in original_png_bytes.iter().enumerate() {
        let current = fs::read(session.frame_path(idx).expect("frame path")).expect("read png");
        assert_eq!(&current, expected, "frame {idx} PNG must not be mutated");
    }
}

/// CT-H-011-05: AnnotationStore (6 cores, clamp, rejeicao B-007 NaN/Inf e normalizacao B-010 em resize invertido).
#[test]
fn test_ct_h011_05_annotations_palette_clamp_b007_non_finite_and_b010_inverted_resize() {
    let mut store = AnnotationStore::new();
    let frame_w = 400_u32;
    let frame_h = 300_u32;

    // 1. All 6 palette colors are accepted (case-insensitive); invalid colors and empty texts fail
    assert_eq!(ANNOTATION_PALETTE.len(), 6);
    for color in AnnotationColor::ALL {
        let created = store
            .add_rect(&color.hex().to_ascii_uppercase(), frame_w, frame_h)
            .expect("palette color must be accepted");
        assert_eq!(created.color, color.hex());
        assert_eq!(created.color_rgba().expect("rgba"), color.rgba());
        assert!(store.remove(created.id));
    }
    assert!(store.is_empty());

    assert_eq!(
        store
            .add_text("   \t\n  ", "#ef4444", frame_w, frame_h)
            .expect_err("whitespace text must fail")
            .code(),
        "error.annotation.empty_text"
    );
    assert_eq!(
        store
            .add_rect("#123456", frame_w, frame_h)
            .expect_err("non-palette hex must fail")
            .code(),
        "error.annotation.invalid_color"
    );

    // 2. Create Text, Arrow, and Rect; verify clamping on `move_by`
    let text_ann = store
        .add_text(" Atenção: ação concluída! ", "#ef4444", frame_w, frame_h)
        .expect("create text");
    assert_eq!(text_ann.text, "Atenção: ação concluída!");
    assert_eq!(text_ann.kind, AnnotationKind::Text);

    assert_eq!(
        store
            .set_text(text_ann.id, "   ")
            .expect_err("clearing text must fail")
            .code(),
        "error.annotation.empty_text"
    );
    assert_eq!(
        store.get(text_ann.id).expect("text exists").text,
        "Atenção: ação concluída!"
    );

    let orig_w = text_ann.width();
    let orig_h = text_ann.height();
    let clamped_tl = store
        .move_by(text_ann.id, -5_000, -5_000, frame_w, frame_h)
        .expect("clamp top-left");
    assert_eq!((clamped_tl.x, clamped_tl.y), (0, 0));
    assert_eq!((clamped_tl.width(), clamped_tl.height()), (orig_w, orig_h));

    let clamped_br = store
        .move_by(text_ann.id, 5_000, 5_000, frame_w, frame_h)
        .expect("clamp bottom-right");
    assert_eq!(clamped_br.x2, 400);
    assert_eq!(clamped_br.y2, 300);
    assert_eq!((clamped_br.width(), clamped_br.height()), (orig_w, orig_h));

    // 3. Regression B-010: inverted resize (`nx1 > nx2`, `ny1 > ny2`) normalizes `x <= x2`, `y <= y2`
    // across Text, Rect, and Arrow while preserving Arrow direction (`arrow_points`)
    let resized_text = store
        .resize(text_ann.id, (320, 260, 80, 40), (frame_w, frame_h))
        .expect("inverted resize on text");
    assert_eq!(
        (
            resized_text.x,
            resized_text.y,
            resized_text.x2,
            resized_text.y2
        ),
        (80, 40, 320, 260)
    );
    assert!(
        (MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&resized_text.font_size),
        "font_size must stay within 8..=96"
    );

    // Collapsing handle resize enforces `MIN_SHAPE_SIZE` and minimum font size
    let tiny_text = store
        .resize(text_ann.id, (100, 100, 100, 100), (frame_w, frame_h))
        .expect("tiny resize on text");
    assert!(tiny_text.width() >= MIN_SHAPE_SIZE);
    assert!(tiny_text.height() >= MIN_SHAPE_SIZE);
    assert_eq!(tiny_text.font_size, MIN_FONT_SIZE);

    let rect_ann = store
        .add_rect("#22c55e", frame_w, frame_h)
        .expect("create rect");
    let resized_rect = store
        .resize(rect_ann.id, (500, 450, -30, -20), (frame_w, frame_h))
        .expect("inverted out-of-bounds resize on rect");
    assert_eq!(
        (
            resized_rect.x,
            resized_rect.y,
            resized_rect.x2,
            resized_rect.y2
        ),
        (0, 0, 400, 300)
    );

    let arrow_ann = store
        .add_arrow("#2563eb", frame_w, frame_h)
        .expect("create arrow");
    let resized_arrow = store
        .resize(arrow_ann.id, (310, 240, 60, 50), (frame_w, frame_h))
        .expect("inverted resize on arrow pointing up-left");
    assert!(resized_arrow.x <= resized_arrow.x2 && resized_arrow.y <= resized_arrow.y2);
    assert_eq!(
        (
            resized_arrow.x,
            resized_arrow.y,
            resized_arrow.x2,
            resized_arrow.y2
        ),
        (60, 50, 310, 240)
    );
    assert_eq!(resized_arrow.arrow_points(), ((310, 240), (60, 50)));

    // Moving an inverted arrow keeps its directional `p1 -> p2` orientation intact
    let moved_arrow = store
        .move_by(arrow_ann.id, 20, 10, frame_w, frame_h)
        .expect("move inverted arrow");
    assert_eq!(moved_arrow.arrow_points(), ((330, 250), (80, 60)));

    // 4. Regression B-007: reject NaN, Inf, -Inf, negative, overflow, empty, and `start > end`
    let valid_timed = store
        .set_time_range_seconds(text_ann.id, false, "0,25", "1.75")
        .expect("comma and dot decimal seconds must work");
    assert!(!valid_timed.full_gif);
    assert_eq!((valid_timed.start_ms, valid_timed.end_ms), (250, 1750));

    let b007_bad_inputs = [
        ("NaN", "1.0"),
        ("0.5", "nan"),
        ("inf", "2.0"),
        ("0.0", "Infinity"),
        ("-inf", "1.0"),
        ("-Infinity", "1.0"),
        ("-0.1", "1.0"),
        ("-0", "1.0"),
        ("", "1.0"),
        ("abc", "1.0"),
        ("1e309", "1e309"),
        ("999999999999", "999999999999"),
        ("2.50", "1.20"),
    ];

    for (bad_start, bad_end) in b007_bad_inputs {
        let err = store
            .set_time_range_seconds(text_ann.id, false, bad_start, bad_end)
            .expect_err("invalid or non-finite time range must fail");
        assert_eq!(
            err.code(),
            "error.annotation.invalid_range",
            "unexpected code for ({bad_start}, {bad_end})"
        );
    }

    // Previous valid range (250..1750 ms) remains untouched after all B-007 errors
    let preserved = store
        .get(text_ann.id)
        .expect("text annotation still exists");
    assert!(!preserved.full_gif);
    assert_eq!((preserved.start_ms, preserved.end_ms), (250, 1750));
    assert!(!preserved.is_visible_at_ms(249));
    assert!(preserved.is_visible_at_ms(250));
    assert!(preserved.is_visible_at_ms(1750));
    assert!(!preserved.is_visible_at_ms(1751));
}

/// CT-H-011-06: Fluxo integrado ponta-a-ponta do nucleo Rust + `run_self_check`.
#[test]
fn test_ct_h011_06_end_to_end_domain_workflow_and_self_check() {
    let sandbox = SandboxGuard::new("ct06-e2e");
    let root = sandbox.path();

    // 1. Headless self-check passes for both languages
    let check_msg = run_self_check(true, Language::PtBr).expect("self-check must pass");
    assert!(check_msg.contains("check OK"));

    // 2. Portable app bootstrap with locale auto-detection
    let usb_app = root.join("LiteGifPortable");
    let untouched_os = root.join("UntouchedOsProfile");
    fs::create_dir_all(&usb_app).expect("create usb app dir");
    fs::write(usb_app.join(PORTABLE_MARKER_NAME), b"").expect("write marker");

    let env_ctx = SettingsEnvContext {
        appdata: Some(untouched_os.clone()),
        home: Some(untouched_os.clone()),
        ..SettingsEnvContext::default()
    };
    let settings_store =
        SettingsStore::resolve_with_context(false, &usb_app, TargetOsKind::Windows, &env_ctx);
    let detected = I18nCatalog::detect_language("pt_BR.UTF-8");
    let mut settings = settings_store.load_or_default(detected);
    assert_eq!(settings.language, Language::PtBr);

    let mut i18n = I18nCatalog::embedded(settings.language).expect("load i18n");

    // 3. Record 5 frames (0, 100, 200, 300, 400 ms; trailing frame = 100 ms -> 500 ms total)
    let temp_root = usb_app.join("temp");
    let session_mgr = SessionManager::new(&temp_root)
        .expect("session mgr")
        .with_default_frame_ms(100);
    let mut session = session_mgr.create_session().expect("start session");
    for i in 0..5_u64 {
        let r = u8::try_from(30 + i * 40).unwrap_or(255);
        session
            .add_frame(&solid_rgba(160, 120, r, 80, 140), i * 100)
            .expect("capture frame");
    }
    session.finalize().expect("finalize recording");

    let reopened = RecordingSession::load_from_dir(session.root_dir()).expect("reopen session");
    let initial_pngs: Vec<Vec<u8>> = (0..5)
        .map(|idx| fs::read(reopened.frame_path(idx).expect("frame path")).expect("read png"))
        .collect();

    // 4. Edit timeline: trim [0..450] and remove middle [100..300] -> effective 250 ms ([0..100] + [300..450])
    let mut timeline = TimelineState::new(reopened.frames());
    timeline.set_trim(0, 450).expect("trim end to 450 ms");
    timeline
        .add_cut_range(100, 300)
        .expect("cut middle 100..300 ms");
    assert_eq!(timeline.effective_duration_ms(), 250);

    // 5. Add timed annotation visible only on source [300..450] ms (i.e. effective [100..250] ms)
    let mut annotations = AnnotationStore::new();
    let badge = annotations
        .add_text(
            "Passo final",
            "#22c55e",
            reopened.width(),
            reopened.height(),
        )
        .expect("add badge");
    annotations
        .set_time_range_seconds(badge.id, false, "0,30", "0.45")
        .expect("set badge range 300..450 ms");

    let src_at_eff_50 = timeline
        .effective_to_source_ms(50)
        .expect("map effective 50 ms");
    assert_eq!(src_at_eff_50, 50);
    assert!(annotations.visible_at(src_at_eff_50).is_empty());

    let src_at_eff_120 = timeline
        .effective_to_source_ms(120)
        .expect("map effective 120 ms");
    assert_eq!(src_at_eff_120, 320);
    assert_eq!(annotations.visible_at(src_at_eff_120).len(), 1);

    // Domain errors translate cleanly in both PT-BR and EN when user switches language live
    let blocked_err = timeline
        .add_cut_range(0, 500)
        .expect_err("block total wipe");
    let err_pt = i18n.t(blocked_err.code()).to_owned();
    i18n.set_language(Language::En);
    settings.language = Language::En;
    settings.last_profile = QualityProfileId::Light;
    settings_store
        .save_atomic(&settings)
        .expect("persist updated portable settings");
    let err_en = i18n.t(blocked_err.code()).to_owned();
    assert_ne!(err_pt, err_en);
    assert_ne!(err_en, blocked_err.code());

    // 6. Verify non-destructive PNGs and clean session disposal with zero orphans
    for (idx, before) in initial_pngs.iter().enumerate() {
        let after = fs::read(reopened.frame_path(idx).expect("path")).expect("read after");
        assert_eq!(&after, before);
    }
    assert!(session_mgr.discard_session(&reopened).expect("discard"));
    assert_eq!(session_mgr.cleanup_orphans().expect("orphan scan"), 0);
    assert!(!untouched_os.exists(), "OS profile must remain untouched");
}
