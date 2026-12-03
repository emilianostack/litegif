use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;

use image::{Rgba, RgbaImage};
use litegif_core::annotations::{AnnotationColor, AnnotationStore};
use litegif_core::gif_encoder::{
    compute_rgb_mae, duration_ms_to_centisecs, is_cancelled_error, quantize_frame_rgba,
    resample_spans, temp_path_for, GifEncoder, CANCELLED_ERROR_CODE,
};
use litegif_core::models::QualityProfileId;
use litegif_core::profiles::ExportOptions;
use litegif_core::session::{RecordingSession, SessionManager};
use litegif_core::timeline::TimelineState;

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_test_dir(tag: &str) -> PathBuf {
    let pid = std::process::id();
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = env::temp_dir().join(format!("litegif-gifenc-{tag}-{pid}-{seq}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create test dir");
    dir
}

/// Synthesizes a realistic modern desktop UI frame (`640x400`) with a gradient top header,
/// dark navigation sidebar, content cards, subtle animated progress/cursor motion per frame,
/// and a state transition halfway through the recording.
fn synthesize_ui_frame(width: u32, height: u32, frame_idx: usize) -> RgbaImage {
    let mut img = RgbaImage::new(width, height);
    let modal_open = frame_idx >= 10;

    for y in 0..height {
        for x in 0..width {
            let px = if y < 48 {
                // Smooth horizontal gradient header bar
                let r = (30 + (x * 75) / width) as u8;
                let g = (58 + (x * 60) / width + (y * 12) / 48) as u8;
                let b = (138 + (x * 80) / width) as u8;
                [r, g, b, 255]
            } else if x < 150 {
                // Left sidebar with subtle vertical shading and active menu item
                if (90..126).contains(&y) {
                    [37, 99, 235, 255]
                } else {
                    let shade = (18 + (y * 12) / height) as u8;
                    [shade, shade + 6, shade + 18, 255]
                }
            } else {
                // Main workspace area with subtle card and gradient chart band
                let in_card = (180..600).contains(&x) && (80..340).contains(&y);
                if in_card {
                    if (180..220).contains(&y) {
                        let grad = ((x - 180) * 140 / 420) as u8;
                        [40 + grad / 2, 120 + grad / 3, 210 - grad / 4, 255]
                    } else if modal_open && (260..520).contains(&x) && (120..290).contains(&y) {
                        // Modal dialog appearing in the second half of the demo
                        let border = !(263..517).contains(&x) || !(123..287).contains(&y);
                        if border {
                            [59, 130, 246, 255]
                        } else {
                            [255, 255, 255, 255]
                        }
                    } else {
                        [248, 250, 252, 255]
                    }
                } else {
                    [226, 232, 240, 255]
                }
            };
            img.put_pixel(x, y, Rgba(px));
        }
    }

    // Animated cursor (12x12) moving slightly each frame so consecutive MAE is ~0.3..1.4 (> 0.0, <= 2.5)
    let cursor_x = (220 + (frame_idx as u32) * 8).min(width - 16);
    let cursor_y = (140 + ((frame_idx as u32) * 3) % 40).min(height - 16);
    for dy in 0..12 {
        for dx in 0..=dy.min(8) {
            img.put_pixel(cursor_x + dx, cursor_y + dy, Rgba([17, 24, 39, 255]));
        }
    }

    // Subtle animated progress bar at the bottom of the card
    let prog_end = (200 + (frame_idx as u32) * 18).min(580);
    for y in 310..318 {
        for x in 200..prog_end {
            img.put_pixel(x, y, Rgba([34, 197, 94, 255]));
        }
    }

    img
}

fn build_realistic_ui_session(
    root: &Path,
    frame_count: usize,
) -> (SessionManager, RecordingSession) {
    let mgr = SessionManager::new(root.join("temp_sessions")).expect("session manager");
    let mut session = mgr.create_session().expect("create session");
    for idx in 0..frame_count {
        let frame = synthesize_ui_frame(640, 400, idx);
        session
            .add_frame(&frame, (idx as u64) * 67)
            .expect("add frame");
    }
    session.finalize().expect("finalize session");
    (mgr, session)
}

struct DecodedGifSummary {
    width: u16,
    height: u16,
    global_palette_len: usize,
    first_local_palette_len: Option<usize>,
    frame_count: usize,
    total_delay_cs: u32,
}

fn inspect_gif_file(path: &Path) -> DecodedGifSummary {
    let raw = fs::read(path).expect("read gif bytes");
    assert!(raw.starts_with(b"GIF89a"), "must start with GIF89a header");
    assert!(
        raw.windows(11).any(|w| w == b"NETSCAPE2.0"),
        "GIF89a must embed NETSCAPE2.0 infinite loop application extension"
    );

    let file = File::open(path).expect("open gif");
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::Indexed);
    let mut decoder = opts.read_info(file).expect("valid GIF89a stream");

    let width = decoder.width();
    let height = decoder.height();
    let global_palette_len = decoder.global_palette().map_or(0, <[u8]>::len);

    let mut frame_count = 0_usize;
    let mut total_delay_cs = 0_u32;
    let mut first_local_palette_len = None;

    while let Some(frame) = decoder.read_next_frame().expect("decode gif frame") {
        if frame_count == 0 {
            first_local_palette_len = frame.palette.as_ref().map(Vec::len);
        }
        frame_count += 1;
        total_delay_cs += u32::from(frame.delay);
    }

    DecodedGifSummary {
        width,
        height,
        global_palette_len,
        first_local_palette_len,
        frame_count,
        total_delay_cs,
    }
}

