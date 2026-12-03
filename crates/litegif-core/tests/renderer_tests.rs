use image::{Rgba, RgbaImage};
use litegif_core::annotations::{AnnotationColor, AnnotationStore};
use litegif_core::renderer::{
    embedded_font, text_outline_rgba, FrameRenderer, OUTLINE_DARK_RGBA, OUTLINE_LIGHT_RGBA,
};

#[test]
fn renders_hollow_rect_at_original_and_scaled_resolutions_and_clamps_bounds() {
    let bg = [30, 41, 59, 255];
    let mut store = AnnotationStore::new();
    let rect = store
        .add_rect(AnnotationColor::Red.hex(), 200, 120)
        .expect("add rect");
    let rect = store
        .resize(rect.id, (20, 20, 180, 100), (200, 120))
        .expect("resize rect");

    let renderer = FrameRenderer::new();

    // 1. Original resolution (200x120)
    let mut canvas_orig = RgbaImage::from_pixel(200, 120, Rgba(bg));
    renderer
        .render_store(&mut canvas_orig, (200, 120), &store, 0)
        .expect("render original");

    let red = AnnotationColor::Red.rgba();
    assert_eq!(
        canvas_orig.get_pixel(20, 20).0,
        red,
        "top-left corner painted"
    );
    assert_eq!(
        canvas_orig.get_pixel(180, 100).0,
        red,
        "bottom-right corner painted"
    );
    assert_eq!(
        canvas_orig.get_pixel(100, 60).0,
        bg,
        "interior of hollow rectangle must remain untouched"
    );

    // 2. Scaled resolution (50% -> 100x60): border at (10, 10)..(90, 50)
    let mut canvas_half = RgbaImage::from_pixel(100, 60, Rgba(bg));
    renderer
        .render_store(&mut canvas_half, (200, 120), &store, 0)
        .expect("render scaled");
    assert_eq!(canvas_half.get_pixel(10, 10).0, red);
    assert_eq!(canvas_half.get_pixel(90, 50).0, red);
    assert_eq!(canvas_half.get_pixel(50, 30).0, bg);

    // 3. Out-of-bounds / edge coordinates clamp cleanly without panic
    let mut out_of_bounds = rect;
    out_of_bounds.x = -50;
    out_of_bounds.y = -30;
    out_of_bounds.x2 = 500;
    out_of_bounds.y2 = 400;
    let mut small_canvas = RgbaImage::from_pixel(32, 24, Rgba(bg));
    renderer
        .render_annotation(&mut small_canvas, (200, 120), &out_of_bounds)
        .expect("clamped rect render must never panic");
    assert_eq!(small_canvas.get_pixel(0, 0).0, red);
    assert_eq!(small_canvas.get_pixel(31, 23).0, red);
}

#[test]
fn renders_directional_arrow_with_filled_proportional_head_and_flips() {
    let bg = [15, 23, 42, 255];
    let green = AnnotationColor::Green.rgba();
    let mut store = AnnotationStore::new();
    let arrow = store
        .add_arrow(AnnotationColor::Green.hex(), 240, 120)
        .expect("add arrow");
    // Horizontal arrow pointing left-to-right: (30, 60) -> (210, 60)
    let arrow = store
        .resize(arrow.id, (30, 60, 210, 60), (240, 120))
        .expect("resize arrow");
    assert_eq!(arrow.arrow_points(), ((30, 60), (210, 60)));

    let renderer = FrameRenderer::new();
    let mut img = RgbaImage::from_pixel(240, 120, Rgba(bg));
    renderer
        .render_annotation(&mut img, (240, 120), &arrow)
        .expect("render arrow");

    // Measure vertical span near shaft start (x=50) vs near arrowhead base (x=200)
    let tail_height = (0..120)
        .filter(|&y| img.get_pixel(50, y).0 == green)
        .count();
    let head_height = (0..120)
        .filter(|&y| img.get_pixel(200, y).0 == green)
        .count();

    assert!(tail_height >= 2, "shaft should be rendered at x=50");
    assert!(
        head_height > tail_height + 4,
        "arrowhead ({head_height}px) must be wider than shaft ({tail_height}px)"
    );

    // Reversed arrow (210, 60) -> (30, 60) flips arrowhead to the left side
    let reversed = store
        .resize(arrow.id, (210, 60, 30, 60), (240, 120))
        .expect("reverse arrow");
    let mut img_rev = RgbaImage::from_pixel(240, 120, Rgba(bg));
    renderer
        .render_annotation(&mut img_rev, (240, 120), &reversed)
        .expect("render reversed arrow");

    let left_head_height = (0..120)
        .filter(|&y| img_rev.get_pixel(40, y).0 == green)
        .count();
    let right_tail_height = (0..120)
        .filter(|&y| img_rev.get_pixel(190, y).0 == green)
        .count();
    assert!(
        left_head_height > right_tail_height + 4,
        "flipped arrow must place triangular head near p2 on the left"
    );
}

