use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;

use image::{Rgba, RgbaImage};
use litegif_core::annotations::{AnnotationColor, AnnotationStore};
use litegif_core::export_service::{
    compute_export_signature, ensure_gif_extension, ExportService, CLIPBOARD_STAGE_FILENAME,
    EXPORT_CACHE_FILENAME, EXPORT_CACHE_SIG_FILENAME,
};
use litegif_core::gif_encoder::{
    compute_rgb_mae, duration_ms_to_centisecs, is_cancelled_error, quantize_frame_rgba,
    resample_spans, temp_path_for, GifEncoder, CANCELLED_ERROR_CODE,
};
use litegif_core::i18n::I18nCatalog;
use litegif_core::models::{Language, QualityProfileId};
use litegif_core::profiles::{
    estimate_gif_size_bytes, estimate_timeline_gif_size_bytes, format_file_size, ExportOptions,
    QualityProfile, ALLOWED_FPS_OVERRIDES, ALLOWED_SCALE_OVERRIDES_PCT,
};
use litegif_core::renderer::{
    embedded_font, text_outline_rgba, FrameRenderer, BLACK_HEX, OUTLINE_DARK_RGBA,
    OUTLINE_LIGHT_RGBA,
};
use litegif_core::session::{RecordingSession, SessionManager};
use litegif_core::settings::SettingsStore;
use litegif_core::timeline::TimelineState;

static SANDBOX_SEQ: AtomicU64 = AtomicU64::new(1);

struct TestSandbox {
    root: PathBuf,
}

