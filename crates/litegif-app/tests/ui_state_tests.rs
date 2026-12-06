use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use litegif_app::state::{
    AppState, CanvasDragMode, CaptureModeChoice, OverlayPhase, OverlayPick, SavePathPicker,
    ScreenMode, TimelineMoveAction,
};
use litegif_app::ui::LiteGifApp;
use litegif_core::errors::Result;
use litegif_core::i18n::I18nService;
use litegif_core::models::{CaptureRect, Language, QualityProfileId};
use litegif_core::session::{RecordingSession, SessionManager};
use litegif_core::settings::{SettingsStore, PORTABLE_MARKER_NAME};
use litegif_core::RgbaImage;
use litegif_platform::{
    ClipboardAdapter, MonitorInfo, PermissionChecker, RecordingConfig, RecordingController,
    ScreenCapturer, WindowInfo, WindowProvider,
};

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

struct UiSandbox {
    root: PathBuf,
}

impl UiSandbox {
    fn new(tag: &str) -> Self {
        let pid = std::process::id();
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = env::temp_dir().join(format!("litegif-ui-test-{tag}-{pid}-{seq}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create ui sandbox");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for UiSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct MockCapturer {
    monitors: Vec<MonitorInfo>,
}

impl ScreenCapturer for MockCapturer {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>> {
        Ok(self.monitors.clone())
    }

    fn capture_rect(&mut self, rect: CaptureRect) -> Result<RgbaImage> {
        let w = rect.width.max(16);
        let h = rect.height.max(16);
        let mut img = RgbaImage::new(w, h);
        for (x, y, px) in img.enumerate_pixels_mut() {
            *px = [(x % 255) as u8, (y % 255) as u8, 120, 255].into();
        }
        Ok(img)
    }
}

struct MockWindows {
    windows: Vec<WindowInfo>,
}

impl WindowProvider for MockWindows {
    fn list_windows(&self) -> Result<Vec<WindowInfo>> {
        Ok(self.windows.clone())
    }

    fn window_rect(&self, window_id: u64) -> Result<CaptureRect> {
        self.windows
            .iter()
            .find(|w| w.id == window_id)
            .map(|w| w.rect)
            .ok_or_else(|| litegif_core::errors::LiteGifError::new("error.capture.failed", "gone"))
    }
}

struct AllowPermissions;

impl PermissionChecker for AllowPermissions {
    fn has_screen_recording_permission(&self) -> bool {
        true
    }
}

#[derive(Default, Clone)]
struct SpyClipboard {
    copied_paths: Arc<Mutex<Vec<PathBuf>>>,
}

impl ClipboardAdapter for SpyClipboard {
    fn copy_gif_file(&self, gif_path: &Path) -> Result<()> {
        assert!(
            gif_path.is_file(),
            "staged clipboard.gif must exist on disk"
        );
        self.copied_paths
            .lock()
            .unwrap()
            .push(gif_path.to_path_buf());
        Ok(())
    }
}

type PickerCalls = Arc<Mutex<Vec<(String, Option<PathBuf>, String)>>>;

#[derive(Default, Clone)]
struct SpySavePicker {
    chosen_return: Option<PathBuf>,
    captured_calls: PickerCalls,
}

impl SavePathPicker for SpySavePicker {
    fn pick_save_gif_path(
        &mut self,
        dialog_title: &str,
        initial_dir: Option<&Path>,
        suggested_filename: &str,
    ) -> Option<PathBuf> {
        self.captured_calls.lock().unwrap().push((
            dialog_title.to_owned(),
            initial_dir.map(Path::to_path_buf),
            suggested_filename.to_owned(),
        ));
        self.chosen_return.clone()
    }
}

fn build_test_app(sb: &UiSandbox, lang: Language) -> (AppState, SpyClipboard, PickerCalls) {
    let cfg_path = sb.path().join("config").join("config.json");
    let store = SettingsStore::from_file(cfg_path, true);
    let settings = store.load_or_default(lang);
    let catalog = I18nService::embedded(settings.language).expect("embedded catalog");

    let monitors = vec![
        MonitorInfo {
            id: 1,
            name: "Primary Display".into(),
            rect: CaptureRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            is_primary: true,
            scale_factor_milli: 1000,
        },
        MonitorInfo {
            id: 2,
            name: "Left Display".into(),
            rect: CaptureRect {
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080,
            },
            is_primary: false,
            scale_factor_milli: 1000,
        },
    ];
    let windows = vec![WindowInfo {
        id: 101,
        title: "Editor Code".into(),
        rect: CaptureRect {
            x: 100,
            y: 100,
            width: 800,
            height: 600,
        },
    }];

    let session_mgr = SessionManager::new(sb.path().join("sessions")).expect("session mgr");
    let fast_cfg = RecordingConfig::default()
        .with_countdown(0, Duration::from_millis(1))
        .with_frame_interval(Duration::from_millis(10));
    let rec_ctrl = RecordingController::new(
        Box::new(MockCapturer { monitors }),
        Box::new(MockWindows { windows }),
        Box::new(AllowPermissions),
        session_mgr,
    )
    .with_config(fast_cfg);

    let spy_clip = SpyClipboard::default();
    let picker_calls = Arc::new(Mutex::new(Vec::new()));
    let spy_picker = SpySavePicker {
        chosen_return: None,
        captured_calls: Arc::clone(&picker_calls),
    };

    let mut state = AppState::with_dependencies(
        catalog,
        store,
        settings,
        rec_ctrl,
        Box::new(spy_clip.clone()),
        Box::new(spy_picker),
    );
    state.refresh_capture_sources();
    (state, spy_clip, picker_calls)
}

fn create_populated_session(sb: &UiSandbox, frames: usize, step_ms: u64) -> RecordingSession {
    let mgr = SessionManager::new(sb.path().join("sessions"))
        .expect("mgr")
        .with_default_frame_ms(step_ms);
    let mut s = mgr.create_session().expect("create session");
    for idx in 0..frames {
        let mut img = RgbaImage::new(120, 80);
        for px in img.pixels_mut() {
            *px = [((idx * 35) % 255) as u8, 90, 180, 255].into();
        }
        s.add_frame(&img, (idx as u64) * step_ms)
            .expect("add frame");
    }
    if frames > 0 {
        s.finalize().expect("finalize");
    }
    s
}

#[test]
fn cli_check_and_portable_check_succeed_headlessly_without_window() {
    let sb = UiSandbox::new("cli-check");
    let bin = env!("CARGO_BIN_EXE_litegif");

    let out_std = Command::new(bin)
        .arg("--check")
        .env("LITEGIF_CONFIG_DIR", sb.path().join("std_cfg"))
        .output()
        .expect("execute litegif --check");
    assert!(out_std.status.success());
    let stdout_std = String::from_utf8_lossy(&out_std.stdout);
    assert!(
        stdout_std.contains(&format!(
            "LiteGif {} check OK (lang=",
            env!("CARGO_PKG_VERSION")
        )),
        "unexpected stdout: {stdout_std}"
    );
    assert!(stdout_std.contains("portable=false)"));

    // Portable flag without env override
    let usb_dir = sb.path().join("usb_portable");
    fs::create_dir_all(&usb_dir).unwrap();
    fs::write(usb_dir.join(PORTABLE_MARKER_NAME), b"").unwrap();
    let out_port = Command::new(bin)
        .args(["--portable", "--check"])
        .env_remove("LITEGIF_CONFIG_DIR")
        .output()
        .expect("execute litegif --portable --check");
    assert!(out_port.status.success());
    let stdout_port = String::from_utf8_lossy(&out_port.stdout);
    assert!(stdout_port.contains(&format!("LiteGif {} check OK", env!("CARGO_PKG_VERSION"))));
    assert!(stdout_port.contains("portable=true)"));
}

#[test]
fn live_language_switch_b002_minimized_clear_error_and_b003_no_duplicate_resolution() {
    let sb = UiSandbox::new("b002-b003-lang");
    let (mut state, _, _) = build_test_app(&sb, Language::PtBr);

    // Trigger no-target error in PT-BR
    let err = state.start_recording().unwrap_err();
    assert_eq!(err.code(), "error.capture.no_target");
    let pt_banner = state.rendered_error().expect("active error in PT-BR");
    let pt_status = state.rendered_status();
    assert!(pt_banner.contains("Selecione uma área"));
    assert_eq!(pt_status, "Pronto para gravar");

    // Switch live to English: persists to SettingsStore and retranslates banner + status immediately
    state.set_language(Language::En);
    let en_banner = state.rendered_error().expect("active error in EN");
    let en_status = state.rendered_status();
    assert!(en_banner.contains("Select an area"));
    assert_eq!(en_status, "Ready to record");
    assert_eq!(
        state
            .settings_store
            .load_or_default(Language::PtBr)
            .language,
        Language::En
    );

    // Ref. B-002: clear_error() while minimized MUST clear banner state unconditionally
    state.window_minimized = true;
    state.clear_error();
    assert!(state.active_error.is_none());
    state.window_minimized = false;
    assert!(state.rendered_error().is_none());

    // Render full egui frame after un-minimizing to verify zero residual Close button / error panel
    let mut app = LiteGifApp::new(state);
    let egui_ctx = egui::Context::default();
    let _ = egui_ctx.run(egui::RawInput::default(), |ctx| {
        app.render_ui(ctx);
    });
    assert!(app.state.rendered_error().is_none());

    // Ref. B-003: Screen mode target summary MUST NOT duplicate resolution in parentheses!
    app.state.set_capture_mode(CaptureModeChoice::Screen);
    app.state.set_language(Language::PtBr);
    let summary_pt = app.state.rendered_target_summary();
    assert_eq!(
        summary_pt,
        "Alvo pronto: Monitor 1 — Principal (1920 x 1080 px)"
    );
    assert_eq!(summary_pt.matches("1920").count(), 1);
    assert!(!summary_pt.contains("(1920x1080)"));

    app.state.set_language(Language::En);
    let summary_en = app.state.rendered_target_summary();
    assert_eq!(
        summary_en,
        "Target ready: Monitor 1 — Primary (1920 x 1080 px)"
    );
    assert_eq!(summary_en.matches("1920").count(), 1);
}

#[test]
fn area_overlay_multi_monitor_negative_coords_validation_and_cancel_preserve_previous() {
    let sb = UiSandbox::new("overlay-multimon");
    let (mut state, _, _) = build_test_app(&sb, Language::PtBr);

    let initial_valid = CaptureRect {
        x: 50,
        y: 60,
        width: 200,
        height: 150,
    };
    state.confirm_area_selection(initial_valid).expect("valid");
    assert_eq!(state.selected_area, Some(initial_valid));

    // Virtual desktop spans [-1920..1920] x [0..1080] -> width 3840, x = -1920
    let bounds = state.open_area_overlay().expect("open overlay");
    assert_eq!(bounds.x, -1920);
    assert_eq!(bounds.width, 3840);
    assert!(state.area_overlay.is_open);

    // Cancel via Esc/right-click preserves previous area
    state.area_overlay.begin_drag(-500, 100);
    state.area_overlay.update_drag(-200, 300);
    state.cancel_area_overlay();
    assert!(!state.area_overlay.is_open);
    assert_eq!(state.selected_area, Some(initial_valid));

    // Dragging < 16x16 rejects with error.area.too_small and preserves previous area
    state.open_area_overlay().unwrap();
    state.area_overlay.begin_drag(-100, 20);
    state.area_overlay.update_drag(-90, 28); // 10x8 (< 16x16)
    let tiny = state.area_overlay.finish_drag().unwrap();
    let err = state.confirm_area_selection(tiny).unwrap_err();
    assert_eq!(err.code(), "error.area.too_small");
    assert_eq!(state.selected_area, Some(initial_valid));
    assert!(state.rendered_error().unwrap().contains("16x16"));

    // Valid negative-monitor selection succeeds
    state.open_area_overlay().unwrap();
    state.area_overlay.begin_drag(-800, 40);
    state.area_overlay.update_drag(-480, 280);
    let neg_rect = state.area_overlay.finish_drag().unwrap();
    let confirmed = state.confirm_area_selection(neg_rect).expect("confirm");
    assert_eq!(confirmed.x, -800);
    assert_eq!(confirmed.width, 320);
    assert_eq!(confirmed.height, 240);
    assert!(state.rendered_error().is_none());
}

#[test]
fn b005_timeline_shift_drag_keeps_extending_selection_even_after_releasing_shift() {
    let sb = UiSandbox::new("b005-shift-drag");
    let (mut state, _, _) = build_test_app(&sb, Language::PtBr);
    let session = create_populated_session(&sb, 6, 100);
    state.load_session(session);

    // Press mouse on timeline at 120 ms WITH Shift held
    let initial = state.timeline_interaction.begin_track_press(120, true);
    assert_eq!(initial, TimelineMoveAction::SelectRange(120, 120));

    // Drag to 260 ms WITH Shift still held
    let step1 = state.timeline_interaction.update_pointer_move(260, true);
    assert_eq!(step1, TimelineMoveAction::SelectRange(120, 260));

    // Release Shift BEFORE releasing mouse button, then drag further to 440 ms!
    let step2 = state.timeline_interaction.update_pointer_move(440, false);
    assert_eq!(
        step2,
        TimelineMoveAction::SelectRange(120, 440),
        "B-005: selection must keep extending from anchor even if Shift was released mid-drag"
    );

    // Drag left past anchor (to 40 ms) still without Shift -> normalizes [40, 120]
    let step3 = state.timeline_interaction.update_pointer_move(40, false);
    assert_eq!(step3, TimelineMoveAction::SelectRange(40, 120));

    state.timeline_interaction.end_pointer_up();
    assert_eq!(
        state.timeline_interaction.update_pointer_move(300, false),
        TimelineMoveAction::None
    );
}

#[test]
fn b006_b011_b013_zero_frame_session_disables_cuts_annotations_and_export() {
    let sb = UiSandbox::new("zero-frames-guards");
    let (mut state, _, _) = build_test_app(&sb, Language::PtBr);

    // Unfinalized 0-frame session loaded into Editor
    let empty_session = create_populated_session(&sb, 0, 67);
    state.load_session(empty_session);
    assert_eq!(state.screen, ScreenMode::Editor);
    assert_eq!(state.session_frame_count(), 0);

    // Ref. B-006, B-011, B-013 capability flags
    assert!(!state.can_edit_cuts(), "B-006: cuts disabled on 0 frames");
    assert!(
        !state.can_add_annotations(),
        "B-011: annotations disabled on 0 frames"
    );
    assert!(
        !state.can_export_gif(),
        "B-013: export actions disabled on 0 frames"
    );

    assert!(state.remove_selected_cut().is_err());
    assert!(!state.undo_cut());
    assert!(!state.restore_original_cuts());
    assert!(state.add_text_annotation().is_err());
    assert!(state.add_arrow_annotation().is_err());
    assert!(state.add_rect_annotation().is_err());
    assert!(state.start_generate_gif().is_err());
    assert!(state.start_save_gif().is_err());
    assert!(state.start_copy_gif().is_err());

    // Render EditorView headlessly with 0 frames to ensure zero panics
    let mut app = LiteGifApp::new(state);
    let egui_ctx = egui::Context::default();
    let _ = egui_ctx.run(egui::RawInput::default(), |ctx| {
        app.render_ui(ctx);
    });
}

#[test]
fn b008_b009_b010_annotations_preserve_invalid_range_draft_and_scrub_on_unload() {
    let sb = UiSandbox::new("b008-b009-b010");
    let (mut state, _, _) = build_test_app(&sb, Language::PtBr);
    let session = create_populated_session(&sb, 5, 100);
    let session_dir = session.root_dir().to_path_buf();
    state.load_session(session);

    state.ann_draft.text_input = "Aviso!".to_owned();
    let created = state.add_text_annotation().expect("create text");
    assert_eq!(state.selected_annotation_id, Some(created.id));

    // Ref. B-010: inverted resize coordinates normalize `x <= x2` and `y <= y2`
    let resized = state
        .resize_annotation(created.id, (100, 70, 15, 10))
        .expect("resize inverted");
    assert!(resized.x <= resized.x2 && resized.y <= resized.y2);

    let arrow = state.add_arrow_annotation().expect("create arrow");
    let resized_arrow = state
        .resize_annotation(arrow.id, (95, 65, 20, 15))
        .expect("resize arrow inverted");
    assert!(resized_arrow.x <= resized_arrow.x2 && resized_arrow.y <= resized_arrow.y2);
    let (p1, p2) = resized_arrow.arrow_points();
    assert!(p1.0 > p2.0 && p1.1 > p2.1);

    // Ref. B-008: uncheck `full_gif`, type invalid ranges (`start > end`, `NaN`, `-1`), click Apply
    for (bad_start, bad_end) in [
        ("4.5", "1.2"),
        ("-1.0", "2.0"),
        ("NaN", "2.0"),
        ("0.5", "inf"),
    ] {
        state.ann_draft.full_gif = false;
        state.ann_draft.start_secs = bad_start.to_owned();
        state.ann_draft.end_secs = bad_end.to_owned();

        let err = state
            .apply_selected_annotation()
            .expect_err("invalid range must fail");
        assert_eq!(err.code(), "error.annotation.invalid_range");
        assert!(
            !state.ann_draft.full_gif,
            "B-008: full_gif checkbox must remain unchecked after range error"
        );
        assert_eq!(
            state.ann_draft.start_secs, bad_start,
            "B-008: start input must keep user text for correction"
        );
        assert_eq!(
            state.ann_draft.end_secs, bad_end,
            "B-008: end input must keep user text for correction"
        );
    }

    // Correct the range -> succeeds!
    state.ann_draft.start_secs = "0,10".to_owned();
    state.ann_draft.end_secs = "0.40".to_owned();
    let applied = state.apply_selected_annotation().expect("valid range");
    assert!(!applied.full_gif);
    assert_eq!((applied.start_ms, applied.end_ms), (100, 400));
    assert!(state.rendered_error().is_none());

    // Simulate active canvas drag, then discard/unload session (Ref. B-009)
    state.canvas_drag = CanvasDragMode::Moving {
        id: arrow.id,
        last_px: (30, 30),
    };
    state.discard_current_session().expect("discard session");

    assert_eq!(state.screen, ScreenMode::Capture);
    assert!(
        !session_dir.exists(),
        "temporary session dir must be deleted"
    );
    assert!(state.annotations.is_empty());
    assert_eq!(state.selected_annotation_id, None);
    assert_eq!(state.ann_draft.text_input, "");
    assert_eq!(state.ann_draft.start_secs, "");
    assert_eq!(state.ann_draft.end_secs, "");
    assert!(state.ann_draft.full_gif);
    assert_eq!(state.canvas_drag, CanvasDragMode::None);
}

#[test]
fn b012_export_worker_save_copy_and_size_invalidation_on_effective_edits_only() {
    let sb = UiSandbox::new("b012-export-flow");
    let (mut state, spy_clip, _) = build_test_app(&sb, Language::PtBr);

    // Record end-to-end via RecordingController -> stop -> EditorView
    state.set_capture_mode(CaptureModeChoice::Window);
    state.start_recording().expect("start recording");
    // Espera o primeiro quadro (com a maquina carregada 45 ms fixos as vezes nao bastavam).
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline
        && !matches!(
            state.recording_controller.state(),
            litegif_platform::RecordingState::Recording { frames_captured, .. } if frames_captured >= 1
        )
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    state.stop_recording().expect("stop recording");
    assert_eq!(state.screen, ScreenMode::Editor);
    assert!(state.session_frame_count() >= 1);

    // Render full EditorView frame in egui::Context::run
    {
        let egui_ctx = egui::Context::default();
        let mut cache = litegif_app::ui::editor_view::EditorUiCache::default();
        let _ = egui_ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                litegif_app::ui::editor_view::show_editor_view(ctx, ui, &mut state, &mut cache);
            });
        });
    }

    // Initially shows "Tamanho estimado: ~..."
    assert!(state
        .rendered_size_label()
        .starts_with("Tamanho estimado: ~"));

    // 1. Generate GIF asynchronously -> transitions to "Tamanho gerado: ..."
    state.start_generate_gif().expect("start generate");
    assert!(state.wait_export_job());
    assert!(state.last_generated_size_bytes.is_some());
    assert!(state.rendered_size_label().starts_with("Tamanho gerado: "));

    // Validation failure (empty cut selection) MUST NOT invalidate generated size (B-012)
    assert!(state.remove_selected_cut().is_err());
    assert!(
        state.last_generated_size_bytes.is_some(),
        "B-012: validation errors that do not mutate state must keep generated size"
    );

    // Effective annotation creation MUST invalidate generated size -> back to estimated!
    let rect_ann = state.add_rect_annotation().expect("add rect");
    assert!(
        state.last_generated_size_bytes.is_none(),
        "B-012: adding annotation must invalidate generated size"
    );
    assert!(state
        .rendered_size_label()
        .starts_with("Tamanho estimado: ~"));

    // Regenerate -> validation error on annotation range (`start > end`) keeps generated size,
    // while moving the annotation invalidates it!
    state.start_generate_gif().unwrap();
    state.wait_export_job();
    assert!(state.last_generated_size_bytes.is_some());

    state.ann_draft.full_gif = false;
    state.ann_draft.start_secs = "3.0".into();
    state.ann_draft.end_secs = "1.0".into();
    assert!(state.apply_selected_annotation().is_err());
    assert!(state.last_generated_size_bytes.is_some());

    state.move_annotation_by(rect_ann.id, 8, 6).unwrap();
    assert!(state.last_generated_size_bytes.is_none());

    // Regenerate -> changing quality profile invalidates generated size!
    state.start_generate_gif().unwrap();
    state.wait_export_job();
    assert!(state.last_generated_size_bytes.is_some());
    state.set_quality_profile(QualityProfileId::Light);
    assert!(state.last_generated_size_bytes.is_none());

    // 2. Save GIF via injected SavePathPicker verifying initial_dir & `litegif-<session_id>.gif`
    let prev_dir = sb.path().join("previous_exports");
    fs::create_dir_all(&prev_dir).unwrap();
    state.settings.last_save_dir = prev_dir.to_string_lossy().into_owned();

    let new_export_dir = sb.path().join("saved_gifs");
    let target_gif = new_export_dir.join("demo.v1"); // tests B-014 `.gif` preservation too!
    let save_calls = Arc::new(Mutex::new(Vec::new()));
    state.set_save_picker(Box::new(SpySavePicker {
        chosen_return: Some(target_gif),
        captured_calls: Arc::clone(&save_calls),
    }));

    let session_id = state.session.as_ref().unwrap().session_id().to_owned();
    assert!(state.start_save_gif().expect("start save"));
    assert!(state.wait_export_job());

    {
        let calls = save_calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1.as_deref(), Some(prev_dir.as_path()));
        assert_eq!(calls[0].2, format!("litegif-{session_id}.gif"));
    }
    assert!(new_export_dir.join("demo.v1.gif").is_file());
    assert_eq!(
        Path::new(&state.settings.last_save_dir),
        new_export_dir.as_path()
    );
    assert!(state.rendered_status().contains("demo.v1.gif"));

    // 3. Copy GIF stages `clipboard.gif` and invokes ClipboardAdapter
    state.start_copy_gif().expect("start copy");
    assert!(state.wait_export_job());
    let copied = spy_clip.copied_paths.lock().unwrap();
    assert_eq!(copied.len(), 1);
    assert!(copied[0].ends_with("clipboard.gif"));
    assert!(state.rendered_status().contains("transferência"));
}

