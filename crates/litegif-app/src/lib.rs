pub mod hotkeys;
pub mod mcp;
pub mod state;
pub mod tray;
pub mod ui;

use std::env;
use std::process::ExitCode;
use std::sync::{mpsc, Arc};

use litegif_core::errors::Result;
use litegif_core::i18n::I18nService;
use litegif_core::settings::SettingsStore;
use litegif_platform::{detect_system_language, enable_dpi_awareness, ensure_console_for_cli};

use crate::hotkeys::GlobalHotkeys;
use crate::state::AppState;
use crate::tray::Tray;
use crate::ui::background::BackgroundRuntime;
use crate::ui::LiteGifApp;

const EMBEDDED_APP_ICON_PNG: &[u8] = include_bytes!("../../../packaging/assets/litegif.png");

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CliOptions {
    pub check: bool,
    pub portable: bool,
    pub version: bool,
    /// `litegif mcp`: servidor MCP via stdio (H-016).
    pub mcp: bool,
    /// `--background`: inicia minimizado, com os atalhos globais ativos (H-018).
    pub background: bool,
    /// `--mcp-config`: imprime a configuracao pronta do Claude Desktop/Claude Code (H-022).
    pub mcp_config: bool,
}

impl CliOptions {
    pub fn from_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut opts = Self::default();
        for arg in args {
            match arg.as_ref() {
                "--check" => opts.check = true,
                "--portable" => opts.portable = true,
                "--version" | "-V" => opts.version = true,
                "mcp" | "--mcp" => opts.mcp = true,
                "--background" => opts.background = true,
                "--mcp-config" => opts.mcp_config = true,
                _ => {}
            }
        }
        opts
    }
}

/// Decodes the embedded `packaging/assets/litegif.png` icon into [`egui::IconData`].
pub fn load_embedded_app_icon() -> Result<egui::IconData> {
    let (rgba, width, height) = litegif_core::decode_png_rgba(EMBEDDED_APP_ICON_PNG)?;
    Ok(egui::IconData {
        rgba,
        width,
        height,
    })
}

/// Executes headless `--check [--portable]` validation without opening a native window.
pub fn run_headless_check(portable: bool) -> Result<String> {
    let detected_lang = detect_system_language();
    let report = litegif_core::run_self_check_report(portable, detected_lang)?;
    Ok(report.summary_line())
}

pub fn run_from_env() -> ExitCode {
    let cli = CliOptions::from_args(env::args().skip(1));

    if cli.version {
        ensure_console_for_cli();
        println!("LiteGif {}", litegif_core::VERSION);
        return ExitCode::SUCCESS;
    }

    if cli.mcp_config {
        ensure_console_for_cli();
        match env::current_exe() {
            Ok(exe) => {
                print!("{}", mcp::client_config_text(&exe));
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                eprintln!("LiteGif: could not resolve the executable path: {err}");
                return ExitCode::FAILURE;
            }
        }
    }

    if cli.mcp {
        return mcp::run_stdio();
    }

    if cli.check {
        ensure_console_for_cli();
        match run_headless_check(cli.portable) {
            Ok(msg) => {
                println!("{msg}");
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                eprintln!("LiteGif check failed: {err}");
                return ExitCode::FAILURE;
            }
        }
    }

    enable_dpi_awareness();

    let detected_lang = detect_system_language();
    let store = SettingsStore::resolve(cli.portable, None);
    let settings = store.load_or_default(detected_lang);
    let catalog = match I18nService::embedded(settings.language) {
        Ok(cat) => cat,
        Err(err) => {
            ensure_console_for_cli();
            eprintln!("LiteGif startup error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let title = catalog.t("app.title").to_owned();
    let state = match AppState::new_native(catalog, store, settings) {
        Ok(st) => st,
        Err(err) => {
            ensure_console_for_cli();
            eprintln!("LiteGif initialization error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([960.0, 680.0])
        .with_min_inner_size([760.0, 520.0])
        .with_title(title);

    if let Ok(icon_data) = load_embedded_app_icon() {
        viewport = viewport.with_icon(Arc::new(icon_data));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..eframe::NativeOptions::default()
    };

    let start_minimized = cli.background;
    let creator = move |cc: &eframe::CreationContext<'_>| -> std::result::Result<
        Box<dyn eframe::App>,
        Box<dyn std::error::Error + Send + Sync>,
    > {
        // Atalhos e bandeja precisam ser criados na thread do event loop (Windows/macOS).
        let (sender, events) = mpsc::channel();
        let hotkeys = GlobalHotkeys::new(sender.clone(), cc.egui_ctx.clone());
        let tray = Tray::new(&state.catalog, sender, cc.egui_ctx.clone());
        let runtime = BackgroundRuntime::new(events)
            .with_services(Some(hotkeys), tray)
            .start_minimized(start_minimized);
        Ok(Box::new(
            LiteGifApp::new(state)
                .with_background(runtime)
                .with_recording_frame(),
        ))
    };
    if let Err(err) = eframe::run_native("LiteGif", options, Box::new(creator)) {
        ensure_console_for_cli();
        eprintln!("LiteGif UI error: {err}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_check_portable_and_version_flags() {
        let opts = CliOptions::from_args(["--portable", "--check"]);
        assert!(opts.check);
        assert!(opts.portable);
        assert!(!opts.version);

        let ver = CliOptions::from_args(["-V"]);
        assert!(ver.version);
        assert!(!ver.background);

        let bg = CliOptions::from_args(["--background"]);
        assert!(bg.background);
        assert!(!bg.mcp);

        let cfg = CliOptions::from_args(["--mcp-config"]);
        assert!(cfg.mcp_config);
        assert!(!cfg.mcp);
    }

    #[test]
    fn loads_embedded_window_icon_with_valid_rgba_bytes() {
        let icon = load_embedded_app_icon().expect("embedded icon should decode");
        assert!(icon.width >= 16 && icon.height >= 16);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    }
}