#[test]
fn renders_utf8_multiline_text_with_embedded_font_and_high_contrast_outline() {
    assert!(embedded_font().is_ok(), "UBUNTU_LIGHT must load cleanly");

    for color in AnnotationColor::ALL {
        let expected_outline = if color == AnnotationColor::Black {
            OUTLINE_LIGHT_RGBA
        } else {
            OUTLINE_DARK_RGBA
        };
        assert_eq!(text_outline_rgba(color.hex()), expected_outline);
    }

    let renderer = FrameRenderer::new();

    // 1. White text on pure white background: dark (#000000) outline guarantees visibility
    let mut store = AnnotationStore::new();
    let white_ann = store
        .add_text(
            "Atenção: exportação ágil!\nLinha 2 — ÇÃÕÉ",
            "#ffffff",
            360,
            180,
        )
        .expect("add utf8 multiline text");
    let white_ann = store
        .resize(white_ann.id, (20, 20, 340, 140), (360, 180))
        .expect("resize text box");

    let mut white_canvas = RgbaImage::from_pixel(360, 180, Rgba([255, 255, 255, 255]));
    renderer
        .render_annotation(&mut white_canvas, (360, 180), &white_ann)
        .expect("render white text");

    let dark_outline_pixels = white_canvas
        .pixels()
        .filter(|px| px.0 == OUTLINE_DARK_RGBA)
        .count();
    assert!(
        dark_outline_pixels > 100,
        "white text on white background must draw dark #000000 outline pixels (got {dark_outline_pixels})"
    );

    // Check multiline layout: non-white pixels exist on both line 1 band and line 2 band
    let line1_ink = (20..75)
        .flat_map(|y| (20..340).map(move |x| (x, y)))
        .filter(|&(x, y)| white_canvas.get_pixel(x, y).0 != [255, 255, 255, 255])
        .count();
    let line2_ink = (75..155)
        .flat_map(|y| (20..340).map(move |x| (x, y)))
        .filter(|&(x, y)| white_canvas.get_pixel(x, y).0 != [255, 255, 255, 255])
        .count();
    assert!(line1_ink > 50, "first line with UTF-8 accents must render");
    assert!(line2_ink > 50, "second line after \\n must render");

    // 2. Black (#111827) text on dark (#111827) background: white (#ffffff) outline guarantees visibility
    let black_fill = AnnotationColor::Black.rgba();
    let black_ann = store
        .add_text("Contraste Escuro", AnnotationColor::Black.hex(), 320, 140)
        .expect("add black text");
    let mut dark_canvas = RgbaImage::from_pixel(320, 140, Rgba(black_fill));
    renderer
        .render_annotation(&mut dark_canvas, (320, 140), &black_ann)
        .expect("render black text on dark bg");

    let white_outline_pixels = dark_canvas
        .pixels()
        .filter(|px| px.0 == OUTLINE_LIGHT_RGBA)
        .count();
    assert!(
        white_outline_pixels > 80,
        "black #111827 text must receive #ffffff outline (got {white_outline_pixels})"
    );
}

#[test]
fn respects_annotation_temporal_visibility_window() {
    let bg = [20, 20, 30, 255];
    let mut store = AnnotationStore::new();
    let ann = store
        .add_rect(AnnotationColor::Yellow.hex(), 160, 120)
        .expect("add rect");
    store
        .set_time_range(ann.id, false, 200, 500)
        .expect("set time window");

    let renderer = FrameRenderer::new();

    for hidden_ts in [0_u64, 199, 501, 1_200] {
        let mut frame = RgbaImage::from_pixel(160, 120, Rgba(bg));
        renderer
            .render_store(&mut frame, (160, 120), &store, hidden_ts)
            .expect("render hidden frame");
        assert!(
            frame.pixels().all(|p| p.0 == bg),
            "annotation must NOT render outside [200, 500] ms (ts={hidden_ts})"
        );
    }

    for visible_ts in [200_u64, 350, 500] {
        let mut frame = RgbaImage::from_pixel(160, 120, Rgba(bg));
        renderer
            .render_store(&mut frame, (160, 120), &store, visible_ts)
            .expect("render visible frame");
        assert!(
            frame
                .pixels()
                .any(|p| p.0 == AnnotationColor::Yellow.rgba()),
            "annotation MUST render inside [200, 500] ms (ts={visible_ts})"
        );
    }
}
