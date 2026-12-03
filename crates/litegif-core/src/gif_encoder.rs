use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use color_quant::NeuQuant;
use image::imageops::FilterType;
use image::RgbaImage;

use crate::annotations::Annotation;
use crate::errors::{LiteGifError, Result};
use crate::profiles::ExportOptions;
use crate::renderer::FrameRenderer;
use crate::session::RecordingSession;
use crate::timeline::{ActiveFrameSpan, TimelineState};

pub const CANCELLED_ERROR_CODE: &str = "editor.quality.cancelled";
const NEUQUANT_SAMPLE_FAC: i32 = 10;

/// Resampled frame descriptor produced by Stage 2 before loading pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SampledFrame {
    pub frame_index: usize,
    pub source_start_ms: u64,
    pub effective_start_ms: u64,
    pub duration_ms: u64,
}

/// Telemetry and file statistics produced by [`GifEncoder`] after a successful GIF89a export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedGifStats {
    pub output_path: PathBuf,
    pub byte_size: u64,
    pub width: u32,
    pub height: u32,
    pub active_spans: usize,
    pub resampled_frames: usize,
    pub encoded_frames: usize,
    pub deduplicated_frames: usize,
    pub total_duration_ms: u64,
}

/// Returns the deterministic `<output>.tmp` path used for atomic GIF writing.
pub fn temp_path_for(output_path: &Path) -> PathBuf {
    let mut os = output_path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

pub fn is_cancelled_error(err: &LiteGifError) -> bool {
    err.code() == CANCELLED_ERROR_CODE
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> Result<()> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(LiteGifError::new(
            CANCELLED_ERROR_CODE,
            "GIF encoding cancelled by user",
        ));
    }
    Ok(())
}

/// Converts a frame duration in milliseconds to GIF89a centiseconds (`1/100 s`),
/// enforcing a 2 cs (`20 ms`) floor so decoders never clamp `0`/`1` cs delays to `100 ms`.
pub fn duration_ms_to_centisecs(dur_ms: u64) -> u16 {
    ((dur_ms.saturating_add(5)) / 10).clamp(2, u64::from(u16::MAX)) as u16
}

/// Stage 2: Resamples active timeline spans to `target_fps` (`min_step_ms = max(20, round(1000 / target_fps))`),
/// accumulating dropped spans' durations onto kept frames so total duration is strictly preserved.
pub fn resample_spans(spans: &[ActiveFrameSpan], target_fps: u16) -> Vec<SampledFrame> {
    if spans.is_empty() {
        return Vec::new();
    }

    let fps = target_fps.max(1);
    let min_step_ms = ((1000.0 / f64::from(fps)).round() as u64).max(20);

    let mut kept: Vec<SampledFrame> = Vec::with_capacity(spans.len());
    let mut next_sample_ms = 0_u64;

    for span in spans {
        if kept.is_empty() {
            kept.push(SampledFrame {
                frame_index: span.frame_index,
                source_start_ms: span.source_start_ms,
                effective_start_ms: span.effective_start_ms,
                duration_ms: span.duration_ms,
            });
            next_sample_ms = span.effective_start_ms.saturating_add(min_step_ms);
            continue;
        }

        if span.effective_start_ms >= next_sample_ms {
            kept.push(SampledFrame {
                frame_index: span.frame_index,
                source_start_ms: span.source_start_ms,
                effective_start_ms: span.effective_start_ms,
                duration_ms: span.duration_ms,
            });
            while next_sample_ms <= span.effective_start_ms {
                next_sample_ms = next_sample_ms.saturating_add(min_step_ms);
            }
        } else if let Some(last) = kept.last_mut() {
            last.duration_ms = last.duration_ms.saturating_add(span.duration_ms);
        }
    }

    kept
}

/// Stage 5 helper: Computes Mean Absolute Error (MAE) across RGB channels (`0.0..=255.0`).
pub fn compute_rgb_mae(a: &RgbaImage, b: &RgbaImage) -> f32 {
    if a.dimensions() != b.dimensions() {
        return 255.0;
    }
    let pixel_count = (a.width() as usize) * (a.height() as usize);
    if pixel_count == 0 {
        return 0.0;
    }

    let mut total_abs_diff: u64 = 0;
    for (pa, pb) in a.as_raw().chunks_exact(4).zip(b.as_raw().chunks_exact(4)) {
        total_abs_diff += u64::from(pa[0].abs_diff(pb[0]));
        total_abs_diff += u64::from(pa[1].abs_diff(pb[1]));
        total_abs_diff += u64::from(pa[2].abs_diff(pb[2]));
    }

    (total_abs_diff as f64 / (pixel_count as f64 * 3.0)) as f32
}

