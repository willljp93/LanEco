use crate::core::protocol::PresenceStatus;
use anyhow::{Context, Result};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const TRAY_ICON_RGBA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tray_icon.rgba"));
pub const TRAY_SEND_MSG_MENU_LABEL: &str = "Enviar mensaje a…";
pub const TRAY_NO_PEERS_LABEL: &str = "Sin clientes conectados";
const TRAY_DM_ID_PREFIX: &str = "dm:";
const TRAY_DM_EMPTY_ID: &str = "dm:__empty__";
const MAX_TRAY_PEERS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayPeerEntry {
    pub peer_id: String,
    pub nickname: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayPeerMenuSpec {
    pub menu_id: String,
    pub label: String,
    pub enabled: bool,
}

pub fn build_peer_submenu_entries(peers: &[TrayPeerEntry]) -> Vec<TrayPeerMenuSpec> {
    let mut seen_ids = HashSet::new();
    let mut clean: Vec<(String, String)> = Vec::new();
    for p in peers {
        let id = p.peer_id.trim();
        if id.is_empty() || !seen_ids.insert(id.to_string()) {
            continue;
        }
        let nick = p.nickname.trim();
        let display = if nick.is_empty() { id } else { nick };
        clean.push((id.to_string(), display.to_string()));
    }
    if clean.is_empty() {
        return vec![TrayPeerMenuSpec {
            menu_id: TRAY_DM_EMPTY_ID.to_string(),
            label: TRAY_NO_PEERS_LABEL.to_string(),
            enabled: false,
        }];
    }
    clean.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    clean.truncate(MAX_TRAY_PEERS);

    let mut nick_counts: HashMap<String, usize> = HashMap::new();
    for (_, label) in &clean {
        *nick_counts.entry(label.to_lowercase()).or_insert(0) += 1;
    }

    clean
        .into_iter()
        .map(|(peer_id, label)| {
            let final_label = if nick_counts.get(&label.to_lowercase()).copied().unwrap_or(0) > 1 {
                let short: String = peer_id.chars().take(4).collect();
                format!("{label} ({short})")
            } else {
                label
            };
            TrayPeerMenuSpec {
                menu_id: format!("{TRAY_DM_ID_PREFIX}{peer_id}"),
                label: final_label,
                enabled: true,
            }
        })
        .collect()
}

pub fn parse_peer_menu_id(id: &str) -> Option<String> {
    if id == TRAY_DM_EMPTY_ID {
        return None;
    }
    let rest = id.strip_prefix(TRAY_DM_ID_PREFIX)?;
    if rest.is_empty() {
        None
    } else {
        Some(rest.to_string())
    }
}

#[derive(Debug, Clone)]
pub enum TrayAction {
    ShowWindow,
    OpenPrivateChat { peer_id: String },
    RefreshPeers,
    SetStatus(PresenceStatus),
    ToggleMute(bool),
    StopRemoteShare,
    Quit,
}

struct TrayInner {
    tray: TrayIcon,
    stop_share_item: MenuItem,
    mute_item: CheckMenuItem,
    msg_sub: Submenu,
    peer_items: Vec<MenuItem>,
}

thread_local! {
    static TRAY_INNER: RefCell<Option<TrayInner>> = const { RefCell::new(None) };
}

#[derive(Debug)]
struct TraySyncState {
    profile_name: String,
    muted: bool,
    unread: usize,
    sharing_peer: Option<String>,
    active: bool,
    peer_specs: Vec<TrayPeerMenuSpec>,
    rendered_peer_specs: Vec<TrayPeerMenuSpec>,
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
    stop_share: MenuId,
    status_avail: MenuId,
    status_away: MenuId,
    status_dnd: MenuId,
    status_inv: MenuId,
    mute: MenuId,
    quit: MenuId,
}

fn format_tooltip(profile_name: &str, unread: usize, sharing_peer: Option<&str>) -> String {
    let base = if profile_name == "default" {
        "LanEco".to_string()
    } else {
        format!("LanEco [{profile_name}]")
    };
    if let Some(peer) = sharing_peer.map(str::trim).filter(|s| !s.is_empty()) {
        format!("{base} — Compartiendo pantalla con {peer}")
    } else if unread > 0 {
        format!("{base} — {unread} sin leer")
    } else {
        base
    }
}

fn format_stop_share_label(sharing_peer: Option<&str>) -> String {
    match sharing_peer.map(str::trim).filter(|s| !s.is_empty()) {
        Some(peer) => format!("Desconectar pantalla ({peer})"),
        None => "Sin pantalla compartida".to_string(),
    }
}

fn apply_state_on_ui_thread(state: &Arc<Mutex<TraySyncState>>) {
    let Ok(mut guard) = state.lock() else {
        return;
    };
    let active = guard.active;
    let muted = guard.muted;
    let unread = guard.unread;
    let profile_name = guard.profile_name.clone();
    let sharing_peer = guard.sharing_peer.clone();
    let specs_to_apply = if guard.peer_specs != guard.rendered_peer_specs {
        let next = guard.peer_specs.clone();
        guard.rendered_peer_specs = next.clone();
        Some(next)
    } else {
        None
    };
    drop(guard);

    TRAY_INNER.with(|cell| {
        if !active {
            *cell.borrow_mut() = None;
            return;
        }
        if let Some(inner) = cell.borrow_mut().as_mut() {
            inner.mute_item.set_checked(muted);
            inner.stop_share_item.set_enabled(
                sharing_peer
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty()),
            );
            inner
                .stop_share_item
                .set_text(format_stop_share_label(sharing_peer.as_deref()));
            let _ = inner.tray.set_tooltip(Some(format_tooltip(
                &profile_name,
                unread,
                sharing_peer.as_deref(),
            )));
            if let Some(specs) = specs_to_apply {
                for old in inner.peer_items.drain(..) {
                    let _ = inner.msg_sub.remove(&old);
                }
                for spec in specs {
                    let item = MenuItem::with_id(spec.menu_id, spec.label, spec.enabled, None);
                    if inner.msg_sub.append(&item).is_ok() {
                        inner.peer_items.push(item);
                    }
                }
            }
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
        let stop_share_item = MenuItem::new(format_stop_share_label(None), false, None);
        let msg_sub = Submenu::new(TRAY_SEND_MSG_MENU_LABEL, true);
        let initial_specs = build_peer_submenu_entries(&[]);
        let mut peer_items = Vec::with_capacity(initial_specs.len());
        for spec in &initial_specs {
            let item =
                MenuItem::with_id(spec.menu_id.clone(), spec.label.clone(), spec.enabled, None);
            msg_sub.append(&item)?;
            peer_items.push(item);
        }

        let status_sub = Submenu::new("Estado", true);
        let s_avail = MenuItem::new("Disponible", true, None);
        let s_away = MenuItem::new("Ausente", true, None);
        let s_dnd = MenuItem::new("No molestar", true, None);
        let s_inv = MenuItem::new("Invisible", true, None);
        status_sub.append_items(&[&s_avail, &s_away, &s_dnd, &s_inv])?;

        let mute_item = CheckMenuItem::new("Silenciar alertas", true, initial_muted, None);
        let quit_item = MenuItem::new("Salir", true, None);

        menu.append_items(&[
            &open_item,
            &stop_share_item,
            &PredefinedMenuItem::separator(),
            &msg_sub,
            &status_sub,
            &mute_item,
            &PredefinedMenuItem::separator(),
            &quit_item,
        ])?;

        let tooltip = format_tooltip(profile_name, 0, None);

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(tooltip)
            .with_icon(icon)
            .build()
            .context("No se pudo crear icono en la bandeja del sistema")?;

        let ids_menu = TrayIds {
            open: open_item.id().clone(),
            stop_share: stop_share_item.id().clone(),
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
            sharing_peer: None,
            active: true,
            peer_specs: initial_specs.clone(),
            rendered_peer_specs: initial_specs,
        }));

        TRAY_INNER.with(|cell| {
            *cell.borrow_mut() = Some(TrayInner {
                tray,
                stop_share_item,
                mute_item,
                msg_sub,
                peer_items,
            });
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
            } else if ev.id == ids_menu.stop_share {
                cb_menu(TrayAction::StopRemoteShare);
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
            } else if let Some(peer_id) = parse_peer_menu_id(ev.id.as_ref()) {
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
                cb_menu(TrayAction::OpenPrivateChat { peer_id });
            }
        })));

        let cb_tray = cb_arc;
        let state_tray = state.clone();
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| match ev {
            TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } => {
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
            TrayIconEvent::Click {
                button: MouseButton::Right,
                button_state: MouseButtonState::Down,
                ..
            } => {
                let is_active = state_tray.lock().map(|g| g.active).unwrap_or(false);
                if is_active {
                    cb_tray(TrayAction::RefreshPeers);
                }
            }
            _ => {}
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

    pub fn set_remote_sharing(&self, peer_nick: Option<String>) {
        if let Ok(mut guard) = self.state.lock() {
            if !guard.active {
                return;
            }
            if guard.sharing_peer == peer_nick {
                return;
            }
            guard.sharing_peer = peer_nick;
        }
        self.dispatch_sync_to_ui();
    }

    pub fn set_online_peers(&self, peers: Vec<TrayPeerEntry>) {
        let next_specs = build_peer_submenu_entries(&peers);
        let changed = if let Ok(mut guard) = self.state.lock() {
            if !guard.active {
                return;
            }
            if guard.peer_specs == next_specs {
                false
            } else {
                guard.peer_specs = next_specs;
                true
            }
        } else {
            return;
        };
        if changed {
            self.dispatch_sync_to_ui();
        }
    }

    pub fn shutdown(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.active = false;
        }
        self.dispatch_sync_to_ui();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_peer_list_shows_disabled_placeholder() {
        let specs = build_peer_submenu_entries(&[]);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].label, TRAY_NO_PEERS_LABEL);
        assert!(!specs[0].enabled);
        assert_eq!(parse_peer_menu_id(&specs[0].menu_id), None);
    }

    #[test]
    fn sorts_dedups_and_disambiguates_duplicate_nicks() {
        let peers = vec![
            TrayPeerEntry {
                peer_id: "b222abcd".into(),
                nickname: "nodo".into(),
            },
            TrayPeerEntry {
                peer_id: "a111wxyz".into(),
                nickname: "Nodo".into(),
            },
            TrayPeerEntry {
                peer_id: "a111wxyz".into(),
                nickname: "Duplicado".into(),
            },
            TrayPeerEntry {
                peer_id: "c3330000".into(),
                nickname: "   ".into(),
            },
            TrayPeerEntry {
                peer_id: "d4440000".into(),
                nickname: "Alfa".into(),
            },
            TrayPeerEntry {
                peer_id: "   ".into(),
                nickname: "Ignorar".into(),
            },
        ];
        let specs = build_peer_submenu_entries(&peers);
        assert_eq!(specs.len(), 4);
        assert!(specs.iter().all(|s| s.enabled));
        assert_eq!(specs[0].label, "Alfa");
        assert_eq!(
            parse_peer_menu_id(&specs[0].menu_id).as_deref(),
            Some("d4440000")
        );
        assert_eq!(specs[1].label, "c3330000");
        assert_eq!(specs[2].label, "Nodo (a111)");
        assert_eq!(
            parse_peer_menu_id(&specs[2].menu_id).as_deref(),
            Some("a111wxyz")
        );
        assert_eq!(specs[3].label, "nodo (b222)");
        assert_eq!(
            parse_peer_menu_id(&specs[3].menu_id).as_deref(),
            Some("b222abcd")
        );
    }

    #[test]
    fn caps_large_peer_lists_at_max() {
        let peers: Vec<TrayPeerEntry> = (0..45)
            .map(|i| TrayPeerEntry {
                peer_id: format!("peer{i:04}"),
                nickname: format!("Equipo {i:02}"),
            })
            .collect();
        let specs = build_peer_submenu_entries(&peers);
        assert_eq!(specs.len(), MAX_TRAY_PEERS);
        assert!(specs.iter().all(|s| s.enabled));
    }

    #[test]
    fn parse_peer_menu_id_rejects_invalid_and_empty() {
        assert_eq!(parse_peer_menu_id(""), None);
        assert_eq!(parse_peer_menu_id("open"), None);
        assert_eq!(parse_peer_menu_id("dm:"), None);
        assert_eq!(parse_peer_menu_id(TRAY_DM_EMPTY_ID), None);
        assert_eq!(parse_peer_menu_id("dm:abc123").as_deref(), Some("abc123"));
    }

    #[test]
    fn formats_tray_tooltip_and_stop_label_for_remote_sharing() {
        assert_eq!(
            format_tooltip("default", 3, Some("Carlos")),
            "LanEco — Compartiendo pantalla con Carlos"
        );
        assert_eq!(
            format_tooltip("soporte", 0, Some("Ana")),
            "LanEco [soporte] — Compartiendo pantalla con Ana"
        );
        assert_eq!(format_tooltip("default", 2, None), "LanEco — 2 sin leer");
        assert_eq!(
            format_stop_share_label(Some("Carlos")),
            "Desconectar pantalla (Carlos)"
        );
        assert_eq!(format_stop_share_label(None), "Sin pantalla compartida");
    }
}
