use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

use crate::annotations::Annotation;
use crate::errors::{LiteGifError, Result};
use crate::gif_encoder::{temp_path_for, GifEncoder, CANCELLED_ERROR_CODE};
use crate::profiles::ExportOptions;
use crate::session::{FrameMeta, RecordingSession};
use crate::settings::{AppSettings, SettingsStore};
use crate::timeline::{CutRange, TimelineState};

pub const EXPORT_CACHE_FILENAME: &str = "export_cache.gif";
pub const EXPORT_CACHE_SIG_FILENAME: &str = "export_cache.sig";
pub const CLIPBOARD_STAGE_FILENAME: &str = "clipboard.gif";

/// Metadata returned when generating, saving, or staging an exported GIF89a artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportArtifact {
    pub path: PathBuf,
    pub byte_size: u64,
    pub signature: String,
    pub cache_hit: bool,
}

#[derive(Serialize)]
struct SignaturePayload<'a> {
    session_id: &'a str,
    width: u32,
    height: u32,
    frame_count: usize,
    frames: &'a [FrameMeta],
    trim_start_ms: u64,
    trim_end_ms: u64,
    cut_ranges: &'a [CutRange],
    effective_duration_ms: u64,
    annotations: &'a [Annotation],
    export_options: &'a ExportOptions,
}

/// Computes a deterministic, cross-platform 128-bit hex signature covering `session_id`,
/// `frame_count` + frame metadata, `timeline` trims/cuts, `annotations`, and `export_options`.
pub fn compute_export_signature(
    session: &RecordingSession,
    timeline: &TimelineState,
    annotations: &[Annotation],
    options: &ExportOptions,
) -> String {
    let payload = SignaturePayload {
        session_id: session.session_id(),
        width: session.width(),
        height: session.height(),
        frame_count: session.frame_count(),
        frames: session.frames(),
        trim_start_ms: timeline.trim_start_ms(),
        trim_end_ms: timeline.trim_end_ms(),
        cut_ranges: timeline.cut_ranges(),
        effective_duration_ms: timeline.effective_duration_ms(),
        annotations,
        export_options: options,
    };

    let canonical_bytes = serde_json::to_vec(&payload).unwrap_or_default();
    let (hi, lo) = deterministic_hash128(&canonical_bytes);
    format!("{hi:016x}{lo:016x}")
}

/// Appends `.gif` to `path` when missing WITHOUT stripping intermediate dot-separated segments
/// (e.g., `demo.v1` -> `demo.v1.gif`, `relatorio.2026.final` -> `relatorio.2026.final.gif`),
/// while preserving existing `.gif` / `.GIF` extensions without duplicating (ref. B-014).
pub fn ensure_gif_extension(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }

    let Some(file_name) = path.file_name() else {
        return path.to_path_buf();
    };

    let bytes = file_name.as_encoded_bytes();
    let already_has_gif = bytes.len() > 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".gif");
    if already_has_gif {
        return path.to_path_buf();
    }

    let mut out = path.as_os_str().to_os_string();
    out.push(".gif");
    PathBuf::from(out)
}

/// Coordinates cached GIF89a generation (`<session_dir>/export_cache.gif`), safe atomic saving
/// (`error.save.failed`), and atomic clipboard file staging (`<session_dir>/clipboard.gif`).
#[derive(Debug, Clone, Default)]
pub struct ExportService {
    encoder: GifEncoder,
    last_session_dir: Option<PathBuf>,
    last_signature: Option<String>,
    generation_count: u64,
}

impl ExportService {
    pub const fn new() -> Self {
        Self {
            encoder: GifEncoder::new(),
            last_session_dir: None,
            last_signature: None,
            generation_count: 0,
        }
    }

    pub const fn with_encoder(encoder: GifEncoder) -> Self {
        Self {
            encoder,
            last_session_dir: None,
            last_signature: None,
            generation_count: 0,
        }
    }

    /// Number of full GIF89a encoding runs executed by this service instance (excluding cache hits).
    pub const fn generation_count(&self) -> u64 {
        self.generation_count
    }

    pub fn last_signature(&self) -> Option<&str> {
        self.last_signature.as_deref()
    }

    pub fn invalidate_cache(&mut self) {
        self.last_session_dir = None;
        self.last_signature = None;
    }

    pub fn cache_path_for(session: &RecordingSession) -> PathBuf {
        session.root_dir().join(EXPORT_CACHE_FILENAME)
    }

    pub fn clipboard_path_for(session: &RecordingSession) -> PathBuf {
        session.root_dir().join(CLIPBOARD_STAGE_FILENAME)
    }