#[test]
fn light_profile_produces_valid_gif89a_at_or_below_50_percent_of_high_rnf03() {
    let root = unique_test_dir("rnf03");
    let (_mgr, session) = build_realistic_ui_session(&root, 18);
    let timeline = TimelineState::new(session.frames());

    let mut ann_store = AnnotationStore::new();
    ann_store
        .add_rect(AnnotationColor::Red.hex(), 640, 400)
        .expect("rect");
    ann_store
        .add_arrow(AnnotationColor::Yellow.hex(), 640, 400)
        .expect("arrow");
    ann_store
        .add_text(
            "Demonstração RNF-03",
            AnnotationColor::White.hex(),
            640,
            400,
        )
        .expect("text");

    let encoder = GifEncoder::new();
    let light_path = root.join("out_light.gif");
    let balanced_path = root.join("out_balanced.gif");
    let high_path = root.join("out_high.gif");

    let mut light_progress = Vec::new();
    let light_stats = encoder
        .encode(
            &session,
            &timeline,
            ann_store.items(),
            &ExportOptions::new(QualityProfileId::Light),
            &light_path,
            None,
            |pct| light_progress.push(pct),
        )
        .expect("encode Light");

    let balanced_stats = encoder
        .encode(
            &session,
            &timeline,
            ann_store.items(),
            &ExportOptions::new(QualityProfileId::Balanced),
            &balanced_path,
            None,
            |_| {},
        )
        .expect("encode Balanced");

    let high_stats = encoder
        .encode(
            &session,
            &timeline,
            ann_store.items(),
            &ExportOptions::new(QualityProfileId::High),
            &high_path,
            None,
            |_| {},
        )
        .expect("encode High");

    assert_eq!(light_progress.first().copied(), Some(0));
    assert_eq!(light_progress.last().copied(), Some(100));

    let light_info = inspect_gif_file(&light_path);
    let balanced_info = inspect_gif_file(&balanced_path);
    let high_info = inspect_gif_file(&high_path);

    // Exact palette sizes (64, 128, 256 colors -> 192, 384, 768 RGB bytes)
    assert_eq!(light_info.width, 384);
    assert_eq!(light_info.height, 240);
    assert_eq!(light_info.global_palette_len, 64 * 3);
    assert_eq!(light_info.first_local_palette_len, Some(64 * 3));

    assert_eq!(balanced_info.width, 512);
    assert_eq!(balanced_info.height, 320);
    assert_eq!(balanced_info.global_palette_len, 128 * 3);
    assert_eq!(balanced_info.first_local_palette_len, Some(128 * 3));

    assert_eq!(high_info.width, 640);
    assert_eq!(high_info.height, 400);
    assert_eq!(high_info.global_palette_len, 256 * 3);
    assert_eq!(high_info.first_local_palette_len, Some(256 * 3));

    // Duration preservation across resampling + MAE deduplication (within centisecond rounding)
    let diff_cs = light_info.total_delay_cs.abs_diff(high_info.total_delay_cs);
    assert!(
        diff_cs <= 6,
        "Light ({} cs) and High ({} cs) must preserve equivalent playback duration",
        light_info.total_delay_cs,
        high_info.total_delay_cs
    );

    // RNF-03: Light GIF size <= 50% of High GIF size!
    assert!(
        light_stats.byte_size < balanced_stats.byte_size,
        "Light ({}) should be smaller than Balanced ({})",
        light_stats.byte_size,
        balanced_stats.byte_size
    );
    assert!(
        light_stats.byte_size * 2 <= high_stats.byte_size,
        "RNF-03 violated: Light ({} B) must be <= 50% of High ({} B)",
        light_stats.byte_size,
        high_stats.byte_size
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cancellation_aborts_immediately_and_removes_partial_tmp_without_corrupt_artifacts() {
    let root = unique_test_dir("cancel");
    let (_mgr, session) = build_realistic_ui_session(&root, 12);
    let timeline = TimelineState::new(session.frames());
    let encoder = GifEncoder::new();

    // Case 1: Pre-cancelled before start
    let pre_cancel = AtomicBool::new(true);
    let pre_out = root.join("precancelled.gif");
    let err = encoder
        .encode(
            &session,
            &timeline,
            &[],
            &ExportOptions::new(QualityProfileId::High),
            &pre_out,
            Some(&pre_cancel),
            |_| {},
        )
        .expect_err("must cancel immediately");
    assert!(is_cancelled_error(&err));
    assert_eq!(err.code(), CANCELLED_ERROR_CODE);
    assert!(!pre_out.exists());
    assert!(!temp_path_for(&pre_out).exists());

    // Case 2: Mid-flight cancellation once <output>.tmp genuinely exists on disk
    let mid_cancel = AtomicBool::new(false);
    let mid_out = root.join("midcancelled.gif");
    let mid_tmp = temp_path_for(&mid_out);
    let mut saw_tmp_on_disk = false;

    let mid_err = encoder
        .encode(
            &session,
            &timeline,
            &[],
            &ExportOptions::new(QualityProfileId::High),
            &mid_out,
            Some(&mid_cancel),
            |pct| {
                if pct >= 20 {
                    if mid_tmp.exists() {
                        saw_tmp_on_disk = true;
                    }
                    mid_cancel.store(true, Ordering::Release);
                }
            },
        )
        .expect_err("must cancel mid-encoding");

    assert!(
        saw_tmp_on_disk,
        "expected <output>.tmp to exist on disk during mid-encoding progress"
    );
    assert!(is_cancelled_error(&mid_err));
    assert!(!mid_out.exists(), "cancelled output GIF must not exist");
    assert!(
        !mid_tmp.exists(),
        "partial <output>.tmp MUST be removed immediately upon cancellation"
    );

    // Case 3: Multi-threaded cancellation via Arc<AtomicBool>
    let arc_cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&arc_cancel);
    let thread_out = root.join("thread_cancelled.gif");
    let thread_out_clone = thread_out.clone();
    let session_clone = session.clone();
    let timeline_clone = timeline.clone();

    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let handle = thread::spawn(move || {
        let enc = GifEncoder::new();
        enc.encode_with_arc_cancel(
            &session_clone,
            &timeline_clone,
            &[],
            &ExportOptions::new(QualityProfileId::High),
            &thread_out_clone,
            Some(&worker_cancel),
            move |pct| {
                if pct > 0 {
                    let _ = started_tx.send(pct);
                    // Yield slightly so coordinator thread flips Arc<AtomicBool> deterministically
                    thread::yield_now();
                }
            },
        )
    });

    started_rx
        .recv()
        .expect("worker should report initial frame progress");
    arc_cancel.store(true, Ordering::Release);

    let worker_res = handle.join().expect("worker thread must not panic");
    let thread_err = worker_res.expect_err("worker should stop with cancellation error");
    assert!(is_cancelled_error(&thread_err));
    assert!(!thread_out.exists());
    assert!(!temp_path_for(&thread_out).exists());

    // Confirm zero leftover .tmp files anywhere in root
    let leftover_tmps: Vec<_> = fs::read_dir(&root)
        .expect("read dir")
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftover_tmps.is_empty(), "zero .tmp artifacts allowed");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn timeline_cuts_empty_timeline_mae_dedup_and_dither_stages_work_accurately() {
    let root = unique_test_dir("stages");
    let mgr = SessionManager::new(root.join("sessions")).expect("mgr");
    let mut session = mgr.create_session().expect("session");

    // 6 static identical frames (6 * 100ms = 600ms) -> MAE == 0.0 -> collapses to 1 encoded frame with 60cs delay!
    let solid = RgbaImage::from_pixel(64, 48, Rgba([40, 80, 160, 255]));
    for i in 0..6_u64 {
        session.add_frame(&solid, i * 100).expect("add solid frame");
    }
    session.finalize().expect("finalize");

    // Empty timeline must fail with error.timeline.empty
    let empty_tl = TimelineState::new(&[]);
    let empty_err = GifEncoder::new()
        .encode(
            &session,
            &empty_tl,
            &[],
            &ExportOptions::default(),
            &root.join("never.gif"),
            None,
            |_| {},
        )
        .expect_err("empty timeline must fail");
    assert_eq!(empty_err.code(), "error.timeline.empty");

    // Cut 200ms out of the middle of our 6-frame session -> remaining duration should be ~400ms (6*100 - 200 + last 67 = 367ms -> 37 cs)
    let mut tl = TimelineState::new(session.frames());
    let raw_dur = tl.raw_duration_ms();
    tl.add_cut_range(100, 300).expect("middle cut");
    assert_eq!(tl.effective_duration_ms(), raw_dur - 200);

    let dedup_gif = root.join("dedup.gif");
    let stats = GifEncoder::new()
        .encode(
            &session,
            &tl,
            &[],
            &ExportOptions::new(QualityProfileId::High),
            &dedup_gif,
            None,
            |_| {},
        )
        .expect("encode deduplicated static session");
    assert_eq!(
        stats.encoded_frames, 1,
        "identical static frames must deduplicate into 1 frame summing durations"
    );
    let info = inspect_gif_file(&dedup_gif);
    assert_eq!(info.frame_count, 1);
    assert_eq!(
        info.total_delay_cs,
        u32::from(duration_ms_to_centisecs(tl.effective_duration_ms()))
    );

    // Stage 2 resampling preserves total duration
    let resampled = resample_spans(&tl.active_frame_spans(), 5);
    let sum_resampled: u64 = resampled.iter().map(|s| s.duration_ms).sum();
    assert_eq!(sum_resampled, tl.effective_duration_ms());

    // Stage 5 MAE helper check
    let mut slightly_different = solid.clone();
    for px in slightly_different.pixels_mut() {
        px.0[0] = px.0[0].saturating_add(3);
    }
    let mae = compute_rgb_mae(&solid, &slightly_different);
    assert!((mae - 1.0).abs() < 0.01, "expected MAE=1.0, got {mae}");

    // Stage 6 quantization: Floyd-Steinberg vs non-dithered on smooth gradient
    let mut gradient = RgbaImage::new(128, 32);
    for y in 0..32 {
        for x in 0..128 {
            let v = (x * 2) as u8;
            gradient.put_pixel(x, y, Rgba([v, v / 2, 255 - v, 255]));
        }
    }
    let (pal_flat, idx_flat) = quantize_frame_rgba(&gradient, 64, false);
    let (pal_dither, idx_dither) = quantize_frame_rgba(&gradient, 64, true);
    assert_eq!(pal_flat.len(), 64 * 3);
    assert_eq!(pal_dither.len(), 64 * 3);
    assert!(idx_flat.iter().all(|&i| i < 64));
    assert!(idx_dither.iter().all(|&i| i < 64));

    // Non-dithered gradient has fewer horizontal index transitions than Floyd-Steinberg dithered
    let transitions_flat = idx_flat.windows(2).filter(|w| w[0] != w[1]).count();
    let transitions_dither = idx_dither.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(
        transitions_flat < transitions_dither,
        "non-dithered ({transitions_flat}) must preserve longer LZW runs than Floyd-Steinberg ({transitions_dither})"
    );

    let _ = fs::remove_dir_all(&root);
}
