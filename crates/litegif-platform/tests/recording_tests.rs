use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use image::{Rgba, RgbaImage};
use litegif_core::errors::{LiteGifError, Result};
use litegif_core::models::CaptureRect;
use litegif_core::session::{RecordingSession, SessionManager, SESSION_DIR_PREFIX};
use litegif_platform::payloads::{
    build_dropfiles_utf16le, build_file_uri, build_gnome_copied_files_payload,
    build_osascript_clipboard_args, build_uri_list_payload, stitch_monitors_region,
    DROPFILES_HEADER_SIZE,
};
use litegif_platform::{
    CaptureTarget, MonitorInfo, PermissionChecker, RecordingConfig, RecordingController,
    RecordingState, ScreenCapturer, WindowInfo, WindowProvider,
};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempTestDir {
    path: PathBuf,
}

impl TempTestDir {
    fn new(label: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "litegif-platform-test-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self { path: dir }
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn list_session_dirs(base: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(base) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| name.starts_with(SESSION_DIR_PREFIX))
        })
        .collect()
}

struct FakePermission {
    allowed: bool,
}

impl PermissionChecker for FakePermission {
    fn has_screen_recording_permission(&self) -> bool {
        self.allowed
    }
}

struct FakeWindowProvider {
    rect: Arc<Mutex<CaptureRect>>,
}

impl FakeWindowProvider {
    fn new(initial: CaptureRect) -> (Self, Arc<Mutex<CaptureRect>>) {
        let shared = Arc::new(Mutex::new(initial));
        (
            Self {
                rect: Arc::clone(&shared),
            },
            shared,
        )
    }
}

impl WindowProvider for FakeWindowProvider {
    fn list_windows(&self) -> Result<Vec<WindowInfo>> {
        let rect = *self.rect.lock().unwrap();
        Ok(vec![WindowInfo {
            id: 42,
            title: "Demo App".to_string(),
            rect,
        }])
    }

    fn window_rect(&self, window_id: u64) -> Result<CaptureRect> {
        if window_id == 42 {
            Ok(*self.rect.lock().unwrap())
        } else {
            Err(LiteGifError::new(
                "error.capture.failed",
                "window not found",
            ))
        }
    }
}

struct FakeNotify {
    captured_count: Mutex<usize>,
    cvar: Condvar,
}

impl FakeNotify {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            captured_count: Mutex::new(0),
            cvar: Condvar::new(),
        })
    }

    fn record_one(&self) -> usize {
        let mut guard = self.captured_count.lock().unwrap();
        *guard += 1;
        let count = *guard;
        self.cvar.notify_all();
        count
    }

    fn wait_for_at_least(&self, target: usize, timeout: Duration) -> usize {
        let deadline = Instant::now() + timeout;
        let mut guard = self.captured_count.lock().unwrap();
        while *guard < target {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next_guard, timed_out) = self.cvar.wait_timeout(guard, remaining).unwrap();
            guard = next_guard;
            if timed_out.timed_out() {
                break;
            }
        }
        *guard
    }
}

struct FakeScreenCapturer {
    notify: Arc<FakeNotify>,
    calls: Arc<AtomicUsize>,
    fail_always: bool,
}

impl FakeScreenCapturer {
    fn working(notify: Arc<FakeNotify>) -> (Self, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        (
            Self {
                notify,
                calls: Arc::clone(&calls),
                fail_always: false,
            },
            calls,
        )
    }

    fn failing(notify: Arc<FakeNotify>) -> Self {
        Self {
            notify,
            calls: Arc::new(AtomicUsize::new(0)),
            fail_always: true,
        }
    }
}