#[test]
fn b004_ui_tick_playback_auto_pauses_and_displays_banner_when_frame_missing() {
    let sb = UiSandbox::new("b004-ui-tick");
    let (mut state, _, _) = build_test_app(&sb, Language::PtBr);
    let session = create_populated_session(&sb, 3, 80);
    let frame1_png = session.frame_path(1).unwrap();
    state.load_session(session);
    assert!(state.playback.is_playing());

    // Delete frame 1 on disk while playing
    fs::remove_file(&frame1_png).unwrap();
    state.tick_playback(90);

    assert!(
        !state.playback.is_playing(),
        "B-004: UI playback must auto-pause immediately on missing frame"
    );
    assert_eq!(
        state.active_error.as_ref().map(|e| e.key),
        Some("error.editor.frame_load_failed")
    );
}

/// The area overlay runs inside the main window (no second GL viewport / transparency, which
/// fail on older GPUs such as Intel HD 3000): hide -> capture frozen backdrop -> select.
#[test]
fn area_overlay_in_main_window_captures_backdrop_selects_and_releases_resources() {
    let sb = UiSandbox::new("overlay-backdrop");
    let (state, _, _) = build_test_app(&sb, Language::PtBr);
    let mut app = LiteGifApp::new(state);

    let bounds = app.state.open_area_overlay().expect("open overlay");
    assert_eq!(app.state.area_overlay.phase, OverlayPhase::Hiding);
    assert!(app.state.area_overlay.backdrop.is_none());

    // Drive real egui frames headlessly until the overlay captured the desktop still.
    let egui_ctx = egui::Context::default();
    for _ in 0..8 {
        let _ = egui_ctx.run(egui::RawInput::default(), |ctx| app.render_ui(ctx));
    }
    assert!(app.state.area_overlay.is_open);
    assert_eq!(app.state.area_overlay.phase, OverlayPhase::Selecting);
    let backdrop = app.state.area_overlay.backdrop.clone().expect("backdrop");
    assert_eq!(
        (backdrop.width(), backdrop.height()),
        (bounds.width, bounds.height)
    );

    // Esc cancels, keeps the previous (empty) target and frees the backdrop.
    let esc = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let _ = egui_ctx.run(esc, |ctx| app.render_ui(ctx));
    assert!(!app.state.area_overlay.is_open);
    assert!(app.state.area_overlay.backdrop.is_none());
    assert_eq!(app.state.selected_area, None);

    // A confirmed selection also releases the backdrop.
    app.state.open_area_overlay().unwrap();
    app.state
        .capture_overlay_backdrop()
        .expect("capture backdrop");
    app.state.area_overlay.begin_drag(bounds.x + 100, 100);
    app.state.area_overlay.update_drag(bounds.x + 600, 400);
    let rect = app.state.area_overlay.finish_drag().unwrap();
    app.state.confirm_area_selection(rect).expect("confirm");
    assert!(app.state.area_overlay.backdrop.is_none());
    assert_eq!(app.state.selected_area.map(|r| r.width), Some(500));
}