/// Stage 6: Quantizes an RGBA frame into an exact `max_colors` RGB palette (`3 * palette_colors` bytes)
/// and indexed pixel buffer (`width * height` bytes), using direct index lookup when `dither == false`
/// or Floyd-Steinberg error diffusion when `dither == true`.
pub fn quantize_frame_rgba(image: &RgbaImage, max_colors: u16, dither: bool) -> (Vec<u8>, Vec<u8>) {
    let target_colors = usize::from(max_colors).clamp(2, 256);
    let gif_table_colors = target_colors.next_power_of_two().min(256);

    let quant = NeuQuant::new(NEUQUANT_SAMPLE_FAC, target_colors, image.as_raw());
    let mut palette = quant.color_map_rgb();
    if palette.len() < gif_table_colors * 3 {
        palette.resize(gif_table_colors * 3, 0);
    } else if palette.len() > gif_table_colors * 3 {
        palette.truncate(gif_table_colors * 3);
    }

    let w = image.width() as usize;
    let h = image.height() as usize;
    let total_px = w * h;
    let mut indices = vec![0_u8; total_px];

    if !dither {
        // Direct-mapped 256-slot cache accelerates long flat UI scanlines while remaining bit-exact.
        let mut cache = [0_u64; 256];
        for (i, rgba) in image.as_raw().chunks_exact(4).enumerate() {
            let r = rgba[0];
            let g = rgba[1];
            let b = rgba[2];
            let slot =
                (((r as usize).wrapping_mul(59)) ^ ((g as usize).wrapping_mul(17)) ^ (b as usize))
                    & 255;
            let tag = (1_u64 << 24) | (u64::from(r) << 16) | (u64::from(g) << 8) | u64::from(b);
            let entry = cache[slot];
            let idx = if (entry >> 8) == tag {
                (entry & 0xFF) as u8
            } else {
                let found = quant.index_of(&[r, g, b, 255]) as u8;
                cache[slot] = (tag << 8) | u64::from(found);
                found
            };
            indices[i] = idx;
        }
    } else {
        // Floyd-Steinberg error diffusion across RGB channels in 1/16th fixed-point precision.
        let mut cache = [0_u64; 1024];
        let mut work = vec![0_i32; total_px * 3];
        for (i, rgba) in image.as_raw().chunks_exact(4).enumerate() {
            work[i * 3] = i32::from(rgba[0]) * 16;
            work[i * 3 + 1] = i32::from(rgba[1]) * 16;
            work[i * 3 + 2] = i32::from(rgba[2]) * 16;
        }

        for y in 0..h {
            for x in 0..w {
                let p = y * w + x;
                let base = p * 3;
                let r = ((work[base] + 8) >> 4).clamp(0, 255) as u8;
                let g = ((work[base + 1] + 8) >> 4).clamp(0, 255) as u8;
                let b = ((work[base + 2] + 8) >> 4).clamp(0, 255) as u8;

                let slot = (((r as usize).wrapping_mul(59))
                    ^ ((g as usize).wrapping_mul(17))
                    ^ (b as usize))
                    & 1023;
                let tag = (1_u64 << 24) | (u64::from(r) << 16) | (u64::from(g) << 8) | u64::from(b);
                let entry = cache[slot];
                let idx = if (entry >> 8) == tag {
                    (entry & 0xFF) as u8
                } else {
                    let found = quant.index_of(&[r, g, b, 255]) as u8;
                    cache[slot] = (tag << 8) | u64::from(found);
                    found
                };
                indices[p] = idx;

                let pal_off = (idx as usize) * 3;
                let er = i32::from(r) - i32::from(palette[pal_off]);
                let eg = i32::from(g) - i32::from(palette[pal_off + 1]);
                let eb = i32::from(b) - i32::from(palette[pal_off + 2]);

                if x + 1 < w {
                    let right = base + 3;
                    work[right] += er * 7;
                    work[right + 1] += eg * 7;
                    work[right + 2] += eb * 7;
                }
                if y + 1 < h {
                    if x > 0 {
                        let bl = ((y + 1) * w + (x - 1)) * 3;
                        work[bl] += er * 3;
                        work[bl + 1] += eg * 3;
                        work[bl + 2] += eb * 3;
                    }
                    let below = ((y + 1) * w + x) * 3;
                    work[below] += er * 5;
                    work[below + 1] += eg * 5;
                    work[below + 2] += eb * 5;
                    if x + 1 < w {
                        let br = ((y + 1) * w + (x + 1)) * 3;
                        work[br] += er;
                        work[br + 1] += eg;
                        work[br + 2] += eb;
                    }
                }
            }
        }
    }

    (palette, indices)
}

/// 7-stage GIF89a optimization and encoding engine with O(1) streaming frame memory,
/// progress reporting, and immediate cooperative cancellation cleaning up `<output>.tmp`.
#[derive(Debug, Clone, Default)]
pub struct GifEncoder {
    renderer: FrameRenderer,
}

