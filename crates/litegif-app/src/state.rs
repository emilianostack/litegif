use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use litegif_core::annotations::{
    parse_time_range_seconds, validate_non_empty_text, Annotation, AnnotationColor, AnnotationKind,
    AnnotationStore,
};
use litegif_core::errors::{LiteGifError, Result};
use litegif_core::export_service::{ExportArtifact, ExportService};
use litegif_core::gif_encoder::CANCELLED_ERROR_CODE;
use litegif_core::i18n::I18nService;
use litegif_core::models::{CaptureRect, Language, QualityProfileId, MIN_CAPTURE_SIZE_PX};
use litegif_core::playback::PlaybackController;
use litegif_core::profiles::{estimate_timeline_gif_size_bytes, format_file_size, ExportOptions};
use litegif_core::session::{RecordingSession, SessionManager};
use litegif_core::settings::{AppSettings, SettingsStore};
use litegif_core::timeline::TimelineState;
use litegif_core::RgbaImage;
use litegif_platform::payloads::{
    normalize_monitors, normalize_windows, validate_capture_rect, virtual_desktop_bounds,
};
use litegif_platform::{
    create_platform_bundle, CaptureTarget, ClipboardAdapter, MonitorInfo, RecordingController,
    RecordingSnapshot, RecordingState, WindowInfo,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScreenMode {
    #[default]
    Capture,
    Editor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaptureModeChoice {
    #[default]
    Area,
    Window,
    Screen,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BannerError {
    pub key: &'static str,
    pub params: Vec<(&'static str, String)>,
}

impl BannerError {
    pub fn from_domain_error(err: &LiteGifError) -> Self {
        let params = match err.code {
            "error.area.too_small" => vec![("min_px", MIN_CAPTURE_SIZE_PX.to_string())],
            "error.capture.failed"
            | "error.recording.disk_failed"
            | "error.editor.frame_load_failed"
            | "error.save.failed"
            | "error.clipboard.failed" => vec![("reason", err.details.clone())],
            _ => Vec::new(),
        };
        Self {
            key: err.code,
            params,
        }
    }

    pub fn render(&self, catalog: &I18nService) -> String {
        if self.params.is_empty() {
            catalog.t(self.key).to_owned()
        } else {
            let borrowed: Vec<(&str, &str)> =
                self.params.iter().map(|(k, v)| (*k, v.as_str())).collect();
            catalog.tf(self.key, &borrowed)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusMessage {
    pub key: &'static str,
    pub params: Vec<(&'static str, String)>,
}

impl StatusMessage {
    pub fn simple(key: &'static str) -> Self {
        Self {
            key,
            params: Vec::new(),
        }
    }

    pub fn with_params(key: &'static str, params: Vec<(&'static str, String)>) -> Self {
        Self { key, params }
    }

    pub fn render(&self, catalog: &I18nService) -> String {
        if self.params.is_empty() {
            catalog.t(self.key).to_owned()
        } else {
            let borrowed: Vec<(&str, &str)> =
                self.params.iter().map(|(k, v)| (*k, v.as_str())).collect();
            catalog.tf(self.key, &borrowed)
        }
    }
}

/// Phase of the area selection overlay. The overlay runs inside the MAIN window (no second
/// OpenGL viewport and no window transparency, which fail on older GPUs/drivers and in VMs):
/// the window first moves off-screen (`Hiding`), a still of the virtual desktop is captured,
/// then the window's client area covers the desktop showing that frozen backdrop (`Selecting`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayPhase {
    #[default]
    Hiding,
    Selecting,
}

/// H-023: what the overlay picks: an area dragged with the mouse or a window clicked on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayPick {
    #[default]
    Area,
    Window,
}

/// Main window placement saved before the area overlay takes over the window (logical points).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SavedWindow {
    /// Outer top-left corner; `None` where the platform does not report it (e.g. Wayland).
    pub position: Option<[f32; 2]>,
    pub inner_size: [f32; 2],
    pub maximized: bool,
}

/// Interactive state of the fullscreen area selection overlay.
#[derive(Debug, Clone, Default)]
pub struct AreaOverlayState {
    pub is_open: bool,
    pub desktop_bounds: Option<CaptureRect>,
    pub previous_area: Option<CaptureRect>,
    pub drag_anchor: Option<(i32, i32)>,
    pub drag_current: Option<(i32, i32)>,
    pub phase: OverlayPhase,
    /// Frames elapsed while hiding the main window before capturing the backdrop.
    pub hide_frames: u8,
    /// Frozen still of the virtual desktop (physical pixels) shown behind the selection.
    pub backdrop: Option<Arc<RgbaImage>>,
    /// Main window placement to restore after the overlay closes.
    pub saved_window: Option<SavedWindow>,
    /// Offset (logical points) from the window's outer corner to its client area corner.
    pub frame_inset: [f32; 2],
    /// H-023: area drag or window pick.
    pub pick: OverlayPick,
    /// H-023: windows shown in the picker, front to back, read when the backdrop is captured.
    pub windows: Vec<WindowInfo>,
}

impl AreaOverlayState {
    pub fn open(&mut self, desktop_bounds: CaptureRect, previous_area: Option<CaptureRect>) {
        self.is_open = true;
        self.desktop_bounds = Some(desktop_bounds);
        self.previous_area = previous_area;
        self.drag_anchor = None;
        self.drag_current = None;
        self.phase = OverlayPhase::Hiding;
        self.hide_frames = 0;
        self.backdrop = None;
        self.pick = OverlayPick::Area;
        self.windows.clear();
    }

    /// Releases overlay-only resources once the selection ends (confirm or cancel).
    fn close(&mut self) {
        self.is_open = false;
        self.drag_anchor = None;
        self.drag_current = None;
        self.phase = OverlayPhase::Hiding;
        self.hide_frames = 0;
        self.backdrop = None;
        self.windows.clear();
    }

    pub fn begin_drag(&mut self, virtual_x: i32, virtual_y: i32) {
        if !self.is_open {
            return;
        }
        let clamped = self.clamp_point(virtual_x, virtual_y);
        self.drag_anchor = Some(clamped);
        self.drag_current = Some(clamped);
    }

    pub fn update_drag(&mut self, virtual_x: i32, virtual_y: i32) {
        if !self.is_open || self.drag_anchor.is_none() {
            return;
        }
        self.drag_current = Some(self.clamp_point(virtual_x, virtual_y));
    }

    pub fn live_rect(&self) -> Option<CaptureRect> {
        let (x1, y1) = self.drag_anchor?;
        let (x2, y2) = self.drag_current?;
        Some(CaptureRect::from_points(x1, y1, x2, y2))
    }

    pub fn finish_drag(&mut self) -> Option<CaptureRect> {
        let rect = self.live_rect();
        self.close();
        rect
    }

    /// Cancels selection (via `Esc` or right click) restoring the previous target untouched.
    pub fn cancel(&mut self) -> Option<CaptureRect> {
        let prev = self.previous_area;
        self.close();
        prev
    }

    fn clamp_point(&self, x: i32, y: i32) -> (i32, i32) {
        let Some(bounds) = self.desktop_bounds else {
            return (x, y);
        };
        let max_x = bounds.x.saturating_add(bounds.width as i32);
        let max_y = bounds.y.saturating_add(bounds.height as i32);
        (x.clamp(bounds.x, max_x), y.clamp(bounds.y, max_y))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimelineDragKind {
    #[default]
    None,
    TrimStart,
    TrimEnd,
    Seeking,
    /// H-019: botao pressionado no trilho; vira selecao se o mouse andar mais que o limite,
    /// senao foi so um clique para posicionar.
    PendingSelect {
        anchor_ms: u64,
    },
    SelectingRange {
        anchor_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineMoveAction {
    None,
    TrimStart(u64),
    TrimEnd(u64),
    SeekSource(u64),
    SelectRange(u64, u64),
}

/// Pure state machine for custom timeline pointer interactions.
///
/// Ref. B-005: once `SelectingRange { anchor_ms }` starts via `Shift + primary drag`,
/// subsequent pointer moves continue extending the selection until mouse button release,
/// even if the user releases `Shift` mid-drag!
#[derive(Debug, Clone, Default)]
pub struct TimelineInteractionState {
    pub drag: TimelineDragKind,
    /// Distancia (ms de gravacao) que o mouse precisa andar para um clique virar selecao.
    pub drag_threshold_ms: u64,
    /// Profundidade do desfazer quando o arrasto comecou (junta o arrasto num passo so).
    pub undo_depth_at_press: Option<usize>,
}

impl TimelineInteractionState {
    pub fn reset(&mut self) {
        self.drag = TimelineDragKind::None;
    }

    pub fn is_dragging(&self) -> bool {
        !matches!(self.drag, TimelineDragKind::None)
    }

    pub fn begin_trim_start(&mut self) {
        self.drag = TimelineDragKind::TrimStart;
    }

    pub fn begin_trim_end(&mut self) {
        self.drag = TimelineDragKind::TrimEnd;
    }

    /// Clique no trilho: posiciona a agulha. Com `Shift` comeca uma selecao na hora; sem `Shift`,
    /// arrastar alem de `drag_threshold_ms` tambem seleciona o trecho (H-019).
    pub fn begin_track_press(&mut self, source_ms: u64, shift_held: bool) -> TimelineMoveAction {
        if shift_held {
            self.drag = TimelineDragKind::SelectingRange {
                anchor_ms: source_ms,
            };
            TimelineMoveAction::SelectRange(source_ms, source_ms)
        } else {
            self.drag = TimelineDragKind::PendingSelect {
                anchor_ms: source_ms,
            };
            TimelineMoveAction::SeekSource(source_ms)
        }
    }

    /// Clique sobre a agulha: arrastar move a agulha (scrub) em vez de selecionar.
    pub fn begin_scrub(&mut self, source_ms: u64) -> TimelineMoveAction {
        self.drag = TimelineDragKind::Seeking;
        TimelineMoveAction::SeekSource(source_ms)
    }

    pub fn update_pointer_move(
        &mut self,
        source_ms: u64,
        _shift_held_now: bool,
    ) -> TimelineMoveAction {
        match self.drag {
            TimelineDragKind::None => TimelineMoveAction::None,
            TimelineDragKind::TrimStart => TimelineMoveAction::TrimStart(source_ms),
            TimelineDragKind::TrimEnd => TimelineMoveAction::TrimEnd(source_ms),
            TimelineDragKind::Seeking => TimelineMoveAction::SeekSource(source_ms),
            TimelineDragKind::PendingSelect { anchor_ms } => {
                if source_ms.abs_diff(anchor_ms) <= self.drag_threshold_ms {
                    return TimelineMoveAction::None;
                }
                self.drag = TimelineDragKind::SelectingRange { anchor_ms };
                TimelineMoveAction::SelectRange(anchor_ms.min(source_ms), anchor_ms.max(source_ms))
            }
            TimelineDragKind::SelectingRange { anchor_ms } => {
                // Ref. B-005: ignore `_shift_held_now`; preserve anchor until mouse release!
                let start = anchor_ms.min(source_ms);
                let end = anchor_ms.max(source_ms);
                TimelineMoveAction::SelectRange(start, end)
            }
        }
    }

    pub fn end_pointer_up(&mut self) {
        self.drag = TimelineDragKind::None;
    }
}

#[derive(Debug, Clone)]
pub struct AnnotationDraftState {
    pub color: AnnotationColor,
    pub text_input: String,
    pub full_gif: bool,
    pub start_secs: String,
    pub end_secs: String,
}

impl Default for AnnotationDraftState {
    fn default() -> Self {
        Self {
            color: AnnotationColor::Red,
            text_input: String::new(),
            full_gif: true,
            start_secs: String::new(),
            end_secs: String::new(),
        }
    }
}

impl AnnotationDraftState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn load_from_annotation(&mut self, ann: &Annotation) {
        self.color = AnnotationColor::ALL
            .into_iter()
            .find(|c| c.hex().eq_ignore_ascii_case(&ann.color))
            .unwrap_or(AnnotationColor::Red);
        if ann.kind == AnnotationKind::Text {
            self.text_input = ann.text.clone();
        }
        self.full_gif = ann.full_gif;
        if ann.full_gif {
            self.start_secs = "0.00".to_owned();
            self.end_secs = "0.00".to_owned();
        } else {
            self.start_secs = format_ms_to_seconds_input(ann.start_ms);
            self.end_secs = format_ms_to_seconds_input(ann.end_ms);
        }
    }
}

/// H-019: ferramenta ativa no painel de anotacoes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnnotationTool {
    #[default]
    Select,
    Text,
    Arrow,
    Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CanvasDragMode {
    #[default]
    None,
    /// H-019: desenhando uma seta/retangulo recem-criado a partir de `origin`.
    Creating {
        id: u64,
        origin: (i32, i32),
    },
    Moving {
        id: u64,
        last_px: (i32, i32),
    },
    ResizingPrimaryHandle {
        id: u64,
        fixed_opposite: (i32, i32),
    },
    ResizingSecondaryHandle {
        id: u64,
        fixed_primary: (i32, i32),
    },
}

/// Injectable file save dialog port (`rfd::FileDialog` in desktop runs, deterministic stub in tests).
pub trait SavePathPicker: Send {
    fn pick_save_gif_path(
        &mut self,
        dialog_title: &str,
        initial_dir: Option<&Path>,
        suggested_filename: &str,
    ) -> Option<PathBuf>;
}

#[derive(Debug, Default)]
pub struct RfdSavePathPicker;

impl SavePathPicker for RfdSavePathPicker {
    fn pick_save_gif_path(
        &mut self,
        dialog_title: &str,
        initial_dir: Option<&Path>,
        suggested_filename: &str,
    ) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(dialog_title)
            .add_filter("GIF", &["gif"])
            .set_file_name(suggested_filename);
        if let Some(dir) = initial_dir {
            if dir.is_dir() {
                dialog = dialog.set_directory(dir);
            }
        }
        dialog.save_file()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportJobKind {
    Generate,
    Save { dest_path: PathBuf },
    Copy,
}

struct ExportWorkerOutcome {
    kind: ExportJobKind,
    export_service: ExportService,
    result: Result<ExportArtifact>,
}

struct ActiveExportJob {
    kind: ExportJobKind,
    progress_pct: Arc<AtomicU8>,
    cancel_flag: Arc<AtomicBool>,
    rx: Receiver<ExportWorkerOutcome>,
    handle: Option<JoinHandle<()>>,
}

/// Complete application controller and state for LiteGif, 100% testable headlessly without a GPU/window.
pub struct AppState {
    pub catalog: I18nService,
    pub settings_store: SettingsStore,
    pub settings: AppSettings,
    pub screen: ScreenMode,
    pub window_minimized: bool,
    pub active_error: Option<BannerError>,
    pub status: StatusMessage,

    // Capture screen state
    pub capture_mode: CaptureModeChoice,
    pub selected_area: Option<CaptureRect>,
    pub windows: Vec<WindowInfo>,
    pub selected_window_idx: Option<usize>,
    pub monitors: Vec<MonitorInfo>,
    pub selected_monitor_idx: Option<usize>,
    pub area_overlay: AreaOverlayState,
    pub recording_controller: RecordingController,
    awaiting_recording_completion: bool,

    // Editor screen state
    pub session: Option<RecordingSession>,
    pub timeline: TimelineState,
    pub playback: PlaybackController,
    pub timeline_interaction: TimelineInteractionState,
    pub cut_selection: Option<(u64, u64)>,
    pub confirm_discard_open: bool,

    // Annotations & canvas state
    pub annotations: AnnotationStore,
    pub selected_annotation_id: Option<u64>,
    pub ann_draft: AnnotationDraftState,
    pub canvas_drag: CanvasDragMode,
    /// H-019: ferramenta de desenho escolhida (Selecionar, Texto, Seta, Retangulo).
    pub ann_tool: AnnotationTool,
    /// H-019: erro de tempo da anotacao mostrado ao lado dos campos (sem banner).
    pub ann_time_error: bool,
    pub annotations_revision: u64,

    // Quality & export state
    pub export_options: ExportOptions,
    pub last_generated_size_bytes: Option<u64>,

    // H-018: atalhos globais e segundo plano
    /// Quantas selecoes (area ou janela, H-023) foram confirmadas (o fluxo do atalho de area compara antes/depois).
    pub area_confirmations: u64,
    /// Estado do registro dos atalhos globais, mostrado na tela de captura.
    pub hotkey_status: crate::hotkeys::HotkeyStatus,
    /// Ha icone na bandeja/barra de menus nesta execucao.
    pub tray_available: bool,
    export_service: Option<ExportService>,
    active_export_job: Option<ActiveExportJob>,
    clipboard: Box<dyn ClipboardAdapter>,
    save_picker: Box<dyn SavePathPicker>,
}

impl AppState {
    /// Creates an [`AppState`] wired to the native OS platform adapters.
    pub fn new_native(
        catalog: I18nService,
        settings_store: SettingsStore,
        settings: AppSettings,
    ) -> Result<Self> {
        let (capturer, window_provider, permission_checker, clipboard) = create_platform_bundle();
        let session_manager = SessionManager::with_system_temp()?;
        let _ =
            session_manager.cleanup_orphans_older_than(std::time::Duration::from_secs(3600), None);
        let recording_controller = RecordingController::new(
            capturer,
            window_provider,
            permission_checker,
            session_manager,
        );

        let mut app = Self::with_dependencies(
            catalog,
            settings_store,
            settings,
            recording_controller,
            clipboard,
            Box::new(RfdSavePathPicker),
        );
        app.refresh_capture_sources();
        Ok(app)
    }

    pub fn with_dependencies(
        catalog: I18nService,
        settings_store: SettingsStore,
        settings: AppSettings,
        recording_controller: RecordingController,
        clipboard: Box<dyn ClipboardAdapter>,
        save_picker: Box<dyn SavePathPicker>,
    ) -> Self {
        let export_options = ExportOptions::new(settings.last_profile);
        Self {
            catalog,
            settings_store,
            settings,
            screen: ScreenMode::Capture,
            window_minimized: false,
            active_error: None,
            status: StatusMessage::simple("status.ready"),
            capture_mode: CaptureModeChoice::Area,
            selected_area: None,
            windows: Vec::new(),
            selected_window_idx: None,
            monitors: Vec::new(),
            selected_monitor_idx: None,
            area_overlay: AreaOverlayState::default(),
            recording_controller,
            awaiting_recording_completion: false,
            session: None,
            timeline: TimelineState::new(&[]),
            playback: PlaybackController::new(),
            timeline_interaction: TimelineInteractionState::default(),
            cut_selection: None,
            confirm_discard_open: false,
            annotations: AnnotationStore::new(),
            selected_annotation_id: None,
            ann_draft: AnnotationDraftState::default(),
            canvas_drag: CanvasDragMode::default(),
            ann_tool: AnnotationTool::Select,
            ann_time_error: false,
            annotations_revision: 0,
            export_options,
            last_generated_size_bytes: None,
            area_confirmations: 0,
            hotkey_status: crate::hotkeys::HotkeyStatus::Off,
            tray_available: false,
            export_service: Some(ExportService::new()),
            active_export_job: None,
            clipboard,
            save_picker,
        }
    }

    pub fn set_save_picker(&mut self, picker: Box<dyn SavePathPicker>) {
        self.save_picker = picker;
    }

    /// Switches active UI language live without restart, persisting to `SettingsStore` and
    /// immediately re-translating status footer and any active error banner.
    pub fn set_language(&mut self, language: Language) {
        if self.catalog.language() == language && self.settings.language == language {
            return;
        }
        self.catalog.set_language(language);
        self.settings.language = language;
        let _ = self.settings_store.save_atomic(&self.settings);
    }

    pub fn set_domain_error(&mut self, err: &LiteGifError) {
        self.active_error = Some(BannerError::from_domain_error(err));
    }

    /// Ref. B-002: clears the active error banner unconditionally regardless of whether the
    /// window is minimized or hidden, never leaving an orphaned Close button behind.
    pub fn clear_error(&mut self) {
        self.active_error = None;
        self.recording_controller.clear_error();
    }

    pub fn rendered_error(&self) -> Option<String> {
        self.active_error.as_ref().map(|e| e.render(&self.catalog))
    }

    pub fn rendered_status(&self) -> String {
        self.status.render(&self.catalog)
    }

    // -------------------------------------------------------------------------
    // Capture screen logic & B-003 target summary formatting
    // -------------------------------------------------------------------------

    pub fn refresh_monitors(&mut self) {
        match self.recording_controller.list_monitors() {
            Ok(raw) => {
                self.monitors = normalize_monitors(raw);
                if self.monitors.is_empty() {
                    self.selected_monitor_idx = None;
                } else if self
                    .selected_monitor_idx
                    .map_or(true, |idx| idx >= self.monitors.len())
                {
                    self.selected_monitor_idx = Some(0);
                }
            }
            Err(err) => {
                self.monitors.clear();
                self.selected_monitor_idx = None;
                self.set_domain_error(&err);
            }
        }
    }

    pub fn refresh_windows(&mut self) {
        let prev_id = self
            .selected_window_idx
            .and_then(|idx| self.windows.get(idx).map(|w| w.id));
        match self.recording_controller.list_windows() {
            Ok(raw) => {
                self.windows = normalize_windows(raw);
                if self.windows.is_empty() {
                    self.selected_window_idx = None;
                } else if let Some(id) = prev_id {
                    self.selected_window_idx =
                        self.windows.iter().position(|w| w.id == id).or(Some(0));
                } else {
                    self.selected_window_idx = Some(0);
                }
            }
            Err(err) => {
                self.windows.clear();
                self.selected_window_idx = None;
                self.set_domain_error(&err);
            }
        }
    }

    pub fn refresh_capture_sources(&mut self) {
        self.refresh_monitors();
        self.refresh_windows();
    }

    pub fn set_capture_mode(&mut self, mode: CaptureModeChoice) {
        if self.recording_controller.is_active() {
            return;
        }
        self.capture_mode = mode;
        match mode {
            CaptureModeChoice::Window if self.windows.is_empty() => self.refresh_windows(),
            CaptureModeChoice::Screen if self.monitors.is_empty() => self.refresh_monitors(),
            _ => {}
        }
        self.update_ready_status_for_target();
    }

    /// Formats a monitor item for the combobox (`Monitor 1 — Principal (1920x1080)`).
    pub fn format_monitor_combo_item(&self, mon: &MonitorInfo) -> String {
        let id_s = mon.id.to_string();
        let w_s = mon.rect.width.to_string();
        let h_s = mon.rect.height.to_string();
        let key = if mon.is_primary {
            "capture.screen.item_primary"
        } else {
            "capture.screen.item"
        };
        self.catalog
            .tf(key, &[("id", &id_s), ("width", &w_s), ("height", &h_s)])
    }

    /// Formats the monitor label WITHOUT `(WxH)` suffix so `capture.target.ready`
    /// (`{label} ({width} x {height} px)`) NEVER duplicates resolution in parentheses (ref. B-003).
    pub fn format_monitor_clean_label(&self, mon: &MonitorInfo) -> String {
        let combo_text = self.format_monitor_combo_item(mon);
        let compact_suffix = format!(" ({}x{})", mon.rect.width, mon.rect.height);
        let spaced_suffix = format!(" ({} x {} px)", mon.rect.width, mon.rect.height);
        combo_text
            .strip_suffix(&compact_suffix)
            .or_else(|| combo_text.strip_suffix(&spaced_suffix))
            .unwrap_or(&combo_text)
            .trim()
            .to_owned()
    }

    pub fn active_capture_target(&self) -> Option<CaptureTarget> {
        match self.capture_mode {
            CaptureModeChoice::Area => self.selected_area.map(CaptureTarget::Area),
            CaptureModeChoice::Window => {
                let idx = self.selected_window_idx?;
                let win = self.windows.get(idx)?;
                Some(CaptureTarget::Window {
                    id: win.id,
                    title: win.title.clone(),
                    fallback_rect: win.rect,
                })
            }
            CaptureModeChoice::Screen => {
                let idx = self.selected_monitor_idx?;
                let mon = self.monitors.get(idx)?;
                Some(CaptureTarget::Screen {
                    monitor_id: mon.id,
                    label: self.format_monitor_clean_label(mon),
                    rect: mon.rect,
                })
            }
        }
    }

    /// Renders the target summary line (`capture.target.none` or `capture.target.ready`).
    /// Ref. B-003: for `Screen`, `{label}` never embeds `(WxH)`, avoiding duplicate resolution.
    pub fn rendered_target_summary(&self) -> String {
        match self.capture_mode {
            CaptureModeChoice::Area => {
                let Some(rect) = self.selected_area else {
                    return self.catalog.t("capture.target.none").to_owned();
                };
                let label = self.catalog.t("capture.mode.area");
                let w = rect.width.to_string();
                let h = rect.height.to_string();
                self.catalog.tf(
                    "capture.target.ready",
                    &[("label", label), ("width", &w), ("height", &h)],
                )
            }
            CaptureModeChoice::Window => {
                let Some(idx) = self.selected_window_idx else {
                    return self.catalog.t("capture.target.none").to_owned();
                };
                let Some(win) = self.windows.get(idx) else {
                    return self.catalog.t("capture.target.none").to_owned();
                };
                let w = win.rect.width.to_string();
                let h = win.rect.height.to_string();
                self.catalog.tf(
                    "capture.target.ready",
                    &[("label", &win.title), ("width", &w), ("height", &h)],
                )
            }
            CaptureModeChoice::Screen => {
                let Some(idx) = self.selected_monitor_idx else {
                    return self.catalog.t("capture.target.none").to_owned();
                };
                let Some(mon) = self.monitors.get(idx) else {
                    return self.catalog.t("capture.target.none").to_owned();
                };
                let clean_label = self.format_monitor_clean_label(mon);
                let w = mon.rect.width.to_string();
                let h = mon.rect.height.to_string();
                self.catalog.tf(
                    "capture.target.ready",
                    &[("label", &clean_label), ("width", &w), ("height", &h)],
                )
            }
        }
    }

    pub fn update_ready_status_for_target(&mut self) {
        if let Some(target) = self.active_capture_target() {
            let rect = target.initial_rect();
            if rect.is_valid() {
                self.status = StatusMessage::with_params(
                    "capture.status.target_ready",
                    vec![
                        ("width", rect.width.to_string()),
                        ("height", rect.height.to_string()),
                    ],
                );
                return;
            }
        }
        self.status = StatusMessage::simple("status.ready");
    }

    pub fn open_area_overlay(&mut self) -> Result<CaptureRect> {
        if self.monitors.is_empty() {
            self.refresh_monitors();
        }
        let bounds = virtual_desktop_bounds(&self.monitors).ok_or_else(|| {
            let err = LiteGifError::new("error.capture.failed", "no active monitors detected");
            self.set_domain_error(&err);
            err
        })?;
        self.area_overlay.open(bounds, self.selected_area);
        Ok(bounds)
    }

    /// H-023: opens the on-screen window picker (same frozen overlay as the area selection).
    pub fn open_window_picker(&mut self) -> Result<CaptureRect> {
        let bounds = self.open_area_overlay()?;
        self.area_overlay.pick = OverlayPick::Window;
        Ok(bounds)
    }

    /// H-023: windows the picker offers, front to back: visible on the desktop and not LiteGif.
    fn load_picker_windows(&mut self, bounds: CaptureRect) -> Result<()> {
        let own_title = self.catalog.t("app.title").to_owned();
        let windows = self.recording_controller.list_windows_front_to_back()?;
        self.area_overlay.windows = windows
            .into_iter()
            .filter(|w| w.title.trim() != own_title)
            .filter(|w| litegif_platform::payloads::rect_intersection(w.rect, bounds).is_some())
            .collect();
        Ok(())
    }

    /// H-023: the person clicked a window in the picker: it becomes the recording target.
    pub fn confirm_window_pick(&mut self, index: usize) -> Result<()> {
        let Some(picked) = self.area_overlay.windows.get(index).cloned() else {
            self.cancel_area_overlay();
            return Err(LiteGifError::new(
                "error.hotkey.no_window",
                "picked window index out of range",
            ));
        };
        self.selected_area = self.area_overlay.previous_area;
        self.area_overlay.close();
        self.refresh_windows();
        let idx = match self.windows.iter().position(|w| w.id == picked.id) {
            Some(idx) => idx,
            None => {
                self.windows.push(picked);
                self.windows.len() - 1
            }
        };
        self.selected_window_idx = Some(idx);
        self.capture_mode = CaptureModeChoice::Window;
        self.area_confirmations += 1;
        self.clear_error();
        self.update_ready_status_for_target();
        Ok(())
    }

    pub fn confirm_area_selection(&mut self, rect: CaptureRect) -> Result<CaptureRect> {
        match validate_capture_rect(rect) {
            Ok(valid) => {
                self.selected_area = Some(valid);
                self.capture_mode = CaptureModeChoice::Area;
                self.area_overlay.close();
                self.area_confirmations += 1;
                self.clear_error();
                self.update_ready_status_for_target();
                Ok(valid)
            }
            Err(err) => {
                self.selected_area = self.area_overlay.previous_area;
                self.area_overlay.close();
                self.set_domain_error(&err);
                Err(err)
            }
        }
    }

    pub fn cancel_area_overlay(&mut self) {
        self.selected_area = self.area_overlay.cancel();
    }

    /// Captures the frozen desktop backdrop for the overlay and enters the `Selecting` phase.
    /// On failure the overlay is cancelled and the error is shown in the banner.
    pub fn capture_overlay_backdrop(&mut self) -> Result<()> {
        let Some(bounds) = self.area_overlay.desktop_bounds else {
            self.cancel_area_overlay();
            return Err(LiteGifError::new(
                "error.capture.failed",
                "overlay opened without desktop bounds",
            ));
        };
        match self.recording_controller.capture_still(bounds) {
            Ok(image) => {
                if self.area_overlay.pick == OverlayPick::Window {
                    if let Err(err) = self.load_picker_windows(bounds) {
                        self.cancel_area_overlay();
                        self.set_domain_error(&err);
                        return Err(err);
                    }
                }
                self.area_overlay.backdrop = Some(Arc::new(image));
                self.area_overlay.phase = OverlayPhase::Selecting;
                Ok(())
            }
            Err(err) => {
                self.cancel_area_overlay();
                self.set_domain_error(&err);
                Err(err)
            }
        }
    }

    pub fn start_recording(&mut self) -> Result<()> {
        let target = self.active_capture_target();
        match self.recording_controller.start(target) {
            Ok(()) => {
                self.clear_error();
                self.awaiting_recording_completion = true;
                Ok(())
            }
            Err(err) => {
                self.awaiting_recording_completion = false;
                self.set_domain_error(&err);
                Err(err)
            }
        }
    }

    /// H-018: inicia a gravacao do alvo atual sem contagem regressiva (atalho global), mantendo a
    /// contagem configurada para o botao Gravar.
    pub fn start_recording_without_countdown(&mut self) -> Result<()> {
        let previous = self.recording_controller.config();
        self.recording_controller
            .set_config(previous.with_countdown(0, std::time::Duration::ZERO));
        let result = self.start_recording();
        self.recording_controller.set_config(previous);
        result
    }

    /// H-018: prepara uma nova captura pelo atalho: descarta a gravacao aberta no editor (os quadros
    /// temporarios sao apagados) e volta para a tela de captura.
    pub fn prepare_hotkey_capture(&mut self) {
        if self.session.is_some() || self.screen == ScreenMode::Editor {
            let _ = self.discard_current_session();
        }
        self.confirm_discard_open = false;
    }

    pub fn stop_recording(&mut self) -> Result<()> {
        self.awaiting_recording_completion = false;
        match self.recording_controller.stop() {
            Ok(session) => {
                self.clear_error();
                let frames_str = session.frame_count().to_string();
                let dur_str = format_mm_ss_tenths(session.total_duration_ms());
                self.load_session(session);
                self.status = StatusMessage::with_params(
                    "capture.status.finished",
                    vec![("frames", frames_str), ("duration", dur_str)],
                );
                Ok(())
            }
            Err(err) => {
                self.set_domain_error(&err);
                Err(err)
            }
        }
    }

    pub fn cancel_recording(&mut self) -> Result<()> {
        self.awaiting_recording_completion = false;
        if let Err(err) = self.recording_controller.cancel() {
            self.set_domain_error(&err);
            return Err(err);
        }
        self.clear_error();
        self.status = StatusMessage::simple("capture.status.cancelled");
        Ok(())
    }

    pub fn recording_snapshot(&mut self) -> RecordingSnapshot {
        let snap = self.recording_controller.snapshot();
        if self.awaiting_recording_completion && matches!(snap.state, RecordingState::Idle) {
            self.awaiting_recording_completion = false;
            if let Err(err) = self.recording_controller.stop() {
                self.set_domain_error(&err);
            }
        }
        snap
    }

    // -------------------------------------------------------------------------
    // Session lifecycle & Editor state (B-006, B-009, B-011, B-013)
    // -------------------------------------------------------------------------

    pub fn session_frame_count(&self) -> usize {
        self.session
            .as_ref()
            .map_or(0, RecordingSession::frame_count)
    }

    /// Kind of the export job currently running, if any.
    pub fn active_export_kind(&self) -> Option<ExportJobKind> {
        self.active_export_job.as_ref().map(|job| job.kind.clone())
    }

    pub fn is_exporting(&self) -> bool {
        self.active_export_job.is_some()
    }

    /// Ref. B-006: cut buttons and timeline cut actions require `frame_count > 0`.
    pub fn can_edit_cuts(&self) -> bool {
        self.session_frame_count() > 0 && !self.is_exporting()
    }

    /// Ref. B-011: `+ Texto`, `+ Seta`, and `+ Retângulo` require `frame_count > 0`.
    pub fn can_add_annotations(&self) -> bool {
        self.session_frame_count() > 0 && !self.is_exporting()
    }

    /// Ref. B-013: `Gerar GIF`, `Salvar GIF`, and `Copiar GIF` require `frame_count > 0`.
    pub fn can_export_gif(&self) -> bool {
        self.session_frame_count() > 0
            && self.timeline.active_frame_count() > 0
            && !self.is_exporting()
    }

    /// Loads a `RecordingSession` into the Editor view, resetting previous edits cleanly.
    pub fn load_session(&mut self, session: RecordingSession) {
        self.unload_session();
        let timeline = TimelineState::new(session.frames());
        let has_frames = session.frame_count() > 0;
        self.timeline = timeline;
        self.session = Some(session);
        self.screen = ScreenMode::Editor;
        if has_frames {
            self.playback.play(&self.timeline);
        }
    }

    /// Ref. B-009: unloads the current session and scrubs all annotation buffers, time inputs,
    /// selection IDs, canvas drag states, timeline selection/drag states, and export size state.
    pub fn unload_session(&mut self) {
        self.cancel_and_join_export_job();
        self.playback.reset();
        self.session = None;
        self.timeline = TimelineState::new(&[]);
        self.timeline_interaction.reset();
        self.cut_selection = None;
        self.confirm_discard_open = false;

        self.annotations.clear();
        self.selected_annotation_id = None;
        self.ann_draft.reset();
        self.ann_tool = AnnotationTool::Select;
        self.ann_time_error = false;
        self.canvas_drag = CanvasDragMode::None;
        self.annotations_revision = self.annotations_revision.wrapping_add(1);

        self.last_generated_size_bytes = None;
        if let Some(svc) = &mut self.export_service {
            svc.invalidate_cache();
        }
    }

    /// Discards the current recording session, deleting its temporary folder on disk and returning
    /// cleanly to `CaptureView`.
    pub fn discard_current_session(&mut self) -> Result<()> {
        self.cancel_and_join_export_job();
        if let Some(session) = self.session.take() {
            self.recording_controller
                .session_manager()
                .discard_session(&session)?;
        }
        self.unload_session();
        self.clear_error();
        self.screen = ScreenMode::Capture;
        self.update_ready_status_for_target();
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Timeline cuts & playback controls (B-004, B-005, B-006, B-012)
    // -------------------------------------------------------------------------

    pub fn tick_playback(&mut self, delta_ms: u64) {
        let Some(session) = &self.session else {
            return;
        };
        if let Err(err) = self.playback.tick(delta_ms, session, &self.timeline) {
            // Ref. B-004: PlaybackController has already paused itself (`is_playing == false`).
            self.active_error = Some(BannerError::from_domain_error(&err));
        }
    }

    pub fn set_timeline_trim_start(&mut self, start_ms: u64) -> Result<()> {
        if !self.can_edit_cuts() {
            return Err(LiteGifError::new(
                "error.timeline.empty",
                "cannot edit cuts on an empty session",
            ));
        }
        let prev = self.timeline.trim_start_ms();
        match self.timeline.set_trim_start(start_ms) {
            Ok(()) => {
                self.clear_error();
                self.playback.clamp_to_timeline(&self.timeline);
                if self.timeline.trim_start_ms() != prev {
                    self.invalidate_generated_gif();
                }
                Ok(())
            }
            Err(err) => {
                self.set_domain_error(&err);
                Err(err)
            }
        }
    }

    pub fn set_timeline_trim_end(&mut self, end_ms: u64) -> Result<()> {
        if !self.can_edit_cuts() {
            return Err(LiteGifError::new(
                "error.timeline.empty",
                "cannot edit cuts on an empty session",
            ));
        }
        let prev = self.timeline.trim_end_ms();
        match self.timeline.set_trim_end(end_ms) {
            Ok(()) => {
                self.clear_error();
                self.playback.clamp_to_timeline(&self.timeline);
                if self.timeline.trim_end_ms() != prev {
                    self.invalidate_generated_gif();
                }
                Ok(())
            }
            Err(err) => {
                self.set_domain_error(&err);
                Err(err)
            }
        }
    }

    pub fn mark_cut_start_at_playhead(&mut self) {
        if !self.can_edit_cuts() {
            return;
        }
        self.playback.pause();
        let src = self.playback.source_pos_ms(&self.timeline);
        let end = self.cut_selection.map_or(src, |(_, e)| e.max(src));
        self.cut_selection = Some((src, end));
    }

    pub fn mark_cut_end_at_playhead(&mut self) {
        if !self.can_edit_cuts() {
            return;
        }
        self.playback.pause();
        let src = self.playback.source_pos_ms(&self.timeline);
        let trim_start = self.timeline.trim_start_ms();
        let start = self.cut_selection.map_or(trim_start, |(s, _)| s.min(src));
        self.cut_selection = Some((start, src));
    }

    /// H-019: inicio de um arrasto na linha do tempo — pausa a reproducao (a agulha para onde a
    /// pessoa clicou) e guarda a profundidade do desfazer.
    pub fn begin_timeline_drag(&mut self) {
        self.playback.pause();
        self.timeline_interaction.undo_depth_at_press = Some(self.timeline.undo_depth());
    }

    /// H-019: fim do arrasto — todas as mudancas de alca viram um unico passo de desfazer.
    /// Um clique (sem arrastar) sobre um trecho removido (vermelho) o restaura; ao terminar de
    /// selecionar, a pre-visualizacao vai para o inicio do trecho, mostrando o que sera removido.
    pub fn finish_timeline_drag(&mut self) {
        if let Some(depth) = self.timeline_interaction.undo_depth_at_press.take() {
            self.timeline.squash_undo_since(depth);
        }
        match self.timeline_interaction.drag {
            TimelineDragKind::PendingSelect { anchor_ms } => {
                if let Some(index) = self.timeline.cut_index_at(anchor_ms) {
                    self.restore_cut(index);
                }
            }
            TimelineDragKind::SelectingRange { .. } => {
                if let Some((s, e)) = self.cut_selection {
                    if s == e {
                        self.cut_selection = None;
                    } else {
                        self.playback.seek_source_ms(&self.timeline, s.min(e));
                    }
                }
            }
            _ => {}
        }
        self.timeline_interaction.end_pointer_up();
    }

    /// H-019: devolve ao GIF o trecho removido de indice `index` (com desfazer).
    pub fn restore_cut(&mut self, index: usize) {
        if !self.can_edit_cuts() {
            return;
        }
        if self.timeline.restore_cut_at(index).is_ok() {
            self.clear_error();
            self.playback.clamp_to_timeline(&self.timeline);
            self.invalidate_generated_gif();
            self.status = StatusMessage::simple("editor.cut.restored_status");
        }
    }

    /// H-019: aparar arrastando a alca. Posicoes invalidas (alca passando da outra, tudo cortado)
    /// sao ignoradas em silencio para nao piscar o banner de erro a cada quadro.
    pub fn drag_timeline_trim(&mut self, start: Option<u64>, end: Option<u64>) {
        if !self.can_edit_cuts() {
            return;
        }
        let before = (self.timeline.trim_start_ms(), self.timeline.trim_end_ms());
        let result = match (start, end) {
            (Some(ms), _) => self.timeline.set_trim_start(ms),
            (_, Some(ms)) => self.timeline.set_trim_end(ms),
            _ => return,
        };
        if result.is_ok() {
            self.playback.clamp_to_timeline(&self.timeline);
            if (self.timeline.trim_start_ms(), self.timeline.trim_end_ms()) != before {
                self.invalidate_generated_gif();
            }
        }
    }

    /// H-019: limpa o trecho selecionado (Esc).
    pub fn clear_cut_selection(&mut self) {
        self.cut_selection = None;
    }

    pub fn remove_selected_cut(&mut self) -> Result<()> {
        if !self.can_edit_cuts() {
            let err = LiteGifError::new("error.timeline.empty", "no frames to cut");
            self.set_domain_error(&err);
            return Err(err);
        }
        let Some((start_ms, end_ms)) = self.cut_selection else {
            let err =
                LiteGifError::new("error.timeline.invalid_selection", "no cut range selected");
            self.set_domain_error(&err);
            return Err(err);
        };

        let prev_cuts = self.timeline.cut_ranges().to_vec();
        match self.timeline.add_cut_range(start_ms, end_ms) {
            Ok(()) => {
                self.cut_selection = None;
                self.clear_error();
                self.status = StatusMessage::with_params(
                    "editor.cut.removed_status",
                    vec![(
                        "duration",
                        format!("{:.1} s", start_ms.abs_diff(end_ms) as f64 / 1000.0),
                    )],
                );
                self.playback.clamp_to_timeline(&self.timeline);
                if self.timeline.cut_ranges() != prev_cuts.as_slice() {
                    self.invalidate_generated_gif();
                }
                Ok(())
            }
            Err(err) => {
                self.set_domain_error(&err);
                Err(err)
            }
        }
    }

    pub fn undo_cut(&mut self) -> bool {
        if !self.can_edit_cuts() {
            return false;
        }
        let changed = self.timeline.undo();
        if changed {
            self.clear_error();
            self.playback.clamp_to_timeline(&self.timeline);
            self.invalidate_generated_gif();
        }
        changed
    }

    pub fn restore_original_cuts(&mut self) -> bool {
        if !self.can_edit_cuts() {
            return false;
        }
        let changed = self.timeline.restore_original();
        if changed {
            self.cut_selection = None;
            self.clear_error();
            self.playback.clamp_to_timeline(&self.timeline);
            self.invalidate_generated_gif();
        }
        changed
    }

    // -------------------------------------------------------------------------
    // Annotations & interactive canvas (B-008, B-010, B-011, B-012)
    // -------------------------------------------------------------------------

    pub fn select_annotation(&mut self, id: Option<u64>) {
        if self.selected_annotation_id == id {
            return;
        }
        self.selected_annotation_id = id;
        self.canvas_drag = CanvasDragMode::None;
        self.ann_time_error = false;
        if let Some(ann_id) = id {
            if let Some(ann) = self.annotations.get(ann_id).cloned() {
                self.ann_draft.load_from_annotation(&ann);
            }
        }
    }

    /// H-019: cria a anotacao da ferramenta ativa no ponto clicado da imagem (pixels do quadro).
    /// Seta e retangulo comecam pequenos e crescem enquanto o mouse e arrastado
    /// ([`CanvasDragMode::Creating`]); texto aparece com o canto no ponto clicado. A ferramenta
    /// volta para Selecionar e a nova anotacao fica selecionada.
    pub fn create_annotation_at(
        &mut self,
        point: (i32, i32),
        default_text: &str,
    ) -> Result<Annotation> {
        let tool = self.ann_tool;
        if tool == AnnotationTool::Select {
            return Err(LiteGifError::new(
                "error.annotation.not_found",
                "no drawing tool",
            ));
        }
        self.playback.pause();
        if tool == AnnotationTool::Text && self.ann_draft.text_input.trim().is_empty() {
            self.ann_draft.text_input = default_text.to_owned();
        }
        let created = match tool {
            AnnotationTool::Text => self.add_text_annotation(),
            AnnotationTool::Arrow => self.add_arrow_annotation(),
            AnnotationTool::Rect => self.add_rect_annotation(),
            AnnotationTool::Select => unreachable!(),
        }?;
        let (px, py) = point;
        let placed = if tool == AnnotationTool::Text {
            self.move_annotation_by(created.id, px - created.x, py - created.y)?
        } else {
            self.canvas_drag = CanvasDragMode::Creating {
                id: created.id,
                origin: point,
            };
            self.resize_annotation(created.id, (px, py, px + 1, py + 1))?
        };
        self.ann_tool = AnnotationTool::Select;
        self.ann_draft.load_from_annotation(&placed);
        Ok(placed)
    }

    /// H-019: muda a cor padrao e, se houver anotacao selecionada, aplica nela na hora.
    pub fn set_annotation_color(&mut self, color: AnnotationColor) {
        self.ann_draft.color = color;
        let Some(id) = self.selected_annotation_id else {
            return;
        };
        let before = self.annotations.get(id).cloned();
        if let Ok(updated) = self.annotations.set_color(id, color.hex()) {
            if before.as_ref() != Some(&updated) {
                self.bump_annotations_and_invalidate();
            }
        }
    }

    /// H-019: o texto digitado atualiza a anotacao de texto selecionada na hora (texto vazio e
    /// ignorado ate a pessoa digitar algo).
    pub fn sync_selected_text_from_draft(&mut self) {
        let Some(id) = self.selected_annotation_id else {
            return;
        };
        let Some(before) = self.annotations.get(id).cloned() else {
            return;
        };
        if before.kind != AnnotationKind::Text {
            return;
        }
        let Ok(text) = validate_non_empty_text(&self.ann_draft.text_input) else {
            return;
        };
        if text != before.text {
            if let Ok(updated) = self.annotations.set_text(id, &text) {
                if updated != before {
                    self.bump_annotations_and_invalidate();
                }
            }
        }
    }

    /// H-019: aplica na hora o intervalo de exibicao do rascunho (GIF inteiro ou inicio/fim em
    /// segundos). Valor invalido nao mexe na anotacao e marca `ann_time_error` (sem banner).
    pub fn sync_selected_time_from_draft(&mut self) {
        let Some(id) = self.selected_annotation_id else {
            return;
        };
        let Some(before) = self.annotations.get(id).cloned() else {
            return;
        };
        let range = if self.ann_draft.full_gif {
            Ok((0, 0))
        } else {
            parse_time_range_seconds(&self.ann_draft.start_secs, &self.ann_draft.end_secs)
        };
        match range {
            Ok((start_ms, end_ms)) => {
                self.ann_time_error = false;
                if let Ok(updated) =
                    self.annotations
                        .set_time_range(id, self.ann_draft.full_gif, start_ms, end_ms)
                {
                    if updated != before {
                        self.bump_annotations_and_invalidate();
                    }
                }
            }
            Err(_) => self.ann_time_error = true,
        }
    }

    /// H-019: botao "agora" — usa a posicao da agulha como inicio ou fim da anotacao selecionada.
    pub fn set_annotation_time_bound_to_playhead(&mut self, is_start: bool) {
        self.playback.pause();
        let secs = format_ms_to_seconds_input(self.playback.source_pos_ms(&self.timeline));
        if self.ann_draft.full_gif {
            self.ann_draft.full_gif = false;
            let total = format_ms_to_seconds_input(self.timeline.raw_duration_ms());
            self.ann_draft.start_secs = "0.00".to_owned();
            self.ann_draft.end_secs = total;
        }
        if is_start {
            self.ann_draft.start_secs = secs;
        } else {
            self.ann_draft.end_secs = secs;
        }
        self.sync_selected_time_from_draft();
    }

    pub fn add_text_annotation(&mut self) -> Result<Annotation> {
        let Some((fw, fh)) = self.session_dimensions() else {
            let err = LiteGifError::new("error.recording.empty", "no frames available");
            self.set_domain_error(&err);
            return Err(err);
        };
        if !self.can_add_annotations() {
            let err = LiteGifError::new("error.recording.empty", "cannot annotate empty session");
            self.set_domain_error(&err);
            return Err(err);
        }

        let candidate_text = self.ann_draft.text_input.clone();

        match self
            .annotations
            .add_text(&candidate_text, self.ann_draft.color.hex(), fw, fh)
        {
            Ok(ann) => {
                self.clear_error();
                self.selected_annotation_id = Some(ann.id);
                self.ann_draft.load_from_annotation(&ann);
                self.bump_annotations_and_invalidate();
                Ok(ann)
            }
            Err(err) => {
                self.set_domain_error(&err);
                Err(err)
            }
        }
    }

    pub fn add_arrow_annotation(&mut self) -> Result<Annotation> {
        let Some((fw, fh)) = self.session_dimensions() else {
            let err = LiteGifError::new("error.recording.empty", "no frames available");
            self.set_domain_error(&err);
            return Err(err);
        };
        if !self.can_add_annotations() {
            let err = LiteGifError::new("error.recording.empty", "cannot annotate empty session");
            self.set_domain_error(&err);
            return Err(err);
        }

        match self
            .annotations
            .add_arrow(self.ann_draft.color.hex(), fw, fh)
        {
            Ok(ann) => {
                self.clear_error();
                self.selected_annotation_id = Some(ann.id);
                self.ann_draft.load_from_annotation(&ann);
                self.bump_annotations_and_invalidate();
                Ok(ann)
            }
            Err(err) => {
                self.set_domain_error(&err);
                Err(err)
            }
        }
    }

    pub fn add_rect_annotation(&mut self) -> Result<Annotation> {
        let Some((fw, fh)) = self.session_dimensions() else {
            let err = LiteGifError::new("error.recording.empty", "no frames available");
            self.set_domain_error(&err);
            return Err(err);
        };
        if !self.can_add_annotations() {
            let err = LiteGifError::new("error.recording.empty", "cannot annotate empty session");
            self.set_domain_error(&err);
            return Err(err);
        }

        match self
            .annotations
            .add_rect(self.ann_draft.color.hex(), fw, fh)
        {
            Ok(ann) => {
                self.clear_error();
                self.selected_annotation_id = Some(ann.id);
                self.ann_draft.load_from_annotation(&ann);
                self.bump_annotations_and_invalidate();
                Ok(ann)
            }
            Err(err) => {
                self.set_domain_error(&err);
                Err(err)
            }
        }
    }

    /// Applies draft edits (color, text if `Text`, and `full_gif` / `start_secs..end_secs`)
    /// to the currently selected annotation.
    ///
    /// Ref. B-008: if validation fails (e.g. `start > end`, negative, non-numeric, `NaN`/`Inf`),
    /// `ann_draft.full_gif` stays unchecked (`false`) and `ann_draft.start_secs` / `end_secs`
    /// remain untouched and editable! Also does NOT invalidate generated GIF size on failure (B-012).
    pub fn apply_selected_annotation(&mut self) -> Result<Annotation> {
        let Some(id) = self.selected_annotation_id else {
            let err = LiteGifError::new("error.annotation.not_found", "no annotation selected");
            self.set_domain_error(&err);
            return Err(err);
        };

        let Some(before) = self.annotations.get(id).cloned() else {
            let err = LiteGifError::new("error.annotation.not_found", "annotation missing");
            self.set_domain_error(&err);
            return Err(err);
        };

        // Pre-validate all fields atomically BEFORE mutating the store (preserves draft on error, ref. B-008)!
        let validated_text = if before.kind == AnnotationKind::Text {
            match validate_non_empty_text(&self.ann_draft.text_input) {
                Ok(t) => Some(t),
                Err(err) => {
                    self.set_domain_error(&err);
                    return Err(err);
                }
            }
        } else {
            None
        };

        let (target_start_ms, target_end_ms) = if self.ann_draft.full_gif {
            (0, 0)
        } else {
            match parse_time_range_seconds(&self.ann_draft.start_secs, &self.ann_draft.end_secs) {
                Ok(pair) => pair,
                Err(err) => {
                    self.set_domain_error(&err);
                    return Err(err);
                }
            }
        };

        self.annotations.set_color(id, self.ann_draft.color.hex())?;
        if let Some(txt) = validated_text {
            self.annotations.set_text(id, &txt)?;
        }
        let updated = self.annotations.set_time_range(
            id,
            self.ann_draft.full_gif,
            target_start_ms,
            target_end_ms,
        )?;

        self.clear_error();
        if updated != before {
            self.bump_annotations_and_invalidate();
        }
        Ok(updated)
    }

    pub fn remove_selected_annotation(&mut self) -> bool {
        let Some(id) = self.selected_annotation_id else {
            return false;
        };
        let removed = self.annotations.remove(id);
        if removed {
            self.selected_annotation_id = None;
            self.canvas_drag = CanvasDragMode::None;
            self.clear_error();
            self.bump_annotations_and_invalidate();
        }
        removed
    }

    pub fn move_annotation_by(&mut self, id: u64, dx: i32, dy: i32) -> Result<Annotation> {
        let Some((fw, fh)) = self.session_dimensions() else {
            return Err(LiteGifError::new("error.recording.empty", "no session"));
        };
        let before = self.annotations.get(id).cloned();
        let updated = self.annotations.move_by(id, dx, dy, fw, fh)?;
        if before.as_ref() != Some(&updated) {
            self.bump_annotations_and_invalidate();
        }
        Ok(updated)
    }

    pub fn resize_annotation(
        &mut self,
        id: u64,
        raw_coords: (i32, i32, i32, i32),
    ) -> Result<Annotation> {
        let Some((fw, fh)) = self.session_dimensions() else {
            return Err(LiteGifError::new("error.recording.empty", "no session"));
        };
        let before = self.annotations.get(id).cloned();
        let updated = self.annotations.resize(id, raw_coords, (fw, fh))?;
        if before.as_ref() != Some(&updated) {
            self.bump_annotations_and_invalidate();
        }
        Ok(updated)
    }

    fn session_dimensions(&self) -> Option<(u32, u32)> {
        let s = self.session.as_ref()?;
        if s.frame_count() == 0 || s.width() == 0 || s.height() == 0 {
            return None;
        }
        Some((s.width(), s.height()))
    }

    fn bump_annotations_and_invalidate(&mut self) {
        self.annotations_revision = self.annotations_revision.wrapping_add(1);
        self.invalidate_generated_gif();
    }

    // -------------------------------------------------------------------------
    // Quality options & async GIF export worker (B-012, B-013)
    // -------------------------------------------------------------------------

    pub fn invalidate_generated_gif(&mut self) {
        self.last_generated_size_bytes = None;
    }

    pub fn set_quality_profile(&mut self, profile: QualityProfileId) {
        if self.export_options.profile == profile {
            return;
        }
        self.export_options.profile = profile;
        self.settings.last_profile = profile;
        let _ = self.settings_store.save_atomic(&self.settings);
        self.invalidate_generated_gif();
    }

    pub fn set_fps_override(&mut self, fps_override: Option<u16>) -> Result<()> {
        if self.export_options.fps_override == fps_override {
            return Ok(());
        }
        if let Err(err) = self.export_options.set_fps_override(fps_override) {
            self.set_domain_error(&err);
            return Err(err);
        }
        self.clear_error();
        self.invalidate_generated_gif();
        Ok(())
    }

    pub fn set_scale_override_pct(&mut self, scale_pct: Option<u8>) -> Result<()> {
        if self.export_options.scale_override_pct == scale_pct {
            return Ok(());
        }
        if let Err(err) = self.export_options.set_scale_override_pct(scale_pct) {
            self.set_domain_error(&err);
            return Err(err);
        }
        self.clear_error();
        self.invalidate_generated_gif();
        Ok(())
    }

    pub fn estimated_size_bytes(&self) -> u64 {
        let Some((w, h)) = self.session_dimensions() else {
            return 0;
        };
        estimate_timeline_gif_size_bytes(&self.timeline, w, h, &self.export_options)
    }

    /// Returns the localized size label (`editor.quality.size_generated` when up-to-date,
    /// reverting to `editor.quality.size_estimated` after any edit per ref. B-012).
    pub fn rendered_size_label(&self) -> String {
        if let Some(actual_bytes) = self.last_generated_size_bytes {
            let formatted = format_file_size(actual_bytes);
            self.catalog
                .tf("editor.quality.size_generated", &[("size", &formatted)])
        } else {
            let estimated = format_file_size(self.estimated_size_bytes());
            self.catalog
                .tf("editor.quality.size_estimated", &[("size", &estimated)])
        }
    }

    pub fn export_progress_percent(&self) -> Option<u8> {
        self.active_export_job
            .as_ref()
            .map(|job| job.progress_pct.load(Ordering::Acquire))
    }

    pub fn start_generate_gif(&mut self) -> Result<()> {
        self.spawn_export_worker(ExportJobKind::Generate)
    }

    pub fn start_copy_gif(&mut self) -> Result<()> {
        self.spawn_export_worker(ExportJobKind::Copy)
    }

    /// Opens the save file dialog (`last_save_dir` + `litegif-<session_id>.gif`) and launches the
    /// background save worker. Returns `Ok(false)` cleanly if the user cancels the dialog.
    pub fn start_save_gif(&mut self) -> Result<bool> {
        if !self.can_export_gif() {
            let err = LiteGifError::new("error.timeline.empty", "no active frames to export");
            self.set_domain_error(&err);
            return Err(err);
        }

        let session_id = self
            .session
            .as_ref()
            .map(|s| s.session_id().to_owned())
            .unwrap_or_else(|| "clip".to_owned());
        let suggested_name = format!("litegif-{session_id}.gif");
        let dialog_title = self.catalog.t("editor.export.save_dialog_title").to_owned();
        let initial_dir = if self.settings.last_save_dir.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(&self.settings.last_save_dir))
        };

        let Some(chosen_path) = self.save_picker.pick_save_gif_path(
            &dialog_title,
            initial_dir.as_deref(),
            &suggested_name,
        ) else {
            return Ok(false);
        };

        self.spawn_export_worker(ExportJobKind::Save {
            dest_path: chosen_path,
        })?;
        Ok(true)
    }

    pub fn cancel_export_job(&mut self) {
        if let Some(job) = &self.active_export_job {
            job.cancel_flag.store(true, Ordering::Release);
        }
    }

    /// Non-blocking poll called on UI frames to harvest finished background export workers.
    pub fn poll_export_job(&mut self) -> bool {
        let Some(job_ref) = &self.active_export_job else {
            return false;
        };

        let Ok(outcome) = job_ref.rx.try_recv() else {
            return false;
        };

        if let Some(mut finished_job) = self.active_export_job.take() {
            if let Some(handle) = finished_job.handle.take() {
                let _ = handle.join();
            }
        }

        self.handle_export_outcome(outcome);
        true
    }

    /// Waits synchronously for any active export worker to finish (used in tests and clean exit).
    pub fn wait_export_job(&mut self) -> bool {
        let Some(mut job) = self.active_export_job.take() else {
            return false;
        };
        let outcome = job.rx.recv().ok();
        if let Some(handle) = job.handle.take() {
            let _ = handle.join();
        }
        if let Some(out) = outcome {
            self.handle_export_outcome(out);
            true
        } else {
            false
        }
    }

    fn spawn_export_worker(&mut self, kind: ExportJobKind) -> Result<()> {
        if !self.can_export_gif() {
            let err = LiteGifError::new("error.timeline.empty", "no active frames to export");
            self.set_domain_error(&err);
            return Err(err);
        }

        let Some(session) = self.session.clone() else {
            let err = LiteGifError::new("error.recording.empty", "missing session");
            self.set_domain_error(&err);
            return Err(err);
        };

        let timeline = self.timeline.clone();
        let annotations = self.annotations.items().to_vec();
        let options = self.export_options;
        let mut service = self.export_service.take().unwrap_or_default();

        let progress_pct = Arc::new(AtomicU8::new(0));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let progress_worker = Arc::clone(&progress_pct);
        let cancel_worker = Arc::clone(&cancel_flag);
        let worker_kind = kind.clone();

        let (tx, rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .name("litegif-export".to_owned())
            .spawn(move || {
                let mut progress_cb = |pct: u8| {
                    progress_worker.store(pct.min(100), Ordering::Release);
                };
                let result = match &worker_kind {
                    ExportJobKind::Generate => service.generate_or_reuse(
                        &session,
                        &timeline,
                        &annotations,
                        &options,
                        Some(&cancel_worker),
                        &mut progress_cb,
                    ),
                    ExportJobKind::Save { dest_path } => service.save_gif(
                        &session,
                        &timeline,
                        &annotations,
                        &options,
                        dest_path,
                        None,
                        Some(&cancel_worker),
                        &mut progress_cb,
                    ),
                    ExportJobKind::Copy => service.stage_clipboard_gif(
                        &session,
                        &timeline,
                        &annotations,
                        &options,
                        Some(&cancel_worker),
                        &mut progress_cb,
                    ),
                };
                let _ = tx.send(ExportWorkerOutcome {
                    kind: worker_kind,
                    export_service: service,
                    result,
                });
            })
            .map_err(|err| {
                let e = LiteGifError::new("error.save.failed", err.to_string());
                self.set_domain_error(&e);
                e
            })?;

        self.clear_error();
        self.active_export_job = Some(ActiveExportJob {
            kind,
            progress_pct,
            cancel_flag,
            rx,
            handle: Some(handle),
        });
        Ok(())
    }

    fn handle_export_outcome(&mut self, outcome: ExportWorkerOutcome) {
        self.export_service = Some(outcome.export_service);

        match outcome.result {
            Ok(artifact) => {
                self.last_generated_size_bytes = Some(artifact.byte_size);
                let size_str = format_file_size(artifact.byte_size);

                match outcome.kind {
                    ExportJobKind::Generate => {
                        self.clear_error();
                    }
                    ExportJobKind::Save { .. } => {
                        self.settings.last_profile = self.export_options.profile;
                        if let Some(parent) = artifact.path.parent() {
                            if !parent.as_os_str().is_empty() {
                                self.settings.last_save_dir = parent.to_string_lossy().into_owned();
                            }
                        }
                        let _ = self.settings_store.save_atomic(&self.settings);
                        let filename = artifact
                            .path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(str::to_owned)
                            .unwrap_or_else(|| artifact.path.to_string_lossy().into_owned());
                        self.clear_error();
                        self.status = StatusMessage::with_params(
                            "editor.export.saved",
                            vec![("filename", filename), ("size", size_str)],
                        );
                    }
                    ExportJobKind::Copy => match self.clipboard.copy_gif_file(&artifact.path) {
                        Ok(()) => {
                            self.clear_error();
                            self.status = StatusMessage::with_params(
                                "editor.export.copied",
                                vec![("size", size_str)],
                            );
                        }
                        Err(clip_err) => {
                            self.set_domain_error(&clip_err);
                        }
                    },
                }
            }
            Err(err) if err.code == CANCELLED_ERROR_CODE => {
                self.status = StatusMessage::simple("editor.quality.cancelled");
            }
            Err(err) => {
                self.set_domain_error(&err);
            }
        }
    }

    fn cancel_and_join_export_job(&mut self) {
        if let Some(mut job) = self.active_export_job.take() {
            job.cancel_flag.store(true, Ordering::Release);
            if let Ok(outcome) = job.rx.recv() {
                self.export_service = Some(outcome.export_service);
            }
            if let Some(handle) = job.handle.take() {
                let _ = handle.join();
            }
        }
    }

    /// Cleans up active workers and temporary session directories when exiting the application.
    pub fn shutdown_cleanup(&mut self) {
        let _ = self.recording_controller.cancel();
        self.cancel_and_join_export_job();
        if let Some(session) = self.session.take() {
            let _ = self
                .recording_controller
                .session_manager()
                .discard_session(&session);
        }
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        self.shutdown_cleanup();
    }
}

pub fn format_mm_ss(ms: u64) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

pub fn format_mm_ss_tenths(ms: u64) -> String {
    let total_tenths = ms / 100;
    let tenths = total_tenths % 10;
    let total_secs = total_tenths / 10;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}.{tenths}")
}

/// H-019: ao desmarcar "GIF inteiro", preenche um intervalo util (inicio da agulha ate o fim).
pub fn default_range_inputs(playhead_ms: u64, duration_ms: u64) -> (String, String) {
    (
        format_ms_to_seconds_input(playhead_ms.min(duration_ms)),
        format_ms_to_seconds_input(duration_ms),
    )
}

pub fn format_ms_to_seconds_input(ms: u64) -> String {
    let secs = ms as f64 / 1000.0;
    format!("{secs:.2}")
}
