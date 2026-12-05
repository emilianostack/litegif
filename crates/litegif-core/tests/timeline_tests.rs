use std::env;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use image::{Rgba, RgbaImage};
use litegif_core::session::{FrameMeta, SessionManager};
use litegif_core::timeline::{CutRange, TimelineState};

static TIMELINE_TEST_ID: AtomicU64 = AtomicU64::new(1);

fn sample_frames(count: usize, duration_ms: u64) -> Vec<FrameMeta> {
    (0..count)
        .map(|i| FrameMeta {
            index: i,
            filename: format!("{:06}.png", i + 1),
            timestamp_ms: (i as u64) * duration_ms,
            duration_ms,
        })
        .collect()
}

#[test]
fn trim_and_merged_middle_cuts_clip_partial_frame_durations_accurately() {
    // 5 frames x 100ms = [0..500)
    let frames = sample_frames(5, 100);
    let mut timeline = TimelineState::new(&frames);
    assert_eq!(timeline.raw_duration_ms(), 500);
    assert_eq!(timeline.effective_duration_ms(), 500);
    assert!(!timeline.is_modified());

    // Trim to [50..450) -> 400ms active
    timeline.set_trim(50, 450).expect("set trim");
    assert_eq!(timeline.effective_duration_ms(), 400);

    // Add overlapping/adjacent cuts in arbitrary order (including inverted end < start):
    // [250..180] -> normalized [180..250]
    // [250..310] -> adjacent (`start == prev.end`), merges to [180..310]
    // [150..200] -> overlaps, merges to [150..310] (160ms removed inside [50..450))
    timeline.add_cut_range(250, 180).expect("cut 1");
    timeline.add_cut_range(250, 310).expect("cut 2 adjacent");
    timeline.add_cut_range(150, 200).expect("cut 3 overlapping");

    assert_eq!(
        timeline.cut_ranges(),
        &[CutRange {
            start_ms: 150,
            end_ms: 310
        }]
    );
    // Remaining segments:
    // Frame 0 [0..100) clipped by trim -> [50..100) = 50ms
    // Frame 1 [100..200) clipped by cut -> [100..150) = 50ms
    // Frame 2 [200..300) completely cut!
    // Frame 3 [300..400) clipped by cut -> [310..400) = 90ms
    // Frame 4 [400..500) clipped by trim -> [400..450) = 50ms
    // Total effective = 50 + 50 + 90 + 50 = 240ms
    let spans = timeline.active_frame_spans();
    assert_eq!(spans.len(), 4);
    assert_eq!(spans[0].frame_index, 0);
    assert_eq!(spans[0].duration_ms, 50);
    assert_eq!(spans[1].frame_index, 1);
    assert_eq!(spans[1].duration_ms, 50);
    assert_eq!(spans[2].frame_index, 3);
    assert_eq!(spans[2].duration_ms, 90);
    assert_eq!(spans[3].frame_index, 4);
    assert_eq!(spans[3].duration_ms, 50);
    assert_eq!(timeline.effective_duration_ms(), 240);
}

#[test]
fn effective_and_source_time_conversions_are_consistent_across_cuts() {
    // 3 frames x 100ms = [0..300), trim [20..280), cut [100..200)
    // Active intervals: [20..100) (eff 0..80) and [200..280) (eff 80..160)
    let frames = sample_frames(3, 100);
    let mut timeline = TimelineState::new(&frames);
    timeline.set_trim(20, 280).expect("trim");
    timeline.add_cut_range(100, 200).expect("cut");

    assert_eq!(timeline.effective_duration_ms(), 160);
    assert_eq!(timeline.effective_to_source_ms(0), Some(20));
    assert_eq!(timeline.effective_to_source_ms(79), Some(99));
    assert_eq!(timeline.effective_to_source_ms(80), Some(200));
    assert_eq!(timeline.effective_to_source_ms(120), Some(240));
    assert_eq!(timeline.effective_to_source_ms(160), Some(280));

    assert_eq!(timeline.source_to_effective_ms(0), Some(0));
    assert_eq!(timeline.source_to_effective_ms(20), Some(0));
    assert_eq!(timeline.source_to_effective_ms(50), Some(30));
    // Timestamp inside cut [100..200) collapses cleanly to effective=80
    assert_eq!(timeline.source_to_effective_ms(150), Some(80));
    assert_eq!(timeline.source_to_effective_ms(200), Some(80));
    assert_eq!(timeline.source_to_effective_ms(240), Some(120));
    assert_eq!(timeline.source_to_effective_ms(295), Some(160));
}

