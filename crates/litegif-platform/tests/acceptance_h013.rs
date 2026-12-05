use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use image::{ImageFormat, Rgba, RgbaImage};
use litegif_core::annotations::{AnnotationStore, DEFAULT_ANNOTATION_COLOR};
use litegif_core::errors::{LiteGifError, Result};
use litegif_core::export_service::{
    ExportService, CLIPBOARD_STAGE_FILENAME, EXPORT_CACHE_FILENAME,
};
use litegif_core::i18n::I18nCatalog;
use litegif_core::models::{CaptureRect, Language, QualityProfileId, MIN_CAPTURE_SIZE_PX};
use litegif_core::profiles::ExportOptions;
use litegif_core::session::{
    RecordingSession, SessionManager, DEFAULT_FRAME_DURATION_MS, SESSION_DIR_PREFIX,
};
use litegif_core::timeline::TimelineState;
use litegif_platform::payloads::{
    build_dropfiles_utf16le, build_file_uri, build_gnome_copied_files_payload,
    build_osascript_clipboard_args, build_uri_list_payload, is_ignored_window_title,
    normalize_monitors, normalize_windows, rect_intersection, stitch_monitors_region,
    strip_windows_verbatim_prefix, validate_capture_rect, virtual_desktop_bounds,
    DROPFILES_HEADER_SIZE, MIN_CAPTURE_DIMENSION,
};
use litegif_platform::recording::{
    DEFAULT_CAPTURE_INTERVAL_MS, DEFAULT_COUNTDOWN_TICKS, DEFAULT_COUNTDOWN_TICK_MS,
};
use litegif_platform::{
    create_platform_bundle, detect_system_language, enable_dpi_awareness, ensure_console_for_cli,
    CaptureTarget, ClipboardAdapter, MonitorInfo, PermissionChecker, RecordingConfig,
    RecordingController, RecordingState, ScreenCapturer, WindowInfo, WindowProvider,
};

static QA_SANDBOX_SEQ: AtomicU64 = AtomicU64::new(1);

struct QaSandbox {
    root: PathBuf,
}

impl QaSandbox {
    fn new(tag: &str) -> Self {
        let pid = std::process::id();
        let seq = QA_SANDBOX_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = env::temp_dir().join(format!("litegif-qa-h013-{tag}-{pid}-{seq}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create QA sandbox directory");
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for QaSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn list_session_dirs(base: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(base) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(SESSION_DIR_PREFIX))
        })
        .collect()
}

struct StubPermission {
    allowed: bool,
}

impl PermissionChecker for StubPermission {
    fn has_screen_recording_permission(&self) -> bool {
        self.allowed
    }
}

struct DynamicWindowProvider {
    live_rect: Arc<Mutex<CaptureRect>>,
}

impl DynamicWindowProvider {
    fn new(initial: CaptureRect) -> (Self, Arc<Mutex<CaptureRect>>) {
        let shared = Arc::new(Mutex::new(initial));
        (
            Self {
                live_rect: Arc::clone(&shared),
            },
            shared,
        )
    }
}

impl WindowProvider for DynamicWindowProvider {
    fn list_windows(&self) -> Result<Vec<WindowInfo>> {
        let rect = *self.live_rect.lock().unwrap();
        Ok(vec![WindowInfo {
            id: 700,
            title: "LiteGif Demo Window".to_string(),
            rect,
        }])
    }

    fn window_rect(&self, window_id: u64) -> Result<CaptureRect> {
        if window_id == 700 {
            Ok(*self.live_rect.lock().unwrap())
        } else {
            Err(LiteGifError::new(
                "error.capture.failed",
                "target window closed",
            ))
        }
    }
}

struct CaptureSignal {
    ticks: Mutex<usize>,
    cvar: Condvar,
}

impl CaptureSignal {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            ticks: Mutex::new(0),
            cvar: Condvar::new(),
        })
    }

    fn notify_tick(&self) -> usize {
        let mut guard = self.ticks.lock().unwrap();
        *guard += 1;
        let current = *guard;
        self.cvar.notify_all();
        current
    }

    fn wait_until_at_least(&self, expected: usize, timeout: Duration) -> usize {
        let deadline = Instant::now() + timeout;
        let mut guard = self.ticks.lock().unwrap();
        while *guard < expected {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next_guard, wait_res) = self.cvar.wait_timeout(guard, remaining).unwrap();
            guard = next_guard;
            if wait_res.timed_out() {
                break;
            }
        }
        *guard
    }
}

enum CaptureBehavior {
    UiScene,
    AlwaysFail,
    TransientFailOnce { fail_on_call: usize },
    SabotageDiskAfterFirstFrame { base_temp: PathBuf },
}

struct ProgrammableCapturer {
    signal: Arc<CaptureSignal>,
    calls: Arc<AtomicUsize>,
    behavior: CaptureBehavior,
    disk_sabotaged: bool,
}

impl ProgrammableCapturer {
    fn new(signal: Arc<CaptureSignal>, behavior: CaptureBehavior) -> (Self, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        (
            Self {
                signal,
                calls: Arc::clone(&calls),
                behavior,
                disk_sabotaged: false,
            },
            calls,
        )
    }
}

impl ScreenCapturer for ProgrammableCapturer {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>> {
        Ok(vec![MonitorInfo {
            id: 1,
            name: "Primary Display".to_string(),
            rect: CaptureRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            is_primary: true,
            scale_factor_milli: 1000,
        }])
    }