impl TestSandbox {
    fn new(tag: &str) -> Self {
        let pid = std::process::id();
        let seq = SANDBOX_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = env::temp_dir().join(format!("litegif-qa-h012-{tag}-{pid}-{seq}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create QA sandbox directory");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for TestSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn count_matching_pixels(img: &RgbaImage, target: [u8; 4]) -> usize {
    img.pixels().filter(|px| px.0 == target).count()
}

fn bounding_box_of_changed_pixels(img: &RgbaImage, bg: [u8; 4]) -> Option<(u32, u32, u32, u32)> {
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0_u32;
    let mut max_y = 0_u32;
    let mut any = false;

    for (x, y, px) in img.enumerate_pixels() {
        if px.0 != bg {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            any = true;
        }
    }

    any.then_some((min_x, min_y, max_x, max_y))
}

fn synthesize_reference_ui_frame(width: u32, height: u32, frame_idx: usize) -> RgbaImage {
    let mut img = RgbaImage::new(width, height);
    let modal_visible = frame_idx >= 10;

    for y in 0..height {
        for x in 0..width {
            let rgba = if y < 48 {
                let r = (28 + (x * 78) / width) as u8;
                let g = (56 + (x * 62) / width + (y * 12) / 48) as u8;
                let b = (136 + (x * 84) / width) as u8;
                [r, g, b, 255]
            } else if x < 148 {
                if (88..124).contains(&y) {
                    [37, 99, 235, 255]
                } else {
                    let shade = (18 + (y * 12) / height) as u8;
                    [shade, shade + 6, shade + 18, 255]
                }
            } else {
                let inside_card = (176..604).contains(&x) && (76..344).contains(&y);
                if inside_card {
                    if (178..218).contains(&y) {
                        let grad = ((x - 176) * 140 / 428) as u8;
                        [42 + grad / 2, 118 + grad / 3, 212 - grad / 4, 255]
                    } else if modal_visible && (256..524).contains(&x) && (118..292).contains(&y) {
                        let border = !(259..521).contains(&x) || !(121..289).contains(&y);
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
            img.put_pixel(x, y, Rgba(rgba));
        }
    }

    let cursor_x = (width / 3 + (frame_idx as u32) * 9).min(width.saturating_sub(16));
    let cursor_y = (height / 3 + ((frame_idx as u32) * 3) % 42).min(height.saturating_sub(16));
    for dy in 0..12.min(height.saturating_sub(cursor_y)) {
        for dx in 0..=dy.min(8).min(width.saturating_sub(cursor_x + 1)) {
            img.put_pixel(cursor_x + dx, cursor_y + dy, Rgba([17, 24, 39, 255]));
        }
    }

    let bar_x0 = (width * 3 / 10).min(width.saturating_sub(1));
    let bar_end = (bar_x0 + 8 + (frame_idx as u32) * 17).min(width.saturating_sub(8));
    let bar_y0 = (height * 78 / 100).min(height.saturating_sub(8));
    let bar_y1 = (bar_y0 + 8).min(height);
    for y in bar_y0..bar_y1 {
        for x in bar_x0..bar_end {
            img.put_pixel(x, y, Rgba([34, 197, 94, 255]));
        }
    }

    img
}

fn create_ui_recording(root: &Path, width: u32, height: u32, count: usize) -> RecordingSession {
    let mgr = SessionManager::new(root.join("sessions")).expect("session manager");
    let mut session = mgr.create_session().expect("create session");
    for idx in 0..count {
        let frame = synthesize_reference_ui_frame(width, height, idx);
        session
            .add_frame(&frame, (idx as u64) * 67)
            .expect("append frame");
    }
    session.finalize().expect("finalize session");
    session
}

struct DecodedGifInfo {
    width: u16,
    height: u16,
    global_palette_bytes: usize,
    first_local_palette_bytes: Option<usize>,
    frame_count: usize,
    min_delay_cs: u16,
    total_delay_cs: u32,
}

fn decode_and_verify_gif89a(path: &Path) -> DecodedGifInfo {
    let raw = fs::read(path).expect("read GIF file");
    assert!(raw.starts_with(b"GIF89a"), "must start with GIF89a header");
    assert_eq!(
        raw.last().copied(),
        Some(0x3B),
        "must end with GIF trailer 0x3B"
    );
    assert!(
        raw.windows(11).any(|w| w == b"NETSCAPE2.0"),
        "must include NETSCAPE2.0 infinite repeat extension"
    );

    let file = File::open(path).expect("open GIF file");
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::Indexed);
    let mut decoder = opts.read_info(file).expect("parse GIF89a header");

    let width = decoder.width();
    let height = decoder.height();
    let global_palette_bytes = decoder.global_palette().map_or(0, <[u8]>::len);

    let mut frame_count = 0_usize;
    let mut min_delay_cs = u16::MAX;
    let mut total_delay_cs = 0_u32;
    let mut first_local_palette_bytes = None;

    while let Some(frame) = decoder.read_next_frame().expect("decode GIF89a frame") {
        if frame_count == 0 {
            first_local_palette_bytes = frame.palette.as_ref().map(Vec::len);
        }
        assert_eq!(frame.width, width);
        assert_eq!(frame.height, height);
        assert_eq!(
            frame.buffer.len(),
            usize::from(width) * usize::from(height),
            "indexed pixel buffer must cover full frame dimensions"
        );
        min_delay_cs = min_delay_cs.min(frame.delay);
        total_delay_cs += u32::from(frame.delay);
        frame_count += 1;
    }

    assert!(
        frame_count >= 1,
        "decoded GIF must contain at least 1 frame"
    );
    DecodedGifInfo {
        width,
        height,
        global_palette_bytes,
        first_local_palette_bytes,
        frame_count,
        min_delay_cs,
        total_delay_cs,
    }
}

fn collect_tmp_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_tmp_files_recursive(&path, out);
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.ends_with(".tmp"))
        {
            out.push(path);
        }
    }
}

#[test]
fn test_ct_h012_01_frame_renderer_utf8_contrast_arrow_rect_and_proportional_scaling() {
    let _font = embedded_font().expect("embedded UBUNTU_LIGHT TrueType font must load");

    // Verify high-contrast outline rule across all 6 palette colors
    for color in AnnotationColor::ALL {
        let expected = if color == AnnotationColor::Black {
            OUTLINE_LIGHT_RGBA
        } else {
            OUTLINE_DARK_RGBA
        };
        assert_eq!(text_outline_rgba(color.hex()), expected);
    }
    assert_eq!(text_outline_rgba("  #111827 "), OUTLINE_LIGHT_RGBA);
    assert_eq!(BLACK_HEX, "#111827");

    let renderer = FrameRenderer::with_stroke_width(3.0);
    let mid_bg = [120_u8, 130, 145, 255];

    // 1. UTF-8 multiline text with light/colored fill (#ffffff) -> dark outline (#000000)
    let mut store_white_txt = AnnotationStore::new();
    let txt_white = store_white_txt
        .add_text(
            "Atenção: Versão 0.3!\nExportação rápida",
            AnnotationColor::White.hex(),
            400,
            240,
        )
        .expect("create white UTF-8 text");
    store_white_txt
        .move_by(txt_white.id, -60, -40, 400, 240)
        .expect("position white text");

    let mut canvas_100 = RgbaImage::from_pixel(400, 240, Rgba(mid_bg));
    renderer
        .render_store(&mut canvas_100, (400, 240), &store_white_txt, 0)
        .expect("render white text at 100%");
    assert!(
        count_matching_pixels(&canvas_100, [0xFF, 0xFF, 0xFF, 0xFF]) > 40,
        "UTF-8 white interior glyphs must be rasterized"
    );
    assert!(
        count_matching_pixels(&canvas_100, OUTLINE_DARK_RGBA) > 40,
        "white text must have high-contrast black outline halo"
    );

    // 2. UTF-8 text with Black fill (#111827) -> light outline (#ffffff)
    let mut store_black_txt = AnnotationStore::new();
    store_black_txt
        .add_text(
            "Contraste Ótimo ÇÃÕ",
            AnnotationColor::Black.hex(),
            400,
            240,
        )
        .expect("create black UTF-8 text");
    let mut canvas_black = RgbaImage::from_pixel(400, 240, Rgba(mid_bg));
    renderer
        .render_store(&mut canvas_black, (400, 240), &store_black_txt, 0)
        .expect("render black text");
    assert!(
        count_matching_pixels(&canvas_black, [0x11, 0x18, 0x27, 0xFF]) > 30,
        "black text interior (#111827) must be rasterized"
    );
    assert!(
        count_matching_pixels(&canvas_black, OUTLINE_LIGHT_RGBA) > 30,
        "black text must have high-contrast white outline halo"
    );

    // 3. Hollow rectangle: border pixels drawn, interior center untouched
    let mut store_shapes = AnnotationStore::new();
    let rect = store_shapes
        .add_rect(AnnotationColor::Red.hex(), 400, 240)
        .expect("add rect");
    let rect = store_shapes
        .resize(rect.id, (40, 30, 180, 130), (400, 240))
        .expect("resize rect");

    let mut rect_img = RgbaImage::from_pixel(400, 240, Rgba(mid_bg));
    renderer
        .render_annotation(&mut rect_img, (400, 240), &rect)
        .expect("render hollow rect");
    let red_rgba = [0xEF, 0x44, 0x44, 0xFF];
    assert_eq!(rect_img.get_pixel(40, 30).0, red_rgba, "top-left corner");
    assert_eq!(
        rect_img.get_pixel(180, 130).0,
        red_rgba,
        "bottom-right corner"
    );
    assert_eq!(
        rect_img.get_pixel(110, 80).0,
        mid_bg,
        "hollow rect interior must remain untouched"
    );

    // 4. Directional arrow including inverted resize (ref. B-010: x <= x2, y <= y2 while pointing p1 -> p2)
    let arrow = store_shapes
        .add_arrow(AnnotationColor::Yellow.hex(), 400, 240)
        .expect("add arrow");
    let inverted_arrow = store_shapes
        .resize(arrow.id, (340, 190, 220, 70), (400, 240))
        .expect("invert arrow handles");
    assert!(inverted_arrow.x <= inverted_arrow.x2 && inverted_arrow.y <= inverted_arrow.y2);
    assert_eq!(inverted_arrow.arrow_points(), ((340, 190), (220, 70)));

    let mut arrow_img = RgbaImage::from_pixel(400, 240, Rgba(mid_bg));
    renderer
        .render_annotation(&mut arrow_img, (400, 240), &inverted_arrow)
        .expect("render inverted arrow");
    let yellow_rgba = [0xF5, 0x9E, 0x0B, 0xFF];
    assert!(
        count_matching_pixels(&arrow_img, yellow_rgba) > 80,
        "arrow shaft + triangular head must rasterize yellow pixels"
    );
    // Midpoint (280, 130) along shaft must be colored
    assert_eq!(arrow_img.get_pixel(280, 130).0, yellow_rgba);

    // 5. Proportional scaling across 100% (400x240), 75% (300x180), and 50% (200x120) + temporal filter
    let timed_txt = store_shapes
        .add_text("Visível 100..300ms", AnnotationColor::Green.hex(), 400, 240)
        .expect("add timed text");
    store_shapes
        .set_time_range(timed_txt.id, false, 100, 300)
        .expect("set time window");
    store_shapes
        .set_time_range(rect.id, false, 100, 300)
        .expect("set rect window");
    store_shapes
        .set_time_range(inverted_arrow.id, false, 100, 300)
        .expect("set arrow window");

    // Outside temporal window (t = 50ms): zero pixels altered
    let mut hidden_img = RgbaImage::from_pixel(200, 120, Rgba(mid_bg));
    renderer
        .render_store(&mut hidden_img, (400, 240), &store_shapes, 50)
        .expect("render outside active window");
    assert_eq!(bounding_box_of_changed_pixels(&hidden_img, mid_bg), None);

    // Inside temporal window (t = 200ms) at 100%, 75%, and 50%
    let mut full_img = RgbaImage::from_pixel(400, 240, Rgba(mid_bg));
    let mut scaled_75 = RgbaImage::from_pixel(300, 180, Rgba(mid_bg));
    let mut scaled_50 = RgbaImage::from_pixel(200, 120, Rgba(mid_bg));
    renderer
        .render_store(&mut full_img, (400, 240), &store_shapes, 200)
        .expect("render 100%");
    renderer
        .render_store(&mut scaled_75, (400, 240), &store_shapes, 200)
        .expect("render 75%");
    renderer
        .render_store(&mut scaled_50, (400, 240), &store_shapes, 200)
        .expect("render 50%");

    let bb_100 = bounding_box_of_changed_pixels(&full_img, mid_bg).expect("100% non-empty");
    let bb_75 = bounding_box_of_changed_pixels(&scaled_75, mid_bg).expect("75% non-empty");
    let bb_50 = bounding_box_of_changed_pixels(&scaled_50, mid_bg).expect("50% non-empty");

    // Verify proportional scaling (~0.75 and ~0.50 within rasterization rounding tolerance)
    assert!((bb_75.0 as i32 - (bb_100.0 as f32 * 0.75).round() as i32).abs() <= 3);
    assert!((bb_50.0 as i32 - (bb_100.0 as f32 * 0.50).round() as i32).abs() <= 3);
    assert!((bb_50.2 as i32 - (bb_100.2 as f32 * 0.50).round() as i32).abs() <= 4);
    assert!((bb_50.3 as i32 - (bb_100.3 as f32 * 0.50).round() as i32).abs() <= 4);

    // Boundary safety: zero-sized image or source dimensions must be safe no-ops
    let mut empty_img = RgbaImage::new(0, 0);
    renderer
        .render_store(&mut empty_img, (400, 240), &store_shapes, 200)
        .expect("0x0 image no-op");
    renderer
        .render_store(&mut scaled_50, (0, 0), &store_shapes, 200)
        .expect("0x0 source dims no-op");
}

#[test]
fn test_ct_h012_02_profiles_overrides_validation_min_dimensions_and_estimator() {
    let light = QualityProfile::for_id(QualityProfileId::Light);
    assert_eq!(light.as_str(), "light");
    assert_eq!(QualityProfileId::Light.i18n_key(), "profile.light");
    assert!((light.scale - 0.60).abs() < f32::EPSILON);
    assert_eq!(light.max_width, Some(800));
    assert_eq!(light.fps, 8);
    assert_eq!(light.max_colors, 64);
    assert!(!light.dither);
    assert!((light.dedup_mae_threshold - 2.5).abs() < f32::EPSILON);

    let balanced = QualityProfile::for_id(QualityProfileId::Balanced);
    assert_eq!(balanced.as_str(), "balanced");
    assert_eq!(QualityProfileId::Balanced.i18n_key(), "profile.balanced");
    assert!((balanced.scale - 0.80).abs() < f32::EPSILON);
    assert_eq!(balanced.max_width, Some(1080));
    assert_eq!(balanced.fps, 12);
    assert_eq!(balanced.max_colors, 128);
    assert!(!balanced.dither);
    assert!((balanced.dedup_mae_threshold - 0.8).abs() < f32::EPSILON);

    let high = QualityProfile::for_id(QualityProfileId::High);
    assert_eq!(high.as_str(), "high");
    assert_eq!(QualityProfileId::High.i18n_key(), "profile.high");
    assert!((high.scale - 1.00).abs() < f32::EPSILON);
    assert_eq!(high.max_width, None);
    assert_eq!(high.fps, 15);
    assert_eq!(high.max_colors, 256);
    assert!(high.dither);
    assert!((high.dedup_mae_threshold - 0.0).abs() < f32::EPSILON);

    // Allowed & rejected FPS overrides (5, 8, 10, 12, 15)
    assert_eq!(ALLOWED_FPS_OVERRIDES, [5, 8, 10, 12, 15]);
    for fps in ALLOWED_FPS_OVERRIDES {
        let opts = ExportOptions::with_overrides(QualityProfileId::Balanced, Some(fps), None)
            .expect("allowed FPS override");
        assert_eq!(opts.effective_fps(), fps);
        let resolved = opts.resolve(1280, 720).expect("resolve valid options");
        assert_eq!(resolved.target_fps, fps);
    }
    for invalid_fps in [0_u16, 1, 4, 6, 7, 9, 11, 14, 16, 24, 30, 60] {
        let err = ExportOptions::with_overrides(QualityProfileId::Light, Some(invalid_fps), None)
            .expect_err("must reject invalid FPS");
        assert_eq!(err.code(), "error.profile.invalid_fps");

        let mut mutable_opts = ExportOptions::default();
        let err_mut = mutable_opts
            .set_fps_override(Some(invalid_fps))
            .expect_err("setter must reject invalid FPS");
        assert_eq!(err_mut.code(), "error.profile.invalid_fps");
        assert_eq!(mutable_opts.fps_override, None);
    }

    // Allowed & rejected scale overrides (50%, 75%, 100%)
    assert_eq!(ALLOWED_SCALE_OVERRIDES_PCT, [50, 75, 100]);
    for scale_pct in ALLOWED_SCALE_OVERRIDES_PCT {
        let opts = ExportOptions::with_overrides(QualityProfileId::Light, None, Some(scale_pct))
            .expect("allowed scale override");
        assert_eq!(opts.scale_override_pct, Some(scale_pct));
    }
    for invalid_scale in [0_u8, 10, 49, 60, 80, 99, 101, 150, 200] {
        let err = ExportOptions::with_overrides(QualityProfileId::High, None, Some(invalid_scale))
            .expect_err("must reject invalid scale");
        assert_eq!(err.code(), "error.profile.invalid_scale");

        let mut mutable_opts = ExportOptions::default();
        let err_mut = mutable_opts
            .set_scale_override_pct(Some(invalid_scale))
            .expect_err("setter must reject invalid scale");
        assert_eq!(err_mut.code(), "error.profile.invalid_scale");
        assert_eq!(mutable_opts.scale_override_pct, None);
    }

    // Output dimensions: max_width cap when auto vs direct scaling when overridden + >=16x16 floor
    assert_eq!(
        ExportOptions::new(QualityProfileId::Light).output_dimensions(1920, 1080),
        (800, 450)
    );
    assert_eq!(
        ExportOptions::new(QualityProfileId::Balanced).output_dimensions(1920, 1080),
        (1080, 608)
    );
    assert_eq!(
        ExportOptions::new(QualityProfileId::High).output_dimensions(1920, 1080),
        (1920, 1080)
    );
    assert_eq!(
        ExportOptions::with_overrides(QualityProfileId::Light, None, Some(100))
            .expect("100% override")
            .output_dimensions(1920, 1080),
        (1920, 1080)
    );
    let tiny_50 = ExportOptions::with_overrides(QualityProfileId::Light, None, Some(50))
        .expect("50% override");
    assert_eq!(tiny_50.output_dimensions(20, 20), (16, 16));
    assert_eq!(tiny_50.output_dimensions(40, 20), (32, 16));

    // Fast estimator & timeline estimator RNF-03 ratio
    let sandbox = TestSandbox::new("profiles-est");
    let session = create_ui_recording(sandbox.path(), 640, 400, 12);
    let timeline = TimelineState::new(session.frames());

    let est_light = estimate_timeline_gif_size_bytes(
        &timeline,
        640,
        400,
        &ExportOptions::new(QualityProfileId::Light),
    );
    let est_bal = estimate_timeline_gif_size_bytes(
        &timeline,
        640,
        400,
        &ExportOptions::new(QualityProfileId::Balanced),
    );
    let est_high = estimate_timeline_gif_size_bytes(
        &timeline,
        640,
        400,
        &ExportOptions::new(QualityProfileId::High),
    );
    assert!(est_light > 0 && est_light < est_bal && est_bal < est_high);
    assert!(
        est_light * 2 <= est_high,
        "estimated Light ({est_light}) must be <= 50% of High ({est_high})"
    );
    assert_eq!(
        estimate_gif_size_bytes(640, 400, 0, 0, &ExportOptions::default()),
        0
    );
    assert_eq!(format_file_size(512), "512 B");
    assert_eq!(format_file_size(2048), "2.0 KB");
    assert_eq!(format_file_size(2_097_152), "2.00 MB");

    // 100% i18n parity check for quality/profile keys
    let cat_pt = I18nCatalog::embedded(Language::PtBr).expect("pt-BR catalog");
    let cat_en = I18nCatalog::embedded(Language::En).expect("en catalog");
    for id in [
        QualityProfileId::Light,
        QualityProfileId::Balanced,
        QualityProfileId::High,
    ] {
        let key = id.i18n_key();
        assert!(cat_pt.has_key(key) && cat_en.has_key(key));
        assert_ne!(cat_pt.t(key), cat_en.t(key));
    }
}

#[test]
fn test_ct_h012_03_gif89a_pipeline_rnf03_light_le_50pct_of_high_and_decoded_stream() {
    let sandbox = TestSandbox::new("rnf03-gif89a");
    let session = create_ui_recording(sandbox.path(), 640, 400, 20);

    // Snapshot original PNG bytes to prove non-destructive encoding
    let first_png_path = session.frame_path(0).expect("frame 0 path");
    let first_png_before = fs::read(&first_png_path).expect("read frame 0 before");

    // Non-destructive middle cut on timeline (removes 200ms..334ms)
    let mut timeline = TimelineState::new(session.frames());
    timeline
        .add_cut_range(200, 334)
        .expect("apply middle cut on timeline");
    let expected_effective_ms = timeline.effective_duration_ms();

    // Active UTF-8 Text + Arrow + Rect annotations
    let mut ann_store = AnnotationStore::new();
    ann_store
        .add_text("Demo v0.3 — Leve!", AnnotationColor::White.hex(), 640, 400)
        .expect("add text");
    let arrow = ann_store
        .add_arrow(AnnotationColor::Yellow.hex(), 640, 400)
        .expect("add arrow");
    ann_store
        .move_by(arrow.id, -80, 40, 640, 400)
        .expect("move arrow");
    let rect = ann_store
        .add_rect(AnnotationColor::Red.hex(), 640, 400)
        .expect("add rect");
    ann_store
        .resize(rect.id, (176, 76, 604, 344), (640, 400))
        .expect("resize rect around card");

    // Unit-check Stage 2 resampling, centisec floor, MAE, and palette sizes
    assert_eq!(duration_ms_to_centisecs(0), 2);
    assert_eq!(duration_ms_to_centisecs(12), 2);
    assert_eq!(duration_ms_to_centisecs(125), 13);
    let spans = timeline.active_frame_spans();
    let resampled_8fps = resample_spans(&spans, 8);
    let sum_resampled_ms: u64 = resampled_8fps.iter().map(|f| f.duration_ms).sum();
    assert_eq!(sum_resampled_ms, expected_effective_ms);

    let sample_img = synthesize_reference_ui_frame(160, 100, 3);
    assert!((compute_rgb_mae(&sample_img, &sample_img) - 0.0).abs() < f32::EPSILON);
    let (pal64, idx64) = quantize_frame_rgba(&sample_img, 64, false);
    let (pal128, _) = quantize_frame_rgba(&sample_img, 128, false);
    let (pal256, idx256_dither) = quantize_frame_rgba(&sample_img, 256, true);
    assert_eq!(pal64.len(), 64 * 3);
    assert_eq!(pal128.len(), 128 * 3);
    assert_eq!(pal256.len(), 256 * 3);
    assert_eq!(idx64.len(), 160 * 100);
    assert_eq!(idx256_dither.len(), 160 * 100);

    let encoder = GifEncoder::new();
    let light_path = sandbox.path().join("out_light.gif");
    let balanced_path = sandbox.path().join("out_balanced.gif");
    let high_path = sandbox.path().join("out_high.gif");

    let mut progress_light = Vec::new();
    let stats_light = encoder
        .encode(
            &session,
            &timeline,
            ann_store.items(),
            &ExportOptions::new(QualityProfileId::Light),
            &light_path,
            None,
            |p| progress_light.push(p),
        )
        .expect("encode Light GIF89a");
    assert_eq!(progress_light.first().copied(), Some(0));
    assert_eq!(progress_light.last().copied(), Some(100));

    let stats_balanced = encoder
        .encode(
            &session,
            &timeline,
            ann_store.items(),
            &ExportOptions::new(QualityProfileId::Balanced),
            &balanced_path,
            None,
            |_| {},
        )
        .expect("encode Balanced GIF89a");

    let stats_high = encoder
        .encode(
            &session,
            &timeline,
            ann_store.items(),
            &ExportOptions::new(QualityProfileId::High),
            &high_path,
            None,
            |_| {},
        )
        .expect("encode High GIF89a");

    // RNF-03 mandatory acceptance check: Light <= 50% of High
    assert!(
        stats_light.byte_size < stats_balanced.byte_size
            && stats_balanced.byte_size < stats_high.byte_size,
        "expected monotonic GIF sizes: Light ({}) < Balanced ({}) < High ({})",
        stats_light.byte_size,
        stats_balanced.byte_size,
        stats_high.byte_size
    );
    assert!(
        stats_light.byte_size * 2 <= stats_high.byte_size,
        "RNF-03 violated: Light ({}) must be <= 50% of High ({})",
        stats_light.byte_size,
        stats_high.byte_size
    );

    // Decode all 3 GIF89a streams and verify dimensions, palettes, delays, and duration preservation
    let dec_light = decode_and_verify_gif89a(&light_path);
    let dec_balanced = decode_and_verify_gif89a(&balanced_path);
    let dec_high = decode_and_verify_gif89a(&high_path);

    assert_eq!((dec_light.width, dec_light.height), (384, 240));
    assert_eq!((dec_balanced.width, dec_balanced.height), (512, 320));
    assert_eq!((dec_high.width, dec_high.height), (640, 400));

    assert_eq!(dec_light.global_palette_bytes, 64 * 3);
    assert_eq!(dec_light.first_local_palette_bytes, Some(64 * 3));
    assert_eq!(dec_balanced.global_palette_bytes, 128 * 3);
    assert_eq!(dec_balanced.first_local_palette_bytes, Some(128 * 3));
    assert_eq!(dec_high.global_palette_bytes, 256 * 3);
    assert_eq!(dec_high.first_local_palette_bytes, Some(256 * 3));

    assert_eq!(dec_light.frame_count, stats_light.encoded_frames);
    assert_eq!(dec_high.frame_count, stats_high.encoded_frames);
    assert!(dec_light.frame_count < dec_high.frame_count);
    assert!(dec_light.min_delay_cs >= 2 && dec_high.min_delay_cs >= 2);

    // Total decoded duration in ms (delay_cs * 10) must match effective timeline duration within centisecond rounding
    let light_decoded_ms = i64::from(dec_light.total_delay_cs) * 10;
    let high_decoded_ms = i64::from(dec_high.total_delay_cs) * 10;
    assert!((light_decoded_ms - expected_effective_ms as i64).abs() <= 80);
    assert!((high_decoded_ms - expected_effective_ms as i64).abs() <= 80);

    // Original PNG unmodified and zero .tmp left behind
    assert_eq!(
        fs::read(&first_png_path).expect("read frame 0 after"),
        first_png_before
    );
    let mut leftover_tmps = Vec::new();
    collect_tmp_files_recursive(sandbox.path(), &mut leftover_tmps);
    assert!(
        leftover_tmps.is_empty(),
        "unexpected .tmp files: {leftover_tmps:?}"
    );
}

#[test]
fn test_ct_h012_04_cooperative_cancellation_atomic_bool_cleans_up_tmp_without_residue() {
    let sandbox = TestSandbox::new("cancel-atomic");
    let session = create_ui_recording(sandbox.path(), 640, 400, 16);
    let timeline = TimelineState::new(session.frames());
    let ann_store = AnnotationStore::new();
    let encoder = GifEncoder::new();
    let opts_high = ExportOptions::new(QualityProfileId::High);

    // 1. Pre-cancelled flag before encoding starts
    let pre_cancel = AtomicBool::new(true);
    let pre_out = sandbox.path().join("pre_cancelled.gif");
    let err_pre = encoder
        .encode(
            &session,
            &timeline,
            ann_store.items(),
            &opts_high,
            &pre_out,
            Some(&pre_cancel),
            |_| {},
        )
        .expect_err("pre-cancelled encode must fail immediately");
    assert!(is_cancelled_error(&err_pre));
    assert_eq!(err_pre.code(), CANCELLED_ERROR_CODE);
    assert!(!pre_out.exists());
    assert!(!temp_path_for(&pre_out).exists());

    // 2. Mid-flight cancellation while <output>.tmp is open, preserving an existing valid GIF at output_path
    let existing_out = sandbox.path().join("keep_previous.gif");
    encoder
        .encode(
            &session,
            &timeline,
            ann_store.items(),
            &ExportOptions::new(QualityProfileId::Light),
            &existing_out,
            None,
            |_| {},
        )
        .expect("create initial valid GIF");
    let previous_bytes = fs::read(&existing_out).expect("read previous GIF");

    let mid_cancel = AtomicBool::new(false);
    let mut saw_tmp_during_encode = false;
    let err_mid = encoder
        .encode(
            &session,
            &timeline,
            ann_store.items(),
            &opts_high,
            &existing_out,
            Some(&mid_cancel),
            |pct| {
                if pct > 0 && pct < 100 {
                    if temp_path_for(&existing_out).exists() {
                        saw_tmp_during_encode = true;
                    }
                    mid_cancel.store(true, Ordering::Release);
                }
            },
        )
        .expect_err("mid-flight cancellation must abort");
    assert!(
        saw_tmp_during_encode,
        "must have created .tmp during streaming"
    );
    assert!(is_cancelled_error(&err_mid));
    assert!(
        !temp_path_for(&existing_out).exists(),
        ".tmp file must be closed and deleted on cancellation"
    );
    assert_eq!(
        fs::read(&existing_out).expect("previous GIF intact"),
        previous_bytes,
        "cancelling re-encode must not corrupt existing destination GIF"
    );

    // 3. Cross-thread Arc<AtomicBool> cancellation via encode_with_arc_cancel + ExportService cancellation
    let arc_cancel = Arc::new(AtomicBool::new(false));
    let worker_flag = Arc::clone(&arc_cancel);
    let threaded_out = sandbox.path().join("threaded_cancel.gif");
    let (tx_started, rx_started) = std::sync::mpsc::channel();

    let session_clone = session.clone();
    let timeline_clone = timeline.clone();
    let threaded_out_clone = threaded_out.clone();
    let handle = thread::spawn(move || {
        let enc = GifEncoder::new();
        enc.encode_with_arc_cancel(
            &session_clone,
            &timeline_clone,
            &[],
            &ExportOptions::new(QualityProfileId::High),
            &threaded_out_clone,
            Some(&worker_flag),
            |pct| {
                if pct > 0 {
                    let _ = tx_started.send(());
                    thread::yield_now();
                }
            },
        )
    });

    rx_started
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("worker started encoding");
    arc_cancel.store(true, Ordering::Release);

    let worker_res = handle.join().expect("join encoder thread");
    let err_worker = worker_res.expect_err("threaded encode must cancel");
    assert!(is_cancelled_error(&err_worker));
    assert!(!threaded_out.exists());
    assert!(!temp_path_for(&threaded_out).exists());

    // ExportService cancellation leaves zero .tmp in session dir or destination
    let mut service = ExportService::new();
    let svc_cancel = AtomicBool::new(true);
    let err_svc = service
        .save_gif(
            &session,
            &timeline,
            &[],
            &opts_high,
            &sandbox.path().join("svc_cancelled.gif"),
            None,
            Some(&svc_cancel),
            |_| {},
        )
        .expect_err("cancelled save_gif must abort");
    assert_eq!(err_svc.code(), CANCELLED_ERROR_CODE);

    let mut leftover_tmps = Vec::new();
    collect_tmp_files_recursive(sandbox.path(), &mut leftover_tmps);
    assert!(
        leftover_tmps.is_empty(),
        "unexpected .tmp residue: {leftover_tmps:?}"
    );
}

#[test]
fn test_ct_h012_05_export_service_cache_hit_b012_invalidation_and_clipboard_staging() {
    let sandbox = TestSandbox::new("cache-b012-clip");
    let session = create_ui_recording(sandbox.path(), 320, 200, 8);
    let mut timeline = TimelineState::new(session.frames());
    let mut annotations = AnnotationStore::new();
    let opts_balanced = ExportOptions::new(QualityProfileId::Balanced);

    let sig_initial_a =
        compute_export_signature(&session, &timeline, annotations.items(), &opts_balanced);
    let sig_initial_b =
        compute_export_signature(&session, &timeline, annotations.items(), &opts_balanced);
    assert_eq!(sig_initial_a, sig_initial_b);
    assert_eq!(
        sig_initial_a.len(),
        32,
        "128-bit hex signature must be 32 hex chars"
    );

    let mut service = ExportService::new();

    // 1st generation: cache miss
    let art_gen = service
        .generate_or_reuse(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            None,
            |_| {},
        )
        .expect("initial generate_or_reuse");
    assert!(!art_gen.cache_hit);
    assert_eq!(service.generation_count(), 1);
    assert_eq!(art_gen.path, session.root_dir().join(EXPORT_CACHE_FILENAME));
    assert!(session.root_dir().join(EXPORT_CACHE_SIG_FILENAME).is_file());

    // 2nd call via stage_clipboard_gif with identical inputs: cache HIT!
    let staged = service
        .stage_clipboard_gif(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            None,
            |_| {},
        )
        .expect("stage clipboard GIF");
    assert!(staged.cache_hit);
    assert_eq!(service.generation_count(), 1);
    assert_eq!(
        staged.path,
        session.root_dir().join(CLIPBOARD_STAGE_FILENAME)
    );
    assert_eq!(staged.byte_size, art_gen.byte_size);
    let _ = decode_and_verify_gif89a(&staged.path);

    // 3rd call from a fresh ExportService instance (in-memory sig empty -> disk .sig + GIF89a header hit)
    let mut fresh_service = ExportService::new();
    let disk_hit = fresh_service
        .generate_or_reuse(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            None,
            |_| {},
        )
        .expect("disk signature cache hit");
    assert!(disk_hit.cache_hit);
    assert_eq!(fresh_service.generation_count(), 0);

    // B-012 regression: editing timeline trim invalidates signature and forces regeneration
    timeline
        .set_trim(67, timeline.raw_duration_ms())
        .expect("trim start");
    let art_after_trim = service
        .generate_or_reuse(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            None,
            |_| {},
        )
        .expect("re-generate after trim");
    assert!(!art_after_trim.cache_hit);
    assert_eq!(service.generation_count(), 2);
    assert_ne!(art_after_trim.signature, art_gen.signature);

    // B-012 regression: adding a middle cut invalidates signature
    timeline.add_cut_range(200, 300).expect("cut middle");
    let art_after_cut = service
        .generate_or_reuse(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            None,
            |_| {},
        )
        .expect("re-generate after cut");
    assert!(!art_after_cut.cache_hit);
    assert_eq!(service.generation_count(), 3);
    assert_ne!(art_after_cut.signature, art_after_trim.signature);

    // B-012 regression: adding/moving an annotation invalidates signature
    let ann = annotations
        .add_text("Novo aviso", AnnotationColor::Red.hex(), 320, 200)
        .expect("add annotation");
    let art_after_ann = service
        .generate_or_reuse(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            None,
            |_| {},
        )
        .expect("re-generate after annotation");
    assert!(!art_after_ann.cache_hit);
    assert_eq!(service.generation_count(), 4);
    assert_ne!(art_after_ann.signature, art_after_cut.signature);

    annotations
        .move_by(ann.id, 15, -10, 320, 200)
        .expect("move annotation");
    let art_after_move = service
        .generate_or_reuse(
            &session,
            &timeline,
            annotations.items(),
            &opts_balanced,
            None,
            |_| {},
        )
        .expect("re-generate after annotation move");
    assert!(!art_after_move.cache_hit);
    assert_eq!(service.generation_count(), 5);
    assert_ne!(art_after_move.signature, art_after_ann.signature);

    // B-012 regression: changing profile or FPS/scale override invalidates signature
    let opts_light_10fps = ExportOptions::with_overrides(QualityProfileId::Light, Some(10), None)
        .expect("light 10fps");
    let art_after_profile = service
        .generate_or_reuse(
            &session,
            &timeline,
            annotations.items(),
            &opts_light_10fps,
            None,
            |_| {},
        )
        .expect("re-generate after profile change");
    assert!(!art_after_profile.cache_hit);
    assert_eq!(service.generation_count(), 6);

    // Corrupted cached file on disk (invalid GIF89a header despite matching signature) must force rebuild
    fs::write(
        &art_after_profile.path,
        b"NOT_A_VALID_GIF89A_STREAM_PAYLOAD",
    )
    .expect("corrupt export_cache.gif");
    let art_recovered = service
        .generate_or_reuse(
            &session,
            &timeline,
            annotations.items(),
            &opts_light_10fps,
            None,
            |_| {},
        )
        .expect("recover from corrupted cache file");
    assert!(
        !art_recovered.cache_hit,
        "corrupted cache header must force regeneration"
    );
    assert_eq!(service.generation_count(), 7);
    let _ = decode_and_verify_gif89a(&art_recovered.path);
}

#[test]
fn test_ct_h012_06_b014_dotted_filenames_b015_save_failures_settings_and_i18n_parity() {
    let sandbox = TestSandbox::new("b014-b015-i18n");
    let session = create_ui_recording(sandbox.path(), 320, 200, 6);
    let timeline = TimelineState::new(session.frames());
    let annotations = AnnotationStore::new();
    let mut service = ExportService::new();
    let opts_light = ExportOptions::new(QualityProfileId::Light);

    // Portable SettingsStore isolation
    let portable_cfg = sandbox
        .path()
        .join("portable_app")
        .join("data")
        .join("config.json");
    let settings_store = SettingsStore::from_file(portable_cfg.clone(), true);
    let mut settings = settings_store.load_or_default(Language::PtBr);

    // B-014: Dotted filenames without .gif and dotted parent directories + case-insensitive .GIF/.GiF
    let dotted_dir = sandbox.path().join("entrega.rc1");
    let saved_demo = service
        .save_gif(
            &session,
            &timeline,
            annotations.items(),
            &opts_light,
            &dotted_dir.join("demo.v1"),
            Some((&settings_store, &mut settings)),
            None,
            |_| {},
        )
        .expect("save demo.v1");
    assert_eq!(saved_demo.path, dotted_dir.join("demo.v1.gif"));
    assert!(saved_demo.path.is_file());
    assert!(
        !dotted_dir.join("demo.gif").exists(),
        "B-014 regression: must never strip .v1 into demo.gif"
    );
    let _ = decode_and_verify_gif89a(&saved_demo.path);

    // Verify portable settings persisted last_save_dir & last_profile
    let reloaded = settings_store.load_or_default(Language::En);
    assert_eq!(reloaded.last_profile, QualityProfileId::Light);
    assert_eq!(reloaded.last_save_dir, dotted_dir.to_string_lossy());

    let saved_multi_dots = service
        .save_gif(
            &session,
            &timeline,
            annotations.items(),
            &opts_light,
            &dotted_dir.join("relatorio.2026.final"),
            None,
            None,
            |_| {},
        )
        .expect("save relatorio.2026.final");
    assert!(saved_multi_dots.cache_hit);
    assert_eq!(
        saved_multi_dots.path,
        dotted_dir.join("relatorio.2026.final.gif")
    );
    assert!(saved_multi_dots.path.is_file());

    for existing_ext_name in ["clip.gif", "UPPER.GIF", "Mixed.Case.GiF"] {
        let target = dotted_dir.join(existing_ext_name);
        assert_eq!(ensure_gif_extension(&target), target);
        let saved = service
            .save_gif(
                &session,
                &timeline,
                annotations.items(),
                &opts_light,
                &target,
                None,
                None,
                |_| {},
            )
            .expect("save with existing gif extension");
        assert_eq!(saved.path, target);
        assert!(saved.path.is_file());
    }

    // B-015: Destination failures must return error.save.failed cleanly without panic or .tmp residue
    let err_empty = service
        .save_gif(
            &session,
            &timeline,
            annotations.items(),
            &opts_light,
            Path::new(""),
            None,
            None,
            |_| {},
        )
        .expect_err("empty destination must fail");
    assert_eq!(err_empty.code(), "error.save.failed");

    let existing_dir_named_gif = sandbox.path().join("folder_named.gif");
    fs::create_dir_all(&existing_dir_named_gif).expect("create dir named .gif");
    let err_is_dir = service
        .save_gif(
            &session,
            &timeline,
            annotations.items(),
            &opts_light,
            &existing_dir_named_gif,
            None,
            None,
            |_| {},
        )
        .expect_err("directory destination must fail");
    assert_eq!(err_is_dir.code(), "error.save.failed");

    let blocker_file = sandbox.path().join("regular_blocker_file");
    fs::write(&blocker_file, b"not a directory").expect("create blocker file");
    let err_parent_file = service
        .save_gif(
            &session,
            &timeline,
            annotations.items(),
            &opts_light,
            &blocker_file.join("out.v2"),
            None,
            None,
            |_| {},
        )
        .expect_err("parent-is-file destination must fail");
    assert_eq!(err_parent_file.code(), "error.save.failed");

    let err_nested_parent_file = service
        .save_gif(
            &session,
            &timeline,
            annotations.items(),
            &opts_light,
            &blocker_file.join("nested").join("out.gif"),
            None,
            None,
            |_| {},
        )
        .expect_err("nested mkdir under regular file must fail");
    assert_eq!(err_nested_parent_file.code(), "error.save.failed");

    // Empty timeline must fail with error.timeline.empty
    let empty_timeline = TimelineState::new(&[]);
    let err_empty_tl = service
        .save_gif(
            &session,
            &empty_timeline,
            annotations.items(),
            &opts_light,
            &dotted_dir.join("never.gif"),
            None,
            None,
            |_| {},
        )
        .expect_err("empty timeline must fail");
    assert_eq!(err_empty_tl.code(), "error.timeline.empty");

    // 100% PT-BR / EN i18n parity & placeholder formatting for all H-012 domain/UI keys
    let cat_pt = I18nCatalog::embedded(Language::PtBr).expect("pt-BR catalog");
    let cat_en = I18nCatalog::embedded(Language::En).expect("en catalog");
    cat_pt.validate_parity().expect("100% catalog parity");

    for key in [
        "profile.light",
        "profile.balanced",
        "profile.high",
        "editor.quality.section",
        "editor.quality.size_estimated",
        "editor.quality.size_generated",
        "editor.quality.generating",
        "editor.quality.cancelled",
        "editor.export.saved",
        "editor.export.copied",
        "error.save.failed",
        "error.clipboard.failed",
        "error.timeline.empty",
        "error.recording.empty",
    ] {
        assert!(
            cat_pt.has_key(key) && cat_en.has_key(key),
            "missing key {key}"
        );
        assert!(!cat_pt.t(key).trim().is_empty());
        assert!(!cat_en.t(key).trim().is_empty());
        assert_ne!(cat_pt.t(key), key);
        assert_ne!(cat_en.t(key), key);
    }

    let msg_pt = cat_pt.tf(err_parent_file.code(), &[("reason", "acesso negado")]);
    let msg_en = cat_en.tf(err_parent_file.code(), &[("reason", "access denied")]);
    assert!(msg_pt.contains("acesso negado") && !msg_pt.contains("{reason}"));
    assert!(msg_en.contains("access denied") && !msg_en.contains("{reason}"));

    let mut leftover_tmps = Vec::new();
    collect_tmp_files_recursive(sandbox.path(), &mut leftover_tmps);
    assert!(
        leftover_tmps.is_empty(),
        "unexpected .tmp files: {leftover_tmps:?}"
    );
}
