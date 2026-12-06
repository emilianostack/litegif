use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use image::imageops::{self, FilterType};
use image::RgbaImage;
use litegif_core::errors::{LiteGifError, Result};
use litegif_core::models::CaptureRect;
use litegif_core::session::{RecordingSession, SessionManager, DEFAULT_FRAME_DURATION_MS};

use crate::payloads::validate_capture_rect;
use crate::{MonitorInfo, PermissionChecker, ScreenCapturer, WindowInfo, WindowProvider};

pub const DEFAULT_COUNTDOWN_TICKS: u8 = 3;
pub const DEFAULT_COUNTDOWN_TICK_MS: u64 = 1000;
pub const DEFAULT_CAPTURE_INTERVAL_MS: u64 = DEFAULT_FRAME_DURATION_MS;
/// Frames waiting for the PNG writer thread; bounds memory to a few full frames.
pub const FRAME_WRITE_QUEUE_DEPTH: usize = 2;

/// How the capture loop ended.
enum LoopEnd {
    Stopped,
    Cancelled,
    Failed(LiteGifError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureTarget {
    Area(CaptureRect),
    Window {
        id: u64,
        title: String,
        fallback_rect: CaptureRect,
    },
    Screen {
        monitor_id: u32,
        label: String,
        rect: CaptureRect,
    },
}

impl CaptureTarget {
    pub fn initial_rect(&self) -> CaptureRect {
        match self {
            Self::Area(rect) => *rect,
            Self::Window { fallback_rect, .. } => *fallback_rect,
            Self::Screen { rect, .. } => *rect,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Area(_) => "Area",
            Self::Window { title, .. } => title.as_str(),
            Self::Screen { label, .. } => label.as_str(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RecordingState {
    #[default]
    Idle,
    Countdown {
        remaining_secs: u8,
    },
    Recording {
        elapsed_ms: u64,
        frames_captured: usize,
    },
    Stopping,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingSnapshot {
    pub state: RecordingState,
    pub target_rect: Option<CaptureRect>,
    pub last_error: Option<LiteGifError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordingConfig {
    pub countdown_ticks: u8,
    pub countdown_tick_duration: Duration,
    pub frame_interval: Duration,
}

impl Default for RecordingConfig {
    fn default() -> Self {
        Self {
            countdown_ticks: DEFAULT_COUNTDOWN_TICKS,
            countdown_tick_duration: Duration::from_millis(DEFAULT_COUNTDOWN_TICK_MS),
            frame_interval: Duration::from_millis(DEFAULT_CAPTURE_INTERVAL_MS),
        }
    }
}

impl RecordingConfig {
    pub fn with_countdown(mut self, ticks: u8, tick_duration: Duration) -> Self {
        self.countdown_ticks = ticks;
        self.countdown_tick_duration = tick_duration;
        self
    }

    pub fn with_frame_interval(mut self, interval: Duration) -> Self {
        self.frame_interval = interval.max(Duration::from_millis(1));
        self
    }
}

#[derive(Debug)]
struct SharedSignalState {
    snapshot: RecordingSnapshot,
    stop_requested: bool,
    cancel_requested: bool,
    worker_finished: bool,
}

#[derive(Debug)]
struct SharedControl {
    state: Mutex<SharedSignalState>,
    wake: Condvar,
}

impl SharedControl {
    fn new() -> Self {
        Self {
            state: Mutex::new(SharedSignalState {
                snapshot: RecordingSnapshot {
                    state: RecordingState::Idle,
                    target_rect: None,
                    last_error: None,
                },
                stop_requested: false,
                cancel_requested: false,
                worker_finished: true,
            }),
            wake: Condvar::new(),
        }
    }

    fn wait_interruptible(&self, duration: Duration) -> (bool, bool) {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.stop_requested || guard.cancel_requested || duration.is_zero() {
            return (guard.stop_requested, guard.cancel_requested);
        }

        let (guard, _) = self
            .wake
            .wait_timeout_while(guard, duration, |st| {
                !st.stop_requested && !st.cancel_requested
            })
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        (guard.stop_requested, guard.cancel_requested)
    }

    fn flags(&self) -> (bool, bool) {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (guard.stop_requested, guard.cancel_requested)
    }

    fn update_state(&self, new_state: RecordingState, rect: Option<CaptureRect>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.snapshot.state = new_state;
        if rect.is_some() {
            guard.snapshot.target_rect = rect;
        }
    }

    fn mark_finished(&self, err: Option<LiteGifError>) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.snapshot.state = RecordingState::Idle;
        guard.snapshot.last_error = err;
        guard.worker_finished = true;
        self.wake.notify_all();
    }
}

enum WorkerOutcome {
    Finished(Result<RecordingSession>),
    Cancelled,
}

pub struct RecordingController {
    capturer: Arc<Mutex<Box<dyn ScreenCapturer>>>,
    window_provider: Arc<Mutex<Box<dyn WindowProvider>>>,
    permission_checker: Box<dyn PermissionChecker>,
    session_manager: SessionManager,
    config: RecordingConfig,
    shared: Arc<SharedControl>,
    worker: Option<JoinHandle<WorkerOutcome>>,
}

impl RecordingController {
    pub fn new(
        capturer: Box<dyn ScreenCapturer>,
        window_provider: Box<dyn WindowProvider>,
        permission_checker: Box<dyn PermissionChecker>,
        session_manager: SessionManager,
    ) -> Self {
        Self {
            capturer: Arc::new(Mutex::new(capturer)),
            window_provider: Arc::new(Mutex::new(window_provider)),
            permission_checker,
            session_manager,
            config: RecordingConfig::default(),
            shared: Arc::new(SharedControl::new()),
            worker: None,
        }
    }

    pub fn with_config(mut self, config: RecordingConfig) -> Self {
        self.config = config;
        self
    }

    pub fn config(&self) -> RecordingConfig {
        self.config
    }

    pub fn set_config(&mut self, config: RecordingConfig) {
        self.config = config;
    }

    pub fn session_manager(&self) -> &SessionManager {
        &self.session_manager
    }

    pub fn snapshot(&self) -> RecordingSnapshot {
        self.shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .snapshot
            .clone()
    }

    pub fn state(&self) -> RecordingState {
        self.snapshot().state
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.state(), RecordingState::Idle)
    }

    pub fn clear_error(&self) {
        let mut guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.snapshot.last_error = None;
    }

    pub fn list_monitors(&self) -> Result<Vec<MonitorInfo>> {
        let guard = self
            .capturer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.list_monitors()
    }

    /// Captures a single still image of `rect` (physical virtual-desktop pixels) while idle.
    /// Used by the area selection overlay to show a frozen backdrop of the desktop.
    pub fn capture_still(&self, rect: CaptureRect) -> Result<image::RgbaImage> {
        if self.is_active() {
            return Err(LiteGifError::new(
                "error.capture.failed",
                "cannot capture a still image while a recording is active",
            ));
        }
        let mut guard = self
            .capturer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.capture_rect(rect)
    }

    pub fn list_windows(&self) -> Result<Vec<WindowInfo>> {
        let guard = self
            .window_provider
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.list_windows()
    }

    /// H-023: windows ordered front to back, for the on-screen window picker.
    pub fn list_windows_front_to_back(&self) -> Result<Vec<WindowInfo>> {
        let guard = self
            .window_provider
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.list_windows_front_to_back()
    }

    /// Starts a recording session for an optional `CaptureTarget`.
    /// Validates screen recording permission (`error.permission.screen_recording`),
    /// target presence (`error.capture.no_target`), and `>= 16x16` dimensions (`error.area.too_small`)
    /// before launching the dedicated capture worker thread.
    pub fn start(&mut self, target: Option<CaptureTarget>) -> Result<()> {
        self.reap_finished_worker();
        if self.worker.is_some() {
            return Err(LiteGifError::new(
                "error.capture.failed",
                "a recording session is already active",
            ));
        }

        if !self.permission_checker.has_screen_recording_permission() {
            let err = LiteGifError::new(
                "error.permission.screen_recording",
                "screen recording permission denied by operating system",
            );
            self.record_sync_error(err.clone());
            return Err(err);
        }

        let Some(target) = target else {
            let err = LiteGifError::new(
                "error.capture.no_target",
                "select an area, window, or monitor before starting recording",
            );
            self.record_sync_error(err.clone());
            return Err(err);
        };

        let resolved_rect = match self.resolve_initial_target_rect(&target) {
            Ok(rect) => rect,
            Err(err) => {
                self.record_sync_error(err.clone());
                return Err(err);
            }
        };

        let session = match self.session_manager.create_session() {
            Ok(s) => s,
            Err(err) => {
                self.record_sync_error(err.clone());
                return Err(err);
            }
        };

        let initial_state = if self.config.countdown_ticks > 0 {
            RecordingState::Countdown {
                remaining_secs: self.config.countdown_ticks,
            }
        } else {
            RecordingState::Recording {
                elapsed_ms: 0,
                frames_captured: 0,
            }
        };

        {
            let mut guard = self
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.snapshot = RecordingSnapshot {
                state: initial_state,
                target_rect: Some(resolved_rect),
                last_error: None,
            };
            guard.stop_requested = false;
            guard.cancel_requested = false;
            guard.worker_finished = false;
        }

        let capturer = Arc::clone(&self.capturer);
        let window_provider = Arc::clone(&self.window_provider);
        let session_manager = self.session_manager.clone();
        let config = self.config;
        let shared = Arc::clone(&self.shared);

        let handle = thread::Builder::new()
            .name("litegif-recorder".to_string())
            .spawn(move || {
                run_recorder_worker(
                    capturer,
                    window_provider,
                    session_manager,
                    session,
                    target,
                    resolved_rect,
                    config,
                    shared,
                )
            })
            .map_err(|err| {
                let spawn_err = LiteGifError::new("error.capture.failed", err.to_string());
                self.record_sync_error(spawn_err.clone());
                spawn_err
            })?;

        self.worker = Some(handle);
        Ok(())
    }

    pub fn start_target(&mut self, target: CaptureTarget) -> Result<()> {
        self.start(Some(target))
    }

    /// Stops the active recording, joins the dedicated worker thread immediately, and returns the
    /// finalized `RecordingSession`. If 0 frames were captured, deletes the temporary folder and
    /// returns `error.recording.empty`.
    pub fn stop(&mut self) -> Result<RecordingSession> {
        let Some(handle) = self.worker.take() else {
            // Check if a background failure was recorded before stop() was called.
            let last_err = self.snapshot().last_error;
            if let Some(err) = last_err {
                return Err(err);
            }
            return Err(LiteGifError::new(
                "error.recording.empty",
                "no active recording session to stop",
            ));
        };

        {
            let mut guard = self
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.stop_requested = true;
            if !guard.worker_finished {
                guard.snapshot.state = RecordingState::Stopping;
            }
            self.shared.wake.notify_all();
        }

        let outcome = handle.join().map_err(|_| {
            LiteGifError::new("error.capture.failed", "recorder worker thread panicked")
        })?;

        match outcome {
            WorkerOutcome::Finished(res) => res,
            WorkerOutcome::Cancelled => Err(LiteGifError::new(
                "error.recording.empty",
                "recording was cancelled",
            )),
        }
    }

    /// Immediately cancels any countdown or active recording, joins the worker thread,
    /// and deletes the temporary session directory from disk.
    pub fn cancel(&mut self) -> Result<()> {
        if let Some(handle) = self.worker.take() {
            {
                let mut guard = self
                    .shared
                    .state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard.cancel_requested = true;
                self.shared.wake.notify_all();
            }

            let _ = handle.join().map_err(|_| {
                LiteGifError::new("error.capture.failed", "recorder worker thread panicked")
            })?;
        }

        let mut guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.snapshot.state = RecordingState::Idle;
        guard.snapshot.target_rect = None;
        guard.snapshot.last_error = None;
        guard.stop_requested = false;
        guard.cancel_requested = false;
        guard.worker_finished = true;
        Ok(())
    }

    fn resolve_initial_target_rect(&self, target: &CaptureTarget) -> Result<CaptureRect> {
        match target {
            CaptureTarget::Area(rect) => validate_capture_rect(*rect),
            CaptureTarget::Screen { rect, .. } => validate_capture_rect(*rect),
            CaptureTarget::Window {
                id, fallback_rect, ..
            } => {
                let provider_res = {
                    let guard = self
                        .window_provider
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.window_rect(*id)
                };
                match provider_res {
                    Ok(live_rect) => validate_capture_rect(live_rect),
                    Err(err) => {
                        if fallback_rect.width > 0 || fallback_rect.height > 0 {
                            validate_capture_rect(*fallback_rect)
                        } else {
                            Err(err)
                        }
                    }
                }
            }
        }
    }

    fn record_sync_error(&self, err: LiteGifError) {
        let mut guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.snapshot.state = RecordingState::Idle;
        guard.snapshot.last_error = Some(err);
        guard.worker_finished = true;
    }

    fn reap_finished_worker(&mut self) {
        let is_done = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .worker_finished;
        if is_done {
            if let Some(handle) = self.worker.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for RecordingController {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.cancel();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_recorder_worker(
    capturer: Arc<Mutex<Box<dyn ScreenCapturer>>>,
    window_provider: Arc<Mutex<Box<dyn WindowProvider>>>,
    session_manager: SessionManager,
    mut session: RecordingSession,
    target: CaptureTarget,
    initial_rect: CaptureRect,
    config: RecordingConfig,
    shared: Arc<SharedControl>,
) -> WorkerOutcome {
    // Phase 1: Interruptible countdown (default 3 ticks x 1000ms)
    for idx in 0..config.countdown_ticks {
        let remaining_secs = config.countdown_ticks - idx;
        shared.update_state(RecordingState::Countdown { remaining_secs }, None);

        let (stopped, cancelled) = shared.wait_interruptible(config.countdown_tick_duration);
        if cancelled {
            let _ = session_manager.discard_session(&session);
            shared.mark_finished(None);
            return WorkerOutcome::Cancelled;
        }
        if stopped {
            let _ = session_manager.discard_session(&session);
            let err = LiteGifError::new(
                "error.recording.empty",
                "recording stopped during countdown before capturing frames",
            );
            shared.mark_finished(Some(err.clone()));
            return WorkerOutcome::Finished(Err(err));
        }
    }

    // Phase 2: capture loop + dedicated PNG writer thread (H-017). The capture thread stamps each
    // frame and hands it to the writer through a small bounded queue, so encoding never delays
    // the next capture; the queue bound keeps memory predictable (a few full frames at most).
    let record_start = Instant::now();
    let mut current_rect = initial_rect;
    let mut locked_dimensions: Option<(u32, u32)> = None;
    let captured = AtomicUsize::new(0);
    let writer_error: Mutex<Option<LiteGifError>> = Mutex::new(None);

    shared.update_state(
        RecordingState::Recording {
            elapsed_ms: 0,
            frames_captured: 0,
        },
        Some(current_rect),
    );

    let loop_end = thread::scope(|scope| {
        let (tx, rx) = mpsc::sync_channel::<(RgbaImage, u64)>(FRAME_WRITE_QUEUE_DEPTH);
        let session_ref = &mut session;
        let writer_error_ref = &writer_error;
        let writer = scope.spawn(move || {
            for (frame, timestamp_ms) in rx {
                if let Err(err) = session_ref.add_frame(&frame, timestamp_ms) {
                    *writer_error_ref
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(err);
                    break;
                }
            }
        });

        let pending_writer_error = || {
            writer_error
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        };

        let end = loop {
            let (stopped, cancelled) = shared.flags();
            if cancelled {
                break LoopEnd::Cancelled;
            }
            if stopped {
                break LoopEnd::Stopped;
            }
            if let Some(err) = pending_writer_error() {
                break LoopEnd::Failed(err);
            }

            let tick_start = Instant::now();

            if let CaptureTarget::Window { id, .. } = &target {
                let maybe_rect = {
                    let guard = window_provider
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.window_rect(*id)
                };
                if let Ok(live_rect) = maybe_rect {
                    if live_rect.is_valid() {
                        current_rect = live_rect;
                    }
                }
            }

            let capture_res = {
                let mut guard = capturer
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard.capture_rect(current_rect)
            };
            let timestamp_ms = record_start.elapsed().as_millis() as u64;

            match capture_res {
                Ok(mut frame) => {
                    if let Some((expected_w, expected_h)) = locked_dimensions {
                        if frame.width() != expected_w || frame.height() != expected_h {
                            frame = imageops::resize(
                                &frame,
                                expected_w,
                                expected_h,
                                FilterType::Triangle,
                            );
                        }
                    } else {
                        locked_dimensions = Some((frame.width(), frame.height()));
                    }

                    if tx.send((frame, timestamp_ms)).is_err() {
                        // The writer stopped: it recorded the disk error before exiting.
                        break LoopEnd::Failed(pending_writer_error().unwrap_or_else(|| {
                            LiteGifError::new(
                                "error.recording.disk_failed",
                                "frame writer stopped unexpectedly",
                            )
                        }));
                    }
                    let frames_captured = captured.fetch_add(1, Ordering::Relaxed) + 1;
                    shared.update_state(
                        RecordingState::Recording {
                            elapsed_ms: record_start.elapsed().as_millis() as u64,
                            frames_captured,
                        },
                        Some(current_rect),
                    );
                }
                Err(cap_err) => {
                    if captured.load(Ordering::Relaxed) == 0 {
                        break LoopEnd::Failed(cap_err);
                    }
                }
            }

            let elapsed_in_tick = tick_start.elapsed();
            if let Some(remaining_wait) = config.frame_interval.checked_sub(elapsed_in_tick) {
                let (_, cancelled_after_wait) = shared.wait_interruptible(remaining_wait);
                if cancelled_after_wait {
                    break LoopEnd::Cancelled;
                }
            }
        };

        drop(tx);
        if writer.join().is_err() {
            return LoopEnd::Failed(LiteGifError::new(
                "error.recording.disk_failed",
                "frame writer thread panicked",
            ));
        }
        match (end, pending_writer_error()) {
            (LoopEnd::Stopped, Some(err)) => LoopEnd::Failed(err),
            (end, _) => end,
        }
    });

    match loop_end {
        LoopEnd::Stopped => {}
        LoopEnd::Cancelled => {
            let _ = session_manager.discard_session(&session);
            shared.mark_finished(None);
            return WorkerOutcome::Cancelled;
        }
        LoopEnd::Failed(err) => {
            let _ = session_manager.discard_session(&session);
            shared.mark_finished(Some(err.clone()));
            return WorkerOutcome::Finished(Err(err));
        }
    }

    // Check if cancellation raced with stop
    let (_, cancelled) = shared.flags();
    if cancelled {
        let _ = session_manager.discard_session(&session);
        shared.mark_finished(None);
        return WorkerOutcome::Cancelled;
    }

    shared.update_state(RecordingState::Stopping, Some(current_rect));

    match session.finalize() {
        Ok(_) => {
            shared.mark_finished(None);
            WorkerOutcome::Finished(Ok(session))
        }
        Err(err) => {
            let _ = session_manager.discard_session(&session);
            shared.mark_finished(Some(err.clone()));
            WorkerOutcome::Finished(Err(err))
        }
    }
}
