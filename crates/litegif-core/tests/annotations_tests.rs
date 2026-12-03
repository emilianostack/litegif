use litegif_core::annotations::{
    parse_seconds_to_ms, parse_time_range_seconds, AnnotationColor, AnnotationKind,
    AnnotationStore, ANNOTATION_PALETTE, MAX_FONT_SIZE, MIN_FONT_SIZE, MIN_SHAPE_SIZE,
};

#[test]
fn palette_has_six_colors_and_creates_centered_proportional_annotations() {
    assert_eq!(
        ANNOTATION_PALETTE,
        ["#ef4444", "#f59e0b", "#22c55e", "#2563eb", "#ffffff", "#111827"]
    );
    assert_eq!(AnnotationColor::ALL.len(), 6);

    let mut store = AnnotationStore::new();
    for color in AnnotationColor::ALL {
        let rect = store
            .add_rect(&color.hex().to_ascii_uppercase(), 800, 600)
            .expect("valid palette color");
        assert_eq!(rect.color, color.hex());
        // 35% of 800 = 280, 25% of 600 = 150, centered at (260, 225)..(540, 375)
        assert_eq!((rect.x, rect.y, rect.x2, rect.y2), (260, 225, 540, 375));
    }

    // Small frame enforces minimum 40x24 box (clamped to frame if smaller)
    let small_text = store
        .add_text("Clique aqui", "#ef4444", 100, 80)
        .expect("create text on small frame");
    assert_eq!(small_text.kind, AnnotationKind::Text);
    assert_eq!(small_text.width(), 40);
    assert_eq!(small_text.height(), 24);
    assert_eq!((small_text.x, small_text.y), (30, 28));

    // Unsupported color is rejected
    let bad_color = store.add_arrow("#ff00ff", 400, 300).unwrap_err();
    assert_eq!(bad_color.code, "error.annotation.invalid_color");
}

#[test]
fn rejects_empty_or_whitespace_text_on_creation_and_update() {
    let mut store = AnnotationStore::new();
    for blank in ["", " ", "   \t\r\n  "] {
        let err = store
            .add_text(blank, "#ef4444", 640, 480)
            .expect_err("blank text must fail");
        assert_eq!(err.code, "error.annotation.empty_text");
    }
    assert!(store.is_empty());

    let created = store
        .add_text("  Passo 1  ", "#22c55e", 640, 480)
        .expect("valid text");
    assert_eq!(created.text, "Passo 1");

    let err_edit = store
        .set_text(created.id, "   ")
        .expect_err("blank edit must fail");
    assert_eq!(err_edit.code, "error.annotation.empty_text");
    assert_eq!(store.get(created.id).expect("exists").text, "Passo 1");
}

#[test]
fn move_clamps_to_frame_bounds_preserving_dimensions_and_arrow_direction() {
    let mut store = AnnotationStore::new();
    let arrow = store.add_arrow("#2563eb", 400, 300).expect("arrow");
    // Resize arrow with inverted drag so it points right-to-left & bottom-to-top
    let inverted = store
        .resize(arrow.id, (300, 220, 200, 140), (400, 300))
        .expect("resize arrow");
    assert_eq!(
        (inverted.x, inverted.y, inverted.x2, inverted.y2),
        (200, 140, 300, 220)
    );
    assert_eq!(inverted.arrow_points(), ((300, 220), (200, 140)));

    // Push past top-left corner (-500, -500) -> clamps cleanly to (0, 0)..(100, 80)
    let top_left = store
        .move_by(arrow.id, -500, -500, 400, 300)
        .expect("move top-left");
    assert_eq!(
        (top_left.x, top_left.y, top_left.x2, top_left.y2),
        (0, 0, 100, 80)
    );
    assert_eq!(top_left.arrow_points(), ((100, 80), (0, 0)));

    // Push past bottom-right corner (+900, +900) -> clamps cleanly to (300, 220)..(400, 300)
    let bottom_right = store
        .move_by(arrow.id, 900, 900, 400, 300)
        .expect("move bottom-right");
    assert_eq!(
        (
            bottom_right.x,
            bottom_right.y,
            bottom_right.x2,
            bottom_right.y2
        ),
        (300, 220, 400, 300)
    );
    assert_eq!(bottom_right.arrow_points(), ((400, 300), (300, 220)));
}

