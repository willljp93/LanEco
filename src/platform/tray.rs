use crate::core::protocol::PresenceStatus;
use anyhow::{Context, Result};
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};

const TRAY_ICON_RGBA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tray_icon.rgba"));

#[derive(Debug, Clone)]
pub enum TrayAction {
    ShowWindow,
    SetStatus(PresenceStatus),
    ToggleMute(bool),
    Quit,
}

pub struct TrayController {
    tray: TrayIcon,
    mute_item: CheckMenuItem,
}

#[derive(Clone)]
struct TrayIds {
    open: MenuId,
    status_avail: MenuId,
    status_away: MenuId,
    status_dnd: MenuId,
    status_inv: MenuId,
    mute: MenuId,
    quit: MenuId,
}

impl TrayController {
    pub fn new(
        profile_name: &str,
        initial_muted: bool,
        on_action: impl Fn(TrayAction) + Send + Sync + 'static,
    ) -> Result<Self> {
        let icon = Icon::from_rgba(TRAY_ICON_RGBA.to_vec(), 32, 32)
            .context("No se pudo construir icono RGBA de tray")?;

        let menu = Menu::new();
        let open_item = MenuItem::new("Abrir LanEco", true, None);
        let status_sub = Submenu::new("Estado", true);
        let s_avail = MenuItem::new("Disponible", true, None);
        let s_away = MenuItem::new("Ausente", true, None);
        let s_dnd = MenuItem::new("No molestar (DND)", true, None);
        let s_inv = MenuItem::new("Invisible", true, None);
        status_sub.append_items(&[&s_avail, &s_away, &s_dnd, &s_inv])?;

        let mute_item = CheckMenuItem::new("Silenciar alertas", true, initial_muted, None);
        let quit_item = MenuItem::new("Salir", true, None);

        menu.append_items(&[
            &open_item,
            &PredefinedMenuItem::separator(),
            &status_sub,
            &mute_item,
            &PredefinedMenuItem::separator(),
            &quit_item,
        ])?;

        let tooltip = if profile_name == "default" {
            "LanEco P2P".to_string()
        } else {
            format!("LanEco [{profile_name}]")
        };

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(tooltip)
            .with_icon(icon)
            .build()
            .context("No se pudo crear icono en la bandeja del sistema")?;

        let ids_menu = TrayIds {
            open: open_item.id().clone(),
            status_avail: s_avail.id().clone(),
            status_away: s_away.id().clone(),
            status_dnd: s_dnd.id().clone(),
            status_inv: s_inv.id().clone(),
            mute: mute_item.id().clone(),
            quit: quit_item.id().clone(),
        };

        let cb_arc = std::sync::Arc::new(on_action);
        let cb_menu = cb_arc.clone();
        let mute_state = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(initial_muted));

        MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
            if ev.id == ids_menu.open {
                cb_menu(TrayAction::ShowWindow);
            } else if ev.id == ids_menu.status_avail {
                cb_menu(TrayAction::SetStatus(PresenceStatus::Available));
            } else if ev.id == ids_menu.status_away {
                cb_menu(TrayAction::SetStatus(PresenceStatus::Away));
            } else if ev.id == ids_menu.status_dnd {
                cb_menu(TrayAction::SetStatus(PresenceStatus::DoNotDisturb));
            } else if ev.id == ids_menu.status_inv {
                cb_menu(TrayAction::SetStatus(PresenceStatus::Invisible));
            } else if ev.id == ids_menu.mute {
                let prev = mute_state.load(std::sync::atomic::Ordering::SeqCst);
                let next = !prev;
                mute_state.store(next, std::sync::atomic::Ordering::SeqCst);
                cb_menu(TrayAction::ToggleMute(next));
            } else if ev.id == ids_menu.quit {
                cb_menu(TrayAction::Quit);
            }
        }));

        let cb_tray = cb_arc;
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            if let TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } = ev
            {
                cb_tray(TrayAction::ShowWindow);
            }
        }));

        Ok(Self { tray, mute_item })
    }

    pub fn set_muted_checked(&self, muted: bool) {
        self.mute_item.set_checked(muted);
    }

    pub fn update_tooltip(&self, profile_name: &str, unread: usize) {
        let base = if profile_name == "default" {
            "LanEco P2P".to_string()
        } else {
            format!("LanEco [{profile_name}]")
        };
        let full = if unread > 0 {
            format!("{base} — {unread} sin leer")
        } else {
            base
        };
        let _ = self.tray.set_tooltip(Some(full));
    }
}