    fn capture_rect(&mut self, rect: CaptureRect) -> Result<RgbaImage> {
        let call_idx = self.calls.fetch_add(1, Ordering::SeqCst);
        match &self.behavior {
            CaptureBehavior::UiScene => {
                let frame = synthesize_ui_scene(rect.width, rect.height, call_idx);
                self.signal.notify_tick();
                Ok(frame)
            }
            CaptureBehavior::AlwaysFail => {
                self.signal.notify_tick();
                Err(LiteGifError::new(
                    "error.capture.failed",
                    "simulated display adapter failure",
                ))
            }
            CaptureBehavior::TransientFailOnce { fail_on_call } => {
                if call_idx == *fail_on_call {
                    self.signal.notify_tick();
                    return Err(LiteGifError::new(
                        "error.capture.failed",
                        "transient frame grab timeout",
                    ));
                }
                let frame = synthesize_ui_scene(rect.width, rect.height, call_idx);
                self.signal.notify_tick();
                Ok(frame)
            }
            CaptureBehavior::SabotageDiskAfterFirstFrame { base_temp } => {
                // Desde a H-017 o PNG e gravado numa thread separada: o 1o quadro pode ainda nao
                // estar no disco na 2a captura, entao tenta a cada captura ate conseguir.
                if call_idx >= 1 && !self.disk_sabotaged {
                    self.disk_sabotaged = sabotage_next_frame_paths(base_temp);
                }
                let frame = synthesize_ui_scene(rect.width, rect.height, call_idx);
                self.signal.notify_tick();
                Ok(frame)
            }
        }
    }
}

fn synthesize_ui_scene(width: u32, height: u32, frame_idx: usize) -> RgbaImage {
    let mut img = RgbaImage::new(width, height);
    let cursor_x = ((frame_idx as u32) * 14 + 24) % width.max(1);
    let cursor_y = ((frame_idx as u32) * 8 + 36) % height.max(1);

    for y in 0..height {
        for x in 0..width {
            let px = if y < 28 {
                // Header bar with subtle horizontal gradient
                let r = (24 + (x * 90) / width.max(1)) as u8;
                let g = (40 + (y * 60) / 28) as u8;
                [r, g, 118, 255]
            } else if x < width / 4 {
                // Sidebar with fine vertical gradient
                let shade = (32 + (y * 48) / height.max(1)) as u8;
                [
                    shade,
                    shade.saturating_add(10),
                    shade.saturating_add(24),
                    255,
                ]
            } else if x.abs_diff(cursor_x) <= 6 && y.abs_diff(cursor_y) <= 6 {
                // Moving accent indicator
                [239, 68, 68, 255]
            } else {
                // Rich gradient canvas exercising NeuQuant + dithering in High vs Light
                let r = (180 + ((x * 65) / width.max(1))) as u8;
                let g = (190 + ((y * 55) / height.max(1))) as u8;
                let b = (210 + (((x + y) * 35) / (width + height).max(1))) as u8;
                [r, g, b, 255]
            };
            img.put_pixel(x, y, Rgba(px));
        }
    }
    img
}

/// Bloqueia (com diretorios no lugar dos arquivos) os nomes dos proximos quadros nas pastas de
/// sessao que ja tem PNG. Devolve `true` se bloqueou alguma pasta.
fn sabotage_next_frame_paths(base_temp: &Path) -> bool {
    let mut png_dirs = Vec::new();
    for session_dir in list_session_dirs(base_temp) {
        collect_dirs_containing_pngs(&session_dir, &mut png_dirs);
    }
    let pid = std::process::id();
    for dir in &png_dirs {
        for idx in 2..=400 {
            for candidate in [format!("{idx:06}.png"), format!("{idx:06}.png.{pid}.tmp")] {
                let blocker = dir.join(candidate);
                if !blocker.exists() {
                    let _ = fs::create_dir_all(&blocker);
                }
            }
        }
    }
    !png_dirs.is_empty()
}

fn collect_dirs_containing_pngs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut has_png = false;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_dirs_containing_pngs(&p, out);
        } else if p
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            has_png = true;
        }
    }
    if has_png {
        out.push(dir.to_path_buf());
    }
}

fn verify_gif89a_binary(path: &Path) -> (u16, u16, usize) {
    let bytes = fs::read(path).expect("read exported GIF89a file");
    assert!(bytes.len() > 32, "GIF89a file must not be truncated");
    assert_eq!(&bytes[0..6], b"GIF89a", "missing GIF89a magic header");
    let width = u16::from_le_bytes([bytes[6], bytes[7]]);
    let height = u16::from_le_bytes([bytes[8], bytes[9]]);
    assert!(
        bytes.windows(11).any(|w| w == b"NETSCAPE2.0"),
        "GIF89a stream must include NETSCAPE2.0 infinite loop extension"
    );
    assert_eq!(
        bytes.last().copied(),
        Some(0x3B),
        "GIF89a stream must end with trailer byte 0x3B"
    );

    let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Gif)
        .expect("image crate must decode exported GIF89a stream")
        .to_rgba8();
    assert_eq!(decoded.dimensions(), (u32::from(width), u32::from(height)));

    (width, height, bytes.len())
}

struct RecordingClipboardProbe {
    copied_paths: Arc<Mutex<Vec<PathBuf>>>,
}

impl RecordingClipboardProbe {
    fn new() -> (Self, Arc<Mutex<Vec<PathBuf>>>) {
        let copied = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                copied_paths: Arc::clone(&copied),
            },
            copied,
        )
    }
}

impl ClipboardAdapter for RecordingClipboardProbe {
    fn copy_gif_file(&self, gif_path: &Path) -> Result<()> {
        if !gif_path.is_file() {
            return Err(LiteGifError::new(
                "error.clipboard.failed",
                "clipboard stage file missing",
            ));
        }
        let header = fs::read(gif_path)
            .map_err(|err| LiteGifError::new("error.clipboard.failed", err.to_string()))?;
        if !header.starts_with(b"GIF89a") {
            return Err(LiteGifError::new(
                "error.clipboard.failed",
                "clipboard stage is not GIF89a",
            ));
        }
        self.copied_paths
            .lock()
            .unwrap()
            .push(gif_path.to_path_buf());
        Ok(())
    }
}