    /// Generates `<session_dir>/export_cache.gif` or reuses it immediately if its deterministic
    /// signature matches and the cached file on disk is an intact GIF89a stream.
    pub fn generate_or_reuse<F>(
        &mut self,
        session: &RecordingSession,
        timeline: &TimelineState,
        annotations: &[Annotation],
        options: &ExportOptions,
        cancel: Option<&AtomicBool>,
        mut on_progress: F,
    ) -> Result<ExportArtifact>
    where
        F: FnMut(u8),
    {
        check_cancelled(cancel)?;
        options.validate()?;

        let spans = timeline.active_frame_spans();
        if spans.is_empty() || timeline.effective_duration_ms() == 0 {
            return Err(LiteGifError::new(
                "error.timeline.empty",
                "timeline has no active segments to export",
            ));
        }

        let signature = compute_export_signature(session, timeline, annotations, options);
        let cache_path = Self::cache_path_for(session);
        let sig_path = session.root_dir().join(EXPORT_CACHE_SIG_FILENAME);

        if self.is_valid_cache_hit(session.root_dir(), &cache_path, &sig_path, &signature) {
            if let Ok(meta) = fs::metadata(&cache_path) {
                on_progress(100);
                self.last_session_dir = Some(session.root_dir().to_path_buf());
                self.last_signature = Some(signature.clone());
                return Ok(ExportArtifact {
                    path: cache_path,
                    byte_size: meta.len(),
                    signature,
                    cache_hit: true,
                });
            }
        }

        let stats = self.encoder.encode(
            session,
            timeline,
            annotations,
            options,
            &cache_path,
            cancel,
            on_progress,
        )?;

        let _ = write_text_atomic(&sig_path, &signature);
        self.last_session_dir = Some(session.root_dir().to_path_buf());
        self.last_signature = Some(signature.clone());
        self.generation_count += 1;

        Ok(ExportArtifact {
            path: cache_path,
            byte_size: stats.byte_size,
            signature,
            cache_hit: false,
        })
    }

    /// Saves the GIF atomically to `dest_path`:
    /// - Appends `.gif` safely preserving dotted names like `demo.v1.gif` (ref. B-014).
    /// - Reuses `<session_dir>/export_cache.gif` when signature matches.
    /// - Converts any destination `create_dir_all`, permission, parent-is-file, or rename failure
    ///   into domain error `error.save.failed` without panicking (ref. B-015).
    /// - Updates `last_save_dir` and `last_profile` in `AppSettings` when `settings_ctx` is provided.
    #[allow(clippy::too_many_arguments)]
    pub fn save_gif<F>(
        &mut self,
        session: &RecordingSession,
        timeline: &TimelineState,
        annotations: &[Annotation],
        options: &ExportOptions,
        dest_path: &Path,
        settings_ctx: Option<(&SettingsStore, &mut AppSettings)>,
        cancel: Option<&AtomicBool>,
        on_progress: F,
    ) -> Result<ExportArtifact>
    where
        F: FnMut(u8),
    {
        check_cancelled(cancel)?;
        let final_dest = ensure_gif_extension(dest_path);
        validate_save_destination(&final_dest)?;

        let cached =
            self.generate_or_reuse(session, timeline, annotations, options, cancel, on_progress)?;

        let byte_size = atomic_copy_file(&cached.path, &final_dest, "error.save.failed", cancel)?;

        if let Some((store, settings)) = settings_ctx {
            settings.last_profile = options.profile;
            if let Some(parent) = final_dest.parent() {
                if !parent.as_os_str().is_empty() {
                    settings.last_save_dir = parent.to_string_lossy().into_owned();
                }
            }
            let _ = store.save_atomic(settings);
        }

        Ok(ExportArtifact {
            path: final_dest,
            byte_size,
            signature: cached.signature,
            cache_hit: cached.cache_hit,
        })
    }

    /// Atomically stages `<session_dir>/clipboard.gif` from the cached/generated GIF89a export
    /// so platform clipboard adapters can place the file onto the native OS clipboard.
    pub fn stage_clipboard_gif<F>(
        &mut self,
        session: &RecordingSession,
        timeline: &TimelineState,
        annotations: &[Annotation],
        options: &ExportOptions,
        cancel: Option<&AtomicBool>,
        on_progress: F,
    ) -> Result<ExportArtifact>
    where
        F: FnMut(u8),
    {
        check_cancelled(cancel)?;
        let cached =
            self.generate_or_reuse(session, timeline, annotations, options, cancel, on_progress)?;

        let stage_path = Self::clipboard_path_for(session);
        let byte_size =
            atomic_copy_file(&cached.path, &stage_path, "error.clipboard.failed", cancel)?;

        Ok(ExportArtifact {
            path: stage_path,
            byte_size,
            signature: cached.signature,
            cache_hit: cached.cache_hit,
        })
    }

