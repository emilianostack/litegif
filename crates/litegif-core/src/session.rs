use std::env;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use image::codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::errors::{LiteGifError, Result};

pub const SESSION_DIR_PREFIX: &str = "litegif-session-";
pub const DEFAULT_FRAME_DURATION_MS: u64 = 67;
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;
pub const MANIFEST_FILENAME: &str = "manifest.json";
pub const FRAMES_SUBDIR: &str = "frames";

static SESSION_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameMeta {
    pub index: usize,
    pub filename: String,
    pub timestamp_ms: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionManifest {
    pub schema_version: u32,
    pub session_id: String,
    pub width: u32,
    pub height: u32,
    pub default_frame_ms: u64,
    pub total_duration_ms: u64,
    pub frames: Vec<FrameMeta>,
}

#[derive(Debug, Clone)]
pub struct RecordingSession {
    session_id: String,
    root_dir: PathBuf,
    frames_dir: PathBuf,
    width: u32,
    height: u32,
    default_frame_ms: u64,
    frames: Vec<FrameMeta>,
    finalized: bool,
}

impl RecordingSession {
    fn new_at(session_id: String, root_dir: PathBuf, default_frame_ms: u64) -> Self {
        let frames_dir = root_dir.join(FRAMES_SUBDIR);
        Self {
            session_id,
            root_dir,
            frames_dir,
            width: 0,
            height: 0,
            default_frame_ms: default_frame_ms.max(1),
            frames: Vec::new(),
            finalized: false,
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    pub fn frames_dir(&self) -> &Path {
        &self.frames_dir
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root_dir.join(MANIFEST_FILENAME)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn default_frame_ms(&self) -> u64 {
        self.default_frame_ms
    }

    pub fn frames(&self) -> &[FrameMeta] {
        &self.frames
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn total_duration_ms(&self) -> u64 {
        self.frames.iter().map(|f| f.duration_ms).sum()
    }

    pub fn is_finalized(&self) -> bool {
        self.finalized
    }

    pub fn frame_path(&self, index: usize) -> Option<PathBuf> {
        let meta = self.frames.get(index)?;
        Some(self.frames_dir.join(&meta.filename))
    }

    /// Appends a captured RGBA frame to `<session>/frames/000001.png`...
    /// Updates the previous frame's `duration_ms` to `max(1, timestamp_ms - prev.timestamp_ms)`
    /// while keeping `default_frame_ms` (67 ms by default) on the newest trailing frame.
    pub fn add_frame(&mut self, image: &RgbaImage, timestamp_ms: u64) -> Result<&FrameMeta> {
        if self.finalized {
            return Err(LiteGifError::new(
                "error.recording.disk_failed",
                "cannot add frames to an already finalized session",
            ));
        }

        let img_w = image.width();
        let img_h = image.height();
        if img_w == 0 || img_h == 0 {
            return Err(LiteGifError::new(
                "error.recording.disk_failed",
                "captured frame has zero width or height",
            ));
        }

        if self.frames.is_empty() {
            self.width = img_w;
            self.height = img_h;
        } else if img_w != self.width || img_h != self.height {
            return Err(LiteGifError::new(
                "error.recording.disk_failed",
                format!(
                    "frame dimension mismatch: expected {}x{}, got {}x{}",
                    self.width, self.height, img_w, img_h
                ),
            ));
        }

        let next_index = self.frames.len();
        let seq = next_index + 1;
        let filename = format!("{seq:06}.png");
        let final_path = self.frames_dir.join(&filename);
        write_png_atomic(&final_path, image)?;

        if let Some(prev) = self.frames.last_mut() {
            let delta = timestamp_ms.saturating_sub(prev.timestamp_ms);
            prev.duration_ms = delta.max(1);
        }

        self.frames.push(FrameMeta {
            index: next_index,
            filename,
            timestamp_ms,
            duration_ms: self.default_frame_ms,
        });

        self.frames.last().ok_or_else(|| {
            LiteGifError::new(
                "error.recording.disk_failed",
                "failed to record frame metadata",
            )
        })
    }

    /// Loads an RGBA frame from disk by 0-based index.
    pub fn load_frame(&self, index: usize) -> Result<RgbaImage> {
        let Some(path) = self.frame_path(index) else {
            return Err(LiteGifError::new(
                "error.editor.frame_load_failed",
                format!("frame index out of bounds: {index}"),
            ));
        };
        let dyn_img = image::open(&path)
            .map_err(|err| LiteGifError::new("error.editor.frame_load_failed", err.to_string()))?;
        Ok(dyn_img.into_rgba8())
    }

    /// Finalizes the recording session by writing `manifest.json` atomically.
    /// If 0 frames were captured, safely removes the session directory and returns `error.recording.empty`.
    pub fn finalize(&mut self) -> Result<SessionManifest> {
        if self.frames.is_empty() {
            if let Some(parent) = self.root_dir.parent() {
                if let Ok(mgr) = SessionManager::new(parent) {
                    let _ = mgr.cleanup_session(&self.root_dir);
                }
            }
            return Err(LiteGifError::new(
                "error.recording.empty",
                "recording finished with zero captured frames",
            ));
        }

        let manifest = SessionManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            session_id: self.session_id.clone(),
            width: self.width,
            height: self.height,
            default_frame_ms: self.default_frame_ms,
            total_duration_ms: self.total_duration_ms(),
            frames: self.frames.clone(),
        };

        let bytes = serde_json::to_vec_pretty(&manifest)
            .map_err(|err| LiteGifError::new("error.recording.disk_failed", err.to_string()))?;
        let manifest_path = self.manifest_path();
        let pid = std::process::id();
        let tmp_path = self.root_dir.join(format!("{MANIFEST_FILENAME}.{pid}.tmp"));

        let write_res = (|| -> std::io::Result<()> {
            let mut f = File::create(&tmp_path)?;
            f.write_all(&bytes)?;
            f.sync_all()?;
            Ok(())
        })();

        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(LiteGifError::new(
                "error.recording.disk_failed",
                err.to_string(),
            ));
        }

        fs::rename(&tmp_path, &manifest_path).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            LiteGifError::new("error.recording.disk_failed", err.to_string())
        })?;

        self.finalized = true;
        Ok(manifest)
    }

    /// Reopens a finalized session from its directory on disk, validating `manifest.json`.
    pub fn load_from_dir(session_dir: &Path) -> Result<Self> {
        let manifest_path = session_dir.join(MANIFEST_FILENAME);
        let bytes = fs::read(&manifest_path)
            .map_err(|err| LiteGifError::new("error.recording.disk_failed", err.to_string()))?;
        let manifest: SessionManifest = serde_json::from_slice(&bytes)
            .map_err(|err| LiteGifError::new("error.recording.disk_failed", err.to_string()))?;

        if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
            return Err(LiteGifError::new(
                "error.recording.disk_failed",
                format!(
                    "unsupported manifest schema_version: {}",
                    manifest.schema_version
                ),
            ));
        }

        for frame in &manifest.frames {
            if !is_safe_plain_filename(&frame.filename) {
                return Err(LiteGifError::new(
                    "error.recording.disk_failed",
                    format!("unsafe frame filename in manifest: {}", frame.filename),
                ));
            }
        }

        Ok(Self {
            session_id: manifest.session_id,
            root_dir: session_dir.to_path_buf(),
            frames_dir: session_dir.join(FRAMES_SUBDIR),
            width: manifest.width,
            height: manifest.height,
            default_frame_ms: manifest.default_frame_ms.max(1),
            frames: manifest.frames,
            finalized: true,
        })
    }
}