#[test]
fn test_ct_h013_01_platform_contracts_monitors_windows_permissions_negative_desktop_and_hidpi_stitching(
) {
    assert_eq!(MIN_CAPTURE_DIMENSION, MIN_CAPTURE_SIZE_PX);
    assert_eq!(MIN_CAPTURE_DIMENSION, 16);

    enable_dpi_awareness();
    ensure_console_for_cli();
    let detected = detect_system_language();
    assert!(matches!(detected, Language::PtBr | Language::En));
    assert_eq!(Language::from_locale_tag("pt_BR.UTF-8"), Language::PtBr);
    assert_eq!(Language::from_locale_tag("en_US.UTF-8"), Language::En);

    // 100% PT-BR / EN parity for capture, permission, recording, and clipboard keys
    let pt_catalog = I18nCatalog::embedded(Language::PtBr).expect("load pt-BR catalog");
    let en_catalog = I18nCatalog::embedded(Language::En).expect("load en catalog");
    assert_eq!(pt_catalog.key_count(), en_catalog.key_count());
    for key in [
        "error.permission.screen_recording",
        "error.capture.no_target",
        "error.capture.failed",
        "error.area.too_small",
        "error.recording.empty",
        "error.clipboard.failed",
    ] {
        let pt_text = pt_catalog.t(key);
        let en_text = en_catalog.t(key);
        assert!(
            !pt_text.is_empty() && pt_text != key,
            "missing pt-BR key {key}"
        );
        assert!(
            !en_text.is_empty() && en_text != key,
            "missing en key {key}"
        );
    }

    // Native bundle instantiation & smoke check in interactive sessions
    let (mut native_cap, native_win, _native_perm, _native_clip) = create_platform_bundle();
    if let Ok(monitors) = native_cap.list_monitors() {
        if let Some(primary) = monitors.first() {
            assert!(primary.is_primary);
            assert!(primary.rect.width > 0 && primary.rect.height > 0);
            assert!(primary.scale_factor_milli > 0);
            if primary.rect.width >= 32 && primary.rect.height >= 32 {
                let sample_rect = CaptureRect {
                    x: primary.rect.x,
                    y: primary.rect.y,
                    width: 32,
                    height: 32,
                };
                if let Ok(sample_img) = native_cap.capture_rect(sample_rect) {
                    assert_eq!(sample_img.dimensions(), (32, 32));
                }
            }
        }
    }
    if let Ok(windows) = native_win.list_windows() {
        for w in &windows {
            assert!(!is_ignored_window_title(&w.title));
            assert!(w.rect.is_valid());
            assert!(w.rect.width >= 16 && w.rect.height >= 16);
        }
    }

    // Boundary validation for 16x16 px including negative virtual desktop coordinates
    assert!(validate_capture_rect(CaptureRect {
        x: -2560,
        y: -400,
        width: 16,
        height: 16,
    })
    .is_ok());
    assert_eq!(
        validate_capture_rect(CaptureRect {
            x: -2560,
            y: 0,
            width: 15,
            height: 16,
        })
        .unwrap_err()
        .code(),
        "error.area.too_small"
    );
    assert_eq!(
        validate_capture_rect(CaptureRect {
            x: 0,
            y: -100,
            width: 16,
            height: 15,
        })
        .unwrap_err()
        .code(),
        "error.area.too_small"
    );

    // Window normalization filters empty, Program Manager, <16x16, duplicates & sorts deterministically
    let normalized_wins = normalize_windows(vec![
        WindowInfo {
            id: 10,
            title: "   ".to_string(),
            rect: CaptureRect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
        },
        WindowInfo {
            id: 11,
            title: "program manager".to_string(),
            rect: CaptureRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
        },
        WindowInfo {
            id: 12,
            title: "Tooltip".to_string(),
            rect: CaptureRect {
                x: 10,
                y: 10,
                width: 16,
                height: 15,
            },
        },
        WindowInfo {
            id: 20,
            title: "  Zed Editor  ".to_string(),
            rect: CaptureRect {
                x: -1200,
                y: 40,
                width: 1000,
                height: 700,
            },
        },
        WindowInfo {
            id: 20,
            title: "Duplicate ID".to_string(),
            rect: CaptureRect {
                x: 0,
                y: 0,
                width: 500,
                height: 400,
            },
        },
        WindowInfo {
            id: 15,
            title: "Alacritty".to_string(),
            rect: CaptureRect {
                x: 50,
                y: 60,
                width: 16,
                height: 16,
            },
        },
    ]);
    assert_eq!(normalized_wins.len(), 2);
    assert_eq!(normalized_wins[0].id, 15);
    assert_eq!(normalized_wins[0].title, "Alacritty");
    assert_eq!(normalized_wins[1].id, 20);
    assert_eq!(normalized_wins[1].title, "Zed Editor");

    // Monitor normalization + negative virtual desktop bounds + duplicate primary deduplication
    assert!(virtual_desktop_bounds(&[]).is_none());
    let monitors = normalize_monitors(vec![
        MonitorInfo {
            id: 3,
            name: "Zero Area".to_string(),
            rect: CaptureRect {
                x: 0,
                y: 0,
                width: 0,
                height: 1080,
            },
            is_primary: true,
            scale_factor_milli: 1000,
        },
        MonitorInfo {
            id: 2,
            name: "  Left Secondary  ".to_string(),
            rect: CaptureRect {
                x: -1920,
                y: -120,
                width: 1920,
                height: 1080,
            },
            is_primary: true,
            scale_factor_milli: 1000,
        },
        MonitorInfo {
            id: 1,
            name: "   ".to_string(),
            rect: CaptureRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            is_primary: true,
            scale_factor_milli: 0,
        },
    ]);
    assert_eq!(monitors.len(), 2);
    assert_eq!(monitors.iter().filter(|m| m.is_primary).count(), 1);
    assert!(monitors[0].is_primary);
    let primary_defaulted = monitors.iter().find(|m| m.id == 1).unwrap();
    assert_eq!(primary_defaulted.name, "Monitor 1");
    assert_eq!(primary_defaulted.scale_factor_milli, 1000);

    let vbounds = virtual_desktop_bounds(&monitors).unwrap();
    assert_eq!(
        vbounds,
        CaptureRect {
            x: -1920,
            y: -120,
            width: 3840,
            height: 1200,
        }
    );
    assert!(rect_intersection(
        CaptureRect {
            x: -1920,
            y: 0,
            width: 100,
            height: 100,
        },
        CaptureRect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        }
    )
    .is_none());

    // Multi-monitor negative coordinate + Retina 2x physical buffer stitching
    let left_mon = MonitorInfo {
        id: 10,
        name: "Left 1x".to_string(),
        rect: CaptureRect {
            x: -160,
            y: -40,
            width: 160,
            height: 120,
        },
        is_primary: false,
        scale_factor_milli: 1000,
    };
    let right_retina = MonitorInfo {
        id: 11,
        name: "Right Retina 2x".to_string(),
        rect: CaptureRect {
            x: 0,
            y: -40,
            width: 160,
            height: 120,
        },
        is_primary: true,
        scale_factor_milli: 2000,
    };
    let left_buf = RgbaImage::from_pixel(160, 120, Rgba([220, 38, 38, 255]));
    // 2x Retina physical pixels (320x240) for logical 160x120 rect
    let right_buf = RgbaImage::from_pixel(320, 240, Rgba([22, 163, 74, 255]));

    let cross_seam_target = CaptureRect {
        x: -24,
        y: -20,
        width: 48,
        height: 32,
    };
    let stitched = stitch_monitors_region(
        cross_seam_target,
        &[
            (left_mon.clone(), left_buf.clone()),
            (right_retina, right_buf),
        ],
    )
    .expect("stitch across negative x=0 seam with Retina 2x scaling");
    assert_eq!(stitched.dimensions(), (48, 32));
    assert_eq!(*stitched.get_pixel(4, 10), Rgba([220, 38, 38, 255]));
    assert_eq!(*stitched.get_pixel(44, 10), Rgba([22, 163, 74, 255]));

    let offscreen_err = stitch_monitors_region(
        CaptureRect {
            x: 5000,
            y: 5000,
            width: 32,
            height: 32,
        },
        &[(left_mon, left_buf)],
    )
    .unwrap_err();
    assert_eq!(offscreen_err.code(), "error.capture.failed");

    // Permission denied & missing target checks in RecordingController
    let sandbox = QaSandbox::new("ct01-perms");
    let manager = SessionManager::new(sandbox.path()).unwrap();
    let (cap, _) = ProgrammableCapturer::new(CaptureSignal::new(), CaptureBehavior::UiScene);
    let (win, _) = DynamicWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 200,
        height: 150,
    });
    let mut denied_ctrl = RecordingController::new(
        Box::new(cap),
        Box::new(win),
        Box::new(StubPermission { allowed: false }),
        manager.clone(),
    );
    let perm_err = denied_ctrl
        .start_target(CaptureTarget::Area(CaptureRect {
            x: 0,
            y: 0,
            width: 64,
            height: 64,
        }))
        .unwrap_err();
    assert_eq!(perm_err.code(), "error.permission.screen_recording");
    assert!(list_session_dirs(sandbox.path()).is_empty());

    let (cap_ok, _) = ProgrammableCapturer::new(CaptureSignal::new(), CaptureBehavior::UiScene);
    let (win_ok, _) = DynamicWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 200,
        height: 150,
    });
    let mut target_ctrl = RecordingController::new(
        Box::new(cap_ok),
        Box::new(win_ok),
        Box::new(StubPermission { allowed: true }),
        manager,
    );
    assert_eq!(
        target_ctrl.start(None).unwrap_err().code(),
        "error.capture.no_target"
    );
}