// -----------------------------------------------------------------------------
// H-018: atalhos globais (eventos injetados no canal, sem registro real no sistema)
// -----------------------------------------------------------------------------

use litegif_app::hotkeys::{BackgroundEvent, HotkeyAction};
use litegif_app::ui::background::{BackgroundRuntime, MINIMIZE_SETTLE};
use litegif_platform::RecordingState;

fn hotkey_app(
    tag: &str,
) -> (
    UiSandbox,
    LiteGifApp,
    std::sync::mpsc::Sender<BackgroundEvent>,
) {
    let sb = UiSandbox::new(tag);
    let (state, _clip, _picker) = build_test_app(&sb, Language::PtBr);
    let (tx, rx) = std::sync::mpsc::channel();
    let app = LiteGifApp::new(state).with_background(BackgroundRuntime::new(rx));
    (sb, app, tx)
}

fn frame(app: &mut LiteGifApp, ctx: &egui::Context) -> egui::FullOutput {
    ctx.run(egui::RawInput::default(), |ctx| app.render_ui(ctx))
}

fn root_commands(out: &egui::FullOutput) -> Vec<egui::ViewportCommand> {
    out.viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.commands.clone())
        .unwrap_or_default()
}

fn wait_until_recording(app: &mut LiteGifApp, ctx: &egui::Context) {
    std::thread::sleep(MINIMIZE_SETTLE + Duration::from_millis(80));
    for _ in 0..150 {
        frame(app, ctx);
        if matches!(
            app.state.recording_controller.state(),
            RecordingState::Recording { frames_captured, .. } if frames_captured >= 1
        ) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!(
        "recording did not start: {:?} / {:?}",
        app.state.recording_controller.state(),
        app.state.rendered_error()
    );
}

#[test]
fn ct_h018_screen_hotkey_minimizes_records_without_countdown_and_second_press_opens_editor() {
    let (_sb, mut app, tx) = hotkey_app("h018-screen");
    let ctx = egui::Context::default();
    frame(&mut app, &ctx);

    tx.send(BackgroundEvent::Hotkey(HotkeyAction::Screen))
        .unwrap();
    let out = frame(&mut app, &ctx);
    assert!(
        root_commands(&out).contains(&egui::ViewportCommand::Minimized(true)),
        "LiteGif must leave the screen before capturing"
    );
    assert_eq!(app.state.capture_mode, CaptureModeChoice::Screen);
    assert!(app.state.selected_monitor_idx.is_some());
    assert!(
        matches!(app.state.recording_controller.state(), RecordingState::Idle),
        "capture waits for the minimize animation"
    );

    wait_until_recording(&mut app, &ctx);

    // Qualquer um dos atalhos para a gravacao e abre o editor com a janela restaurada.
    tx.send(BackgroundEvent::Hotkey(HotkeyAction::Area))
        .unwrap();
    let out = frame(&mut app, &ctx);
    assert_eq!(app.state.screen, ScreenMode::Editor);
    assert!(app.state.session_frame_count() >= 1);
    let cmds = root_commands(&out);
    assert!(cmds.contains(&egui::ViewportCommand::Minimized(false)));
    assert!(cmds.contains(&egui::ViewportCommand::Focus));
    // O botao Gravar continua com a contagem configurada.
    assert_eq!(
        app.state.recording_controller.config().frame_interval,
        Duration::from_millis(10)
    );
}

fn pointer_frame(
    app: &mut LiteGifApp,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let input = egui::RawInput {
        events,
        ..Default::default()
    };
    ctx.run(input, |ctx| app.render_ui(ctx))
}

/// Clica num ponto do desktop virtual dentro do seletor (mesma conversao da superficie).
fn click_desktop_point(app: &mut LiteGifApp, ctx: &egui::Context, vx: i32, vy: i32) {
    let bounds = app
        .state
        .area_overlay
        .desktop_bounds
        .expect("overlay bounds");
    #[allow(deprecated)]
    let full = ctx.screen_rect();
    let scale = bounds.width as f32 / full.width();
    let pos = egui::Pos2::new(
        full.min.x + (vx - bounds.x) as f32 / scale,
        full.min.y + (vy - bounds.y) as f32 / scale,
    );
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    pointer_frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
    pointer_frame(app, ctx, vec![button(true)]);
    pointer_frame(app, ctx, vec![button(false)]);
}

#[test]
fn ct_h023_window_hotkey_opens_picker_and_records_the_clicked_window() {
    let (sb, mut app, tx) = hotkey_app("h023-window");
    let ctx = egui::Context::default();
    app.state
        .load_session(create_populated_session(&sb, 3, 100));
    assert_eq!(app.state.screen, ScreenMode::Editor);
    frame(&mut app, &ctx);

    tx.send(BackgroundEvent::Hotkey(HotkeyAction::Window))
        .unwrap();
    frame(&mut app, &ctx);
    assert_eq!(
        app.state.screen,
        ScreenMode::Capture,
        "editor session discarded"
    );
    assert!(
        app.state.area_overlay.is_open,
        "picker opens instead of guessing"
    );
    assert_eq!(app.state.area_overlay.pick, OverlayPick::Window);
    for _ in 0..8 {
        frame(&mut app, &ctx);
    }
    assert_eq!(app.state.area_overlay.phase, OverlayPhase::Selecting);
    let ids: Vec<u64> = app
        .state
        .area_overlay
        .windows
        .iter()
        .map(|w| w.id)
        .collect();
    assert_eq!(ids, vec![101]);

    // Clicar fora de qualquer janela nao escolhe nada.
    click_desktop_point(&mut app, &ctx, -1000, 900);
    assert!(app.state.area_overlay.is_open);
    assert!(matches!(
        app.state.recording_controller.state(),
        RecordingState::Idle
    ));

    // Clicar na janela a escolhe e a gravacao comeca sem contagem.
    click_desktop_point(&mut app, &ctx, 500, 400);
    assert!(!app.state.area_overlay.is_open);
    assert_eq!(app.state.capture_mode, CaptureModeChoice::Window);
    let idx = app.state.selected_window_idx.expect("window selected");
    assert_eq!(app.state.windows[idx].id, 101);
    let mut cmds = root_commands(&frame(&mut app, &ctx));
    cmds.extend(root_commands(&frame(&mut app, &ctx)));
    assert!(cmds.contains(&egui::ViewportCommand::Minimized(true)));
    wait_until_recording(&mut app, &ctx);

    tx.send(BackgroundEvent::Hotkey(HotkeyAction::Window))
        .unwrap();
    frame(&mut app, &ctx);
    assert_eq!(app.state.screen, ScreenMode::Editor);
    assert!(app.state.session_frame_count() >= 1);
}

#[test]
fn ct_h023_window_picker_cancels_with_escape_or_second_press() {
    let (_sb, mut app, tx) = hotkey_app("h023-cancel");
    let ctx = egui::Context::default();
    frame(&mut app, &ctx);

    // Esc no seletor (botao "Escolher na tela" ou atalho) cancela sem gravar.
    app.state.open_window_picker().expect("picker");
    for _ in 0..8 {
        frame(&mut app, &ctx);
    }
    assert_eq!(app.state.area_overlay.phase, OverlayPhase::Selecting);
    pointer_frame(
        &mut app,
        &ctx,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }],
    );
    assert!(!app.state.area_overlay.is_open);
    assert_eq!(app.state.capture_mode, CaptureModeChoice::Area);

    // Apertar o atalho de novo tambem cancela.
    tx.send(BackgroundEvent::Hotkey(HotkeyAction::Window))
        .unwrap();
    frame(&mut app, &ctx);
    assert!(app.state.area_overlay.is_open);
    tx.send(BackgroundEvent::Hotkey(HotkeyAction::Window))
        .unwrap();
    for _ in 0..3 {
        frame(&mut app, &ctx);
    }
    assert!(!app.state.area_overlay.is_open);
    std::thread::sleep(MINIMIZE_SETTLE + Duration::from_millis(50));
    frame(&mut app, &ctx);
    assert!(matches!(
        app.state.recording_controller.state(),
        RecordingState::Idle
    ));
}

