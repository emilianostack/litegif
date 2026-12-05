//! Diagnostico da moldura de gravacao (H-020): abre a moldura por alguns segundos.
//! `cargo run -p litegif-platform --example frame_probe -- [visivel-em-print] [x y w h]`
use std::time::Duration;

use litegif_core::models::CaptureRect;
use litegif_platform::recording_frame::{debug_allow_frame_in_captures, RecordingFrame};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("visivel-em-print") {
        debug_allow_frame_in_captures();
    }
    let nums: Vec<i64> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let area = if nums.len() == 4 {
        CaptureRect {
            x: nums[0] as i32,
            y: nums[1] as i32,
            width: nums[2] as u32,
            height: nums[3] as u32,
        }
    } else {
        CaptureRect {
            x: 400,
            y: 300,
            width: 640,
            height: 360,
        }
    };
    litegif_platform::enable_dpi_awareness();
    let mut frame = RecordingFrame::new();
    frame.set_label("●  REC  00:00");
    frame.show(area, 0);
    for s in 1..=6 {
        std::thread::sleep(Duration::from_secs(1));
        frame.set_label(&format!("●  REC  00:{s:02}"));
        eprintln!("t={s}s visivel={}", frame.is_visible());
    }
    frame.hide();
    eprintln!("fechada");
}