#[test]
fn blocks_total_wipe_and_empty_selection_preserving_previous_state() {
    let frames = sample_frames(3, 100);
    let mut timeline = TimelineState::new(&frames);
    timeline.add_cut_range(100, 200).expect("valid cut");
    let before_depth = timeline.undo_depth();

    // Empty cut interval (start == end) -> error.timeline.invalid_selection
    let err_sel = timeline
        .add_cut_range(50, 50)
        .expect_err("empty selection must fail");
    assert_eq!(err_sel.code, "error.timeline.invalid_selection");
    assert_eq!(timeline.undo_depth(), before_depth);

    // Cut covering remaining active segments -> error.timeline.empty
    let err_wipe_cut = timeline
        .add_cut_range(0, 300)
        .expect_err("wiping all frames must fail");
    assert_eq!(err_wipe_cut.code, "error.timeline.empty");
    assert_eq!(timeline.effective_duration_ms(), 200);
    assert_eq!(timeline.undo_depth(), before_depth);

    // Trim collapsing solely into the already-cut [100..200) interval -> error.timeline.empty
    let err_wipe_trim = timeline
        .set_trim(110, 190)
        .expect_err("trim into cut gap must fail");
    assert_eq!(err_wipe_trim.code, "error.timeline.empty");

    // Inverted/zero trim -> error.timeline.empty
    let err_inv_trim = timeline
        .set_trim(200, 100)
        .expect_err("inverted trim must fail");
    assert_eq!(err_inv_trim.code, "error.timeline.empty");
    assert_eq!(timeline.effective_duration_ms(), 200);
}

#[test]
fn unlimited_undo_and_undoable_restore_original_preserve_disk_pngs() {
    let pid = std::process::id();
    let seq = TIMELINE_TEST_ID.fetch_add(1, Ordering::Relaxed);
    let sandbox = env::temp_dir().join(format!("litegif-it-timeline-{pid}-{seq}"));
    let _ = fs::remove_dir_all(&sandbox);

    let mgr = SessionManager::new(&sandbox).expect("session mgr");
    let mut session = mgr.create_session().expect("session");
    for i in 0..20_u64 {
        let px = RgbaImage::from_pixel(16, 16, Rgba([i as u8, 100, 200, 255]));
        session.add_frame(&px, i * 50).expect("add frame");
    }
    session.finalize().expect("finalize");

    let mut timeline = TimelineState::new(session.frames());
    let full_duration = timeline.raw_duration_ms();

    // Perform 12 sequential edits (beyond small fixed history caps)
    for step in 0..12_u64 {
        let cut_start = step * 60;
        let cut_end = cut_start + 20;
        timeline
            .add_cut_range(cut_start, cut_end)
            .expect("step cut");
    }
    assert_eq!(timeline.undo_depth(), 12);
    let edited_duration = timeline.effective_duration_ms();
    assert!(edited_duration < full_duration);

    // Restore original is itself undoable!
    assert!(timeline.restore_original());
    assert!(!timeline.is_modified());
    assert_eq!(timeline.effective_duration_ms(), full_duration);
    assert_eq!(timeline.undo_depth(), 13);

    // Undo `restore_original` brings back all 12 edits!
    assert!(timeline.undo());
    assert_eq!(timeline.effective_duration_ms(), edited_duration);

    // Undo all 12 individual edits back to pristine initial state
    for _ in 0..12 {
        assert!(timeline.undo());
    }
    assert!(!timeline.undo());
    assert!(!timeline.is_modified());
    assert_eq!(timeline.effective_duration_ms(), full_duration);

    // Non-destructive guarantee: all 20 original PNG files remain intact on disk
    for i in 0..20 {
        assert!(session.frame_path(i).expect("path").is_file());
    }

    let _ = fs::remove_dir_all(&sandbox);
}

/// H-019: um arrasto de alca (varios set_trim seguidos) vira um unico passo de desfazer.
#[test]
fn squash_undo_since_turns_a_drag_into_a_single_undo_step() {
    let frames = sample_frames(10, 100);
    let mut tl = TimelineState::new(&frames);
    tl.add_cut_range(200, 300).unwrap();
    let depth = tl.undo_depth();

    for ms in [10, 50, 120, 180] {
        tl.set_trim_start(ms).unwrap();
    }
    assert_eq!(tl.undo_depth(), depth + 4);
    tl.squash_undo_since(depth);
    assert_eq!(tl.undo_depth(), depth + 1);
    assert_eq!(tl.trim_start_ms(), 180);

    assert!(tl.undo());
    assert_eq!(
        tl.trim_start_ms(),
        0,
        "um Desfazer volta ao estado antes do arrasto"
    );
    assert_eq!(tl.cut_ranges().len(), 1, "o corte anterior continua");

    // Sem alteracoes no arrasto nao ha nada a juntar.
    let depth = tl.undo_depth();
    tl.squash_undo_since(depth);
    assert_eq!(tl.undo_depth(), depth);
}

/// H-019: um trecho removido pode ser restaurado sozinho (e o restauro tem desfazer).
#[test]
fn a_single_removed_segment_can_be_restored_with_undo() {
    let frames = sample_frames(10, 100);
    let mut tl = TimelineState::new(&frames);
    tl.add_cut_range(100, 200).unwrap();
    tl.add_cut_range(500, 700).unwrap();
    assert_eq!(tl.cut_index_at(550), Some(1));
    assert_eq!(tl.cut_index_at(300), None);

    tl.restore_cut_at(1).unwrap();
    assert_eq!(
        tl.cut_ranges(),
        &[CutRange {
            start_ms: 100,
            end_ms: 200
        }]
    );
    assert_eq!(tl.effective_duration_ms(), 900);
    assert!(tl.restore_cut_at(5).is_err());

    assert!(tl.undo());
    assert_eq!(tl.cut_ranges().len(), 2, "desfazer traz o corte de volta");
}