#[test]
fn ct_h018_area_hotkey_opens_selection_and_records_only_after_confirming() {
    let (_sb, mut app, tx) = hotkey_app("h018-area");
    let ctx = egui::Context::default();
    frame(&mut app, &ctx);

    // Cancelar a selecao (apertando o atalho de novo) nao grava.
    tx.send(BackgroundEvent::Hotkey(HotkeyAction::Area))
        .unwrap();
    frame(&mut app, &ctx);
    assert!(app.state.area_overlay.is_open);
    tx.send(BackgroundEvent::Hotkey(HotkeyAction::Area))
        .unwrap();
    for _ in 0..3 {
        frame(&mut app, &ctx);
    }
    assert!(!app.state.area_overlay.is_open);
    std::thread::sleep(MINIMIZE_SETTLE + Duration::from_millis(50));
    frame(&mut app, &ctx);
    assert!(matches!(
        app.state.recording_controller.state(),
        RecordingState::Idle
    ));

    // Confirmar a area inicia a gravacao sem contagem regressiva.
    tx.send(BackgroundEvent::Hotkey(HotkeyAction::Area))
        .unwrap();
    for _ in 0..8 {
        frame(&mut app, &ctx);
    }
    assert_eq!(app.state.area_overlay.phase, OverlayPhase::Selecting);
    app.state.area_overlay.begin_drag(100, 100);
    app.state.area_overlay.update_drag(500, 400);
    let rect = app.state.area_overlay.finish_drag().expect("drag rect");
    app.state.confirm_area_selection(rect).expect("confirm");
    let mut cmds = root_commands(&frame(&mut app, &ctx));
    cmds.extend(root_commands(&frame(&mut app, &ctx)));
    assert!(cmds.contains(&egui::ViewportCommand::Minimized(true)));
    wait_until_recording(&mut app, &ctx);
    assert_eq!(app.state.capture_mode, CaptureModeChoice::Area);

    tx.send(BackgroundEvent::Hotkey(HotkeyAction::Screen))
        .unwrap();
    frame(&mut app, &ctx);
    assert_eq!(app.state.screen, ScreenMode::Editor);
}