impl ScreenCapturer for FakeScreenCapturer {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>> {
        Ok(vec![MonitorInfo {
            id: 1,
            name: "Primary".to_string(),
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
        let idx = self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_always {
            self.notify.record_one();
            return Err(LiteGifError::new(
                "error.capture.failed",
                "simulated screen capture failure",
            ));
        }
        let img = RgbaImage::from_pixel(
            rect.width,
            rect.height,
            Rgba([((idx * 37) % 255) as u8, 120, 200, 255]),
        );
        self.notify.record_one();
        Ok(img)
    }
}

#[test]
fn start_blocks_when_permission_denied_or_target_missing_or_under_16x16() {
    let temp = TempTestDir::new("validation");
    let manager = SessionManager::new(&temp.path).unwrap();
    let notify = FakeNotify::new();
    let (cap, _) = FakeScreenCapturer::working(notify);
    let (win, _) = FakeWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 100,
        height: 100,
    });

    // 1. Permission denied -> error.permission.screen_recording
    let mut denied_ctrl = RecordingController::new(
        Box::new(cap),
        Box::new(win),
        Box::new(FakePermission { allowed: false }),
        manager.clone(),
    );
    let err = denied_ctrl
        .start_target(CaptureTarget::Area(CaptureRect {
            x: 0,
            y: 0,
            width: 64,
            height: 64,
        }))
        .unwrap_err();
    assert_eq!(err.code(), "error.permission.screen_recording");
    assert_eq!(
        denied_ctrl.snapshot().last_error.unwrap().code(),
        "error.permission.screen_recording"
    );
    assert!(list_session_dirs(&temp.path).is_empty());

    // 2. Allowed permission, validate missing target & < 16x16 regions
    let notify2 = FakeNotify::new();
    let (cap2, _) = FakeScreenCapturer::working(notify2);
    let (win2, _) = FakeWindowProvider::new(CaptureRect {
        x: 10,
        y: 10,
        width: 12,
        height: 40,
    });
    let mut ctrl = RecordingController::new(
        Box::new(cap2),
        Box::new(win2),
        Box::new(FakePermission { allowed: true }),
        manager,
    );

    let no_target_err = ctrl.start(None).unwrap_err();
    assert_eq!(no_target_err.code(), "error.capture.no_target");

    let small_area_err = ctrl
        .start_target(CaptureTarget::Area(CaptureRect {
            x: 0,
            y: 0,
            width: 15,
            height: 32,
        }))
        .unwrap_err();
    assert_eq!(small_area_err.code(), "error.area.too_small");

    let small_height_err = ctrl
        .start_target(CaptureTarget::Screen {
            monitor_id: 1,
            label: "Primary".to_string(),
            rect: CaptureRect {
                x: 0,
                y: 0,
                width: 32,
                height: 15,
            },
        })
        .unwrap_err();
    assert_eq!(small_height_err.code(), "error.area.too_small");

    let small_window_err = ctrl
        .start_target(CaptureTarget::Window {
            id: 42,
            title: "Tiny".to_string(),
            fallback_rect: CaptureRect {
                x: 10,
                y: 10,
                width: 12,
                height: 40,
            },
        })
        .unwrap_err();
    assert_eq!(small_window_err.code(), "error.area.too_small");

    assert_eq!(ctrl.state(), RecordingState::Idle);
    assert!(list_session_dirs(&temp.path).is_empty());
}

#[test]
fn cancel_during_countdown_immediately_deletes_temporary_session_folder() {
    let temp = TempTestDir::new("cancel-countdown");
    let manager = SessionManager::new(&temp.path).unwrap();
    let notify = FakeNotify::new();
    let (cap, calls) = FakeScreenCapturer::working(notify);
    let (win, _) = FakeWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 80,
        height: 60,
    });

    let config = RecordingConfig::default()
        .with_countdown(3, Duration::from_millis(250))
        .with_frame_interval(Duration::from_millis(10));

    let mut ctrl = RecordingController::new(
        Box::new(cap),
        Box::new(win),
        Box::new(FakePermission { allowed: true }),
        manager,
    )
    .with_config(config);

    ctrl.start_target(CaptureTarget::Area(CaptureRect {
        x: 0,
        y: 0,
        width: 32,
        height: 32,
    }))
    .unwrap();

    // Session folder exists immediately while in Countdown state
    assert_eq!(list_session_dirs(&temp.path).len(), 1);
    assert!(matches!(
        ctrl.state(),
        RecordingState::Countdown {
            remaining_secs: 1..=3
        }
    ));

    let cancel_start = Instant::now();
    ctrl.cancel().unwrap();
    // Condvar interruption wakes worker immediately without waiting 3 x 250ms
    assert!(cancel_start.elapsed() < Duration::from_millis(200));
    assert_eq!(ctrl.state(), RecordingState::Idle);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(list_session_dirs(&temp.path).is_empty());
}