#[test]
fn test_ct_h013_02_recording_controller_countdown_capture_stop_and_real_gif89a_export() {
    // Verify ADR / specification defaults: 3s countdown (3 x 1000ms) and ~15 FPS (67ms)
    let default_cfg = RecordingConfig::default();
    assert_eq!(default_cfg.countdown_ticks, DEFAULT_COUNTDOWN_TICKS);
    assert_eq!(default_cfg.countdown_ticks, 3);
    assert_eq!(
        default_cfg.countdown_tick_duration,
        Duration::from_millis(DEFAULT_COUNTDOWN_TICK_MS)
    );
    assert_eq!(default_cfg.countdown_tick_duration, Duration::from_secs(1));
    assert_eq!(
        default_cfg.frame_interval,
        Duration::from_millis(DEFAULT_CAPTURE_INTERVAL_MS)
    );
    assert_eq!(DEFAULT_CAPTURE_INTERVAL_MS, DEFAULT_FRAME_DURATION_MS);

    let sandbox = QaSandbox::new("ct02-e2e-export");
    let manager = SessionManager::new(sandbox.path()).unwrap();
    let signal = CaptureSignal::new();
    let (cap, _) = ProgrammableCapturer::new(Arc::clone(&signal), CaptureBehavior::UiScene);
    let initial_rect = CaptureRect {
        x: 40,
        y: 30,
        width: 320,
        height: 200,
    };
    let (win, live_rect) = DynamicWindowProvider::new(initial_rect);

    let fast_cfg = RecordingConfig::default()
        .with_countdown(3, Duration::from_millis(12))
        .with_frame_interval(Duration::from_millis(8));

    let mut ctrl = RecordingController::new(
        Box::new(cap),
        Box::new(win),
        Box::new(StubPermission { allowed: true }),
        manager.clone(),
    )
    .with_config(fast_cfg);

    let target = CaptureTarget::Window {
        id: 700,
        title: "LiteGif Demo Window".to_string(),
        fallback_rect: initial_rect,
    };
    assert_eq!(target.label(), "LiteGif Demo Window");
    assert_eq!(target.initial_rect(), initial_rect);

    ctrl.start_target(target)
        .expect("start recording with 3-tick countdown");
    assert!(ctrl.is_active());
    assert!(matches!(
        ctrl.state(),
        RecordingState::Countdown {
            remaining_secs: 1..=3
        } | RecordingState::Recording { .. }
    ));

    // Wait for first frames after countdown transitions into Recording
    let before_resize = signal.wait_until_at_least(3, Duration::from_secs(3));
    assert!(before_resize >= 3);

    // Resize target window mid-recording; RecordingController must normalize back to 320x200
    *live_rect.lock().unwrap() = CaptureRect {
        x: 60,
        y: 50,
        width: 400,
        height: 250,
    };
    let after_resize = signal.wait_until_at_least(8, Duration::from_secs(3));
    assert!(after_resize >= 8);

    let session = ctrl
        .stop()
        .expect("stop recording and finalize manifest.json");
    assert_eq!(ctrl.state(), RecordingState::Idle);
    assert!(!ctrl.is_active());
    assert!(session.is_finalized());
    assert_eq!(session.width(), 320);
    assert_eq!(session.height(), 200);
    assert!(session.frame_count() >= 8);

    // Reload session from disk to prove atomic manifest.json + PNG persistence
    let reloaded = RecordingSession::load_from_dir(session.root_dir())
        .expect("reload finalized RecordingSession from disk");
    assert_eq!(reloaded.frame_count(), session.frame_count());
    assert_eq!(reloaded.width(), 320);
    assert_eq!(reloaded.height(), 200);

    // Chain into TimelineState + AnnotationStore + ExportService (real GIF89a export!)
    let timeline = TimelineState::new(reloaded.frames());
    let mut annotations = AnnotationStore::new();
    annotations
        .add_text("H-013 QA OK", DEFAULT_ANNOTATION_COLOR, 320, 200)
        .expect("add text annotation");

    let mut export_service = ExportService::new();
    let export_dir = sandbox.path().join("exports");

    // Export High profile with dotted filename without .gif extension (B-014 regression check)
    let high_opts = ExportOptions::new(QualityProfileId::High);
    let high_saved = export_service
        .save_gif(
            &reloaded,
            &timeline,
            annotations.items(),
            &high_opts,
            &export_dir.join("demo.v1"),
            None,
            None,
            |_| {},
        )
        .expect("export High GIF89a via ExportService");
    assert_eq!(high_saved.path, export_dir.join("demo.v1.gif"));
    assert!(!high_saved.cache_hit);
    let (high_w, high_h, high_len) = verify_gif89a_binary(&high_saved.path);
    assert_eq!((high_w, high_h), (320, 200));
    assert_eq!(high_saved.byte_size, high_len as u64);
    assert!(reloaded.root_dir().join(EXPORT_CACHE_FILENAME).is_file());

    // Staging clipboard with same options reuses deterministic cache without re-encoding
    let staged_high = export_service
        .stage_clipboard_gif(
            &reloaded,
            &timeline,
            annotations.items(),
            &high_opts,
            None,
            |_| {},
        )
        .expect("stage clipboard GIF from cache");
    assert!(staged_high.cache_hit);
    assert_eq!(export_service.generation_count(), 1);
    assert_eq!(
        staged_high.path,
        reloaded.root_dir().join(CLIPBOARD_STAGE_FILENAME)
    );
    verify_gif89a_binary(&staged_high.path);

    // Export Light profile and verify RNF-03 (Light <= 50% of High byte size)
    let light_opts = ExportOptions::new(QualityProfileId::Light);
    let light_saved = export_service
        .save_gif(
            &reloaded,
            &timeline,
            annotations.items(),
            &light_opts,
            &export_dir.join("demo.light.gif"),
            None,
            None,
            |_| {},
        )
        .expect("export Light GIF89a via ExportService");
    let (_, _, light_len) = verify_gif89a_binary(&light_saved.path);
    assert!(
        light_saved.byte_size * 2 <= high_saved.byte_size,
        "RNF-03 violated: Light ({light_len} B) must be <= 50% of High ({high_len} B)"
    );

    // Clean session discard removes session dir including clipboard.gif & export_cache.gif
    manager
        .discard_session(&reloaded)
        .expect("discard finalized session");
    assert!(list_session_dirs(sandbox.path()).is_empty());
}