#[test]
fn ct_h018_closing_keeps_running_in_background_and_tray_quit_really_closes() {
    let (_sb, mut app, tx) = hotkey_app("h018-close");
    let ctx = egui::Context::default();
    app.state.settings.keep_in_background = true;

    let mut close = egui::RawInput::default();
    close
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    let out = ctx.run(close.clone(), |ctx| app.render_ui(ctx));
    let cmds = root_commands(&out);
    assert!(cmds.contains(&egui::ViewportCommand::CancelClose));
    assert!(cmds.contains(&egui::ViewportCommand::Minimized(true)));

    // Com a opcao desligada, fechar encerra normalmente.
    app.state.settings.keep_in_background = false;
    let out = ctx.run(close.clone(), |ctx| app.render_ui(ctx));
    assert!(!root_commands(&out).contains(&egui::ViewportCommand::CancelClose));

    // "Sair" na bandeja fecha mesmo com a opcao ligada.
    app.state.settings.keep_in_background = true;
    tx.send(BackgroundEvent::Quit).unwrap();
    let out = ctx.run(close, |ctx| app.render_ui(ctx));
    let cmds = root_commands(&out);
    assert!(cmds.contains(&egui::ViewportCommand::Close));
    assert!(!cmds.contains(&egui::ViewportCommand::CancelClose));
    assert!(app.background().unwrap().quit_requested());
}

