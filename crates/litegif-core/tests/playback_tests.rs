use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use image::{Rgba, RgbaImage};
use litegif_core::models::Language;
use litegif_core::playback::{
    FrameCache, PlaybackController, DEFAULT_FRAME_CACHE_CAPACITY, MIN_PLAYBACK_FRAME_MS,
};
use litegif_core::run_self_check_report;
use litegif_core::session::{RecordingSession, SessionManager};
use litegif_core::timeline::TimelineState;

static SEQ: AtomicU64 = AtomicU64::new(1);

struct TempSandbox {
    dir: PathBuf,
}

impl TempSandbox {
    fn new(tag: &str) -> Self {
        let pid = std::process::id();
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("litegif-playback-test-{tag}-{pid}-{n}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create sandbox");
        Self { dir }
    }

    fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for TempSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn build_session(base: &Path, count: usize, step_ms: u64) -> RecordingSession {
    let mgr = SessionManager::new(base)
        .expect("session mgr")
        .with_default_frame_ms(step_ms);
    let mut session = mgr.create_session().expect("session");
    for idx in 0..count {
        let img = RgbaImage::from_pixel(32, 24, Rgba([(idx % 251) as u8, 40, 90, 255]));
        session
            .add_frame(&img, (idx as u64) * step_ms)
            .expect("add frame");
    }
    session.finalize().expect("finalize");
    session
}

#[test]
fn frame_cache_enforces_default_30_lru_capacity_and_promotes_hits() {
    let mut cache = FrameCache::default();
    assert_eq!(cache.capacity(), DEFAULT_FRAME_CACHE_CAPACITY);
    assert_eq!(cache.capacity(), 30);
    assert!(cache.is_empty());

    for i in 0..30 {
        let img = RgbaImage::from_pixel(16, 16, Rgba([i as u8, 0, 0, 255]));
        cache.insert(i, img);
    }
    assert_eq!(cache.len(), 30);
    assert_eq!(cache.lru_order()[0], 0);
    assert_eq!(cache.lru_order()[29], 29);

    // Touch frame 0 and frame 1 -> frame 2 becomes the oldest (LRU)
    assert!(cache.get(0).is_some());
    assert!(cache.get(1).is_some());
    assert_eq!(cache.lru_order()[0], 2);
    assert_eq!(cache.lru_order()[28], 0);
    assert_eq!(cache.lru_order()[29], 1);

    // Inserting frame 30 must evict frame 2 (the LRU), keeping 0 and 1
    cache.insert(30, RgbaImage::from_pixel(16, 16, Rgba([30, 0, 0, 255])));
    assert_eq!(cache.len(), 30);
    assert!(!cache.contains(2), "frame 2 should have been evicted");
    assert!(cache.contains(0));
    assert!(cache.contains(1));
    assert!(cache.contains(30));
}

#[test]
fn playback_loops_across_trimmed_and_cut_timeline_and_honors_min_16ms_step() {
    let sb = TempSandbox::new("loop-and-min-step");
    // 5 frames x 100 ms = 500 ms total: [0..100], [100..200], [200..300], [300..400], [400..500]
    let session = build_session(sb.path(), 5, 100);
    let mut timeline = TimelineState::new(session.frames());

    // Trim to [95..400] and cut [100..300]:
    // Span 0: frame 0 [95..100] -> duration 5 ms (< 16 ms! Must hold at least 16 ms during tick!)
    // Span 1: frame 3 [300..400] -> duration 100 ms
    timeline.set_trim(95, 400).expect("trim");
    timeline.add_cut_range(100, 300).expect("cut middle");
    assert_eq!(timeline.active_frame_count(), 2);
    assert_eq!(timeline.effective_duration_ms(), 105);

    let mut player = PlaybackController::new();
    assert!(!player.is_playing());
    assert!(player.toggle_play(&timeline));
    assert!(player.is_playing());

    // At t=0 effective, we are on span 0 (frame 0, duration 5ms, display step max(16, 5) = 16ms)
    let (span0, img0) = player
        .load_current_frame(&session, &timeline)
        .expect("load initial")
        .expect("has frame");
    assert_eq!(span0.frame_index, 0);
    assert_eq!(img0.get_pixel(0, 0).0[0], 0);

    // Advance by 10 ms (< MIN_PLAYBACK_FRAME_MS = 16 ms): must still remain on frame 0!
    assert_eq!(MIN_PLAYBACK_FRAME_MS, 16);
    let (span_after_10, _) = player
        .tick(10, &session, &timeline)
        .expect("tick 10ms")
        .expect("frame");
    assert_eq!(span_after_10.frame_index, 0);

    // Advance by another 6 ms (total 16 ms): crosses into span 1 (frame 3, skipping cut frames 1 & 2!)
    let (span_after_16, img3) = player
        .tick(6, &session, &timeline)
        .expect("tick +6ms")
        .expect("frame");
    assert_eq!(span_after_16.frame_index, 3);
    assert_eq!(img3.get_pixel(0, 0).0[0], 3);
    assert_eq!(player.source_pos_ms(&timeline), 300);

    // Advance 100 ms to finish span 1 -> wraps seamlessly back to span 0 (frame 0) in loop!
    let (wrapped_span, _) = player
        .tick(100, &session, &timeline)
        .expect("tick 100ms wrap")
        .expect("frame");
    assert_eq!(wrapped_span.frame_index, 0);
    assert_eq!(player.effective_pos_ms(), 0);
    assert!(player.is_playing());

    // Seek by source timestamp inside cut [100..300] collapses to boundary at source 300 (effective 5)
    player.seek_source_ms(&timeline, 220);
    assert_eq!(player.effective_pos_ms(), 5);
    assert_eq!(player.source_pos_ms(&timeline), 300);
}

#[test]
fn b004_playback_pauses_immediately_on_frame_disk_read_failure() {
    let sb = TempSandbox::new("b004-disk-failure");
    let session = build_session(sb.path(), 3, 80);
    let timeline = TimelineState::new(session.frames());

    // Delete frame 1 (`000002.png`) from disk before playback reaches it
    let missing_png = session.frame_path(1).expect("frame 1 path");
    fs::remove_file(&missing_png).expect("delete frame 1 png");

    let mut player = PlaybackController::new();
    player.play(&timeline);
    assert!(player.is_playing());

    // Frame 0 loads fine
    let initial = player
        .load_current_frame(&session, &timeline)
        .expect("frame 0 ok")
        .expect("present");
    assert_eq!(initial.0.frame_index, 0);
    assert!(player.is_playing());

    // Ticking 85 ms moves into uncached missing frame 1 -> must return error.editor.frame_load_failed
    // AND automatically set is_playing = false (ref. B-004)!
    let err = player
        .tick(85, &session, &timeline)
        .expect_err("missing frame must fail");
    assert_eq!(err.code(), "error.editor.frame_load_failed");
    assert!(
        !player.is_playing(),
        "B-004: PlaybackController must pause immediately on frame load failure"
    );
}

#[test]
fn self_check_report_formats_cli_line_with_lang_and_portable_status() {
    let report = run_self_check_report(true, Language::PtBr).expect("self check report");
    let line = report.summary_line();
    assert!(line.starts_with(&format!(
        "LiteGif {} check OK (lang=",
        litegif_core::VERSION
    )));
    assert!(line.contains("portable=true)"));
}