#[test]
fn test_ct_h013_03_immediate_cancel_in_countdown_and_recording_leaves_zero_orphan_dirs() {
    let sandbox = QaSandbox::new("ct03-cancel");
    let manager = SessionManager::new(sandbox.path()).unwrap();

    // 1. Immediate cancel during 3-tick countdown (3 x 500ms = 1500ms if not interrupted)
    let sig_cd = CaptureSignal::new();
    let (cap_cd, calls_cd) = ProgrammableCapturer::new(sig_cd, CaptureBehavior::UiScene);
    let (win_cd, _) = DynamicWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 64,
        height: 64,
    });
    let mut ctrl_cd = RecordingController::new(
        Box::new(cap_cd),
        Box::new(win_cd),
        Box::new(StubPermission { allowed: true }),
        manager.clone(),
    )
    .with_config(
        RecordingConfig::default()
            .with_countdown(3, Duration::from_millis(500))
            .with_frame_interval(Duration::from_millis(10)),
    );

    ctrl_cd
        .start_target(CaptureTarget::Area(CaptureRect {
            x: 0,
            y: 0,
            width: 64,
            height: 64,
        }))
        .unwrap();
    assert_eq!(list_session_dirs(sandbox.path()).len(), 1);
    assert!(matches!(
        ctrl_cd.state(),
        RecordingState::Countdown {
            remaining_secs: 1..=3
        }
    ));

    let cancel_t0 = Instant::now();
    ctrl_cd.cancel().expect("cancel during countdown");
    assert!(
        cancel_t0.elapsed() < Duration::from_millis(300),
        "Condvar must wake worker immediately on cancel"
    );
    assert_eq!(ctrl_cd.state(), RecordingState::Idle);
    assert!(ctrl_cd.snapshot().last_error.is_none());
    assert_eq!(calls_cd.load(Ordering::SeqCst), 0);
    assert!(list_session_dirs(sandbox.path()).is_empty());

    // 2. Immediate cancel during active recording after writing multiple PNG frames
    let sig_rec = CaptureSignal::new();
    let (cap_rec, _) = ProgrammableCapturer::new(Arc::clone(&sig_rec), CaptureBehavior::UiScene);
    let (win_rec, _) = DynamicWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 64,
        height: 64,
    });
    let mut ctrl_rec = RecordingController::new(
        Box::new(cap_rec),
        Box::new(win_rec),
        Box::new(StubPermission { allowed: true }),
        manager.clone(),
    )
    .with_config(
        RecordingConfig::default()
            .with_countdown(0, Duration::from_millis(1))
            .with_frame_interval(Duration::from_millis(6)),
    );

    ctrl_rec
        .start_target(CaptureTarget::Screen {
            monitor_id: 1,
            label: "Primary Display".to_string(),
            rect: CaptureRect {
                x: 0,
                y: 0,
                width: 64,
                height: 64,
            },
        })
        .unwrap();
    assert!(sig_rec.wait_until_at_least(4, Duration::from_secs(2)) >= 4);
    assert_eq!(list_session_dirs(sandbox.path()).len(), 1);

    ctrl_rec.cancel().expect("cancel active recording");
    assert_eq!(ctrl_rec.state(), RecordingState::Idle);
    assert!(ctrl_rec.snapshot().last_error.is_none());
    assert!(list_session_dirs(sandbox.path()).is_empty());

    // 3. RAII Drop safety: dropping an active RecordingController joins worker and cleans session
    {
        let sig_drop = CaptureSignal::new();
        let (cap_drop, _) =
            ProgrammableCapturer::new(Arc::clone(&sig_drop), CaptureBehavior::UiScene);
        let (win_drop, _) = DynamicWindowProvider::new(CaptureRect {
            x: 0,
            y: 0,
            width: 48,
            height: 48,
        });
        let mut ctrl_drop = RecordingController::new(
            Box::new(cap_drop),
            Box::new(win_drop),
            Box::new(StubPermission { allowed: true }),
            manager,
        )
        .with_config(
            RecordingConfig::default()
                .with_countdown(0, Duration::from_millis(1))
                .with_frame_interval(Duration::from_millis(6)),
        );
        ctrl_drop
            .start_target(CaptureTarget::Area(CaptureRect {
                x: 0,
                y: 0,
                width: 48,
                height: 48,
            }))
            .unwrap();
        assert!(sig_drop.wait_until_at_least(2, Duration::from_secs(2)) >= 2);
        assert_eq!(list_session_dirs(sandbox.path()).len(), 1);
    }
    assert!(
        list_session_dirs(sandbox.path()).is_empty(),
        "Drop on active RecordingController must remove temporary session directory"
    );
}