// -----------------------------------------------------------------------------
// H-019: editor mais intuitivo (cortes e anotacoes)
// -----------------------------------------------------------------------------

use litegif_app::state::AnnotationTool;
use litegif_core::annotations::{AnnotationColor, AnnotationKind};

fn editor_state(tag: &str, frames: usize) -> (UiSandbox, AppState) {
    let sb = UiSandbox::new(tag);
    let (mut state, _, _) = build_test_app(&sb, Language::PtBr);
    let session = create_populated_session(&sb, frames, 100);
    state.load_session(session);
    (sb, state)
}

#[test]
fn ct_h019_click_seeks_but_dragging_the_track_selects_a_segment_without_shift() {
    let (_sb, mut state) = editor_state("h019-select", 10);
    state.timeline_interaction.drag_threshold_ms = 20;

    // Clique simples: posiciona e, sem arrastar, nao seleciona nada.
    state.begin_timeline_drag();
    assert!(!state.playback.is_playing(), "interagir pausa a reproducao");
    let press = state.timeline_interaction.begin_track_press(300, false);
    assert_eq!(press, TimelineMoveAction::SeekSource(300));
    assert_eq!(
        state.timeline_interaction.update_pointer_move(310, false),
        TimelineMoveAction::None,
        "tremida da mao abaixo do limite nao vira selecao"
    );
    state.finish_timeline_drag();
    assert!(state.cut_selection.is_none());

    // Arrastar sem Shift seleciona o trecho a partir do ponto clicado.
    state.begin_timeline_drag();
    state.timeline_interaction.begin_track_press(300, false);
    assert_eq!(
        state.timeline_interaction.update_pointer_move(620, false),
        TimelineMoveAction::SelectRange(300, 620)
    );
    assert_eq!(
        state.timeline_interaction.update_pointer_move(150, false),
        TimelineMoveAction::SelectRange(150, 300)
    );
    state.finish_timeline_drag();

    // Arrastar a agulha continua sendo scrub.
    assert_eq!(
        state.timeline_interaction.begin_scrub(400),
        TimelineMoveAction::SeekSource(400)
    );
    assert_eq!(
        state.timeline_interaction.update_pointer_move(700, false),
        TimelineMoveAction::SeekSource(700)
    );
    state.finish_timeline_drag();
}