    fn is_valid_cache_hit(
        &self,
        session_dir: &Path,
        cache_path: &Path,
        sig_path: &Path,
        expected_sig: &str,
    ) -> bool {
        let sig_matches = if self.last_session_dir.as_deref() == Some(session_dir)
            && self.last_signature.as_deref() == Some(expected_sig)
        {
            true
        } else if let Ok(disk_sig) = fs::read_to_string(sig_path) {
            disk_sig.trim() == expected_sig
        } else {
            false
        };

        if !sig_matches {
            return false;
        }

        has_valid_gif89a_header(cache_path)
    }
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> Result<()> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(LiteGifError::new(
            CANCELLED_ERROR_CODE,
            "export cancelled by user",
        ));
    }
    Ok(())
}

fn validate_save_destination(final_dest: &Path) -> Result<()> {
    if final_dest.as_os_str().is_empty() || final_dest.file_name().is_none() {
        return Err(LiteGifError::new(
            "error.save.failed",
            "destination GIF path is empty or missing a file name",
        ));
    }
    if final_dest.is_dir() {
        return Err(LiteGifError::new(
            "error.save.failed",
            "destination path points to an existing directory",
        ));
    }
    Ok(())
}

fn has_valid_gif89a_header(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let Ok(meta) = f.metadata() else {
        return false;
    };
    if meta.len() < 14 {
        return false;
    }
    let mut header = [0_u8; 6];
    if f.read_exact(&mut header).is_err() {
        return false;
    }
    &header == b"GIF89a"
}

fn atomic_copy_file(
    src: &Path,
    dst: &Path,
    error_code: &'static str,
    cancel: Option<&AtomicBool>,
) -> Result<u64> {
    if dst.as_os_str().is_empty() || dst.file_name().is_none() || dst.is_dir() {
        return Err(LiteGifError::new(
            error_code,
            "invalid destination file path",
        ));
    }

    if let Some(parent) = dst.parent() {
        if !parent.as_os_str().is_empty() {
            if parent.is_file() {
                return Err(LiteGifError::new(
                    error_code,
                    "destination parent path is an existing regular file",
                ));
            }
            fs::create_dir_all(parent)
                .map_err(|err| LiteGifError::new(error_code, err.to_string()))?;
        }
    }

    let tmp_dst = temp_path_for(dst);

    let copy_res = (|| -> std::io::Result<u64> {
        let src_file = File::open(src)?;
        let mut reader = BufReader::new(src_file);
        let dst_file = File::create(&tmp_dst)?;
        let mut writer = BufWriter::new(dst_file);
        let copied = io::copy(&mut reader, &mut writer)?;
        writer.flush()?;
        let inner = writer
            .into_inner()
            .map_err(io::IntoInnerError::into_error)?;
        inner.sync_all()?;
        Ok(copied)
    })();

    let copied_bytes = match copy_res {
        Ok(bytes) => bytes,
        Err(err) => {
            let _ = fs::remove_file(&tmp_dst);
            return Err(LiteGifError::new(error_code, err.to_string()));
        }
    };

    if let Err(err) = check_cancelled(cancel) {
        let _ = fs::remove_file(&tmp_dst);
        return Err(err);
    }

    fs::rename(&tmp_dst, dst).map_err(|err| {
        let _ = fs::remove_file(&tmp_dst);
        LiteGifError::new(error_code, err.to_string())
    })?;

    Ok(copied_bytes)
}

fn write_text_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = temp_path_for(path);
    let res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.flush()?;
        Ok(())
    })();
    if let Err(err) = res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

fn deterministic_hash128(bytes: &[u8]) -> (u64, u64) {
    // Lane A: FNV-1a 64-bit
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    // Lane B: SplitMix64-seeded secondary accumulator
    let mut h2: u64 = 0x9e37_79b9_7f4a_7c15 ^ (bytes.len() as u64);

    for (idx, &b) in bytes.iter().enumerate() {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);

        let mixed = u64::from(b).wrapping_add((idx as u64).wrapping_mul(0x517c_c1b7_2722_0a95));
        h2 = (h2 ^ mixed)
            .rotate_left(11)
            .wrapping_mul(0xbf58_476d_1ce4_e5b9);
    }

    h2 = (h2 ^ (h2 >> 30)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h2 ^= h2 >> 31;

    (h1, h2)
}