#[derive(Debug, Clone)]
pub struct SessionManager {
    base_temp: PathBuf,
    default_frame_ms: u64,
}

impl SessionManager {
    pub fn new(base_temp: impl Into<PathBuf>) -> Result<Self> {
        let base_temp = base_temp.into();
        fs::create_dir_all(&base_temp)
            .map_err(|err| LiteGifError::new("error.recording.disk_failed", err.to_string()))?;
        Ok(Self {
            base_temp,
            default_frame_ms: DEFAULT_FRAME_DURATION_MS,
        })
    }

    pub fn with_system_temp() -> Result<Self> {
        Self::new(env::temp_dir())
    }

    pub fn with_default_frame_ms(mut self, default_frame_ms: u64) -> Self {
        self.default_frame_ms = default_frame_ms.max(1);
        self
    }

    pub fn base_temp(&self) -> &Path {
        &self.base_temp
    }

    pub fn default_frame_ms(&self) -> u64 {
        self.default_frame_ms
    }

    /// Creates `<base_temp>/litegif-session-<id_hex>/` and its `frames/` subdirectory.
    pub fn create_session(&self) -> Result<RecordingSession> {
        fs::create_dir_all(&self.base_temp)
            .map_err(|err| LiteGifError::new("error.recording.disk_failed", err.to_string()))?;

        for attempt in 0..32_u64 {
            let id_hex = generate_session_id_hex(attempt);
            let dir_name = format!("{SESSION_DIR_PREFIX}{id_hex}");
            let session_dir = self.base_temp.join(dir_name);

            match fs::create_dir(&session_dir) {
                Ok(()) => {
                    let frames_dir = session_dir.join(FRAMES_SUBDIR);
                    if let Err(err) = fs::create_dir(&frames_dir) {
                        let _ = fs::remove_dir_all(&session_dir);
                        return Err(LiteGifError::new(
                            "error.recording.disk_failed",
                            err.to_string(),
                        ));
                    }
                    return Ok(RecordingSession::new_at(
                        id_hex,
                        session_dir,
                        self.default_frame_ms,
                    ));
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => {
                    return Err(LiteGifError::new(
                        "error.recording.disk_failed",
                        err.to_string(),
                    ));
                }
            }
        }

        Err(LiteGifError::new(
            "error.recording.disk_failed",
            "could not allocate a unique session directory",
        ))
    }

    pub fn discard_session(&self, session: &RecordingSession) -> Result<bool> {
        self.cleanup_session(session.root_dir())
    }

    /// Safely removes a session directory after validating:
    /// 1. It is not a symlink at the root (`symlink_metadata` check).
    /// 2. Its directory name has the required `litegif-session-` prefix.
    /// 3. Its canonicalized path is a direct child strictly contained within canonical `base_temp`.
    pub fn cleanup_session(&self, session_dir: &Path) -> Result<bool> {
        let meta = match fs::symlink_metadata(session_dir) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(err) => {
                return Err(LiteGifError::new(
                    "error.recording.disk_failed",
                    err.to_string(),
                ));
            }
        };

        if meta.file_type().is_symlink() {
            return Err(LiteGifError::new(
                "error.session.unsafe_path",
                "refusing to follow symlink at session root",
            ));
        }

        if !meta.file_type().is_dir() {
            return Err(LiteGifError::new(
                "error.session.unsafe_path",
                "session target is not a directory",
            ));
        }

        if !has_valid_session_dir_name(session_dir) {
            return Err(LiteGifError::new(
                "error.session.unsafe_path",
                "directory does not match litegif-session-* prefix",
            ));
        }

        let canon_base = fs::canonicalize(&self.base_temp)
            .map_err(|err| LiteGifError::new("error.session.unsafe_path", err.to_string()))?;
        let canon_target = fs::canonicalize(session_dir)
            .map_err(|err| LiteGifError::new("error.session.unsafe_path", err.to_string()))?;

        if canon_target == canon_base
            || !canon_target.starts_with(&canon_base)
            || canon_target.parent() != Some(canon_base.as_path())
            || !has_valid_session_dir_name(&canon_target)
        {
            return Err(LiteGifError::new(
                "error.session.unsafe_path",
                "session directory is outside canonical base_temp containment",
            ));
        }

        fs::remove_dir_all(session_dir)
            .map_err(|err| LiteGifError::new("error.recording.disk_failed", err.to_string()))?;
        Ok(true)
    }