#[test]
fn ct_h019_dragging_a_trim_handle_is_one_undo_step_and_never_flashes_errors() {
    let (_sb, mut state) = editor_state("h019-trim", 10);
    state.begin_timeline_drag();
    state.timeline_interaction.begin_trim_start();
    for ms in [20, 60, 110, 170, 230] {
        state.drag_timeline_trim(Some(ms), None);
    }
    // Passar a alca por cima da outra e ignorado em silencio.
    state.drag_timeline_trim(Some(5_000), None);
    assert!(
        state.rendered_error().is_none(),
        "sem banner durante o arrasto"
    );
    state.finish_timeline_drag();
    assert_eq!(state.timeline.trim_start_ms(), 230);
    assert_eq!(state.timeline.undo_depth(), 1);

    assert!(state.undo_cut());
    assert_eq!(
        state.timeline.trim_start_ms(),
        0,
        "um Desfazer desfaz o arrasto inteiro"
    );
    assert!(!state.timeline.can_undo());
}

#[test]
fn ct_h019_marking_buttons_pause_and_end_mark_starts_at_the_kept_part() {
    let (_sb, mut state) = editor_state("h019-marks", 10);
    state.set_timeline_trim_start(200).unwrap();
    assert!(state.playback.is_playing());
    state.playback.seek_source_ms(&state.timeline, 600);
    state.mark_cut_end_at_playhead();
    assert!(
        !state.playback.is_playing(),
        "marcar pausa para a agulha nao fugir"
    );
    assert_eq!(
        state.cut_selection,
        Some((200, 600)),
        "sem inicio marcado, o trecho comeca no inicio mantido (nao no 0:00 aparado)"
    );
    state.remove_selected_cut().unwrap();
    assert_eq!(state.timeline.cut_ranges().len(), 1);
}

#[test]
fn ct_h019_drawing_tools_create_annotations_where_the_person_clicks() {
    let (_sb, mut state) = editor_state("h019-draw", 6);

    // Seta: desenha do ponto clicado ate onde o mouse for solto (ponta no fim).
    state.ann_tool = AnnotationTool::Arrow;
    state.set_annotation_color(AnnotationColor::Yellow);
    let arrow = state.create_annotation_at((20, 30), "Texto").unwrap();
    assert_eq!(
        state.ann_tool,
        AnnotationTool::Select,
        "volta para Selecionar"
    );
    assert_eq!(state.selected_annotation_id, Some(arrow.id));
    assert!(!state.playback.is_playing());
    let CanvasDragMode::Creating { id, origin } = state.canvas_drag else {
        panic!("seta deve estar em modo de desenho");
    };
    assert_eq!((id, origin), (arrow.id, (20, 30)));
    let drawn = state
        .resize_annotation(id, (origin.0, origin.1, 100, 60))
        .unwrap();
    assert_eq!(drawn.arrow_points(), ((20, 30), (100, 60)));
    assert_eq!(drawn.color, AnnotationColor::Yellow.hex());

    // Texto: aparece com o canto no ponto clicado; vazio usa o texto padrao.
    state.select_annotation(None);
    state.ann_draft.text_input.clear();
    state.ann_tool = AnnotationTool::Text;
    let text = state.create_annotation_at((10, 12), "Texto").unwrap();
    assert_eq!(text.kind, AnnotationKind::Text);
    assert_eq!((text.x, text.y), (10, 12));
    assert_eq!(text.text, "Texto");

    // Sem ferramenta nao cria nada.
    assert!(state.create_annotation_at((5, 5), "Texto").is_err());
    assert_eq!(state.annotations.len(), 2);
}