#[test]
fn dedicated_worker_records_png_frames_and_stop_writes_valid_manifest_with_durations() {
    let temp = TempTestDir::new("record-and-stop");
    let manager = SessionManager::new(&temp.path).unwrap();
    let notify = FakeNotify::new();
    let (cap, _) = FakeScreenCapturer::working(Arc::clone(&notify));
    let (win, live_window_rect) = FakeWindowProvider::new(CaptureRect {
        x: 10,
        y: 20,
        width: 48,
        height: 36,
    });

    let config = RecordingConfig::default()
        .with_countdown(2, Duration::from_millis(4))
        .with_frame_interval(Duration::from_millis(6));

    let mut ctrl = RecordingController::new(
        Box::new(cap),
        Box::new(win),
        Box::new(FakePermission { allowed: true }),
        manager,
    )
    .with_config(config);

    ctrl.start_target(CaptureTarget::Window {
        id: 42,
        title: "Demo App".to_string(),
        fallback_rect: CaptureRect {
            x: 10,
            y: 20,
            width: 48,
            height: 36,
        },
    })
    .unwrap();

    let captured = notify.wait_for_at_least(2, Duration::from_secs(2));
    assert!(captured >= 2);

    // Simulate dynamic window resize mid-recording; controller must normalize to initial 48x36
    *live_window_rect.lock().unwrap() = CaptureRect {
        x: 15,
        y: 25,
        width: 64,
        height: 48,
    };

    let captured_after_resize = notify.wait_for_at_least(4, Duration::from_secs(2));
    assert!(captured_after_resize >= 4);

    let session = ctrl.stop().unwrap();
    assert_eq!(ctrl.state(), RecordingState::Idle);
    assert!(session.is_finalized());
    assert_eq!(session.width(), 48);
    assert_eq!(session.height(), 36);
    assert!(session.frame_count() >= 4);
    assert!(session.manifest_path().is_file());

    // Reload manifest.json from disk and verify PNG frames + real durations
    let reloaded = RecordingSession::load_from_dir(session.root_dir()).unwrap();
    assert_eq!(reloaded.frame_count(), session.frame_count());
    assert_eq!(reloaded.width(), 48);
    assert_eq!(reloaded.height(), 36);
    assert!(reloaded.total_duration_ms() >= reloaded.frame_count() as u64);

    for (idx, meta) in reloaded.frames().iter().enumerate() {
        assert_eq!(meta.index, idx);
        assert!(meta.duration_ms >= 1);
        let png_path = reloaded.frame_path(idx).unwrap();
        assert!(png_path.is_file());
        let decoded = image::open(&png_path).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (48, 36));
    }
}

#[test]
fn cancel_during_active_recording_deletes_temporary_session_and_pngs() {
    let temp = TempTestDir::new("cancel-recording");
    let manager = SessionManager::new(&temp.path).unwrap();
    let notify = FakeNotify::new();
    let (cap, _) = FakeScreenCapturer::working(Arc::clone(&notify));
    let (win, _) = FakeWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 32,
        height: 32,
    });

    let config = RecordingConfig::default()
        .with_countdown(0, Duration::from_millis(1))
        .with_frame_interval(Duration::from_millis(5));

    let mut ctrl = RecordingController::new(
        Box::new(cap),
        Box::new(win),
        Box::new(FakePermission { allowed: true }),
        manager,
    )
    .with_config(config);

    ctrl.start_target(CaptureTarget::Area(CaptureRect {
        x: 0,
        y: 0,
        width: 32,
        height: 32,
    }))
    .unwrap();

    let count = notify.wait_for_at_least(3, Duration::from_secs(2));
    assert!(count >= 3);
    assert_eq!(list_session_dirs(&temp.path).len(), 1);

    ctrl.cancel().unwrap();
    assert_eq!(ctrl.state(), RecordingState::Idle);
    assert!(list_session_dirs(&temp.path).is_empty());
}