impl GifEncoder {
    pub const fn new() -> Self {
        Self {
            renderer: FrameRenderer::new(),
        }
    }

    pub const fn with_renderer(renderer: FrameRenderer) -> Self {
        Self { renderer }
    }

    /// Convenience wrapper accepting `Option<&Arc<AtomicBool>>` directly.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_with_arc_cancel<F>(
        &self,
        session: &RecordingSession,
        timeline: &TimelineState,
        annotations: &[Annotation],
        options: &ExportOptions,
        output_path: &Path,
        cancel: Option<&Arc<AtomicBool>>,
        on_progress: F,
    ) -> Result<EncodedGifStats>
    where
        F: FnMut(u8),
    {
        self.encode(
            session,
            timeline,
            annotations,
            options,
            output_path,
            cancel.map(Arc::as_ref),
            on_progress,
        )
    }

    /// Executes the full 7-stage GIF89a encoding pipeline into `<output>.tmp` followed by atomic `rename`.
    #[allow(clippy::too_many_arguments)]
    pub fn encode<F>(
        &self,
        session: &RecordingSession,
        timeline: &TimelineState,
        annotations: &[Annotation],
        options: &ExportOptions,
        output_path: &Path,
        cancel: Option<&AtomicBool>,
        mut on_progress: F,
    ) -> Result<EncodedGifStats>
    where
        F: FnMut(u8),
    {
        check_cancelled(cancel)?;

        // Stage 1: Active timeline spans validation.
        let spans = timeline.active_frame_spans();
        let total_duration_ms: u64 = spans.iter().map(|s| s.duration_ms).sum();
        if spans.is_empty() || total_duration_ms == 0 {
            return Err(LiteGifError::new(
                "error.timeline.empty",
                "timeline has no active frame spans to export",
            ));
        }

        let src_w = session.width();
        let src_h = session.height();
        if src_w == 0 || src_h == 0 || session.frame_count() == 0 {
            return Err(LiteGifError::new(
                "error.recording.empty",
                "recording session has no frames or invalid dimensions",
            ));
        }

        let resolved = options.resolve(src_w, src_h)?;
        let out_w = resolved.out_width;
        let out_h = resolved.out_height;
        let out_w_u16 = u16::try_from(out_w).map_err(|_| {
            LiteGifError::new(
                "error.save.failed",
                format!("output width {out_w} exceeds GIF89a u16 limit"),
            )
        })?;
        let out_h_u16 = u16::try_from(out_h).map_err(|_| {
            LiteGifError::new(
                "error.save.failed",
                format!("output height {out_h} exceeds GIF89a u16 limit"),
            )
        })?;

        // Stage 2: Temporal FPS resampling preserving total effective duration.
        let resampled = resample_spans(&spans, resolved.target_fps);
        let resampled_count = resampled.len();

        on_progress(0);
        check_cancelled(cancel)?;

        if let Some(parent) = output_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|err| LiteGifError::new("error.save.failed", err.to_string()))?;
            }
        }

        let tmp_path = temp_path_for(output_path);

        // Run file creation + streaming Stages 3..7 inside a scoped block so the file handle
        // is guaranteed closed before rename or error/cancellation cleanup on Windows.
        let stream_result = (|| -> Result<(usize, usize)> {
            let tmp_file = File::create(&tmp_path)
                .map_err(|err| LiteGifError::new("error.save.failed", err.to_string()))?;
            let mut sink = GifStreamSink::Uninit(Some(BufWriter::new(tmp_file)));

            let mut pending: Option<(RgbaImage, u64)> = None;
            let mut encoded_frames = 0_usize;
            let mut deduplicated_frames = 0_usize;

            for (idx, sample) in resampled.iter().enumerate() {
                check_cancelled(cancel)?;

                // Stage 3: Load PNG frame and resize via Lanczos3 when scaled.
                let raw_frame = session.load_frame(sample.frame_index)?;
                check_cancelled(cancel)?;

                let mut frame_rgba = if raw_frame.width() == out_w && raw_frame.height() == out_h {
                    raw_frame
                } else {
                    image::imageops::resize(&raw_frame, out_w, out_h, FilterType::Lanczos3)
                };

                // Stage 4: Rasterize visible annotations at source timestamp.
                self.renderer.render_frame(
                    &mut frame_rgba,
                    (src_w, src_h),
                    annotations,
                    sample.source_start_ms,
                )?;
                check_cancelled(cancel)?;

                // Stage 5: Consecutive RGB MAE deduplication accumulating duration_ms.
                match &mut pending {
                    None => {
                        pending = Some((frame_rgba, sample.duration_ms));
                    }
                    Some((prev_rgba, prev_dur_ms)) => {
                        let mae = compute_rgb_mae(prev_rgba, &frame_rgba);
                        if mae <= resolved.dedup_mae_threshold {
                            *prev_dur_ms = prev_dur_ms.saturating_add(sample.duration_ms);
                            deduplicated_frames += 1;
                        } else {
                            let (ready_rgba, ready_dur_ms) =
                                pending.replace((frame_rgba, sample.duration_ms)).unwrap();
                            sink.write_quantized_frame(
                                out_w_u16,
                                out_h_u16,
                                &ready_rgba,
                                ready_dur_ms,
                                resolved.max_colors,
                                resolved.dither,
                            )?;
                            encoded_frames += 1;
                        }
                    }
                }

                let pct = (((idx + 1) * 92) / resampled_count.max(1)).min(95) as u8;
                on_progress(pct);
                check_cancelled(cancel)?;
            }

            if let Some((last_rgba, last_dur_ms)) = pending.take() {
                check_cancelled(cancel)?;
                sink.write_quantized_frame(
                    out_w_u16,
                    out_h_u16,
                    &last_rgba,
                    last_dur_ms,
                    resolved.max_colors,
                    resolved.dither,
                )?;
                encoded_frames += 1;
            }

            sink.finish()?;

            Ok((encoded_frames, deduplicated_frames))
        })();

        let (encoded_frames, deduplicated_frames) = match stream_result {
            Ok(counts) => counts,
            Err(err) => {
                let _ = fs::remove_file(&tmp_path);
                return Err(err);
            }
        };

        if let Err(err) = check_cancelled(cancel) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        fs::rename(&tmp_path, output_path).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            LiteGifError::new("error.save.failed", err.to_string())
        })?;

        let byte_size = fs::metadata(output_path)
            .map(|m| m.len())
            .map_err(|err| LiteGifError::new("error.save.failed", err.to_string()))?;

        on_progress(100);

        Ok(EncodedGifStats {
            output_path: output_path.to_path_buf(),
            byte_size,
            width: out_w,
            height: out_h,
            active_spans: spans.len(),
            resampled_frames: resampled_count,
            encoded_frames,
            deduplicated_frames,
            total_duration_ms,
        })
    }
}