#[test]
fn ct_h019_color_text_and_time_apply_immediately_to_the_selected_annotation() {
    let (_sb, mut state) = editor_state("h019-live", 10);
    state.ann_tool = AnnotationTool::Text;
    let ann = state.create_annotation_at((0, 0), "Texto").unwrap();

    state.set_annotation_color(AnnotationColor::Blue);
    assert_eq!(
        state.annotations.get(ann.id).unwrap().color,
        AnnotationColor::Blue.hex()
    );

    state.ann_draft.text_input = "Clique aqui".into();
    state.sync_selected_text_from_draft();
    assert_eq!(state.annotations.get(ann.id).unwrap().text, "Clique aqui");
    state.ann_draft.text_input = "   ".into();
    state.sync_selected_text_from_draft();
    assert_eq!(
        state.annotations.get(ann.id).unwrap().text,
        "Clique aqui",
        "vazio e ignorado"
    );

    // Botoes "agora": inicio e fim pela agulha.
    state.playback.seek_source_ms(&state.timeline, 300);
    state.set_annotation_time_bound_to_playhead(true);
    state.playback.seek_source_ms(&state.timeline, 700);
    state.set_annotation_time_bound_to_playhead(false);
    let timed = state.annotations.get(ann.id).unwrap().clone();
    assert!(!timed.full_gif);
    assert_eq!((timed.start_ms, timed.end_ms), (300, 700));

    // Valor invalido: anotacao intacta, aviso ao lado dos campos e sem banner.
    state.ann_draft.start_secs = "abc".into();
    state.sync_selected_time_from_draft();
    assert!(state.ann_time_error);
    assert!(state.rendered_error().is_none());
    assert_eq!(state.annotations.get(ann.id).unwrap().start_ms, 300);

    state.ann_draft.full_gif = true;
    state.sync_selected_time_from_draft();
    assert!(!state.ann_time_error);
    assert!(state.annotations.get(ann.id).unwrap().full_gif);
}

#[test]
fn ct_h019_keyboard_delete_escape_and_space_in_the_editor() {
    let sb = UiSandbox::new("h019-keys");
    let (state, _, _) = build_test_app(&sb, Language::PtBr);
    let mut app = LiteGifApp::new(state);
    app.state
        .load_session(create_populated_session(&sb, 6, 100));
    app.state.ann_tool = AnnotationTool::Rect;
    app.state.create_annotation_at((4, 4), "Texto").unwrap();
    app.state.canvas_drag = CanvasDragMode::None;
    let ctx = egui::Context::default();
    let key = |k: egui::Key| egui::RawInput {
        events: vec![egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };

    let _ = ctx.run(key(egui::Key::Space), |ctx| app.render_ui(ctx));
    assert!(app.state.playback.is_playing(), "Espaco volta a reproduzir");

    let _ = ctx.run(key(egui::Key::Delete), |ctx| app.render_ui(ctx));
    assert!(
        app.state.annotations.is_empty(),
        "Delete apaga a anotacao selecionada"
    );

    app.state.cut_selection = Some((100, 300));
    let _ = ctx.run(key(egui::Key::Escape), |ctx| app.render_ui(ctx));
    assert!(
        app.state.cut_selection.is_none(),
        "Esc limpa o trecho selecionado"
    );

    app.state.cut_selection = Some((100, 300));
    let _ = ctx.run(key(egui::Key::Delete), |ctx| app.render_ui(ctx));
    assert_eq!(
        app.state.timeline.cut_ranges().len(),
        1,
        "Delete remove o trecho"
    );
}

#[test]
fn ct_h019_remove_flow_select_remove_and_click_red_segment_to_restore() {
    let (_sb, mut state) = editor_state("h019-remove-flow", 10);
    state.timeline_interaction.drag_threshold_ms = 20;

    // 1. Arrastar no trilho seleciona; ao soltar, a previa vai para o inicio do trecho.
    state.begin_timeline_drag();
    state.timeline_interaction.begin_track_press(600, false);
    let act = state.timeline_interaction.update_pointer_move(300, false);
    assert_eq!(act, TimelineMoveAction::SelectRange(300, 600));
    state.cut_selection = Some((300, 600));
    state.finish_timeline_drag();
    assert_eq!(state.playback.source_pos_ms(&state.timeline), 300);

    // 2. Remover mostra confirmacao com a duracao e o desfazer.
    state.remove_selected_cut().unwrap();
    assert!(state.cut_selection.is_none());
    let status = state.rendered_status();
    assert!(
        status.contains("0.3 s") && status.contains("Ctrl+Z"),
        "{status}"
    );

    // 3. Clique (sem arrastar) sobre o trecho vermelho devolve o trecho.
    state.begin_timeline_drag();
    state.timeline_interaction.begin_track_press(450, false);
    state.finish_timeline_drag();
    assert!(
        state.timeline.cut_ranges().is_empty(),
        "clique no vermelho restaura"
    );
    assert_eq!(state.rendered_status(), "Trecho restaurado.");

    // ... e o restauro tambem tem desfazer.
    assert!(state.undo_cut());
    assert_eq!(state.timeline.cut_ranges().len(), 1);
}

#[test]
fn ct_h019_keys_i_and_o_mark_the_segment_at_the_playhead() {
    let sb = UiSandbox::new("h019-io");
    let (state, _, _) = build_test_app(&sb, Language::PtBr);
    let mut app = LiteGifApp::new(state);
    app.state
        .load_session(create_populated_session(&sb, 10, 100));
    let ctx = egui::Context::default();
    let key = |k: egui::Key| egui::RawInput {
        events: vec![egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    app.state.playback.pause();
    app.state.playback.seek_source_ms(&app.state.timeline, 200);
    let _ = ctx.run(key(egui::Key::I), |ctx| app.render_ui(ctx));
    app.state.playback.seek_source_ms(&app.state.timeline, 500);
    let _ = ctx.run(key(egui::Key::O), |ctx| app.render_ui(ctx));
    assert_eq!(app.state.cut_selection, Some((200, 500)));
}