    /// Removes all orphan `litegif-session-*` directories inside `base_temp` without following symlinks.
    pub fn cleanup_orphans(&self) -> Result<usize> {
        self.cleanup_orphans_older_than(Duration::ZERO, None)
    }

    /// Removes orphan `litegif-session-*` directories inside `base_temp` whose age is `>= min_age`,
    /// skipping symlinks, unrelated files/folders, and an optional active `exclude_session_dir`.
    pub fn cleanup_orphans_older_than(
        &self,
        min_age: Duration,
        exclude_session_dir: Option<&Path>,
    ) -> Result<usize> {
        if !self.base_temp.exists() {
            return Ok(0);
        }

        let excluded_canon = exclude_session_dir.and_then(|p| fs::canonicalize(p).ok());
        let now = SystemTime::now();
        let mut removed = 0_usize;

        let entries = fs::read_dir(&self.base_temp)
            .map_err(|err| LiteGifError::new("error.recording.disk_failed", err.to_string()))?;

        for entry_res in entries {
            let Ok(entry) = entry_res else {
                continue;
            };
            let path = entry.path();
            if !has_valid_session_dir_name(&path) {
                continue;
            }

            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                continue;
            }

            if let Some(ref excl) = excluded_canon {
                if let Ok(candidate_canon) = fs::canonicalize(&path) {
                    if &candidate_canon == excl {
                        continue;
                    }
                }
            }

            if !min_age.is_zero() {
                if let Ok(modified) = meta.modified() {
                    let age = now.duration_since(modified).unwrap_or(Duration::ZERO);
                    if age < min_age {
                        continue;
                    }
                }
            }

            if self.cleanup_session(&path)? {
                removed += 1;
            }
        }

