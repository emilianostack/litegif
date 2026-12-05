//! Mede o custo por quadro da captura nativa e da gravacao do PNG (diagnostico de desempenho).
//! Uso: cargo run --release -p litegif-platform --example capture_bench [quadros]
use std::io::Cursor;
use std::time::Instant;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use litegif_platform::{create_platform_bundle, enable_dpi_awareness};

fn main() {
    let n: u32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(10);
    enable_dpi_awareness();
    let (mut cap, _, _, _) = create_platform_bundle();
    let monitor = cap
        .list_monitors()
        .expect("monitors")
        .into_iter()
        .find(|m| m.is_primary)
        .unwrap();
    println!("monitor {:?}", monitor.rect);
    let mut frame = cap.capture_rect(monitor.rect).unwrap();
    let t = Instant::now();
    for _ in 0..n {
        frame = cap.capture_rect(monitor.rect).unwrap();
    }
    println!(
        "capture   {:>7.1} ms/frame",
        t.elapsed().as_secs_f64() * 1000.0 / f64::from(n)
    );
    for (label, comp, filt) in [
        (
            "png default",
            CompressionType::Default,
            FilterType::Adaptive,
        ),
        ("png fast   ", CompressionType::Fast, FilterType::Adaptive),
        ("png fast/sub", CompressionType::Fast, FilterType::Sub),
    ] {
        let t = Instant::now();
        let mut size = 0;
        for _ in 0..n {
            let mut out = Cursor::new(Vec::new());
            PngEncoder::new_with_quality(&mut out, comp, filt)
                .write_image(
                    frame.as_raw(),
                    frame.width(),
                    frame.height(),
                    ExtendedColorType::Rgba8,
                )
                .unwrap();
            size = out.into_inner().len();
        }
        println!(
            "{label} {:>7.1} ms/frame  {:>8} bytes",
            t.elapsed().as_secs_f64() * 1000.0 / f64::from(n),
            size
        );
    }
}
