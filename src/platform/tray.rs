use crate::core::protocol::PresenceStatus;
use anyhow::{Context, Result};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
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

struct TrayInner {
    tray: TrayIcon,
    mute_item: CheckMenuItem,
}

thread_local! {
    static TRAY_INNER: RefCell<Option<TrayInner>> = const { RefCell::new(None) };
}

#[derive(Debug)]
struct TraySyncState {
    profile_name: String,
    muted: bool,
    unread: usize,
    active: bool,
}

/// Thread-safe (`Send + Sync`) handle for controlling the Windows system tray icon.
/// Non-`Send`/non-`Sync` `tray-icon` and `muda` objects stay confined to the UI thread
/// and all updates from worker threads are marshaled onto Slint's event loop.
#[derive(Clone)]
pub struct TrayController {
    state: Arc<Mutex<TraySyncState>>,
    ui_thread_id: ThreadId,
}

const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<TrayController>();
};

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

fn format_tooltip(profile_name: &str, unread: usize) -> String {
    let base = if profile_name == "default" {
        "LanEco P2P".to_string()
    } else {
        format!("LanEco [{profile_name}]")
    };
    if unread > 0 {
        format!("{base} — {unread} sin leer")
    } else {
        base
    }
}

fn apply_state_on_ui_thread(state: &Arc<Mutex<TraySyncState>>) {
    let Ok(guard) = state.lock() else {
        return;
    };
    let active = guard.active;
    let muted = guard.muted;
    let unread = guard.unread;
    let profile_name = guard.profile_name.clone();
    drop(guard);

    TRAY_INNER.with(|cell| {
        if !active {
            *cell.borrow_mut() = None;
            return;
        }
        if let Some(inner) = cell.borrow().as_ref() {
            inner.mute_item.set_checked(muted);
            let _ = inner
                .tray
                .set_tooltip(Some(format_tooltip(&profile_name, unread)));
        }
    });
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

        let tooltip = format_tooltip(profile_name, 0);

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

        let state = Arc::new(Mutex::new(TraySyncState {
            profile_name: profile_name.to_string(),
            muted: initial_muted,
            unread: 0,
            active: true,
        }));

        TRAY_INNER.with(|cell| {
            *cell.borrow_mut() = Some(TrayInner { tray, mute_item });
        });

        let cb_arc = Arc::new(on_action);
        let cb_menu = cb_arc.clone();
        let state_menu = state.clone();

        MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
            if ev.id == ids_menu.open {
                if let Ok(mut guard) = state_menu.lock() {
                    if !guard.active {
                        return;
                    }
                    guard.unread = 0;
                }
                let refresh_state = state_menu.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    apply_state_on_ui_thread(&refresh_state);
                });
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
                let next = if let Ok(mut guard) = state_menu.lock() {
                    if !guard.active {
                        return;
                    }
                    guard.muted = !guard.muted;
                    guard.muted
                } else {
                    return;
                };
                cb_menu(TrayAction::ToggleMute(next));
            } else if ev.id == ids_menu.quit {
                cb_menu(TrayAction::Quit);
            }
        })));

        let cb_tray = cb_arc;
        let state_tray = state.clone();
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            if let TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } = ev
            {
                if let Ok(mut guard) = state_tray.lock() {
                    if !guard.active {
                        return;
                    }
                    guard.unread = 0;
                }
                let refresh_state = state_tray.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    apply_state_on_ui_thread(&refresh_state);
                });
                cb_tray(TrayAction::ShowWindow);
            }
        }));

        Ok(Self {
            state,
            ui_thread_id: std::thread::current().id(),
        })
    }

    fn dispatch_sync_to_ui(&self) {
        if std::thread::current().id() == self.ui_thread_id {
            apply_state_on_ui_thread(&self.state);
        } else {
            let state = self.state.clone();
            let _ = slint::invoke_from_event_loop(move || {
                apply_state_on_ui_thread(&state);
            });
        }
    }

    pub fn set_muted_checked(&self, muted: bool) {
        if let Ok(mut guard) = self.state.lock() {
            if !guard.active {
                return;
            }
            guard.muted = muted;
        }
        self.dispatch_sync_to_ui();
    }

    pub fn update_tooltip(&self, unread: usize) {
        if let Ok(mut guard) = self.state.lock() {
            if !guard.active {
                return;
            }
            guard.unread = unread;
        }
        self.dispatch_sync_to_ui();
    }

    pub fn shutdown(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.active = false;
        }
        self.dispatch_sync_to_ui();
    }
}