        Ok(removed)
    }
}

fn has_valid_session_dir_name(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some(suffix) = name.strip_prefix(SESSION_DIR_PREFIX) else {
        return false;
    };
    !suffix.is_empty()
        && suffix
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

fn is_safe_plain_filename(name: &str) -> bool {
    if name.is_empty() || name.contains('/') || name.contains('\\') {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

fn write_png_atomic(target_path: &Path, image: &RgbaImage) -> Result<()> {
    let parent = target_path.parent().ok_or_else(|| {
        LiteGifError::new("error.recording.disk_failed", "frame path has no parent")
    })?;
    let file_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("frame.png");
    let pid = std::process::id();
    let tmp_path = parent.join(format!("{file_name}.{pid}.tmp"));

    let encode_res = (|| -> Result<()> {
        let file = File::create(&tmp_path)
            .map_err(|err| LiteGifError::new("error.recording.disk_failed", err.to_string()))?;
        let mut writer = BufWriter::new(file);
        // Temporary frames favour speed: fast deflate is ~6x quicker than the default level
        // (1080p: ~33 ms vs ~210 ms) for ~2x larger files that are deleted after the export.
        let encoder = PngEncoder::new_with_quality(
            &mut writer,
            CompressionType::Fast,
            PngFilterType::Adaptive,
        );
        encoder
            .write_image(
                image.as_raw(),
                image.width(),
                image.height(),
                ExtendedColorType::Rgba8,
            )
            .map_err(|err| LiteGifError::new("error.recording.disk_failed", err.to_string()))?;
        writer
            .flush()
            .map_err(|err| LiteGifError::new("error.recording.disk_failed", err.to_string()))?;
        Ok(())
    })();

    if let Err(err) = encode_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    fs::rename(&tmp_path, target_path).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        LiteGifError::new("error.recording.disk_failed", err.to_string())
    })
}

fn generate_session_id_hex(attempt: u64) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let pid = u64::from(std::process::id());
    let seq = SESSION_COUNTER.fetch_add(1, Ordering::Relaxed);

    // SplitMix64 mixing for clean, non-predictable 16-hex-digit session identifiers.
    let mut z = nanos
        .wrapping_add(pid.rotate_left(17))
        .wrapping_add(seq.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(attempt.rotate_left(31));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;

    format!("{z:016x}")
}
