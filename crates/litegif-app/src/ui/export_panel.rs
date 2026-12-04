use std::time::Duration;

use litegif_core::models::QualityProfileId;
use litegif_core::profiles::{ALLOWED_FPS_OVERRIDES, ALLOWED_SCALE_OVERRIDES_PCT};

use crate::state::AppState;

pub fn show_quality_export_panel(ctx: &egui::Context, ui: &mut egui::Ui, state: &mut AppState) {
    let _ = state.poll_export_job();
    let is_exporting = state.is_exporting();
    if is_exporting {
        ctx.request_repaint_after(Duration::from_millis(40));
    }

    ui.group(|ui| {
        ui.set_min_width(ui.available_width());
        ui.strong(state.catalog.t("editor.quality.section"));
        ui.add_space(4.0);

        // Profile + FPS + Scale controls (disabled while export worker is running or when 0 frames, ref. B-013)
        let controls_enabled = state.session_frame_count() > 0 && !is_exporting;
        ui.add_enabled_ui(controls_enabled, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(state.catalog.t("editor.quality.profile_label"));
                let mut selected_profile = state.export_options.profile;
                for profile_id in QualityProfileId::ALL {
                    let label = state.catalog.t(profile_id.i18n_key()).to_owned();
                    if ui
                        .radio_value(&mut selected_profile, profile_id, label)
                        .changed()
                    {
                        state.set_quality_profile(selected_profile);
                    }
                }

                ui.separator();

                // FPS override combo
                ui.label(state.catalog.t("editor.quality.fps_label"));
                let auto_text = state.catalog.t("editor.quality.auto").to_owned();
                let current_fps = state.export_options.fps_override;
                let fps_selected_label = current_fps
                    .map(|f| format!("{f} FPS"))
                    .unwrap_or_else(|| auto_text.clone());

                let mut next_fps = current_fps;
                egui::ComboBox::from_id_salt("export_fps_override_combo")
                    .selected_text(fps_selected_label)
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut next_fps, None, &auto_text);
                        for fps in ALLOWED_FPS_OVERRIDES {
                            ui.selectable_value(&mut next_fps, Some(fps), format!("{fps} FPS"));
                        }
                    });
                if next_fps != current_fps {
                    let _ = state.set_fps_override(next_fps);
                }

                ui.separator();

                // Scale override combo
                ui.label(state.catalog.t("editor.quality.scale_label"));
                let current_scale = state.export_options.scale_override_pct;
                let scale_selected_label = current_scale
                    .map(|s| format!("{s}%"))
                    .unwrap_or_else(|| auto_text.clone());

                let mut next_scale = current_scale;
                egui::ComboBox::from_id_salt("export_scale_override_combo")
                    .selected_text(scale_selected_label)
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut next_scale, None, &auto_text);
                        for pct in ALLOWED_SCALE_OVERRIDES_PCT {
                            ui.selectable_value(&mut next_scale, Some(pct), format!("{pct}%"));
                        }
                    });
                if next_scale != current_scale {
                    let _ = state.set_scale_override_pct(next_scale);
                }
            });
        });

        ui.add_space(6.0);

        // Size label (Ref. B-012: switches back to Estimated whenever timeline/annotations/options change)
        ui.label(state.rendered_size_label());

        ui.add_space(6.0);

        if let Some(pct) = state.export_progress_percent() {
            let pct_str = pct.to_string();
            let progress_text = state
                .catalog
                .tf("editor.quality.generating", &[("percent", &pct_str)]);
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::ProgressBar::new(f32::from(pct) / 100.0)
                        .desired_width(260.0)
                        .text(progress_text),
                );
                if ui
                    .button(state.catalog.t("editor.quality.cancel_btn"))
                    .clicked()
                {
                    state.cancel_export_job();
                }
            });
        } else {
            // Ref. B-013: Generate, Save, and Copy buttons disabled when `frame_count == 0`
            let can_export = state.can_export_gif();
            ui.add_enabled_ui(can_export, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(state.catalog.t("editor.quality.generate_btn"))
                        .clicked()
                    {
                        let _ = state.start_generate_gif();
                    }
                    if ui
                        .button(state.catalog.t("editor.action.save_gif"))
                        .clicked()
                    {
                        let _ = state.start_save_gif();
                    }
                    if ui
                        .button(state.catalog.t("editor.action.copy_gif"))
                        .clicked()
                    {
                        let _ = state.start_copy_gif();
                    }
                });
            });
        }
    });
}