#[test]
fn test_ct_h013_04_error_handling_zero_frames_capture_failure_and_disk_failure() {
    let sandbox = QaSandbox::new("ct04-errors");
    let manager = SessionManager::new(sandbox.path()).unwrap();

    // 1. stop() while Idle & stop() during countdown (0 frames) + double start() rejection
    let sig_a = CaptureSignal::new();
    let (cap_a, calls_a) = ProgrammableCapturer::new(sig_a, CaptureBehavior::UiScene);
    let (win_a, _) = DynamicWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 48,
        height: 48,
    });
    let mut ctrl_a = RecordingController::new(
        Box::new(cap_a),
        Box::new(win_a),
        Box::new(StubPermission { allowed: true }),
        manager.clone(),
    )
    .with_config(
        RecordingConfig::default()
            .with_countdown(3, Duration::from_millis(250))
            .with_frame_interval(Duration::from_millis(10)),
    );

    assert_eq!(ctrl_a.stop().unwrap_err().code(), "error.recording.empty");

    let area = CaptureTarget::Area(CaptureRect {
        x: 0,
        y: 0,
        width: 48,
        height: 48,
    });
    ctrl_a.start_target(area.clone()).unwrap();
    assert_eq!(list_session_dirs(sandbox.path()).len(), 1);

    // Starting a second session concurrently must fail cleanly without leaking the active one
    let double_start_err = ctrl_a.start_target(area).unwrap_err();
    assert_eq!(double_start_err.code(), "error.capture.failed");

    let zero_frames_err = ctrl_a.stop().unwrap_err();
    assert_eq!(zero_frames_err.code(), "error.recording.empty");
    assert_eq!(calls_a.load(Ordering::SeqCst), 0);
    assert!(list_session_dirs(sandbox.path()).is_empty());
    ctrl_a.clear_error();
    assert!(ctrl_a.snapshot().last_error.is_none());

    // 2. Capture failure on first frame -> error.capture.failed and zero orphan folders
    let sig_fail = CaptureSignal::new();
    let (cap_fail, _) =
        ProgrammableCapturer::new(Arc::clone(&sig_fail), CaptureBehavior::AlwaysFail);
    let (win_fail, _) = DynamicWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 48,
        height: 48,
    });
    let mut ctrl_fail = RecordingController::new(
        Box::new(cap_fail),
        Box::new(win_fail),
        Box::new(StubPermission { allowed: true }),
        manager.clone(),
    )
    .with_config(
        RecordingConfig::default()
            .with_countdown(0, Duration::from_millis(1))
            .with_frame_interval(Duration::from_millis(5)),
    );
    ctrl_fail
        .start_target(CaptureTarget::Area(CaptureRect {
            x: 0,
            y: 0,
            width: 48,
            height: 48,
        }))
        .unwrap();
    assert_eq!(sig_fail.wait_until_at_least(1, Duration::from_secs(2)), 1);
    let first_frame_err = ctrl_fail.stop().unwrap_err();
    assert_eq!(first_frame_err.code(), "error.capture.failed");
    assert!(list_session_dirs(sandbox.path()).is_empty());

    // 3. Transient capture glitch after valid frames were already saved is tolerated
    let sig_trans = CaptureSignal::new();
    let (cap_trans, _) = ProgrammableCapturer::new(
        Arc::clone(&sig_trans),
        CaptureBehavior::TransientFailOnce { fail_on_call: 2 },
    );
    let (win_trans, _) = DynamicWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 48,
        height: 48,
    });
    let mut ctrl_trans = RecordingController::new(
        Box::new(cap_trans),
        Box::new(win_trans),
        Box::new(StubPermission { allowed: true }),
        manager.clone(),
    )
    .with_config(
        RecordingConfig::default()
            .with_countdown(0, Duration::from_millis(1))
            .with_frame_interval(Duration::from_millis(5)),
    );
    ctrl_trans
        .start_target(CaptureTarget::Area(CaptureRect {
            x: 0,
            y: 0,
            width: 48,
            height: 48,
        }))
        .unwrap();
    assert!(sig_trans.wait_until_at_least(5, Duration::from_secs(2)) >= 5);
    let recovered_session = ctrl_trans
        .stop()
        .expect("transient single-frame failure after valid frames must keep recording");
    assert!(recovered_session.frame_count() >= 3);
    manager.discard_session(&recovered_session).unwrap();
    assert!(list_session_dirs(sandbox.path()).is_empty());

    // 4. Disk write failure mid-recording in session.add_frame -> aborts & discards session dir
    let sig_disk = CaptureSignal::new();
    let (cap_disk, _) = ProgrammableCapturer::new(
        Arc::clone(&sig_disk),
        CaptureBehavior::SabotageDiskAfterFirstFrame {
            base_temp: sandbox.path().to_path_buf(),
        },
    );
    let (win_disk, _) = DynamicWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 48,
        height: 48,
    });
    let mut ctrl_disk = RecordingController::new(
        Box::new(cap_disk),
        Box::new(win_disk),
        Box::new(StubPermission { allowed: true }),
        manager,
    )
    .with_config(
        RecordingConfig::default()
            .with_countdown(0, Duration::from_millis(1))
            .with_frame_interval(Duration::from_millis(5)),
    );
    ctrl_disk
        .start_target(CaptureTarget::Area(CaptureRect {
            x: 0,
            y: 0,
            width: 48,
            height: 48,
        }))
        .unwrap();
    assert!(sig_disk.wait_until_at_least(2, Duration::from_secs(2)) >= 2);

    let wait_deadline = Instant::now() + Duration::from_secs(2);
    while ctrl_disk.state() != RecordingState::Idle && Instant::now() < wait_deadline {
        thread::sleep(Duration::from_millis(4));
    }

    let disk_err = ctrl_disk
        .stop()
        .expect_err("disk write sabotage on 2nd frame must return error");
    assert!(
        disk_err.code().starts_with("error."),
        "unexpected disk error code: {}",
        disk_err.code()
    );
    assert_eq!(
        ctrl_disk
            .snapshot()
            .last_error
            .as_ref()
            .map(LiteGifError::code),
        Some(disk_err.code())
    );
    assert!(
        list_session_dirs(sandbox.path()).is_empty(),
        "disk write failure must clean up session directory without orphans"
    );
}