#[test]
fn stop_with_zero_captured_frames_returns_recording_empty_and_cleans_session_dir() {
    let temp = TempTestDir::new("empty-stop");
    let manager = SessionManager::new(&temp.path).unwrap();
    let notify = FakeNotify::new();
    let (cap, calls) = FakeScreenCapturer::working(notify);
    let (win, _) = FakeWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 40,
        height: 40,
    });

    let config = RecordingConfig::default()
        .with_countdown(3, Duration::from_millis(200))
        .with_frame_interval(Duration::from_millis(10));

    let mut ctrl = RecordingController::new(
        Box::new(cap),
        Box::new(win),
        Box::new(FakePermission { allowed: true }),
        manager.clone(),
    )
    .with_config(config);

    // Calling stop() when Idle -> error.recording.empty
    let idle_stop_err = ctrl.stop().unwrap_err();
    assert_eq!(idle_stop_err.code(), "error.recording.empty");

    // Start session and call stop() before countdown finishes (0 frames captured)
    ctrl.start_target(CaptureTarget::Area(CaptureRect {
        x: 0,
        y: 0,
        width: 40,
        height: 40,
    }))
    .unwrap();
    assert_eq!(list_session_dirs(&temp.path).len(), 1);

    let err = ctrl.stop().unwrap_err();
    assert_eq!(err.code(), "error.recording.empty");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(ctrl.state(), RecordingState::Idle);
    assert!(list_session_dirs(&temp.path).is_empty());

    // Also verify first-frame capture error cleans up temporary directory deterministically
    let fail_notify = FakeNotify::new();
    let (win2, _) = FakeWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 40,
        height: 40,
    });
    let mut failing_ctrl = RecordingController::new(
        Box::new(FakeScreenCapturer::failing(Arc::clone(&fail_notify))),
        Box::new(win2),
        Box::new(FakePermission { allowed: true }),
        manager,
    )
    .with_config(
        RecordingConfig::default()
            .with_countdown(0, Duration::from_millis(1))
            .with_frame_interval(Duration::from_millis(5)),
    );

    failing_ctrl
        .start_target(CaptureTarget::Area(CaptureRect {
            x: 0,
            y: 0,
            width: 40,
            height: 40,
        }))
        .unwrap();
    assert_eq!(fail_notify.wait_for_at_least(1, Duration::from_secs(2)), 1);
    let cap_err = failing_ctrl.stop().unwrap_err();
    assert_eq!(cap_err.code(), "error.capture.failed");
    assert!(list_session_dirs(&temp.path).is_empty());
}

