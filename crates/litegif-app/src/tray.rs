//! H-018: icone na bandeja (Windows) / barra de menus (macOS) com Abrir, gravar e Sair.
//! No Linux nao ha bandeja (exigiria GTK/libappindicator): fechar a janela so minimiza.

use std::sync::mpsc::Sender;

use litegif_core::i18n::I18nService;
use litegif_core::settings::TargetOsKind;

use crate::hotkeys::{shortcut_label, BackgroundEvent, HotkeyAction};

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use super::*;
    use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    };

    pub struct Tray {
        _icon: TrayIcon,
        open: MenuItem,
        record: Vec<(HotkeyAction, MenuItem)>,
        quit: MenuItem,
    }

    impl Tray {
        pub fn new(
            catalog: &I18nService,
            sender: Sender<BackgroundEvent>,
            ctx: egui::Context,
        ) -> Option<Self> {
            let open = MenuItem::new(catalog.t("tray.open"), true, None);
            let record: Vec<(HotkeyAction, MenuItem)> = HotkeyAction::ALL
                .iter()
                .map(|&a| (a, MenuItem::new(record_text(catalog, a), true, None)))
                .collect();
            let quit = MenuItem::new(catalog.t("tray.quit"), true, None);

            let menu = Menu::new();
            menu.append(&open).ok()?;
            menu.append(&PredefinedMenuItem::separator()).ok()?;
            for (_, item) in &record {
                menu.append(item).ok()?;
            }
            menu.append(&PredefinedMenuItem::separator()).ok()?;
            menu.append(&quit).ok()?;

            let routes: Vec<(MenuId, BackgroundEvent)> =
                std::iter::once((open.id().clone(), BackgroundEvent::ShowWindow))
                    .chain(
                        record
                            .iter()
                            .map(|(a, item)| (item.id().clone(), BackgroundEvent::Hotkey(*a))),
                    )
                    .chain(std::iter::once((quit.id().clone(), BackgroundEvent::Quit)))
                    .collect();
            let menu_sender = sender.clone();
            let menu_ctx = ctx.clone();
            MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                if let Some((_, ev)) = routes.iter().find(|(id, _)| *id == event.id) {
                    let _ = menu_sender.send(*ev);
                    menu_ctx.request_repaint();
                }
            }));
            // Clique esquerdo no icone abre a janela (Windows); o menu fica no clique direito.
            TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    let _ = sender.send(BackgroundEvent::ShowWindow);
                    ctx.request_repaint();
                }
            }));

            let (rgba, width, height) = crate::load_embedded_app_icon()
                .ok()
                .map(|i| (i.rgba, i.width, i.height))?;
            let icon = Icon::from_rgba(rgba, width, height).ok()?;
            let builder = TrayIconBuilder::new()
                .with_icon(icon)
                .with_tooltip(catalog.t("app.title"))
                .with_menu(Box::new(menu));
            #[cfg(windows)]
            let builder = builder.with_menu_on_left_click(false);
            let tray = builder.build().ok()?;
            Some(Self {
                _icon: tray,
                open,
                record,
                quit,
            })
        }

        pub fn retranslate(&self, catalog: &I18nService) {
            self.open.set_text(catalog.t("tray.open"));
            for (action, item) in &self.record {
                item.set_text(record_text(catalog, *action));
            }
            self.quit.set_text(catalog.t("tray.quit"));
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::*;

    pub struct Tray;

    impl Tray {
        pub fn new(
            _catalog: &I18nService,
            _sender: Sender<BackgroundEvent>,
            _ctx: egui::Context,
        ) -> Option<Self> {
            None
        }

        pub fn retranslate(&self, _catalog: &I18nService) {}
    }
}

pub use imp::Tray;

/// Texto do item de menu: "Gravar — Tela inteira (Ctrl+Shift+F3)".
pub fn record_text(catalog: &I18nService, action: HotkeyAction) -> String {
    let shortcut = shortcut_label(action, TargetOsKind::current());
    catalog.tf(
        "tray.record",
        &[
            ("mode", catalog.t(action.mode_key())),
            ("shortcut", &shortcut),
        ],
    )
}

/// Ha bandeja/barra de menus neste sistema?
pub const fn tray_supported() -> bool {
    cfg!(any(windows, target_os = "macos"))
}