#[test]
fn test_ct_h013_05_clipboard_payloads_cf_hdrop_rfc8089_gnome_osascript_and_live_clipboard_gif() {
    // 1. Win32 CF_HDROP DROPFILES UTF-16LE binary contract (local verbatim + UNC verbatim)
    assert_eq!(
        strip_windows_verbatim_prefix(r"\\?\C:\Temp\clip.gif").as_ref(),
        r"C:\Temp\clip.gif"
    );
    assert_eq!(
        strip_windows_verbatim_prefix(r"\\?\UNC\srv01\equipe\demo.v1.gif").as_ref(),
        r"\\srv01\equipe\demo.v1.gif"
    );

    let win_verbatim = Path::new(r"\\?\C:\Users\João Silva\Gravações\demo.v1 (final).gif");
    let dropfiles = build_dropfiles_utf16le(win_verbatim);
    assert_eq!(DROPFILES_HEADER_SIZE, 20);
    assert!(dropfiles.len() > 24 && dropfiles.len() % 2 == 0);
    // pFiles = 20, pt = (0, 0), fNC = 0, fWide = 1
    assert_eq!(u32::from_le_bytes(dropfiles[0..4].try_into().unwrap()), 20);
    assert_eq!(&dropfiles[4..16], &[0_u8; 12]);
    assert_eq!(i32::from_le_bytes(dropfiles[16..20].try_into().unwrap()), 1);
    assert_eq!(&dropfiles[dropfiles.len() - 4..], &[0, 0, 0, 0]);
    let decoded_utf16: Vec<u16> = dropfiles[20..dropfiles.len() - 4]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    assert_eq!(
        String::from_utf16(&decoded_utf16).unwrap(),
        r"C:\Users\João Silva\Gravações\demo.v1 (final).gif"
    );

    // 2. RFC 8089 file:// URI + RFC 3986 percent-encoding + text/uri-list + GNOME copied-files
    let linux_special = Path::new("/home/usuário/Capturas/Bug #14 - 100% (v1)?.gif");
    let expected_posix_uri =
        "file:///home/usu%C3%A1rio/Capturas/Bug%20%2314%20-%20100%25%20%28v1%29%3F.gif";
    assert_eq!(build_file_uri(linux_special), expected_posix_uri);
    assert_eq!(
        String::from_utf8(build_uri_list_payload(linux_special)).unwrap(),
        format!("{expected_posix_uri}\r\n")
    );
    assert_eq!(
        String::from_utf8(build_gnome_copied_files_payload(linux_special)).unwrap(),
        format!("copy\n{expected_posix_uri}")
    );

    let win_uri_path = Path::new(r"\\?\D:\Projetos\LiteGif #1\demo 50%.gif");
    assert_eq!(
        build_file_uri(win_uri_path),
        "file:///D:/Projetos/LiteGif%20%231/demo%2050%25.gif"
    );
    let unc_uri_path = Path::new(r"\\?\UNC\fileserver\qa share\clip 01.gif");
    assert_eq!(
        build_file_uri(unc_uri_path),
        "file://fileserver/qa%20share/clip%2001.gif"
    );

    // 3. macOS osascript argv contract (zero shell or AppleScript string interpolation)
    let hostile_mac_path =
        Path::new("/Users/qa/Downloads/clip \"pwn\" 'single' `id` $(rm -rf /); osascript.gif");
    let osascript_argv = build_osascript_clipboard_args(hostile_mac_path);
    assert_eq!(osascript_argv.len(), 3);
    assert_eq!(osascript_argv[0], "-e");
    assert_eq!(
        osascript_argv[1],
        "on run argv\nset the clipboard to (POSIX file (item 1 of argv))\nend run"
    );
    assert_eq!(
        osascript_argv[2],
        "/Users/qa/Downloads/clip \"pwn\" 'single' `id` $(rm -rf /); osascript.gif"
    );
    assert!(!osascript_argv[1].contains("pwn"));
    assert!(!osascript_argv[1].contains("rm -rf"));

    // 4. Native ClipboardAdapter error contracts + live clipboard.gif lifecycle until session end
    let sandbox = QaSandbox::new("ct05-clipboard-live");
    let (_cap, _win, _perm, native_clipboard) = create_platform_bundle();
    assert_eq!(
        native_clipboard
            .copy_gif_file(&sandbox.path().join("missing_clipboard.gif"))
            .unwrap_err()
            .code(),
        "error.clipboard.failed"
    );
    assert_eq!(
        native_clipboard
            .copy_gif_file(sandbox.path())
            .unwrap_err()
            .code(),
        "error.clipboard.failed"
    );

    // Stage a real GIF89a clipboard.gif inside an active session and verify it stays alive
    let manager = SessionManager::new(sandbox.path()).unwrap();
    let mut session = manager.create_session().unwrap();
    for idx in 0..4_u64 {
        let frame = synthesize_ui_scene(64, 48, idx as usize);
        session.add_frame(&frame, idx * 67).unwrap();
    }
    session.finalize().unwrap();

    let timeline = TimelineState::new(session.frames());
    let mut export_service = ExportService::new();
    let cancel_flag = AtomicBool::new(false);
    let staged = export_service
        .stage_clipboard_gif(
            &session,
            &timeline,
            &[],
            &ExportOptions::new(QualityProfileId::Balanced),
            Some(&cancel_flag),
            |_| {},
        )
        .expect("stage clipboard.gif inside session directory");

    assert_eq!(staged.path, ExportService::clipboard_path_for(&session));
    let original_bytes = fs::read(&staged.path).expect("read staged clipboard.gif");
    verify_gif89a_binary(&staged.path);

    let (probe_adapter, copied_list) = RecordingClipboardProbe::new();
    probe_adapter
        .copy_gif_file(&staged.path)
        .expect("probe clipboard adapter accepts staged GIF89a");
    assert_eq!(
        copied_list.lock().unwrap().as_slice(),
        std::slice::from_ref(&staged.path)
    );

    // Exercise native OS clipboard adapter too; whether interactive OS clipboard succeeds or
    // reports unavailable headless display, clipboard.gif MUST remain intact in the session folder.
    if let Err(native_err) = native_clipboard.copy_gif_file(&staged.path) {
        assert_eq!(native_err.code(), "error.clipboard.failed");
    }
    assert!(
        staged.path.is_file(),
        "clipboard.gif must remain alive on disk while session is open"
    );
    assert_eq!(
        fs::read(&staged.path).unwrap(),
        original_bytes,
        "clipboard.gif bytes must remain untouched after clipboard copy"
    );

    manager.discard_session(&session).unwrap();
    assert!(!staged.path.exists());
    assert!(list_session_dirs(sandbox.path()).is_empty());
}
