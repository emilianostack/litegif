#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use std::env;
use std::marker::PhantomData;
use std::process::ExitCode;

use litegif_core::i18n::I18nCatalog;
use litegif_core::settings::SettingsStore;
use litegif_platform::{detect_system_language, ensure_console_for_cli};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct CliOptions {
    check: bool,
    portable: bool,
    version: bool,
}

impl CliOptions {
    fn from_args<I, S>(args: I) -> Self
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
                _ => {}
            }
        }
        opts
    }
}

struct LiteGifShellApp {
    catalog: I18nCatalog,
    _dialog_marker: PhantomData<rfd::FileDialog>,
}

impl eframe::App for LiteGifShellApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading(self.catalog.t("app.title"));
            ui.label(self.catalog.t("app.subtitle"));
        });
    }
}

fn main() -> ExitCode {
    let cli = CliOptions::from_args(env::args().skip(1));
    let detected_lang = detect_system_language();

    if cli.version {
        ensure_console_for_cli();
        println!("LiteGif {}", litegif_core::VERSION);
        return ExitCode::SUCCESS;
    }

    if cli.check {
        ensure_console_for_cli();
        match litegif_core::run_self_check(cli.portable, detected_lang) {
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

    let store = SettingsStore::resolve(cli.portable, None);
    let settings = store.load_or_default(detected_lang);
    let catalog = match I18nCatalog::embedded(settings.language) {
        Ok(cat) => cat,
        Err(err) => {
            ensure_console_for_cli();
            eprintln!("LiteGif startup error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([920.0, 640.0])
            .with_min_inner_size([720.0, 480.0])
            .with_title(catalog.t("app.title")),
        ..eframe::NativeOptions::default()
    };

    let app = LiteGifShellApp {
        catalog,
        _dialog_marker: PhantomData,
    };
    if let Err(err) = eframe::run_native("LiteGif", options, Box::new(|_cc| Ok(Box::new(app)))) {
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
    fn parses_check_and_portable_flags() {
        let opts = CliOptions::from_args(["--portable", "--check"]);
        assert!(opts.check);
        assert!(opts.portable);
        assert!(!opts.version);
    }
}