#[test]
fn cross_platform_clipboard_and_dpi_payload_builders_produce_exact_contracts() {
    // 1. Win32 CF_HDROP DROPFILES UTF-16LE with verbatim prefix stripping and accents
    let win_path = Path::new(r"\\?\C:\Users\Ação\Meus GIFs\demo final.gif");
    let dropfiles = build_dropfiles_utf16le(win_path);
    assert_eq!(
        u32::from_le_bytes(dropfiles[0..4].try_into().unwrap()),
        DROPFILES_HEADER_SIZE
    );
    assert_eq!(&dropfiles[4..16], &[0_u8; 12]);
    assert_eq!(i32::from_le_bytes(dropfiles[16..20].try_into().unwrap()), 1);
    assert_eq!(&dropfiles[dropfiles.len() - 4..], &[0, 0, 0, 0]);
    let utf16_units: Vec<u16> = dropfiles[20..dropfiles.len() - 4]
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(
        String::from_utf16(&utf16_units).unwrap(),
        r"C:\Users\Ação\Meus GIFs\demo final.gif"
    );

    // 2. RFC 8089 file:// URI + Linux text/uri-list & GNOME x-special/gnome-copied-files
    let linux_path = Path::new("/home/usuário/Vídeos/Captura 01 (teste) #gif?.gif");
    let expected_uri =
        "file:///home/usu%C3%A1rio/V%C3%ADdeos/Captura%2001%20%28teste%29%20%23gif%3F.gif";
    assert_eq!(build_file_uri(linux_path), expected_uri);
    assert_eq!(
        String::from_utf8(build_uri_list_payload(linux_path)).unwrap(),
        format!("{expected_uri}\r\n")
    );
    assert_eq!(
        String::from_utf8(build_gnome_copied_files_payload(linux_path)).unwrap(),
        format!("copy\n{expected_uri}")
    );

    // 3. macOS safe osascript argv (zero AppleScript/shell string interpolation)
    let mac_path = Path::new("/Users/ana/Desktop/clip \"quote\" `id` $(whoami).gif");
    let argv = build_osascript_clipboard_args(mac_path);
    assert_eq!(
        argv,
        vec![
            "-e".to_string(),
            "on run argv\nset the clipboard to (POSIX file (item 1 of argv))\nend run".to_string(),
            "/Users/ana/Desktop/clip \"quote\" `id` $(whoami).gif".to_string(),
        ]
    );

    // 4. Multi-monitor HiDPI / Retina stitching
    let mon = MonitorInfo {
        id: 1,
        name: "Built-in Retina Display".to_string(),
        rect: CaptureRect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        },
        is_primary: true,
        scale_factor_milli: 2000,
    };
    let physical = RgbaImage::from_pixel(200, 200, Rgba([10, 200, 50, 255]));
    let cropped = stitch_monitors_region(
        CaptureRect {
            x: 10,
            y: 10,
            width: 32,
            height: 24,
        },
        &[(mon, physical)],
    )
    .unwrap();
    assert_eq!(cropped.dimensions(), (32, 24));
    assert_eq!(*cropped.get_pixel(16, 12), Rgba([10, 200, 50, 255]));
}

/// H-017: PNG writing runs on a dedicated thread; a disk failure there must still stop the
/// recording, surface `error.recording.disk_failed` and leave no session folder behind.
#[test]
fn disk_failure_in_frame_writer_thread_stops_recording_with_disk_error() {
    let temp = TempTestDir::new("writer-disk-failure");
    let manager = SessionManager::new(&temp.path).unwrap();
    let notify = FakeNotify::new();
    let (cap, _) = FakeScreenCapturer::working(Arc::clone(&notify));
    let (win, _) = FakeWindowProvider::new(CaptureRect {
        x: 0,
        y: 0,
        width: 32,
        height: 32,
    });
    let config = RecordingConfig::default()
        .with_countdown(0, Duration::from_millis(1))
        .with_frame_interval(Duration::from_millis(5));
    let mut ctrl = RecordingController::new(
        Box::new(cap),
        Box::new(win),
        Box::new(FakePermission { allowed: true }),
        manager,
    )
    .with_config(config);

    ctrl.start_target(CaptureTarget::Area(CaptureRect {
        x: 0,
        y: 0,
        width: 32,
        height: 32,
    }))
    .unwrap();
    assert!(notify.wait_for_at_least(3, Duration::from_secs(2)) >= 3);

    // Remove the frames folder under the writer's feet (retry: Windows may hold a file briefly).
    let session_dir = list_session_dirs(&temp.path).pop().expect("session dir");
    let frames_dir = session_dir.join("frames");
    let deadline = Instant::now() + Duration::from_secs(5);
    while frames_dir.exists() && Instant::now() < deadline {
        let _ = fs::remove_dir_all(&frames_dir);
    }
    assert!(
        !frames_dir.exists(),
        "could not remove frames dir for the test"
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    while ctrl.state() != RecordingState::Idle && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        ctrl.state(),
        RecordingState::Idle,
        "writer failure must end the recording"
    );
    let err = ctrl.snapshot().last_error.expect("disk error surfaced");
    assert_eq!(err.code, "error.recording.disk_failed");
    assert!(ctrl.stop().is_err());
    assert!(
        list_session_dirs(&temp.path).is_empty(),
        "failed session cleaned up"
    );
}