#[test]
fn resize_normalizes_inverted_coordinates_across_text_rect_and_arrow_ref_b010() {
    let mut store = AnnotationStore::new();
    let txt = store.add_text("Aviso", "#ffffff", 640, 480).expect("text");
    let rect = store.add_rect("#f59e0b", 640, 480).expect("rect");
    let arrow = store.add_arrow("#ef4444", 640, 480).expect("arrow");

    // Ref. B-010: dragging start handle past end handle (x1=150, y1=100, x2=40, y2=20)
    let resized_txt = store
        .resize(txt.id, (150, 100, 40, 20), (640, 480))
        .expect("resize inverted text");
    assert_eq!(
        (resized_txt.x, resized_txt.y, resized_txt.x2, resized_txt.y2),
        (40, 20, 150, 100)
    );
    assert!(resized_txt.x <= resized_txt.x2 && resized_txt.y <= resized_txt.y2);
    assert!((MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&resized_txt.font_size));

    // Tiny text box clamps font_size to MIN_FONT_SIZE (8), huge box clamps to MAX_FONT_SIZE (96)
    let tiny_txt = store
        .resize(txt.id, (50, 50, 52, 52), (640, 480))
        .expect("tiny text");
    assert_eq!(tiny_txt.font_size, MIN_FONT_SIZE);
    let huge_txt = store
        .resize(txt.id, (0, 0, 640, 480), (640, 480))
        .expect("huge text");
    assert_eq!(huge_txt.font_size, MAX_FONT_SIZE);

    // Rect inverted + collapsed enforces MIN_SHAPE_SIZE = 8 and x <= x2, y <= y2
    let tiny_rect = store
        .resize(rect.id, (200, 150, 198, 149), (640, 480))
        .expect("tiny inverted rect");
    assert!(tiny_rect.x <= tiny_rect.x2 && tiny_rect.y <= tiny_rect.y2);
    assert!(tiny_rect.width() >= MIN_SHAPE_SIZE);
    assert!(tiny_rect.height() >= MIN_SHAPE_SIZE);

    // Arrow inverted keeps bounds normalized while preserving directional p1 -> p2
    let inv_arrow = store
        .resize(arrow.id, (420, 310, 120, 90), (640, 480))
        .expect("inverted arrow");
    assert_eq!(
        (inv_arrow.x, inv_arrow.y, inv_arrow.x2, inv_arrow.y2),
        (120, 90, 420, 310)
    );
    assert_eq!(inv_arrow.arrow_points(), ((420, 310), (120, 90)));
}

#[test]
fn parses_dot_and_comma_seconds_and_rejects_nan_inf_negatives_and_inverted_ranges_ref_b007() {
    assert_eq!(parse_seconds_to_ms("0").expect("0"), 0);
    assert_eq!(parse_seconds_to_ms("1.25").expect("dot"), 1250);
    assert_eq!(parse_seconds_to_ms("  2,750 ").expect("comma"), 2750);
    assert_eq!(
        parse_time_range_seconds("0,5", "2.0").expect("range"),
        (500, 2000)
    );
    assert_eq!(
        parse_time_range_seconds("1,5", "1.5").expect("instant range"),
        (1500, 1500)
    );

    // Ref. B-007: NaN, inf, -inf, negatives, overflow, garbage, and start > end must all return error.annotation.invalid_range
    for bad in [
        "",
        "   ",
        "abc",
        "NaN",
        "nan",
        "inf",
        "-inf",
        "Infinity",
        "-Infinity",
        "-0.1",
        "-0",
        "1e309",
        "999999999999999",
    ] {
        let err = parse_seconds_to_ms(bad).expect_err("must reject invalid seconds");
        assert_eq!(
            err.code, "error.annotation.invalid_range",
            "unexpected code for {bad:?}"
        );
    }

    let inverted_err = parse_time_range_seconds("2,5", "1,0").unwrap_err();
    assert_eq!(inverted_err.code, "error.annotation.invalid_range");

    let mut store = AnnotationStore::new();
    let ann = store.add_rect("#111827", 320, 240).expect("rect");
    store
        .set_time_range_seconds(ann.id, false, "0,5", "1.5")
        .expect("set valid range");
    assert!(store.visible_at(499).is_empty());
    assert_eq!(store.visible_at(500).len(), 1);
    assert_eq!(store.visible_at(1500).len(), 1);
    assert!(store.visible_at(1501).is_empty());

    assert!(store.remove(ann.id));
    assert!(store.is_empty());
}
