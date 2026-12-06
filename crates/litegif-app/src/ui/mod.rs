pub mod area_overlay;
pub mod background;
pub mod capture_view;
pub mod editor_view;
pub mod export_panel;
pub mod timeline_widget;

use egui::{Color32, Pos2, Rect, Stroke};
use litegif_core::models::Language;

use litegif_platform::{RecordingFrame, RecordingState};

use crate::state::{format_mm_ss, AppState, CaptureModeChoice, ScreenMode};
use crate::ui::background::BackgroundRuntime;
use crate::ui::capture_view::show_capture_view;
use crate::ui::editor_view::{show_editor_view, EditorUiCache};

const BANNER_BG_RED: Color32 = Color32::from_rgb(0x7F, 0x1D, 0x1D);
const BANNER_TEXT_LIGHT: Color32 = Color32::from_rgb(0xFE, 0xE2, 0xE2);

/// Main `eframe::App` shell wrapping [`AppState`] with live bilingual switching,
/// reactive error banner (`B-002`), status footer, and safe exit session cleanup.
pub struct LiteGifApp {
    pub state: AppState,
    editor_cache: EditorUiCache,
    last_title_lang: Option<Language>,
    /// H-018: atalhos globais, bandeja e segundo plano (ausente nos testes sem janela).
    background: Option<BackgroundRuntime>,
    /// H-020: moldura nativa em volta da area durante a gravacao (ausente nos testes sem janela).
    recording_frame: Option<RecordingFrame>,
}

impl LiteGifApp {
    pub fn new(state: AppState) -> Self {
        Self {
            state,
            editor_cache: EditorUiCache::default(),
            last_title_lang: None,
            background: None,
            recording_frame: None,
        }
    }

    /// H-020: liga a moldura que destaca a area gravada (Windows; nos demais nao faz nada).
    pub fn with_recording_frame(mut self) -> Self {
        self.recording_frame = Some(RecordingFrame::new());
        self
    }

    /// H-020: mostra a moldura durante a contagem e a gravacao de uma area (e de uma janela, H-023);
    /// esconde no resto.
    fn update_recording_frame(&mut self) {
        let Some(frame) = &mut self.recording_frame else {
            return;
        };
        let snap = self.state.recording_controller.snapshot();
        // H-023: a janela gravada tambem ganha moldura (segue o retangulo atual da janela).
        let area = match self.state.capture_mode {
            CaptureModeChoice::Area => snap.target_rect.or(self.state.selected_area),
            CaptureModeChoice::Window => snap.target_rect,
            CaptureModeChoice::Screen => None,
        };
        let label = match (snap.state, area) {
            (RecordingState::Countdown { remaining_secs }, Some(_)) => {
                Some(format!("●  {remaining_secs}…"))
            }
            (RecordingState::Recording { elapsed_ms, .. }, Some(_)) => {
                Some(format!("●  REC  {}", format_mm_ss(elapsed_ms)))
            }
            _ => None,
        };
        match (label, area) {
            (Some(text), Some(rect)) => {
                let desktop_top = self
                    .state
                    .monitors
                    .iter()
                    .map(|m| m.rect.y)
                    .min()
                    .unwrap_or(rect.y - 1000);
                frame.set_label(&text);
                frame.show(rect, desktop_top);
            }
            _ => frame.hide(),
        }
    }

    pub fn with_background(mut self, runtime: BackgroundRuntime) -> Self {
        self.background = Some(runtime);
        self
    }

    pub fn background(&self) -> Option<&BackgroundRuntime> {
        self.background.as_ref()
    }

    /// Renders a complete UI frame into any `egui::Context` (works both in desktop windows and
    /// headless `egui::Context::run` unit/integration tests!).
    pub fn render_ui(&mut self, ctx: &egui::Context) {
        self.state.window_minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));

        if let Some(background) = &mut self.background {
            background.frame(ctx, &mut self.state);
        }
        self.update_recording_frame();

        // Area selection overlay owns the whole (temporarily fullscreen) main window.
        if crate::ui::area_overlay::show_area_overlay(ctx, &mut self.state) {
            return;
        }

        let current_lang = self.state.catalog.language();
        if self.last_title_lang != Some(current_lang) {
            self.last_title_lang = Some(current_lang);
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(
                self.state.catalog.t("app.title").to_owned(),
            ));
        }

        // Top bilingual AppShell header
        egui::TopBottomPanel::top("litegif_top_header").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.heading(self.state.catalog.t("app.title"));
                ui.label("—");
                ui.label(self.state.catalog.t("app.subtitle"));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut selected_lang = self.state.catalog.language();
                    let selected_label = match selected_lang {
                        Language::PtBr => self.state.catalog.t("lang.pt_br").to_owned(),
                        Language::En => self.state.catalog.t("lang.en").to_owned(),
                    };

                    egui::ComboBox::from_id_salt("app_shell_language_selector")
                        .selected_text(selected_label)
                        .width(155.0)
                        .show_ui(ui, |ui| {
                            let pt_text = self.state.catalog.t("lang.pt_br").to_owned();
                            let en_text = self.state.catalog.t("lang.en").to_owned();
                            ui.selectable_value(&mut selected_lang, Language::PtBr, pt_text);
                            ui.selectable_value(&mut selected_lang, Language::En, en_text);
                        });

                    if selected_lang != self.state.catalog.language() {
                        self.state.set_language(selected_lang);
                    }

                    ui.label(format!("{}:", self.state.catalog.t("lang.label")));
                });
            });
            ui.add_space(4.0);
        });

        // Reactive error banner (Ref. B-002: rendered if and only if `active_error.is_some()`,
        // never leaving an orphaned Close button after minimizing/restoring).
        if let Some(error_msg) = self.state.rendered_error() {
            let banner_frame = egui::Frame::NONE
                .fill(BANNER_BG_RED)
                .inner_margin(egui::Margin::symmetric(12, 6));
            egui::TopBottomPanel::top("litegif_error_banner")
                .frame(banner_frame)
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(BANNER_TEXT_LIGHT, format!("⚠ {error_msg}"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(self.state.catalog.t("action.close")).clicked() {
                                self.state.clear_error();
                            }
                        });
                    });
                });
        }

        // Bottom live-retranslating status bar
        egui::TopBottomPanel::bottom("litegif_status_footer").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(self.state.rendered_status());
            });
        });

        // Main content view (`CaptureView` or `EditorView`)
        egui::CentralPanel::default().show(ctx, |ui| match self.state.screen {
            ScreenMode::Capture => {
                if self.editor_cache.texture.is_some() {
                    self.editor_cache.clear();
                }
                show_capture_view(ctx, ui, &mut self.state);
            }
            ScreenMode::Editor => {
                show_editor_view(ctx, ui, &mut self.state, &mut self.editor_cache);
            }
        });
    }
}

impl eframe::App for LiteGifApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render_ui(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(frame) = &mut self.recording_frame {
            frame.hide();
        }
        self.editor_cache.clear();
        self.state.shutdown_cleanup();
    }
}

/// Helper drawing a crisp rectangular border with 4 segments across any egui version.
pub fn draw_rect_outline(painter: &egui::Painter, rect: Rect, stroke: Stroke) {
    let tl = rect.left_top();
    let tr = Pos2::new(rect.max.x, rect.min.y);
    let br = rect.right_bottom();
    let bl = Pos2::new(rect.min.x, rect.max.y);
    painter.line_segment([tl, tr], stroke);
    painter.line_segment([tr, br], stroke);
    painter.line_segment([br, bl], stroke);
    painter.line_segment([bl, tl], stroke);
}