enum GifStreamSink {
    Uninit(Option<BufWriter<File>>),
    Active(gif::Encoder<BufWriter<File>>),
}

impl GifStreamSink {
    fn write_quantized_frame(
        &mut self,
        width: u16,
        height: u16,
        rgba: &RgbaImage,
        duration_ms: u64,
        max_colors: u16,
        dither: bool,
    ) -> Result<()> {
        // Stage 6: Palette quantization (`max_colors`: 64, 128, 256) + optional Floyd-Steinberg.
        let (palette, indices) = quantize_frame_rgba(rgba, max_colors, dither);

        // Stage 7: Initialize GIF89a stream (`Repeat::Infinite`) on first emitted frame.
        if let Self::Uninit(writer_slot) = self {
            let writer = writer_slot.take().ok_or_else(|| {
                LiteGifError::new("error.save.failed", "GIF writer already consumed")
            })?;
            let mut enc = gif::Encoder::new(writer, width, height, &palette)
                .map_err(|err| LiteGifError::new("error.save.failed", err.to_string()))?;
            enc.set_repeat(gif::Repeat::Infinite)
                .map_err(|err| LiteGifError::new("error.save.failed", err.to_string()))?;
            *self = Self::Active(enc);
        }

        let mut gif_frame =
            gif::Frame::from_palette_pixels(width, height, Cow::Owned(indices), palette, None);
        gif_frame.delay = duration_ms_to_centisecs(duration_ms);
        gif_frame.dispose = gif::DisposalMethod::Any;

        if let Self::Active(enc) = self {
            enc.write_frame(&gif_frame)
                .map_err(|err| LiteGifError::new("error.save.failed", err.to_string()))?;
        }
        Ok(())
    }

    fn finish(self) -> Result<()> {
        let mut writer = match self {
            Self::Active(enc) => enc
                .into_inner()
                .map_err(|err| LiteGifError::new("error.save.failed", err.to_string()))?,
            Self::Uninit(mut slot) => slot.take().ok_or_else(|| {
                LiteGifError::new("error.save.failed", "GIF writer missing on finish")
            })?,
        };
        writer
            .flush()
            .map_err(|err| LiteGifError::new("error.save.failed", err.to_string()))?;
        let inner_file = writer
            .into_inner()
            .map_err(|err| LiteGifError::new("error.save.failed", err.error().to_string()))?;
        inner_file
            .sync_all()
            .map_err(|err| LiteGifError::new("error.save.failed", err.to_string()))?;
        Ok(())
    }
}
