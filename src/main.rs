#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod core;
mod platform;

use anyhow::{Context, Result};
use clap::Parser;
use cli::CliArgs;
use core::commands::{IrcCommand, ParsedInput, parse_chat_input};
use core::config::{
    AppConfig, AppLanguage, FileConflictPolicy, MessageLayout, ThemeMode, TransferAcceptPolicy,
    TrustedPeerEntry,
};
use core::crypto::{NodeIdentity, bytes_to_hex};
use core::debug_log::{
    export_debug_log, init_debug_logging, log_startup_banner, record_fatal_error,
};
use core::net::{NetCommand, NetEvent, P2pEngine, is_image_file_ext, list_network_interfaces};
use core::protocol::{ChatScope, PeerId, PresenceStatus};
use core::storage::{HistoryStore, StoredMessage};
use platform::audio::{SoundEvent, play_sound_for_event};
use platform::tray::{TrayAction, TrayController};
use platform::windows::{
    WinSystemEvent, acquire_profile_mutex, attach_or_alloc_console, copy_text_to_clipboard,
    enable_drag_drop_by_title, flash_taskbar_by_title, idle_seconds, is_firewall_rule_present,
    open_external_url, open_local_file, open_native_emoji_picker, register_windows_toast_identity,
    request_firewall_rule_uac, resolve_profile_paths, save_clipboard_image_to_temp,
    set_windows_startup, shake_window_by_title, show_toast_notification,
    start_system_event_listener,
};
use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, VecModel};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::{error, info, warn};

slint::include_modules!();

#[derive(Clone)]
struct PeerDirEntry {
    peer_id: PeerId,
    ed25519_pubkey: [u8; 32],
    nickname: String,
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn format_ts_from_ms(ms: u64, short: bool) -> String {
    let secs = ms / 1000;
    let day_secs = secs % 86_400;
    let h = day_secs / 3_600;
    let m = (day_secs % 3_600) / 60;
    let s = day_secs % 60;
    if short {
        format!("{h:02}:{m:02}")
    } else {
        format!("{h:02}:{m:02}:{s:02}")
    }
}

fn format_hms_from_ms(ms: u64) -> String {
    format_ts_from_ms(ms, false)
}

fn next_client_wire_id(counter: &AtomicU64) -> u64 {
    counter.fetch_add(1, Ordering::Relaxed)
}

fn show_ui_toast(ui: &MainWindow, seq: &Arc<AtomicUsize>, text: &str) {
    let my_seq = seq.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    ui.set_toast_text(text.into());
    let ui_weak = ui.as_weak();
    let seq_clone = seq.clone();
    slint::Timer::single_shot(Duration::from_millis(2600), move || {
        if seq_clone.load(Ordering::SeqCst) == my_seq
            && let Some(u) = ui_weak.upgrade()
        {
            u.set_toast_text("".into());
        }
    });
}

fn extract_first_url(text: &str) -> String {
    for token in text.split_whitespace() {
        let trimmed = token.trim_end_matches([',', '.', ')', ']', ';', '!']);
        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            return trimmed.to_string();
        }
    }
    String::new()
}

const IMAGE_BODY_PREFIX: &str = "[[IMAGE:";

fn detect_image_ext(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "jpg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "gif"
    } else if bytes.starts_with(b"BM") {
        "bmp"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        "png"
    }
}

fn load_slint_image(path: &Path) -> Option<slint::Image> {
    match slint::Image::load_from_path(path) {
        Ok(img) => Some(img),
        Err(err) => {
            warn!(path = %path.display(), error = %err, "No se pudo cargar imagen en Slint");
            None
        }
    }
}

fn encode_image_body(path: &Path, caption: &str) -> String {
    let p = path.to_string_lossy();
    if caption.is_empty() {
        format!("{IMAGE_BODY_PREFIX}{p}]]")
    } else {
        format!("{IMAGE_BODY_PREFIX}{p}]]\n{caption}")
    }
}

fn parse_image_body(body: &str) -> Option<(PathBuf, String)> {
    let rest = body.strip_prefix(IMAGE_BODY_PREFIX)?;
    let end_idx = rest.find("]]")?;
    let path_str = &rest[..end_idx];
    let caption = rest[end_idx + 2..]
        .trim_start_matches(['\r', '\n'])
        .to_string();
    Some((PathBuf::from(path_str), caption))
}

#[allow(clippy::too_many_arguments)]
fn build_chat_item(
    msg_id: i32,
    db_id: i32,
    wire_id: &str,
    sender: &str,
    timestamp: String,
    body: &str,
    is_system: bool,
    is_own: bool,
    is_edited: bool,
) -> ChatMessageItem {
    if !is_system && let Some((img_path, caption)) = parse_image_body(body) {
        let img_opt = load_slint_image(&img_path);
        let has_image = img_opt.is_some();
        let display_text = if caption.is_empty() && !has_image {
            format!("[Imagen: {}]", img_path.display())
        } else {
            caption
        };
        return ChatMessageItem {
            msg_id,
            db_id,
            wire_id: wire_id.into(),
            sender: sender.into(),
            timestamp: timestamp.into(),
            text: display_text.into(),
            link_url: img_path.to_string_lossy().as_ref().into(),
            image: img_opt.unwrap_or_default(),
            has_image,
            is_system: false,
            is_own,
            is_edited,
        };
    }
    let url = extract_first_url(body);
    ChatMessageItem {
        msg_id,
        db_id,
        wire_id: wire_id.into(),
        sender: sender.into(),
        timestamp: timestamp.into(),
        text: body.into(),
        link_url: url.into(),
        image: slint::Image::default(),
        has_image: false,
        is_system,
        is_own,
        is_edited,
    }
}

fn find_cached_peer_avatar(profile_dir: &Path, short_id: &str) -> Option<PathBuf> {
    let dir = profile_dir.join("peer_avatars");
    for ext in ["png", "jpg", "jpeg", "gif", "bmp", "webp"] {
        let candidate = dir.join(format!("{short_id}.{ext}"));
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn dispatch_outbound_paths(
    ui: &MainWindow,
    dir: &Arc<Mutex<HashMap<String, PeerDirEntry>>>,
    cfg: &Arc<Mutex<AppConfig>>,
    hist: &HistoryStore,
    local_short: &str,
    handle: &core::net::P2pHandle,
    rt_handle: &tokio::runtime::Handle,
    target_short: &str,
    paths: Vec<PathBuf>,
    source_label: &str,
) {
    if paths.is_empty() {
        return;
    }

    let targets: Vec<PeerId> = if !target_short.is_empty() {
        dir.lock()
            .ok()
            .and_then(|g| g.get(target_short).map(|e| vec![e.peer_id]))
            .unwrap_or_default()
    } else {
        dir.lock()
            .ok()
            .map(|g| g.values().map(|e| e.peer_id).collect())
            .unwrap_or_default()
    };

    if targets.is_empty() {
        system_chat(
            ui,
            source_label,
            "No hay pares conectados para enviar los archivos o imágenes.".to_string(),
        );
        return;
    }

    let active_channel = ui.get_active_channel().to_string();
    let (scope, scope_type, scope_name) = if !target_short.is_empty() {
        (ChatScope::Private, "private", target_short.to_string())
    } else {
        (
            ChatScope::Channel(active_channel.clone()),
            "channel",
            active_channel,
        )
    };

    let (my_nick, show_ts, short_ts) = cfg
        .lock()
        .map(|c| {
            (
                c.general.nickname.clone(),
                c.appearance.show_timestamps,
                c.appearance.short_timestamps,
            )
        })
        .unwrap_or_else(|_| ("Usuario".to_string(), true, false));

    let mut image_paths = Vec::new();
    let mut other_paths = Vec::new();
    for p in paths {
        if p.is_file() && is_image_file_ext(&p.to_string_lossy()) {
            image_paths.push(p);
        } else {
            other_paths.push(p);
        }
    }

    let is_viewing_scope = if !target_short.is_empty() {
        ui.get_private_target_id().as_str() == target_short
    } else {
        ui.get_private_target_id().is_empty() && ui.get_active_channel().as_str() == scope_name
    };

    for img_path in image_paths {
        let now_ms = now_unix_ms();
        let ts_str = if show_ts {
            format_ts_from_ms(now_ms, short_ts)
        } else {
            String::new()
        };
        let body = encode_image_body(&img_path, "");
        let db_id = match hist.insert_message(&StoredMessage {
            id: 0,
            scope_type: scope_type.to_string(),
            scope_name: scope_name.clone(),
            sender_peer_id: local_short.to_string(),
            sender_nick: my_nick.clone(),
            body: body.clone(),
            is_system: false,
            timestamp_unix_ms: now_ms,
            wire_msg_id: 0,
            is_edited: false,
        }) {
            Ok(id) => id as i32,
            Err(err) => {
                error!(error = %err, "Error guardando imagen saliente en historial");
                0
            }
        };
        if is_viewing_scope {
            let item = build_chat_item(0, db_id, "", &my_nick, ts_str, &body, false, true, false);
            push_chat_item(ui, item);
        }
        for target_peer in &targets {
            let hc = handle.clone();
            let sc = scope.clone();
            let tp = *target_peer;
            let ps = vec![img_path.clone()];
            rt_handle.spawn(async move {
                if let Err(err) = hc
                    .send_command(NetCommand::OfferFiles {
                        target_peer: tp,
                        scope: sc,
                        paths: ps,
                    })
                    .await
                {
                    error!(error = %err, "Error enviando oferta de imagen P2P");
                }
            });
        }
    }

    if !other_paths.is_empty() {
        let count = other_paths.len();
        system_chat(
            ui,
            source_label,
            format!(
                "Enviando oferta de {count} elemento(s) a {} par(es)...",
                targets.len()
            ),
        );
        for target_peer in targets {
            let hc = handle.clone();
            let sc = scope.clone();
            let ps = other_paths.clone();
            rt_handle.spawn(async move {
                if let Err(err) = hc
                    .send_command(NetCommand::OfferFiles {
                        target_peer,
                        scope: sc,
                        paths: ps,
                    })
                    .await
                {
                    error!(error = %err, "Error enviando oferta de archivos P2P");
                }
            });
        }
    }
}

fn status_label(status: PresenceStatus) -> &'static str {
    match status {
        PresenceStatus::Available => "Disponible",
        PresenceStatus::Away => "Ausente",
        PresenceStatus::DoNotDisturb => "Ocupado",
        PresenceStatus::Invisible => "Invisible",
    }
}

fn status_from_index(idx: i32) -> PresenceStatus {
    match idx {
        1 => PresenceStatus::Away,
        2 => PresenceStatus::DoNotDisturb,
        3 => PresenceStatus::Invisible,
        _ => PresenceStatus::Available,
    }
}

fn index_from_status(status: PresenceStatus) -> i32 {
    match status {
        PresenceStatus::Available => 0,
        PresenceStatus::Away => 1,
        PresenceStatus::DoNotDisturb => 2,
        PresenceStatus::Invisible => 3,
    }
}

fn path_to_string(p: &Option<PathBuf>) -> String {
    p.as_ref()
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn string_to_opt_path(s: &str) -> Option<PathBuf> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(PathBuf::from(t))
    }
}

fn to_settings_data(cfg: &AppConfig, downloads_fallback: &std::path::Path) -> SettingsData {
    SettingsData {
        nickname: cfg.general.nickname.clone().into(),
        language_index: match cfg.general.language {
            AppLanguage::Es => 0,
            AppLanguage::En => 1,
        },
        launch_startup: cfg.general.launch_on_windows_startup,
        start_minimized: cfg.general.start_minimized,
        close_to_tray: cfg.general.close_to_tray,
        check_firewall: cfg.general.check_firewall_on_startup,
        global_hotkey: cfg.general.global_hotkey.clone().into(),
        quic_port: cfg.network.quic_port.to_string().into(),
        discovery_port: cfg.network.discovery_port.to_string().into(),
        enable_mdns: cfg.network.enable_mdns,
        enable_multicast: cfg.network.enable_multicast,
        multicast_group: cfg.network.multicast_group.clone().into(),
        enable_broadcast: cfg.network.enable_broadcast_fallback,
        preferred_nic: cfg
            .network
            .preferred_interface
            .clone()
            .unwrap_or_default()
            .into(),
        static_peers_csv: cfg.network.static_peers.join(", ").into(),
        peer_timeout_secs: cfg.network.peer_timeout_secs.to_string().into(),
        enable_toast: cfg.notifications.enable_toast,
        respect_dnd: cfg.notifications.respect_windows_dnd,
        allow_mass_popups: cfg.notifications.allow_mass_message_popups,
        mute_all: cfg.notifications.mute_all,
        nudge_cooldown_secs: cfg.notifications.nudge_cooldown_secs.to_string().into(),
        toast_app_name: cfg.notifications.toast_app_name.clone().into(),
        toast_show_preview: cfg.notifications.toast_show_preview,
        toast_show_channel: cfg.notifications.toast_show_channel,
        snd_public_enabled: cfg.notifications.sounds.public_message.enabled,
        snd_public_wav: path_to_string(&cfg.notifications.sounds.public_message.custom_wav_path)
            .into(),
        snd_private_enabled: cfg.notifications.sounds.private_message.enabled,
        snd_private_wav: path_to_string(&cfg.notifications.sounds.private_message.custom_wav_path)
            .into(),
        snd_file_enabled: cfg.notifications.sounds.file_transfer.enabled,
        snd_file_wav: path_to_string(&cfg.notifications.sounds.file_transfer.custom_wav_path)
            .into(),
        snd_presence_enabled: cfg.notifications.sounds.peer_presence.enabled,
        snd_presence_wav: path_to_string(&cfg.notifications.sounds.peer_presence.custom_wav_path)
            .into(),
        snd_nudge_enabled: cfg.notifications.sounds.nudge.enabled,
        snd_nudge_wav: path_to_string(&cfg.notifications.sounds.nudge.custom_wav_path).into(),
        snd_mass_enabled: cfg.notifications.sounds.mass_message.enabled,
        snd_mass_wav: path_to_string(&cfg.notifications.sounds.mass_message.custom_wav_path).into(),
        save_history: cfg.privacy.save_history,
        ephemeral_mode: cfg.privacy.ephemeral_mode,
        send_typing: cfg.privacy.send_typing_indicator,
        auto_away_minutes: cfg.privacy.auto_away_minutes.to_string().into(),
        download_dir: cfg
            .transfers
            .download_dir
            .as_deref()
            .unwrap_or(downloads_fallback)
            .to_string_lossy()
            .as_ref()
            .into(),
        accept_policy_index: match cfg.transfers.accept_policy {
            TransferAcceptPolicy::AskAlways => 0,
            TransferAcceptPolicy::AutoAcceptTrusted => 1,
            TransferAcceptPolicy::AutoAcceptBelowLimit => 2,
        },
        auto_accept_max_mb: cfg.transfers.auto_accept_max_mb.to_string().into(),
        bw_limit_kbps: cfg
            .transfers
            .bandwidth_limit_kbps
            .map(|v| v.to_string())
            .unwrap_or_default()
            .into(),
        conflict_policy_index: match cfg.transfers.conflict_policy {
            FileConflictPolicy::Rename => 0,
            FileConflictPolicy::Overwrite => 1,
            FileConflictPolicy::Skip => 2,
        },
        theme_index: match cfg.appearance.theme {
            ThemeMode::System => 0,
            ThemeMode::Light => 1,
            ThemeMode::Dark => 2,
        },
        font_size: cfg.appearance.chat_font_size.to_string().into(),
        show_timestamps: cfg.appearance.show_timestamps,
        short_timestamps: cfg.appearance.short_timestamps,
        layout_index: match cfg.appearance.message_layout {
            MessageLayout::Compact => 0,
            MessageLayout::Bubbles => 1,
            MessageLayout::Cards => 2,
            MessageLayout::Irc => 3,
        },
        accent_index: i32::from(cfg.appearance.accent_index),
        show_avatars_in_chat: cfg.appearance.show_avatars_in_chat,
        message_density: i32::from(cfg.appearance.message_density),
        bubble_radius: i32::from(cfg.appearance.bubble_radius),
    }
}

fn summarize_privacy(cfg: &AppConfig) -> (String, String) {
    let trusted = if cfg.privacy.trusted_peers.is_empty() {
        "Ninguno".to_string()
    } else {
        cfg.privacy
            .trusted_peers
            .iter()
            .map(|t| {
                let short = t.peer_id.get(..16).unwrap_or(&t.peer_id);
                match &t.alias {
                    Some(a) => format!("{a} ({short})"),
                    None => short.to_string(),
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };

    let blocked = if cfg.privacy.blocked_peer_ids.is_empty() {
        "Ninguno".to_string()
    } else {
        cfg.privacy
            .blocked_peer_ids
            .iter()
            .map(|b| b.get(..16).unwrap_or(b).to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };

    (trusted, blocked)
}

fn scroll_chat_to_bottom(ui: &MainWindow) {
    ui.invoke_scroll_chat_to_bottom();
    let ui_weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(24), move || {
        if let Some(u) = ui_weak.upgrade() {
            u.invoke_scroll_chat_to_bottom();
        }
    });
}

fn push_chat_item(ui: &MainWindow, item: ChatMessageItem) {
    if let Some(model) = ui
        .get_messages()
        .as_any()
        .downcast_ref::<VecModel<ChatMessageItem>>()
    {
        model.push(item);
        scroll_chat_to_bottom(ui);
    }
}

fn system_chat(ui: &MainWindow, sender: &str, text: String) {
    let url = extract_first_url(&text);
    push_chat_item(
        ui,
        ChatMessageItem {
            msg_id: 0,
            db_id: 0,
            wire_id: "".into(),
            sender: sender.into(),
            timestamp: format_hms_from_ms(now_unix_ms()).into(),
            text: text.into(),
            link_url: url.into(),
            image: slint::Image::default(),
            has_image: false,
            is_system: true,
            is_own: false,
            is_edited: false,
        },
    );
}

fn ensure_channel_listed(ui: &MainWindow, channel: &str) {
    if let Some(model) = ui
        .get_channels()
        .as_any()
        .downcast_ref::<VecModel<slint::SharedString>>()
    {
        for i in 0..model.row_count() {
            if let Some(existing) = model.row_data(i)
                && existing.as_str() == channel
            {
                return;
            }
        }
        model.push(channel.into());
    }
}

fn remove_channel_listed(ui: &MainWindow, channel: &str) {
    if channel == "#Main" {
        return;
    }
    if let Some(model) = ui
        .get_channels()
        .as_any()
        .downcast_ref::<VecModel<slint::SharedString>>()
    {
        for i in 0..model.row_count() {
            if let Some(existing) = model.row_data(i)
                && existing.as_str() == channel
            {
                model.remove(i);
                return;
            }
        }
    }
}

fn ensure_chat_tab(ui: &MainWindow, id: &str, title: &str, kind: &str) {
    if let Some(model) = ui
        .get_chat_tabs()
        .as_any()
        .downcast_ref::<VecModel<ChatTabItem>>()
    {
        for i in 0..model.row_count() {
            if let Some(mut row) = model.row_data(i)
                && row.id.as_str() == id
                && row.kind.as_str() == kind
            {
                if row.title.as_str() != title && !title.is_empty() {
                    row.title = title.into();
                    model.set_row_data(i, row);
                }
                return;
            }
        }
        model.push(ChatTabItem {
            id: id.into(),
            title: title.into(),
            kind: kind.into(),
            unread: 0,
            closable: kind != "main",
        });
    }
}

fn reset_tab_unread(ui: &MainWindow, id: &str, kind: &str) {
    if let Some(model) = ui
        .get_chat_tabs()
        .as_any()
        .downcast_ref::<VecModel<ChatTabItem>>()
    {
        for i in 0..model.row_count() {
            if let Some(mut row) = model.row_data(i)
                && row.id.as_str() == id
                && row.kind.as_str() == kind
            {
                if row.unread != 0 {
                    row.unread = 0;
                    model.set_row_data(i, row);
                }
                return;
            }
        }
    }
}

fn increment_tab_unread(ui: &MainWindow, id: &str, kind: &str) {
    if let Some(model) = ui
        .get_chat_tabs()
        .as_any()
        .downcast_ref::<VecModel<ChatTabItem>>()
    {
        for i in 0..model.row_count() {
            if let Some(mut row) = model.row_data(i)
                && row.id.as_str() == id
                && row.kind.as_str() == kind
            {
                row.unread = row.unread.saturating_add(1);
                model.set_row_data(i, row);
                return;
            }
        }
    }
}

fn remove_chat_tab(ui: &MainWindow, id: &str, kind: &str) {
    if kind == "main" || id == "#Main" {
        return;
    }
    if let Some(model) = ui
        .get_chat_tabs()
        .as_any()
        .downcast_ref::<VecModel<ChatTabItem>>()
    {
        for i in 0..model.row_count() {
            if let Some(row) = model.row_data(i)
                && row.id.as_str() == id
                && row.kind.as_str() == kind
            {
                model.remove(i);
                return;
            }
        }
    }
}

fn find_tab_title(ui: &MainWindow, id: &str, kind: &str) -> String {
    if let Some(model) = ui
        .get_chat_tabs()
        .as_any()
        .downcast_ref::<VecModel<ChatTabItem>>()
    {
        for i in 0..model.row_count() {
            if let Some(row) = model.row_data(i)
                && row.id.as_str() == id
                && row.kind.as_str() == kind
            {
                return row.title.to_string();
            }
        }
    }
    if let Some(peers) = ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>() {
        for i in 0..peers.row_count() {
            if let Some(p) = peers.row_data(i)
                && p.peer_id.as_str() == id
            {
                return p.nickname.to_string();
            }
        }
    }
    id.to_string()
}

fn load_scope_messages(
    ui: &MainWindow,
    hist: &HistoryStore,
    local_short: &str,
    scope_type: &str,
    scope_name: &str,
) {
    if let Some(model) = ui
        .get_messages()
        .as_any()
        .downcast_ref::<VecModel<ChatMessageItem>>()
    {
        model.clear();
        let settings = ui.get_settings();
        let show_ts = settings.show_timestamps;
        let short_ts = settings.short_timestamps;
        match hist.load_recent(scope_type, scope_name, 100) {
            Ok(saved) => {
                for m in saved {
                    let is_own = !m.is_system && m.sender_peer_id == local_short;
                    let ts = if show_ts {
                        format_ts_from_ms(m.timestamp_unix_ms, short_ts)
                    } else {
                        String::new()
                    };
                    let wire_str = if m.wire_msg_id > 0 {
                        m.wire_msg_id.to_string()
                    } else {
                        String::new()
                    };
                    model.push(build_chat_item(
                        0,
                        m.id as i32,
                        &wire_str,
                        &m.sender_nick,
                        ts,
                        &m.body,
                        m.is_system,
                        is_own,
                        m.is_edited,
                    ));
                }
            }
            Err(err) => {
                error!(
                    scope_type,
                    scope_name,
                    error = %err,
                    "Error cargando historial de mensajes"
                );
            }
        }
    }
    scroll_chat_to_bottom(ui);
}

#[allow(clippy::too_many_arguments)]
fn leave_channel_and_switch_to_main(
    ui: &MainWindow,
    hist: &HistoryStore,
    local_short: &str,
    handle: &core::net::P2pHandle,
    rt_handle: &tokio::runtime::Handle,
    toast_seq: &Arc<AtomicUsize>,
    channel: &str,
) {
    if channel == "#Main" {
        show_ui_toast(ui, toast_seq, "No puedes salir del canal general #Main.");
        return;
    }
    remove_channel_listed(ui, channel);
    remove_chat_tab(ui, channel, "channel");
    let viewing_left =
        ui.get_private_target_id().is_empty() && ui.get_active_channel().as_str() == channel;
    if viewing_left {
        reset_tab_unread(ui, "#Main", "main");
        ui.set_private_target_id("".into());
        ui.set_private_target_nick("".into());
        ui.set_active_channel("#Main".into());
        ui.set_typing_hint("".into());
        load_scope_messages(ui, hist, local_short, "channel", "#Main");
    }
    let ch_owned = channel.to_string();
    let h = handle.clone();
    rt_handle.spawn(async move {
        let _ = h.send_command(NetCommand::LeaveChannel(ch_owned)).await;
    });
    show_ui_toast(ui, toast_seq, &format!("Saliste del grupo {channel}."));
}

fn upsert_transfer(ui: &MainWindow, item: TransferItem) {
    if let Some(model) = ui
        .get_transfers()
        .as_any()
        .downcast_ref::<VecModel<TransferItem>>()
    {
        for i in 0..model.row_count() {
            if let Some(row) = model.row_data(i)
                && row.transfer_id == item.transfer_id
            {
                model.set_row_data(i, item);
                return;
            }
        }
        model.push(item);
    }
}

fn send_nudge_with_cooldown(
    cfg_arc: &Arc<Mutex<AppConfig>>,
    last_nudge: &Arc<Mutex<Option<Instant>>>,
    handle: &core::net::P2pHandle,
    rt_handle: &tokio::runtime::Handle,
    target_peer: Option<PeerId>,
    scope: ChatScope,
    ui_weak: &slint::Weak<MainWindow>,
) {
    let cooldown_secs = cfg_arc
        .lock()
        .map(|c| c.notifications.nudge_cooldown_secs)
        .unwrap_or(15);

    if let Ok(mut guard) = last_nudge.lock() {
        let now = Instant::now();
        if let Some(prev) = *guard {
            let elapsed = now.duration_since(prev).as_secs();
            if elapsed < cooldown_secs {
                let rem = cooldown_secs - elapsed;
                if let Some(ui) = ui_weak.upgrade() {
                    system_chat(
                        &ui,
                        "Zumbido",
                        format!("Espera {rem}s antes de enviar otro zumbido."),
                    );
                }
                return;
            }
        }
        *guard = Some(now);
    }

    let h = handle.clone();
    rt_handle.spawn(async move {
        let _ = h
            .send_command(NetCommand::SendNudge { target_peer, scope })
            .await;
    });
}

fn run() -> Result<()> {
    let args = CliArgs::parse();
    if args.console {
        attach_or_alloc_console();
    }

    let paths = resolve_profile_paths(args.portable, &args.profile)?;
    let (_log_guard, debug_log_path) = init_debug_logging(&paths.logs_dir, args.console);
    let _instance_guard = acquire_profile_mutex(&paths.profile_name)?;

    let mut config = AppConfig::load_or_create(&paths.config_path, &paths.downloads_dir)?;
    if let Some(port) = args.port {
        config.network.quic_port = port;
    }
    if let Some(ref nick) = args.nick {
        config.general.nickname = nick.clone();
    }
    register_windows_toast_identity(&config.notifications.toast_app_name);

    let identity = if config.privacy.ephemeral_mode {
        NodeIdentity::generate_ephemeral()
    } else {
        NodeIdentity::load_or_generate(&paths.profile_dir)?
    };

    let history = HistoryStore::open(
        &paths.profile_dir,
        config.privacy.save_history,
        config.privacy.ephemeral_mode,
        config.privacy.max_history_messages,
    )?;

    info!(
        profile = %paths.profile_name,
        peer_id = %identity.peer_id().short_hex(),
        quic_port = config.network.quic_port,
        "Iniciando LanEco"
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("laneco-tokio")
        .build()
        .context("No se pudo iniciar el runtime Tokio")?;

    let _rt_guard = rt.enter();
    let (p2p_handle, mut net_rx) = P2pEngine::start(
        identity.clone(),
        config.general.nickname.clone(),
        config.network.clone(),
        config.privacy.clone(),
        config.transfers.clone(),
        paths.downloads_dir.clone(),
        args.connect.clone(),
    )?;

    let main_window = MainWindow::new().context("No se pudo crear la ventana principal Slint")?;
    let profile_suffix = if paths.profile_name == "default" {
        String::new()
    } else {
        format!(" [{}]", paths.profile_name)
    };
    let window_title = format!(
        "LanEco{} — {}:{}",
        profile_suffix, config.general.nickname, config.network.quic_port
    );

    let nics_summary = list_network_interfaces()
        .into_iter()
        .filter(|n| !n.is_loopback)
        .map(|n| {
            let tag = if n.is_likely_virtual {
                " [virtual]"
            } else {
                ""
            };
            format!("{} ({}){tag}", n.name, n.ip)
        })
        .collect::<Vec<_>>()
        .join(", ");

    log_startup_banner(
        &paths.profile_name,
        paths.mode.label(),
        &paths.profile_dir,
        &identity.peer_id().short_hex(),
        config.network.quic_port,
        config.network.discovery_port,
        &nics_summary,
    );

    let (trusted_summary, blocked_summary) = summarize_privacy(&config);

    let init_status = config.general.status;
    let init_status_msg = config.general.status_message.clone();
    main_window.set_window_title_text(window_title.clone().into());
    main_window.set_local_peer_short(identity.peer_id().short_hex().into());
    main_window.set_local_peer_full(identity.peer_id().to_string().into());
    main_window.set_nickname(config.general.nickname.clone().into());
    main_window.set_status_index(index_from_status(init_status));
    main_window.set_status_message(init_status_msg.clone().into());
    main_window.set_debug_log_path(debug_log_path.to_string_lossy().as_ref().into());

    let mut init_avatar_bytes: Option<Vec<u8>> = None;
    if let Some(ref av_path) = config.general.avatar_path
        && av_path.exists()
    {
        if let Some(img) = load_slint_image(av_path) {
            main_window.set_avatar_image(img);
            main_window.set_has_avatar(true);
        }
        match std::fs::read(av_path) {
            Ok(bytes) if bytes.len() <= 2 * 1024 * 1024 => {
                init_avatar_bytes = Some(bytes);
            }
            Ok(_) => {
                warn!(path = %av_path.display(), "Avatar guardado supera 2 MB");
            }
            Err(err) => {
                warn!(path = %av_path.display(), error = %err, "Error leyendo avatar guardado");
            }
        }
    }

    main_window.set_quic_port(i32::from(config.network.quic_port));
    main_window.set_active_profile(paths.profile_name.clone().into());
    main_window.set_storage_info(
        format!("{} ({})", paths.mode.label(), paths.profile_dir.display()).into(),
    );
    main_window.set_available_nics_text(if nics_summary.is_empty() {
        "Solo loopback".into()
    } else {
        nics_summary.into()
    });
    main_window.set_trusted_peers_summary(trusted_summary.into());
    main_window.set_blocked_peers_summary(blocked_summary.into());
    main_window.set_chat_font_px(f32::from(config.appearance.chat_font_size.clamp(10, 26)));
    main_window.invoke_apply_appearance(
        i32::from(config.appearance.accent_index),
        match config.appearance.message_layout {
            MessageLayout::Compact => 0,
            MessageLayout::Bubbles => 1,
            MessageLayout::Cards => 2,
            MessageLayout::Irc => 3,
        },
        config.appearance.show_avatars_in_chat,
        i32::from(config.appearance.message_density),
        i32::from(config.appearance.bubble_radius),
    );
    main_window.set_settings(to_settings_data(&config, &paths.downloads_dir));
    match config.appearance.theme {
        ThemeMode::Light => main_window.invoke_apply_theme_mode(1),
        ThemeMode::Dark => main_window.invoke_apply_theme_mode(2),
        ThemeMode::System => {}
    }

    if config.general.check_firewall_on_startup && !is_firewall_rule_present() {
        main_window.set_show_firewall_banner(true);
    }

    let toast_seq = Arc::new(AtomicUsize::new(0));
    let client_wire_seq = Arc::new(AtomicU64::new((now_unix_ms() << 20).max(1)));

    let channels_model = Rc::new(VecModel::from(vec![slint::SharedString::from("#Main")]));
    let chat_tabs_model = Rc::new(VecModel::from(vec![ChatTabItem {
        id: "#Main".into(),
        title: "#Main".into(),
        kind: "main".into(),
        unread: 0,
        closable: false,
    }]));
    let peers_model = Rc::new(VecModel::<PeerItem>::default());
    let messages_model = Rc::new(VecModel::<ChatMessageItem>::default());
    let transfers_model = Rc::new(VecModel::<TransferItem>::default());
    let local_short_init = identity.peer_id().short_hex();

    match history.load_recent("channel", "#Main", 100) {
        Ok(saved) => {
            let show_ts = config.appearance.show_timestamps;
            let short_ts = config.appearance.short_timestamps;
            for m in saved {
                let is_own = !m.is_system && m.sender_peer_id == local_short_init;
                let ts = if show_ts {
                    format_ts_from_ms(m.timestamp_unix_ms, short_ts)
                } else {
                    String::new()
                };
                let wire_str = if m.wire_msg_id > 0 {
                    m.wire_msg_id.to_string()
                } else {
                    String::new()
                };
                messages_model.push(build_chat_item(
                    0,
                    m.id as i32,
                    &wire_str,
                    &m.sender_nick,
                    ts,
                    &m.body,
                    m.is_system,
                    is_own,
                    m.is_edited,
                ));
            }
        }
        Err(err) => {
            error!(error = %err, "Error cargando historial inicial de #Main");
        }
    }

    main_window.set_channels(ModelRc::from(channels_model));
    main_window.set_chat_tabs(ModelRc::from(chat_tabs_model));
    main_window.set_peers(ModelRc::from(peers_model));
    main_window.set_messages(ModelRc::from(messages_model));
    main_window.set_transfers(ModelRc::from(transfers_model));
    {
        let ui_weak_scroll = main_window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(120), move || {
            if let Some(ui) = ui_weak_scroll.upgrade() {
                ui.invoke_scroll_chat_to_bottom();
            }
        });
    }

    let shared_config = Arc::new(Mutex::new(config.clone()));
    let peer_directory: Arc<Mutex<HashMap<String, PeerDirEntry>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let current_status = Arc::new(Mutex::new(init_status));
    {
        let h_init = p2p_handle.clone();
        let nick_init = config.general.nickname.clone();
        let msg_init = init_status_msg;
        let av_init = init_avatar_bytes;
        rt.spawn(async move {
            let _ = h_init
                .send_command(NetCommand::UpdatePresence {
                    nickname: nick_init,
                    status: init_status,
                    status_message: msg_init,
                })
                .await;
            if av_init.is_some() {
                let _ = h_init.send_command(NetCommand::UpdateAvatar(av_init)).await;
            }
        });
    }
    let is_window_visible = Arc::new(AtomicBool::new(
        !(args.minimized || config.general.start_minimized),
    ));
    let unread_count = Arc::new(AtomicUsize::new(0));
    let last_outbound_nudge = Arc::new(Mutex::new(None::<Instant>));
    let last_typing_sent = Arc::new(Mutex::new(None::<Instant>));

    let ui_weak_tray = main_window.as_weak();
    let vis_tray = is_window_visible.clone();
    let unread_tray = unread_count.clone();
    let cfg_tray = shared_config.clone();
    let cfg_path_tray = paths.config_path.clone();
    let p2p_tray = p2p_handle.clone();
    let rt_tray = rt.handle().clone();
    let status_tray = current_status.clone();
    let title_tray = window_title.clone();

    let tray_ctrl = TrayController::new(
        &paths.profile_name,
        config.notifications.mute_all,
        move |action| {
            let ui_w = ui_weak_tray.clone();
            let vis = vis_tray.clone();
            let unread = unread_tray.clone();
            let cfg_m = cfg_tray.clone();
            let cfg_p = cfg_path_tray.clone();
            let h = p2p_tray.clone();
            let rt_h = rt_tray.clone();
            let st_m = status_tray.clone();
            let title = title_tray.clone();

            let _ = slint::invoke_from_event_loop(move || match action {
                TrayAction::ShowWindow => {
                    if let Some(ui) = ui_w.upgrade() {
                        let _ = ui.show();
                        ui.window().set_minimized(false);
                        enable_drag_drop_by_title(&title);
                        vis.store(true, Ordering::SeqCst);
                        unread.store(0, Ordering::SeqCst);
                    }
                }
                TrayAction::SetStatus(new_status) => {
                    if let Ok(mut g) = st_m.lock() {
                        *g = new_status;
                    }
                    let status_msg = if let Some(ui) = ui_w.upgrade() {
                        ui.set_status_index(index_from_status(new_status));
                        ui.get_status_message().to_string()
                    } else {
                        String::new()
                    };
                    let nick = cfg_m
                        .lock()
                        .map(|mut c| {
                            c.general.status = new_status;
                            c.general.status_message = status_msg.clone();
                            let _ = c.save(&cfg_p);
                            c.general.nickname.clone()
                        })
                        .unwrap_or_else(|_| "Usuario".to_string());
                    rt_h.spawn(async move {
                        let _ = h
                            .send_command(NetCommand::UpdatePresence {
                                nickname: nick,
                                status: new_status,
                                status_message: status_msg,
                            })
                            .await;
                    });
                }
                TrayAction::ToggleMute(muted) => {
                    if let Ok(mut c) = cfg_m.lock() {
                        c.notifications.mute_all = muted;
                    }
                    if let Some(ui) = ui_w.upgrade() {
                        let mut s = ui.get_settings();
                        s.mute_all = muted;
                        ui.set_settings(s);
                    }
                }
                TrayAction::Quit => {
                    let _ = slint::quit_event_loop();
                }
            });
        },
    )?;

    {
        let cfg_close = shared_config.clone();
        let ui_weak_close = main_window.as_weak();
        let vis_close = is_window_visible.clone();
        main_window.window().on_close_requested(move || {
            let close_to_tray = cfg_close
                .lock()
                .map(|c| c.general.close_to_tray)
                .unwrap_or(true);
            if close_to_tray {
                if let Some(ui) = ui_weak_close.upgrade() {
                    let _ = ui.hide();
                    vis_close.store(false, Ordering::SeqCst);
                }
                CloseRequestResponse::KeepWindowShown
            } else {
                CloseRequestResponse::HideWindow
            }
        });
    }

    let (win_tx, win_rx) = std::sync::mpsc::channel::<WinSystemEvent>();
    start_system_event_listener(config.general.global_hotkey.clone(), win_tx);

    if !(args.minimized || config.general.start_minimized) {
        let title_dd = window_title.clone();
        slint::Timer::single_shot(Duration::from_millis(350), move || {
            enable_drag_drop_by_title(&title_dd);
        });
    }

    {
        let ui_weak_hk = main_window.as_weak();
        let vis_hk = is_window_visible.clone();
        let unread_hk = unread_count.clone();
        let tray_hk = tray_ctrl.clone();
        let h_hk = p2p_handle.clone();
        let rt_hk = rt.handle().clone();
        let dir_dd = peer_directory.clone();
        let cfg_dd = shared_config.clone();
        let hist_dd = history.clone();
        let local_short_dd = identity.peer_id().short_hex();
        let title_dd = window_title.clone();

        let _ = std::thread::Builder::new()
            .name("laneco-win-bridge".to_string())
            .spawn(move || {
                while let Ok(ev) = win_rx.recv() {
                    match ev {
                        WinSystemEvent::HotkeyToggleWindow => {
                            let ui_w = ui_weak_hk.clone();
                            let vis = vis_hk.clone();
                            let unread = unread_hk.clone();
                            let tray = tray_hk.clone();
                            let title = title_dd.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                let Some(ui) = ui_w.upgrade() else {
                                    return;
                                };
                                let currently_visible = vis.load(Ordering::SeqCst);
                                if currently_visible {
                                    let _ = ui.hide();
                                    vis.store(false, Ordering::SeqCst);
                                } else {
                                    let _ = ui.show();
                                    ui.window().set_minimized(false);
                                    enable_drag_drop_by_title(&title);
                                    vis.store(true, Ordering::SeqCst);
                                    unread.store(0, Ordering::SeqCst);
                                    tray.update_tooltip(0);
                                }
                            });
                        }
                        WinSystemEvent::PowerResumed => {
                            let h = h_hk.clone();
                            rt_hk.spawn(async move {
                                let _ = h.send_command(NetCommand::RediscoverPeers).await;
                            });
                        }
                        WinSystemEvent::FilesDropped(dropped_paths) => {
                            let ui_w = ui_weak_hk.clone();
                            let dir = dir_dd.clone();
                            let cfg = cfg_dd.clone();
                            let hist = hist_dd.clone();
                            let ls = local_short_dd.clone();
                            let h = h_hk.clone();
                            let rt_h = rt_hk.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                let Some(ui) = ui_w.upgrade() else {
                                    return;
                                };
                                let private_id = ui.get_private_target_id().to_string();
                                dispatch_outbound_paths(
                                    &ui,
                                    &dir,
                                    &cfg,
                                    &hist,
                                    &ls,
                                    &h,
                                    &rt_h,
                                    &private_id,
                                    dropped_paths,
                                    "Drag & Drop",
                                );
                            });
                        }
                    }
                }
            });
    }

    {
        let cfg_away = shared_config.clone();
        let status_away = current_status.clone();
        let h_away = p2p_handle.clone();
        let ui_weak_away = main_window.as_weak();
        rt.spawn(async move {
            let mut auto_away_active = false;
            let mut tick = tokio::time::interval(Duration::from_secs(15));
            loop {
                tick.tick().await;
                let (minutes, nick, saved_status_msg) = cfg_away
                    .lock()
                    .map(|c| {
                        (
                            c.privacy.auto_away_minutes,
                            c.general.nickname.clone(),
                            c.general.status_message.clone(),
                        )
                    })
                    .unwrap_or((10, "Usuario".to_string(), String::new()));
                if minutes == 0 {
                    continue;
                }
                let idle = idle_seconds();
                let threshold = u64::from(minutes) * 60;
                if idle >= threshold && !auto_away_active {
                    let is_avail = status_away
                        .lock()
                        .map(|s| *s == PresenceStatus::Available)
                        .unwrap_or(false);
                    if is_avail {
                        auto_away_active = true;
                        if let Ok(mut s) = status_away.lock() {
                            *s = PresenceStatus::Away;
                        }
                        let _ = h_away
                            .send_command(NetCommand::UpdatePresence {
                                nickname: nick,
                                status: PresenceStatus::Away,
                                status_message: "Ausente automáticamente".to_string(),
                            })
                            .await;
                        let ui_w = ui_weak_away.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = ui_w.upgrade() {
                                ui.set_status_index(1);
                            }
                        });
                    }
                } else if idle < 15 && auto_away_active {
                    auto_away_active = false;
                    if let Ok(mut s) = status_away.lock() {
                        *s = PresenceStatus::Available;
                    }
                    let _ = h_away
                        .send_command(NetCommand::UpdatePresence {
                            nickname: nick,
                            status: PresenceStatus::Available,
                            status_message: saved_status_msg,
                        })
                        .await;
                    let ui_w = ui_weak_away.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = ui_w.upgrade() {
                            ui.set_status_index(0);
                        }
                    });
                }
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        main_window.on_fix_firewall_clicked(move || match request_firewall_rule_uac() {
            Ok(()) => {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_show_firewall_banner(false);
                }
            }
            Err(err) => warn!(error = %err, "Error configurando Firewall UAC"),
        });
    }

    {
        let ui_weak = main_window.as_weak();
        main_window.on_dismiss_firewall_banner(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_show_firewall_banner(false);
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let cfg_m = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let st_m = current_status.clone();
        main_window.on_status_changed(move |idx, custom_msg| {
            let st = status_from_index(idx);
            if let Ok(mut g) = st_m.lock() {
                *g = st;
            }
            let msg = custom_msg.to_string();
            let nick = if let Ok(mut cfg) = cfg_m.lock() {
                cfg.general.status = st;
                cfg.general.status_message = msg.clone();
                if let Err(err) = cfg.save(&cfg_path) {
                    warn!(error = %err, "Error guardando estado rápido en config.toml");
                }
                cfg.general.nickname.clone()
            } else {
                "Usuario".to_string()
            };
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::UpdatePresence {
                        nickname: nick,
                        status: st,
                        status_message: msg,
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let cfg_m = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let st_m = current_status.clone();
        let ui_weak = main_window.as_weak();
        let ts = toast_seq.clone();
        main_window.on_status_saved(move |idx, custom_msg| {
            let st = status_from_index(idx);
            if let Ok(mut g) = st_m.lock() {
                *g = st;
            }
            let msg = custom_msg.to_string();
            let nick = if let Ok(mut cfg) = cfg_m.lock() {
                cfg.general.status = st;
                cfg.general.status_message = msg.clone();
                if let Err(err) = cfg.save(&cfg_path) {
                    warn!(error = %err, "Error guardando estado rápido en config.toml");
                }
                cfg.general.nickname.clone()
            } else {
                "Usuario".to_string()
            };
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::UpdatePresence {
                        nickname: nick,
                        status: st,
                        status_message: msg,
                    })
                    .await;
            });
            if let Some(ui) = ui_weak.upgrade() {
                show_ui_toast(&ui, &ts, "Estado rápido guardado.");
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let cfg_av = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let prof_dir = paths.profile_dir.clone();
        let h_av = p2p_handle.clone();
        let rt_av = rt.handle().clone();
        main_window.on_select_avatar_clicked(move || {
            let Some(picked) = rfd::FileDialog::new()
                .add_filter("Imágenes", &["png", "jpg", "jpeg", "bmp", "webp", "gif"])
                .pick_file()
            else {
                return;
            };
            let bytes = match std::fs::read(&picked) {
                Ok(b) => b,
                Err(err) => {
                    warn!(path = %picked.display(), error = %err, "Error leyendo imagen de avatar");
                    if let Some(ui) = ui_weak.upgrade() {
                        system_chat(
                            &ui,
                            "Perfil",
                            "No se pudo leer el archivo de imagen seleccionado.".to_string(),
                        );
                    }
                    return;
                }
            };
            if bytes.len() > 2 * 1024 * 1024 {
                if let Some(ui) = ui_weak.upgrade() {
                    system_chat(
                        &ui,
                        "Perfil",
                        "La foto de perfil debe pesar máximo 2 MB.".to_string(),
                    );
                }
                return;
            }
            let ext = detect_image_ext(&bytes);
            for old_ext in ["png", "jpg", "jpeg", "gif", "bmp", "webp"] {
                let old_path = prof_dir.join(format!("avatar.{old_ext}"));
                if old_path.exists() {
                    let _ = std::fs::remove_file(old_path);
                }
            }
            let dest = prof_dir.join(format!("avatar.{ext}"));
            if let Err(err) = std::fs::write(&dest, &bytes) {
                error!(path = %dest.display(), error = %err, "Error guardando archivo de avatar");
                if let Some(ui) = ui_weak.upgrade() {
                    system_chat(&ui, "Perfil", format!("Error guardando avatar: {err}"));
                }
                return;
            }
            if let Some(img) = load_slint_image(&dest) {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_avatar_image(img);
                    ui.set_has_avatar(true);
                }
                if let Ok(mut cfg) = cfg_av.lock() {
                    cfg.general.avatar_path = Some(dest);
                    if let Err(err) = cfg.save(&cfg_path) {
                        warn!(error = %err, "Error guardando avatar en config.toml");
                    }
                }
                let hc = h_av.clone();
                rt_av.spawn(async move {
                    if let Err(err) = hc.send_command(NetCommand::UpdateAvatar(Some(bytes))).await {
                        error!(error = %err, "Error enviando avatar actualizado al motor P2P");
                    }
                });
            } else if let Some(ui) = ui_weak.upgrade() {
                system_chat(
                    &ui,
                    "Perfil",
                    "Formato de imagen no compatible para el avatar.".to_string(),
                );
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let cfg_av = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let prof_dir = paths.profile_dir.clone();
        let h_av = p2p_handle.clone();
        let rt_av = rt.handle().clone();
        main_window.on_clear_avatar_clicked(move || {
            for old_ext in ["png", "jpg", "jpeg", "gif", "bmp", "webp"] {
                let old_path = prof_dir.join(format!("avatar.{old_ext}"));
                if old_path.exists() {
                    let _ = std::fs::remove_file(old_path);
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_avatar_image(slint::Image::default());
                ui.set_has_avatar(false);
            }
            if let Ok(mut cfg) = cfg_av.lock() {
                cfg.general.avatar_path = None;
                if let Err(err) = cfg.save(&cfg_path) {
                    warn!(error = %err, "Error guardando config.toml al quitar avatar");
                }
            }
            let hc = h_av.clone();
            rt_av.spawn(async move {
                if let Err(err) = hc.send_command(NetCommand::UpdateAvatar(None)).await {
                    error!(error = %err, "Error limpiando avatar en motor P2P");
                }
            });
        });
    }

    {
        let ui_weak = main_window.as_weak();
        main_window.on_open_url_clicked(move |url| {
            let res = if url.starts_with("https://") || url.starts_with("http://") {
                open_external_url(&url)
            } else {
                open_local_file(Path::new(url.as_str()))
            };
            if let Err(err) = res {
                warn!(url = %url, error = %err, "Error abriendo enlace o archivo local");
                if let Some(ui) = ui_weak.upgrade() {
                    system_chat(&ui, "Enlace", err.to_string());
                }
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let full_id = identity.peer_id().to_string();
        main_window.on_copy_peer_id_clicked(move || {
            let msg = match copy_text_to_clipboard(&full_id) {
                Ok(()) => "PeerId público copiado al portapapeles.".to_string(),
                Err(err) => {
                    warn!(error = %err, "Error copiando PeerId al portapapeles");
                    format!("Error copiando PeerId: {err}")
                }
            };
            if let Some(ui) = ui_weak.upgrade() {
                system_chat(&ui, "Identidad", msg);
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let log_path = debug_log_path.clone();
        main_window.on_open_debug_log_clicked(move || {
            if let Err(err) = open_local_file(&log_path) {
                error!(path = %log_path.display(), error = %err, "No se pudo abrir laneco-debug.log");
                if let Some(ui) = ui_weak.upgrade() {
                    system_chat(
                        &ui,
                        "Depuración",
                        format!("No se pudo abrir el log ({}): {err}", log_path.display()),
                    );
                }
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let log_path = debug_log_path.clone();
        main_window.on_export_debug_log_clicked(move || {
            let Some(dest) = rfd::FileDialog::new()
                .set_file_name("laneco-debug.log")
                .add_filter("Log de depuración", &["log", "txt"])
                .save_file()
            else {
                return;
            };
            match export_debug_log(&log_path, &dest) {
                Ok(bytes) => {
                    info!(dest = %dest.display(), bytes, "Log de depuración exportado");
                    if let Some(ui) = ui_weak.upgrade() {
                        system_chat(
                            &ui,
                            "Depuración",
                            format!("Log exportado ({bytes} bytes) en {}", dest.display()),
                        );
                    }
                }
                Err(err) => {
                    error!(dest = %dest.display(), error = %err, "Error exportando log de depuración");
                    if let Some(ui) = ui_weak.upgrade() {
                        system_chat(&ui, "Depuración", format!("Error exportando log: {err}"));
                    }
                }
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let cfg_t = shared_config.clone();
        let last_t = last_typing_sent.clone();
        let ui_weak = main_window.as_weak();
        let dir_t = peer_directory.clone();
        main_window.on_typing_edited(move |val| {
            let enabled = cfg_t
                .lock()
                .map(|c| c.privacy.send_typing_indicator)
                .unwrap_or(true);
            if !enabled {
                return;
            }
            let is_typing = !val.is_empty();
            if is_typing && let Ok(mut guard) = last_t.lock() {
                let now = Instant::now();
                if let Some(prev) = *guard
                    && now.duration_since(prev) < Duration::from_secs(2)
                {
                    return;
                }
                *guard = Some(now);
            }
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let priv_id = ui.get_private_target_id().to_string();
            let (target_peer, scope) = if !priv_id.is_empty() {
                let tp = dir_t
                    .lock()
                    .ok()
                    .and_then(|g| g.get(&priv_id).map(|e| e.peer_id));
                (tp, ChatScope::Private)
            } else {
                (
                    None,
                    ChatScope::Channel(ui.get_active_channel().to_string()),
                )
            };
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::SendTyping {
                        target_peer,
                        scope,
                        is_typing,
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let local_short_join = identity.peer_id().short_hex();
        main_window.on_join_channel_clicked(move |raw_ch, raw_pass| {
            let trimmed = raw_ch.trim();
            if trimmed.is_empty() {
                return;
            }
            let channel = if trimmed.starts_with('#') {
                trimmed.to_string()
            } else {
                format!("#{trimmed}")
            };
            let pass_opt = if raw_pass.trim().is_empty() {
                None
            } else {
                Some(raw_pass.to_string())
            };

            if let Some(ui) = ui_weak.upgrade() {
                let kind = if channel == "#Main" {
                    "main"
                } else {
                    "channel"
                };
                ensure_channel_listed(&ui, &channel);
                ensure_chat_tab(&ui, &channel, &channel, kind);
                reset_tab_unread(&ui, &channel, kind);
                ui.set_private_target_id("".into());
                ui.set_private_target_nick("".into());
                ui.set_active_channel(channel.clone().into());
                ui.set_typing_hint("".into());
                load_scope_messages(&ui, &hist, &local_short_join, "channel", &channel);
                let enc_note = if pass_opt.is_some() {
                    " (canal cifrado con ChaCha20-Poly1305)"
                } else {
                    ""
                };
                system_chat(&ui, "Canal", format!("Unido a {channel}{enc_note}"));
            }

            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::JoinChannel {
                        channel,
                        password: pass_opt,
                    })
                    .await;
            });
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let local_short_tab = identity.peer_id().short_hex();
        main_window.on_select_chat_tab_clicked(move |tab_id, kind| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let id_str = tab_id.to_string();
            let kind_str = kind.to_string();
            ui.set_typing_hint("".into());
            if kind_str == "private" {
                let title = find_tab_title(&ui, &id_str, "private");
                ensure_chat_tab(&ui, &id_str, &title, "private");
                reset_tab_unread(&ui, &id_str, "private");
                ui.set_private_target_id(id_str.clone().into());
                ui.set_private_target_nick(title.into());
                load_scope_messages(&ui, &hist, &local_short_tab, "private", &id_str);
            } else {
                let ch_kind = if id_str == "#Main" { "main" } else { "channel" };
                ensure_channel_listed(&ui, &id_str);
                ensure_chat_tab(&ui, &id_str, &id_str, ch_kind);
                reset_tab_unread(&ui, &id_str, ch_kind);
                ui.set_private_target_id("".into());
                ui.set_private_target_nick("".into());
                ui.set_active_channel(id_str.clone().into());
                load_scope_messages(&ui, &hist, &local_short_tab, "channel", &id_str);
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let local_short_leave = identity.peer_id().short_hex();
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ts = toast_seq.clone();
        main_window.on_leave_channel_clicked(move |ch| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            leave_channel_and_switch_to_main(
                &ui,
                &hist,
                &local_short_leave,
                &h,
                &rt_h,
                &ts,
                ch.as_str(),
            );
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let local_short_close = identity.peer_id().short_hex();
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ts = toast_seq.clone();
        main_window.on_close_chat_tab_clicked(move |tab_id, kind| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let id_str = tab_id.to_string();
            let kind_str = kind.to_string();
            if kind_str == "main" || id_str == "#Main" {
                return;
            }
            if kind_str == "channel" {
                leave_channel_and_switch_to_main(
                    &ui,
                    &hist,
                    &local_short_close,
                    &h,
                    &rt_h,
                    &ts,
                    &id_str,
                );
                return;
            }
            let was_active = ui.get_private_target_id().as_str() == id_str;
            remove_chat_tab(&ui, &id_str, &kind_str);
            if was_active {
                reset_tab_unread(&ui, "#Main", "main");
                ui.set_private_target_id("".into());
                ui.set_private_target_nick("".into());
                ui.set_active_channel("#Main".into());
                ui.set_typing_hint("".into());
                load_scope_messages(&ui, &hist, &local_short_close, "channel", "#Main");
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let ts = toast_seq.clone();
        main_window.on_copy_message_clicked(move |payload| {
            let text = payload.to_string();
            if text.is_empty() {
                return;
            }
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            match copy_text_to_clipboard(&text) {
                Ok(()) => show_ui_toast(&ui, &ts, "Mensaje copiado al portapapeles."),
                Err(err) => {
                    warn!(error = %err, "Error copiando mensaje");
                    system_chat(&ui, "Portapapeles", err.to_string());
                }
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let cfg_fwd = shared_config.clone();
        let hist = history.clone();
        let dir_fwd = peer_directory.clone();
        let local_short_fwd = identity.peer_id().short_hex();
        let wire_seq = client_wire_seq.clone();
        let ts = toast_seq.clone();
        main_window.on_forward_message_clicked(
            move |target_kind, target_id, target_label, raw_text, orig_sender, link_url| {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                let kind_str = target_kind.to_string();
                let id_str = target_id.to_string();
                let label_str = target_label.to_string();
                let text_str = raw_text.to_string();
                let sender_str = orig_sender.to_string();
                let link_str = link_url.to_string();

                let is_local_image = !link_str.is_empty()
                    && !link_str.starts_with("http://")
                    && !link_str.starts_with("https://")
                    && Path::new(&link_str).is_file()
                    && is_image_file_ext(&link_str);

                let (my_nick, show_ts, short_ts) = cfg_fwd
                    .lock()
                    .map(|c| {
                        (
                            c.general.nickname.clone(),
                            c.appearance.show_timestamps,
                            c.appearance.short_timestamps,
                        )
                    })
                    .unwrap_or_else(|_| ("Usuario".to_string(), true, false));
                let now_ms = now_unix_ms();
                let ts_str = if show_ts {
                    format_ts_from_ms(now_ms, short_ts)
                } else {
                    String::new()
                };

                let base_content = if !text_str.is_empty() {
                    text_str
                } else {
                    link_str.clone()
                };
                let fwd_text = if base_content.is_empty() {
                    String::new()
                } else if sender_str.is_empty() {
                    format!("[Reenviado] {base_content}")
                } else {
                    format!("[Reenviado de {sender_str}] {base_content}")
                };

                if kind_str == "private" {
                    let target_peer = dir_fwd
                        .lock()
                        .ok()
                        .and_then(|g| g.get(&id_str).map(|e| e.peer_id));
                    let Some(target_peer) = target_peer else {
                        system_chat(
                            &ui,
                            "Reenviar",
                            format!("{label_str} no está conectado en este momento."),
                        );
                        return;
                    };
                    ensure_chat_tab(&ui, &id_str, &label_str, "private");
                    let is_viewing = ui.get_private_target_id().as_str() == id_str;

                    if is_local_image {
                        let img_path = PathBuf::from(&link_str);
                        let body = encode_image_body(&img_path, &fwd_text);
                        let db_id = hist
                            .insert_message(&StoredMessage {
                                id: 0,
                                scope_type: "private".to_string(),
                                scope_name: id_str.clone(),
                                sender_peer_id: local_short_fwd.clone(),
                                sender_nick: my_nick.clone(),
                                body: body.clone(),
                                is_system: false,
                                timestamp_unix_ms: now_ms,
                                wire_msg_id: 0,
                                is_edited: false,
                            })
                            .unwrap_or(0) as i32;
                        if is_viewing {
                            push_chat_item(
                                &ui,
                                build_chat_item(
                                    0,
                                    db_id,
                                    "",
                                    &my_nick,
                                    ts_str,
                                    &body,
                                    false,
                                    true,
                                    false,
                                ),
                            );
                        }
                        let hc = h.clone();
                        rt_h.spawn(async move {
                            let _ = hc
                                .send_command(NetCommand::OfferFiles {
                                    target_peer,
                                    scope: ChatScope::Private,
                                    paths: vec![img_path],
                                })
                                .await;
                        });
                    } else if !fwd_text.is_empty() {
                        let wire_id = next_client_wire_id(&wire_seq);
                        let db_id = hist
                            .insert_message(&StoredMessage {
                                id: 0,
                                scope_type: "private".to_string(),
                                scope_name: id_str.clone(),
                                sender_peer_id: local_short_fwd.clone(),
                                sender_nick: my_nick.clone(),
                                body: fwd_text.clone(),
                                is_system: false,
                                timestamp_unix_ms: now_ms,
                                wire_msg_id: wire_id,
                                is_edited: false,
                            })
                            .unwrap_or(0) as i32;
                        if is_viewing {
                            push_chat_item(
                                &ui,
                                build_chat_item(
                                    0,
                                    db_id,
                                    &wire_id.to_string(),
                                    &my_nick,
                                    ts_str,
                                    &fwd_text,
                                    false,
                                    true,
                                    false,
                                ),
                            );
                        }
                        let hc = h.clone();
                        rt_h.spawn(async move {
                            let _ = hc
                                .send_command(NetCommand::SendPrivateMessage {
                                    target_peer,
                                    text: fwd_text,
                                    reply_to_msg_id: None,
                                    client_msg_id: Some(wire_id),
                                })
                                .await;
                        });
                    }
                    show_ui_toast(&ui, &ts, &format!("Mensaje reenviado a {label_str}."));
                    return;
                }

                let ch_name = if id_str.is_empty() {
                    "#Main".to_string()
                } else {
                    id_str
                };
                let ch_kind = if ch_name == "#Main" {
                    "main"
                } else {
                    "channel"
                };
                ensure_channel_listed(&ui, &ch_name);
                ensure_chat_tab(&ui, &ch_name, &ch_name, ch_kind);
                let is_viewing = ui.get_private_target_id().is_empty()
                    && ui.get_active_channel().as_str() == ch_name;

                if is_local_image {
                    let img_path = PathBuf::from(&link_str);
                    let body = encode_image_body(&img_path, &fwd_text);
                    let db_id = hist
                        .insert_message(&StoredMessage {
                            id: 0,
                            scope_type: "channel".to_string(),
                            scope_name: ch_name.clone(),
                            sender_peer_id: local_short_fwd.clone(),
                            sender_nick: my_nick.clone(),
                            body: body.clone(),
                            is_system: false,
                            timestamp_unix_ms: now_ms,
                            wire_msg_id: 0,
                            is_edited: false,
                        })
                        .unwrap_or(0) as i32;
                    if is_viewing {
                        push_chat_item(
                            &ui,
                            build_chat_item(
                                0,
                                db_id,
                                "",
                                &my_nick,
                                ts_str,
                                &body,
                                false,
                                true,
                                false,
                            ),
                        );
                    }
                    let targets: Vec<PeerId> = dir_fwd
                        .lock()
                        .map(|g| g.values().map(|e| e.peer_id).collect())
                        .unwrap_or_default();
                    for tp in targets {
                        let hc = h.clone();
                        let sc = ChatScope::Channel(ch_name.clone());
                        let ps = vec![img_path.clone()];
                        rt_h.spawn(async move {
                            let _ = hc
                                .send_command(NetCommand::OfferFiles {
                                    target_peer: tp,
                                    scope: sc,
                                    paths: ps,
                                })
                                .await;
                        });
                    }
                } else if !fwd_text.is_empty() {
                    let wire_id = next_client_wire_id(&wire_seq);
                    let db_id = hist
                        .insert_message(&StoredMessage {
                            id: 0,
                            scope_type: "channel".to_string(),
                            scope_name: ch_name.clone(),
                            sender_peer_id: local_short_fwd.clone(),
                            sender_nick: my_nick.clone(),
                            body: fwd_text.clone(),
                            is_system: false,
                            timestamp_unix_ms: now_ms,
                            wire_msg_id: wire_id,
                            is_edited: false,
                        })
                        .unwrap_or(0) as i32;
                    if is_viewing {
                        push_chat_item(
                            &ui,
                            build_chat_item(
                                0,
                                db_id,
                                &wire_id.to_string(),
                                &my_nick,
                                ts_str,
                                &fwd_text,
                                false,
                                true,
                                false,
                            ),
                        );
                    }
                    let hc = h.clone();
                    rt_h.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::SendChannelMessage {
                                channel: ch_name,
                                text: fwd_text,
                                reply_to_msg_id: None,
                                client_msg_id: Some(wire_id),
                            })
                            .await;
                    });
                }
                show_ui_toast(&ui, &ts, &format!("Mensaje reenviado a {label_str}."));
            },
        );
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let dir_edit = peer_directory.clone();
        let local_short_edit = identity.peer_id().short_hex();
        let ts = toast_seq.clone();
        main_window.on_edit_message_submitted(move |db_id, wire_id_str, raw_new_text| {
            let new_text = raw_new_text.trim().to_string();
            if new_text.is_empty() {
                return;
            }
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let wire_str = wire_id_str.trim().to_string();
            let wire_id = wire_str.parse::<u64>().unwrap_or(0);

            if db_id > 0 {
                if let Err(err) = hist.update_message_body(i64::from(db_id), &new_text) {
                    error!(db_id, error = %err, "Error actualizando mensaje editado en SQLite");
                }
            } else if wire_id > 0
                && let Err(err) = hist.update_message_by_wire(&local_short_edit, wire_id, &new_text)
            {
                error!(wire_id, error = %err, "Error actualizando mensaje editado por wire_id");
            }

            if let Some(model) = ui
                .get_messages()
                .as_any()
                .downcast_ref::<VecModel<ChatMessageItem>>()
            {
                let url = extract_first_url(&new_text);
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i) {
                        let matches_db = db_id > 0 && row.db_id == db_id;
                        let matches_wire = !wire_str.is_empty() && row.wire_id.as_str() == wire_str;
                        if matches_db || matches_wire {
                            row.text = new_text.clone().into();
                            row.link_url = url.into();
                            row.is_edited = true;
                            model.set_row_data(i, row);
                            break;
                        }
                    }
                }
            }

            if wire_id > 0 {
                let priv_id = ui.get_private_target_id().to_string();
                let active_ch = ui.get_active_channel().to_string();
                let (scope, target_peer) = if !priv_id.is_empty() {
                    let tp = dir_edit
                        .lock()
                        .ok()
                        .and_then(|g| g.get(&priv_id).map(|e| e.peer_id));
                    (ChatScope::Private, tp)
                } else {
                    (ChatScope::Channel(active_ch), None)
                };
                if !matches!(scope, ChatScope::Private) || target_peer.is_some() {
                    let hc = h.clone();
                    rt_h.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::EditMessage {
                                scope,
                                target_peer,
                                target_msg_id: wire_id,
                                new_text,
                            })
                            .await;
                    });
                }
            }
            show_ui_toast(&ui, &ts, "Mensaje editado.");
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let dir_del = peer_directory.clone();
        let local_short_del = identity.peer_id().short_hex();
        let ts = toast_seq.clone();
        main_window.on_delete_message_clicked(move |db_id, wire_id_str, is_own| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let wire_str = wire_id_str.trim().to_string();
            let wire_id = wire_str.parse::<u64>().unwrap_or(0);

            if db_id > 0 {
                if let Err(err) = hist.delete_message(i64::from(db_id)) {
                    error!(db_id, error = %err, "Error eliminando mensaje de SQLite");
                }
            } else if wire_id > 0
                && is_own
                && let Err(err) = hist.delete_message_by_wire(&local_short_del, wire_id)
            {
                error!(wire_id, error = %err, "Error eliminando mensaje por wire_id");
            }

            if let Some(model) = ui
                .get_messages()
                .as_any()
                .downcast_ref::<VecModel<ChatMessageItem>>()
            {
                for i in 0..model.row_count() {
                    if let Some(row) = model.row_data(i) {
                        let matches_db = db_id > 0 && row.db_id == db_id;
                        let matches_wire = !wire_str.is_empty() && row.wire_id.as_str() == wire_str;
                        if matches_db || matches_wire {
                            model.remove(i);
                            break;
                        }
                    }
                }
            }

            if is_own && wire_id > 0 {
                let priv_id = ui.get_private_target_id().to_string();
                let active_ch = ui.get_active_channel().to_string();
                let (scope, target_peer) = if !priv_id.is_empty() {
                    let tp = dir_del
                        .lock()
                        .ok()
                        .and_then(|g| g.get(&priv_id).map(|e| e.peer_id));
                    (ChatScope::Private, tp)
                } else {
                    (ChatScope::Channel(active_ch), None)
                };
                if !matches!(scope, ChatScope::Private) || target_peer.is_some() {
                    let hc = h.clone();
                    rt_h.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::DeleteMessage {
                                scope,
                                target_peer,
                                target_msg_id: wire_id,
                            })
                            .await;
                    });
                }
            }
            show_ui_toast(&ui, &ts, "Mensaje eliminado.");
        });
    }

    {
        let cfg_t = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let ui_weak = main_window.as_weak();
        let ts = toast_seq.clone();
        main_window.on_test_toast_clicked(move |raw_app_name| {
            let name = if raw_app_name.trim().is_empty() {
                "LanEco"
            } else {
                raw_app_name.trim()
            };
            if let Ok(mut c) = cfg_t.lock() {
                c.notifications.toast_app_name = name.to_string();
                let _ = c.save(&cfg_path);
            }
            register_windows_toast_identity(name);
            show_toast_notification(
                &format!("{name} · Notificación de prueba"),
                "Alerta personalizada activa (sin mostrar PowerShell).",
            );
            if let Some(ui) = ui_weak.upgrade() {
                show_ui_toast(&ui, &ts, &format!("Notificación enviada como «{name}»."));
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let local_short_dm = identity.peer_id().short_hex();
        main_window.on_open_private_clicked(move |pid, pnick| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let id_str = pid.to_string();
            let nick_str = if pnick.is_empty() {
                find_tab_title(&ui, &id_str, "private")
            } else {
                pnick.to_string()
            };
            ensure_chat_tab(&ui, &id_str, &nick_str, "private");
            reset_tab_unread(&ui, &id_str, "private");
            ui.set_private_target_id(id_str.clone().into());
            ui.set_private_target_nick(nick_str.into());
            ui.set_typing_hint("".into());
            load_scope_messages(&ui, &hist, &local_short_dm, "private", &id_str);
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        main_window.on_clear_chat_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if let Some(model) = ui
                .get_messages()
                .as_any()
                .downcast_ref::<VecModel<ChatMessageItem>>()
            {
                model.clear();
            }
            let priv_id = ui.get_private_target_id().to_string();
            let active_ch = ui.get_active_channel().to_string();
            let res = if !priv_id.is_empty() {
                hist.clear_scope("private", &priv_id)
            } else {
                hist.clear_scope("channel", &active_ch)
            };
            if let Err(err) = res {
                error!(error = %err, "Error limpiando historial de chat");
            }
        });
    }

    {
        main_window.on_native_emoji_clicked(move || {
            open_native_emoji_picker();
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let dir_arc = peer_directory.clone();
        let cfg_arc = shared_config.clone();
        let hist_arc = history.clone();
        let local_short_att = identity.peer_id().short_hex();
        let ui_weak = main_window.as_weak();
        main_window.on_attach_images_clicked(move |short_id| {
            let Some(files) = rfd::FileDialog::new()
                .add_filter("Imágenes", &["png", "jpg", "jpeg", "gif", "bmp", "webp"])
                .pick_files()
            else {
                return;
            };
            if let Some(ui) = ui_weak.upgrade() {
                dispatch_outbound_paths(
                    &ui,
                    &dir_arc,
                    &cfg_arc,
                    &hist_arc,
                    &local_short_att,
                    &h,
                    &rt_h,
                    short_id.as_str(),
                    files,
                    "Imagen",
                );
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let dir_arc = peer_directory.clone();
        let cfg_arc = shared_config.clone();
        let hist_arc = history.clone();
        let local_short_att = identity.peer_id().short_hex();
        let ui_weak = main_window.as_weak();
        main_window.on_attach_files_clicked(move |short_id| {
            let Some(files) = rfd::FileDialog::new().pick_files() else {
                return;
            };
            if let Some(ui) = ui_weak.upgrade() {
                dispatch_outbound_paths(
                    &ui,
                    &dir_arc,
                    &cfg_arc,
                    &hist_arc,
                    &local_short_att,
                    &h,
                    &rt_h,
                    short_id.as_str(),
                    files,
                    "Archivos",
                );
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let dir_arc = peer_directory.clone();
        let cfg_arc = shared_config.clone();
        let hist_arc = history.clone();
        let local_short_att = identity.peer_id().short_hex();
        let ui_weak = main_window.as_weak();
        main_window.on_attach_folder_clicked(move |short_id| {
            let Some(folder) = rfd::FileDialog::new().pick_folder() else {
                return;
            };
            if let Some(ui) = ui_weak.upgrade() {
                dispatch_outbound_paths(
                    &ui,
                    &dir_arc,
                    &cfg_arc,
                    &hist_arc,
                    &local_short_att,
                    &h,
                    &rt_h,
                    short_id.as_str(),
                    vec![folder],
                    "Carpeta",
                );
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let dir_arc = peer_directory.clone();
        let cfg_arc = shared_config.clone();
        let hist_arc = history.clone();
        let local_short_att = identity.peer_id().short_hex();
        let prof_dir = paths.profile_dir.clone();
        let ui_weak = main_window.as_weak();
        main_window.on_paste_screenshot_clicked(
            move |short_id| match save_clipboard_image_to_temp(&prof_dir) {
                Ok(bmp_path) => {
                    if let Some(ui) = ui_weak.upgrade() {
                        dispatch_outbound_paths(
                            &ui,
                            &dir_arc,
                            &cfg_arc,
                            &hist_arc,
                            &local_short_att,
                            &h,
                            &rt_h,
                            short_id.as_str(),
                            vec![bmp_path],
                            "Portapapeles",
                        );
                    }
                }
                Err(err) => {
                    warn!(error = %err, "No se pudo pegar captura del portapapeles");
                    if let Some(ui) = ui_weak.upgrade() {
                        system_chat(&ui, "Portapapeles", err.to_string());
                    }
                }
            },
        );
    }

    {
        let ui_weak = main_window.as_weak();
        main_window.on_browse_download_dir(move || {
            if let Some(folder) = rfd::FileDialog::new().pick_folder()
                && let Some(ui) = ui_weak.upgrade()
            {
                let mut s = ui.get_settings();
                s.download_dir = folder.to_string_lossy().as_ref().into();
                ui.set_settings(s);
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        main_window.on_browse_sound_wav(move |idx| {
            if let Some(file) = rfd::FileDialog::new()
                .add_filter("Audio WAV", &["wav"])
                .pick_file()
                && let Some(ui) = ui_weak.upgrade()
            {
                let path_str: slint::SharedString = file.to_string_lossy().as_ref().into();
                let mut s = ui.get_settings();
                match idx {
                    0 => s.snd_public_wav = path_str,
                    1 => s.snd_private_wav = path_str,
                    2 => s.snd_file_wav = path_str,
                    3 => s.snd_presence_wav = path_str,
                    4 => s.snd_nudge_wav = path_str,
                    5 => s.snd_mass_wav = path_str,
                    _ => {}
                }
                ui.set_settings(s);
            }
        });
    }

    {
        let cfg_save = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let prof_name = paths.profile_name.clone();
        let tray_save = tray_ctrl.clone();
        let h_save = p2p_handle.clone();
        let rt_save = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let st_save = current_status.clone();
        let ts_save = toast_seq.clone();

        main_window.on_save_settings(move |s| {
            if let Ok(mut cfg) = cfg_save.lock() {
                cfg.general.nickname = s.nickname.to_string();
                cfg.general.language = if s.language_index == 1 {
                    AppLanguage::En
                } else {
                    AppLanguage::Es
                };
                cfg.general.launch_on_windows_startup = s.launch_startup;
                cfg.general.start_minimized = s.start_minimized;
                cfg.general.close_to_tray = s.close_to_tray;
                cfg.general.check_firewall_on_startup = s.check_firewall;
                cfg.general.global_hotkey = s.global_hotkey.to_string();

                if let Ok(port) = s.quic_port.trim().parse::<u16>() {
                    cfg.network.quic_port = port;
                }
                if let Ok(dport) = s.discovery_port.trim().parse::<u16>() {
                    cfg.network.discovery_port = dport;
                }
                cfg.network.enable_mdns = s.enable_mdns;
                cfg.network.enable_multicast = s.enable_multicast;
                cfg.network.multicast_group = s.multicast_group.to_string();
                cfg.network.enable_broadcast_fallback = s.enable_broadcast;
                let nic = s.preferred_nic.trim().to_string();
                cfg.network.preferred_interface = if nic.is_empty() { None } else { Some(nic) };
                cfg.network.static_peers = s
                    .static_peers_csv
                    .split(',')
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .map(ToString::to_string)
                    .collect();
                if let Ok(timeout) = s.peer_timeout_secs.trim().parse::<u64>() {
                    cfg.network.peer_timeout_secs = timeout.max(10);
                }

                cfg.notifications.enable_toast = s.enable_toast;
                cfg.notifications.respect_windows_dnd = s.respect_dnd;
                cfg.notifications.allow_mass_message_popups = s.allow_mass_popups;
                cfg.notifications.mute_all = s.mute_all;
                if let Ok(cd) = s.nudge_cooldown_secs.trim().parse::<u64>() {
                    cfg.notifications.nudge_cooldown_secs = cd;
                }
                let toast_name = s.toast_app_name.trim();
                cfg.notifications.toast_app_name = if toast_name.is_empty() {
                    "LanEco".to_string()
                } else {
                    toast_name.to_string()
                };
                cfg.notifications.toast_show_preview = s.toast_show_preview;
                cfg.notifications.toast_show_channel = s.toast_show_channel;

                cfg.notifications.sounds.public_message.enabled = s.snd_public_enabled;
                cfg.notifications.sounds.public_message.custom_wav_path =
                    string_to_opt_path(&s.snd_public_wav);
                cfg.notifications.sounds.private_message.enabled = s.snd_private_enabled;
                cfg.notifications.sounds.private_message.custom_wav_path =
                    string_to_opt_path(&s.snd_private_wav);
                cfg.notifications.sounds.file_transfer.enabled = s.snd_file_enabled;
                cfg.notifications.sounds.file_transfer.custom_wav_path =
                    string_to_opt_path(&s.snd_file_wav);
                cfg.notifications.sounds.peer_presence.enabled = s.snd_presence_enabled;
                cfg.notifications.sounds.peer_presence.custom_wav_path =
                    string_to_opt_path(&s.snd_presence_wav);
                cfg.notifications.sounds.nudge.enabled = s.snd_nudge_enabled;
                cfg.notifications.sounds.nudge.custom_wav_path =
                    string_to_opt_path(&s.snd_nudge_wav);
                cfg.notifications.sounds.mass_message.enabled = s.snd_mass_enabled;
                cfg.notifications.sounds.mass_message.custom_wav_path =
                    string_to_opt_path(&s.snd_mass_wav);
                tray_save.set_muted_checked(s.mute_all);

                cfg.privacy.save_history = s.save_history;
                cfg.privacy.ephemeral_mode = s.ephemeral_mode;
                cfg.privacy.send_typing_indicator = s.send_typing;
                if let Ok(mins) = s.auto_away_minutes.trim().parse::<u32>() {
                    cfg.privacy.auto_away_minutes = mins;
                }

                let dl = s.download_dir.trim();
                if !dl.is_empty() {
                    cfg.transfers.download_dir = Some(PathBuf::from(dl));
                }
                cfg.transfers.accept_policy = match s.accept_policy_index {
                    1 => TransferAcceptPolicy::AutoAcceptTrusted,
                    2 => TransferAcceptPolicy::AutoAcceptBelowLimit,
                    _ => TransferAcceptPolicy::AskAlways,
                };
                if let Ok(mb) = s.auto_accept_max_mb.trim().parse::<u64>() {
                    cfg.transfers.auto_accept_max_mb = mb;
                }
                cfg.transfers.bandwidth_limit_kbps = s.bw_limit_kbps.trim().parse::<u32>().ok();
                cfg.transfers.conflict_policy = match s.conflict_policy_index {
                    1 => FileConflictPolicy::Overwrite,
                    2 => FileConflictPolicy::Skip,
                    _ => FileConflictPolicy::Rename,
                };

                cfg.appearance.theme = match s.theme_index {
                    1 => ThemeMode::Light,
                    2 => ThemeMode::Dark,
                    _ => ThemeMode::System,
                };
                if let Ok(fsz) = s.font_size.trim().parse::<u8>() {
                    cfg.appearance.chat_font_size = fsz.clamp(10, 26);
                }
                cfg.appearance.show_timestamps = s.show_timestamps;
                cfg.appearance.short_timestamps = s.short_timestamps;
                cfg.appearance.message_layout = match s.layout_index {
                    0 => MessageLayout::Compact,
                    2 => MessageLayout::Cards,
                    3 => MessageLayout::Irc,
                    _ => MessageLayout::Bubbles,
                };
                cfg.appearance.accent_index = s.accent_index.clamp(0, 4) as u8;
                cfg.appearance.show_avatars_in_chat = s.show_avatars_in_chat;
                cfg.appearance.message_density = s.message_density.clamp(0, 2) as u8;
                cfg.appearance.bubble_radius = s.bubble_radius.clamp(0, 2) as u8;

                register_windows_toast_identity(&cfg.notifications.toast_app_name);
                if let Err(err) = set_windows_startup(
                    cfg.general.launch_on_windows_startup,
                    &prof_name,
                    cfg.general.start_minimized,
                ) {
                    warn!(error = %err, "Error configurando inicio automático con Windows");
                }
                if let Err(err) = cfg.save(&cfg_path) {
                    warn!(error = %err, "Error guardando config.toml");
                }

                let new_nick = cfg.general.nickname.clone();
                let font_px = f32::from(cfg.appearance.chat_font_size);
                let accent_idx = i32::from(cfg.appearance.accent_index);
                let show_av = cfg.appearance.show_avatars_in_chat;
                let density = i32::from(cfg.appearance.message_density);
                let radius = i32::from(cfg.appearance.bubble_radius);
                let status_now = st_save
                    .lock()
                    .map(|g| *g)
                    .unwrap_or(PresenceStatus::Available);
                let mut status_msg = String::new();
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_nickname(new_nick.clone().into());
                    ui.set_chat_font_px(font_px);
                    ui.invoke_apply_appearance(
                        accent_idx,
                        s.layout_index,
                        show_av,
                        density,
                        radius,
                    );
                    show_ui_toast(&ui, &ts_save, "Configuración guardada.");
                    status_msg = ui.get_status_message().to_string();
                }

                let static_addrs: Vec<SocketAddr> = cfg
                    .network
                    .static_peers
                    .iter()
                    .filter_map(|raw| match raw.parse::<SocketAddr>() {
                        Ok(addr) => Some(addr),
                        Err(err) => {
                            warn!(
                                entry = %raw,
                                error = %err,
                                "Par estático inválido (use IP:Puerto)"
                            );
                            None
                        }
                    })
                    .collect();
                let priv_clone = cfg.privacy.clone();
                let tr_clone = cfg.transfers.clone();

                let hc = h_save.clone();
                rt_save.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::UpdateRuntimeConfig {
                            privacy: priv_clone,
                            transfers: tr_clone,
                            static_peers: static_addrs,
                        })
                        .await;
                    let _ = hc
                        .send_command(NetCommand::UpdatePresence {
                            nickname: new_nick,
                            status: status_now,
                            status_message: status_msg,
                        })
                        .await;
                });
            }
        });
    }

    {
        let cfg_tofu = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let dir_arc = peer_directory.clone();
        let ui_weak = main_window.as_weak();
        let h_pin = p2p_handle.clone();
        let rt_pin = rt.handle().clone();

        main_window.on_pin_peer_clicked(move |short_id| {
            let Some(entry) = dir_arc
                .lock()
                .ok()
                .and_then(|g| g.get(short_id.as_str()).cloned())
            else {
                return;
            };

            if let Ok(mut cfg) = cfg_tofu.lock() {
                let peer_hex = entry.peer_id.to_string();
                let pubkey_hex = bytes_to_hex(&entry.ed25519_pubkey);
                if let Some(existing) = cfg
                    .privacy
                    .trusted_peers
                    .iter_mut()
                    .find(|t| t.peer_id == peer_hex)
                {
                    existing.public_key_hex = pubkey_hex;
                    existing.alias = Some(entry.nickname.clone());
                    existing.verified_at_unix = now_unix_ms() / 1000;
                } else {
                    cfg.privacy.trusted_peers.push(TrustedPeerEntry {
                        peer_id: peer_hex,
                        public_key_hex: pubkey_hex,
                        alias: Some(entry.nickname.clone()),
                        verified_at_unix: now_unix_ms() / 1000,
                    });
                }
                let _ = cfg.save(&cfg_path);
                let (trusted_sum, _) = summarize_privacy(&cfg);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_trusted_peers_summary(trusted_sum.into());
                }
                let priv_clone = cfg.privacy.clone();
                let tr_clone = cfg.transfers.clone();
                let static_addrs: Vec<SocketAddr> = cfg
                    .network
                    .static_peers
                    .iter()
                    .filter_map(|raw| raw.parse::<SocketAddr>().ok())
                    .collect();
                let hc = h_pin.clone();
                rt_pin.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::UpdateRuntimeConfig {
                            privacy: priv_clone,
                            transfers: tr_clone,
                            static_peers: static_addrs,
                        })
                        .await;
                });
            }

            if let Some(ui) = ui_weak.upgrade() {
                system_chat(
                    &ui,
                    "TOFU",
                    format!(
                        "Huella {} ({}) fijada como contacto de confianza.",
                        entry.nickname, short_id
                    ),
                );
            }
        });
    }

    {
        let cfg_blk = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let dir_arc = peer_directory.clone();
        let ui_weak = main_window.as_weak();
        let h_blk = p2p_handle.clone();
        let rt_blk = rt.handle().clone();

        main_window.on_block_peer_clicked(move |short_id| {
            let Some(entry) = dir_arc
                .lock()
                .ok()
                .and_then(|g| g.get(short_id.as_str()).cloned())
            else {
                return;
            };
            if let Ok(mut cfg) = cfg_blk.lock() {
                let hex = entry.peer_id.to_string();
                if !cfg.privacy.blocked_peer_ids.contains(&hex) {
                    cfg.privacy.blocked_peer_ids.push(hex);
                    let _ = cfg.save(&cfg_path);
                }
                let (_, blocked_sum) = summarize_privacy(&cfg);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_blocked_peers_summary(blocked_sum.into());
                }
                let priv_clone = cfg.privacy.clone();
                let tr_clone = cfg.transfers.clone();
                let static_addrs: Vec<SocketAddr> = cfg
                    .network
                    .static_peers
                    .iter()
                    .filter_map(|raw| raw.parse::<SocketAddr>().ok())
                    .collect();
                let hc = h_blk.clone();
                rt_blk.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::UpdateRuntimeConfig {
                            privacy: priv_clone,
                            transfers: tr_clone,
                            static_peers: static_addrs,
                        })
                        .await;
                });
            }
            if let Some(ui) = ui_weak.upgrade() {
                system_chat(
                    &ui,
                    "Seguridad",
                    format!(
                        "Par {} ({short_id}) agregado a la lista de bloqueados.",
                        entry.nickname
                    ),
                );
            }
        });
    }

    {
        let cfg_clr = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let ui_weak = main_window.as_weak();
        let h_clr = p2p_handle.clone();
        let rt_clr = rt.handle().clone();
        main_window.on_clear_trusted_clicked(move || {
            if let Ok(mut cfg) = cfg_clr.lock() {
                cfg.privacy.trusted_peers.clear();
                let _ = cfg.save(&cfg_path);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_trusted_peers_summary("Ninguno".into());
                }
                let priv_clone = cfg.privacy.clone();
                let tr_clone = cfg.transfers.clone();
                let static_addrs: Vec<SocketAddr> = cfg
                    .network
                    .static_peers
                    .iter()
                    .filter_map(|raw| raw.parse::<SocketAddr>().ok())
                    .collect();
                let hc = h_clr.clone();
                rt_clr.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::UpdateRuntimeConfig {
                            privacy: priv_clone,
                            transfers: tr_clone,
                            static_peers: static_addrs,
                        })
                        .await;
                });
            }
        });
    }

    {
        let cfg_clr = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let ui_weak = main_window.as_weak();
        let h_clr = p2p_handle.clone();
        let rt_clr = rt.handle().clone();
        main_window.on_clear_blocked_clicked(move || {
            if let Ok(mut cfg) = cfg_clr.lock() {
                cfg.privacy.blocked_peer_ids.clear();
                let _ = cfg.save(&cfg_path);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_blocked_peers_summary("Ninguno".into());
                }
                let priv_clone = cfg.privacy.clone();
                let tr_clone = cfg.transfers.clone();
                let static_addrs: Vec<SocketAddr> = cfg
                    .network
                    .static_peers
                    .iter()
                    .filter_map(|raw| raw.parse::<SocketAddr>().ok())
                    .collect();
                let hc = h_clr.clone();
                rt_clr.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::UpdateRuntimeConfig {
                            privacy: priv_clone,
                            transfers: tr_clone,
                            static_peers: static_addrs,
                        })
                        .await;
                });
            }
        });
    }

    {
        let handle = p2p_handle.clone();
        let rt_handle = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let cfg_chat = shared_config.clone();
        let hist = history.clone();
        let local_short = identity.peer_id().short_hex();
        let dir_chat = peer_directory.clone();
        let nudge_cd = last_outbound_nudge.clone();
        let wire_seq = client_wire_seq.clone();
        let ts_send = toast_seq.clone();

        main_window.on_send_input(move |raw| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let active_channel = ui.get_active_channel().to_string();
            let private_id = ui.get_private_target_id().to_string();
            let private_nick = ui.get_private_target_nick().to_string();
            let reply_id = ui.get_reply_to_id();
            let reply_preview = ui.get_reply_to_preview().to_string();
            let reply_to_msg_id = if reply_id > 0 {
                Some(reply_id as u64)
            } else {
                None
            };
            ui.set_reply_to_id(0);
            ui.set_reply_to_preview("".into());

            let (my_nick, show_ts, short_ts) = cfg_chat
                .lock()
                .map(|c| {
                    (
                        c.general.nickname.clone(),
                        c.appearance.show_timestamps,
                        c.appearance.short_timestamps,
                    )
                })
                .unwrap_or_else(|_| ("Usuario".to_string(), true, false));
            let now_ms = now_unix_ms();
            let ts_str: slint::SharedString = if show_ts {
                format_ts_from_ms(now_ms, short_ts).into()
            } else {
                "".into()
            };

            match parse_chat_input(&raw) {
                ParsedInput::Message(text) => {
                    if text.is_empty() {
                        return;
                    }
                    let final_text = if !reply_preview.is_empty() {
                        format!("[Cita: {reply_preview}] {text}")
                    } else {
                        text
                    };
                    let url = extract_first_url(&final_text);

                    if !private_id.is_empty() {
                        if let Some(target_peer) = dir_chat
                            .lock()
                            .ok()
                            .and_then(|g| g.get(&private_id).map(|e| e.peer_id))
                        {
                            let wire_id = next_client_wire_id(&wire_seq);
                            ensure_chat_tab(&ui, &private_id, &private_nick, "private");
                            let db_id = match hist.insert_message(&StoredMessage {
                                id: 0,
                                scope_type: "private".to_string(),
                                scope_name: private_id.clone(),
                                sender_peer_id: local_short.clone(),
                                sender_nick: my_nick.clone(),
                                body: final_text.clone(),
                                is_system: false,
                                timestamp_unix_ms: now_ms,
                                wire_msg_id: wire_id,
                                is_edited: false,
                            }) {
                                Ok(id) => id as i32,
                                Err(err) => {
                                    error!(
                                        error = %err,
                                        "Error guardando mensaje privado saliente"
                                    );
                                    0
                                }
                            };
                            push_chat_item(
                                &ui,
                                ChatMessageItem {
                                    msg_id: 0,
                                    db_id,
                                    wire_id: wire_id.to_string().into(),
                                    sender: my_nick.into(),
                                    timestamp: ts_str,
                                    text: final_text.clone().into(),
                                    link_url: url.into(),
                                    image: slint::Image::default(),
                                    has_image: false,
                                    is_system: false,
                                    is_own: true,
                                    is_edited: false,
                                },
                            );
                            let h = handle.clone();
                            rt_handle.spawn(async move {
                                if let Err(err) = h
                                    .send_command(NetCommand::SendPrivateMessage {
                                        target_peer,
                                        text: final_text,
                                        reply_to_msg_id,
                                        client_msg_id: Some(wire_id),
                                    })
                                    .await
                                {
                                    error!(error = %err, "Error enviando mensaje privado P2P");
                                }
                            });
                        } else {
                            system_chat(
                                &ui,
                                "Privado",
                                format!("{private_nick} no está conectado en este momento."),
                            );
                        }
                        return;
                    }

                    let wire_id = next_client_wire_id(&wire_seq);
                    let db_id = match hist.insert_message(&StoredMessage {
                        id: 0,
                        scope_type: "channel".to_string(),
                        scope_name: active_channel.clone(),
                        sender_peer_id: local_short.clone(),
                        sender_nick: my_nick.clone(),
                        body: final_text.clone(),
                        is_system: false,
                        timestamp_unix_ms: now_ms,
                        wire_msg_id: wire_id,
                        is_edited: false,
                    }) {
                        Ok(id) => id as i32,
                        Err(err) => {
                            error!(error = %err, "Error guardando mensaje de canal saliente");
                            0
                        }
                    };
                    push_chat_item(
                        &ui,
                        ChatMessageItem {
                            msg_id: 0,
                            db_id,
                            wire_id: wire_id.to_string().into(),
                            sender: my_nick.into(),
                            timestamp: ts_str,
                            text: final_text.clone().into(),
                            link_url: url.into(),
                            image: slint::Image::default(),
                            has_image: false,
                            is_system: false,
                            is_own: true,
                            is_edited: false,
                        },
                    );
                    let h = handle.clone();
                    rt_handle.spawn(async move {
                        if let Err(err) = h
                            .send_command(NetCommand::SendChannelMessage {
                                channel: active_channel,
                                text: final_text,
                                reply_to_msg_id,
                                client_msg_id: Some(wire_id),
                            })
                            .await
                        {
                            error!(error = %err, "Error enviando mensaje de canal P2P");
                        }
                    });
                }
                ParsedInput::Command(cmd) => match cmd {
                    IrcCommand::Action { text } => {
                        let formatted = format!("* {my_nick} {text}");
                        let wire_id = next_client_wire_id(&wire_seq);
                        system_chat(&ui, "", formatted.clone());
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::SendChannelMessage {
                                    channel: active_channel,
                                    text: formatted,
                                    reply_to_msg_id: None,
                                    client_msg_id: Some(wire_id),
                                })
                                .await;
                        });
                    }
                    IrcCommand::PrivateMsg { target, text } => {
                        let mut resolved = dir_chat
                            .lock()
                            .ok()
                            .and_then(|g| g.get(&target).map(|e| (e.peer_id, e.nickname.clone())));
                        if resolved.is_none()
                            && let Some(peers_model) =
                                ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
                        {
                            for i in 0..peers_model.row_count() {
                                if let Some(row) = peers_model.row_data(i)
                                    && row.nickname.as_str().eq_ignore_ascii_case(&target)
                                {
                                    resolved = dir_chat.lock().ok().and_then(|g| {
                                        g.get(row.peer_id.as_str())
                                            .map(|e| (e.peer_id, e.nickname.clone()))
                                    });
                                    break;
                                }
                            }
                        }
                        if let Some((target_peer, target_nick)) = resolved {
                            let target_short = target_peer.short_hex();
                            let wire_id = next_client_wire_id(&wire_seq);
                            ensure_chat_tab(&ui, &target_short, &target_nick, "private");
                            let db_id = hist
                                .insert_message(&StoredMessage {
                                    id: 0,
                                    scope_type: "private".to_string(),
                                    scope_name: target_short.clone(),
                                    sender_peer_id: local_short.clone(),
                                    sender_nick: my_nick.clone(),
                                    body: text.clone(),
                                    is_system: false,
                                    timestamp_unix_ms: now_ms,
                                    wire_msg_id: wire_id,
                                    is_edited: false,
                                })
                                .unwrap_or(0) as i32;
                            if private_id == target_short {
                                let url = extract_first_url(&text);
                                push_chat_item(
                                    &ui,
                                    ChatMessageItem {
                                        msg_id: 0,
                                        db_id,
                                        wire_id: wire_id.to_string().into(),
                                        sender: my_nick.into(),
                                        timestamp: ts_str,
                                        text: text.clone().into(),
                                        link_url: url.into(),
                                        image: slint::Image::default(),
                                        has_image: false,
                                        is_system: false,
                                        is_own: true,
                                        is_edited: false,
                                    },
                                );
                            } else {
                                reset_tab_unread(&ui, &target_short, "private");
                                ui.set_private_target_id(target_short.clone().into());
                                ui.set_private_target_nick(target_nick.into());
                                load_scope_messages(
                                    &ui,
                                    &hist,
                                    &local_short,
                                    "private",
                                    &target_short,
                                );
                            }
                            let h = handle.clone();
                            rt_handle.spawn(async move {
                                let _ = h
                                    .send_command(NetCommand::SendPrivateMessage {
                                        target_peer,
                                        text,
                                        reply_to_msg_id,
                                        client_msg_id: Some(wire_id),
                                    })
                                    .await;
                            });
                        } else {
                            system_chat(&ui, "Error", format!("Par '{target}' no encontrado."));
                        }
                    }
                    IrcCommand::Connect { addr } => {
                        system_chat(&ui, "Red", format!("Conectando a {addr}..."));
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h.send_command(NetCommand::ConnectStatic(addr)).await;
                        });
                    }
                    IrcCommand::Nick { new_nick } => {
                        if let Ok(mut c) = cfg_chat.lock() {
                            c.general.nickname = new_nick.clone();
                        }
                        ui.set_nickname(new_nick.clone().into());
                        let status_msg = ui.get_status_message().to_string();
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::UpdatePresence {
                                    nickname: new_nick,
                                    status: PresenceStatus::Available,
                                    status_message: status_msg,
                                })
                                .await;
                        });
                    }
                    IrcCommand::Topic { topic } => {
                        ui.set_channel_topic(topic.clone().into());
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::SetChannelTopic {
                                    channel: active_channel,
                                    topic,
                                })
                                .await;
                        });
                    }
                    IrcCommand::Join { channel, password } => {
                        let ch_kind = if channel == "#Main" {
                            "main"
                        } else {
                            "channel"
                        };
                        ensure_channel_listed(&ui, &channel);
                        ensure_chat_tab(&ui, &channel, &channel, ch_kind);
                        reset_tab_unread(&ui, &channel, ch_kind);
                        ui.set_private_target_id("".into());
                        ui.set_private_target_nick("".into());
                        ui.set_active_channel(channel.clone().into());
                        load_scope_messages(&ui, &hist, &local_short, "channel", &channel);
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::JoinChannel { channel, password })
                                .await;
                        });
                    }
                    IrcCommand::Leave { channel } => {
                        let target_ch = channel.unwrap_or(active_channel);
                        leave_channel_and_switch_to_main(
                            &ui,
                            &hist,
                            &local_short,
                            &handle,
                            &rt_handle,
                            &ts_send,
                            &target_ch,
                        );
                    }
                    IrcCommand::Clear => {
                        if let Some(model) = ui
                            .get_messages()
                            .as_any()
                            .downcast_ref::<VecModel<ChatMessageItem>>()
                        {
                            model.clear();
                        }
                        if !private_id.is_empty() {
                            let _ = hist.clear_scope("private", &private_id);
                        } else {
                            let _ = hist.clear_scope("channel", &active_channel);
                        }
                    }
                    IrcCommand::Whois { target } => {
                        if let Some(peers_model) =
                            ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
                        {
                            let mut info_txt = format!("WHOIS: '{target}' no conectado.");
                            for i in 0..peers_model.row_count() {
                                if let Some(row) = peers_model.row_data(i)
                                    && (row.nickname.as_str().eq_ignore_ascii_case(&target)
                                        || row.peer_id.as_str() == target)
                                {
                                    info_txt = format!(
                                        "WHOIS {} -> PeerId: {} | Addr: {} | {}",
                                        row.nickname, row.peer_id, row.addr, row.trust
                                    );
                                    break;
                                }
                            }
                            system_chat(&ui, "WHOIS", info_txt);
                        }
                    }
                    IrcCommand::Nudge => {
                        send_nudge_with_cooldown(
                            &cfg_chat,
                            &nudge_cd,
                            &handle,
                            &rt_handle,
                            None,
                            ChatScope::Channel(active_channel),
                            &ui_weak,
                        );
                    }
                    IrcCommand::Mass { text } => {
                        ui.set_mass_banner(format!("{my_nick}: {text}").into());
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::SendMassMessage {
                                    text,
                                    urgent_popup: true,
                                })
                                .await;
                        });
                    }
                    IrcCommand::Help => {
                        system_chat(
                            &ui,
                            "Ayuda",
                            concat!(
                                "Comandos disponibles:\n",
                                "/me <acción> · /msg <par> <texto> · /join <#canal> [clave] · ",
                                "/leave [#canal]\n",
                                "/nick <nombre> · /topic <tema> · /mass <aviso> · /nudge · ",
                                "/whois <par> · /connect <IP:Puerto> · /clear",
                            )
                            .to_string(),
                        );
                    }
                },
                ParsedInput::InvalidCommand(err) => {
                    system_chat(&ui, "Error", err);
                }
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let cfg_n = shared_config.clone();
        let nudge_cd = last_outbound_nudge;
        let dir_n = peer_directory.clone();

        main_window.on_nudge_clicked(move || {
            let (priv_id, ch) = ui_weak
                .upgrade()
                .map(|u| {
                    (
                        u.get_private_target_id().to_string(),
                        u.get_active_channel().to_string(),
                    )
                })
                .unwrap_or_else(|| (String::new(), "#Main".to_string()));
            let (target_peer, scope) = if !priv_id.is_empty() {
                let tp = dir_n
                    .lock()
                    .ok()
                    .and_then(|g| g.get(&priv_id).map(|e| e.peer_id));
                (tp, ChatScope::Private)
            } else {
                (None, ChatScope::Channel(ch))
            };
            send_nudge_with_cooldown(&cfg_n, &nudge_cd, &h, &rt_h, target_peer, scope, &ui_weak);
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let cfg_m = shared_config.clone();
        main_window.on_mass_clicked(move |raw_text| {
            let text = raw_text.trim().to_string();
            if text.is_empty() {
                return;
            }
            let my_nick = cfg_m
                .lock()
                .map(|c| c.general.nickname.clone())
                .unwrap_or_else(|_| "Usuario".to_string());
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_mass_banner(format!("{my_nick}: {text}").into());
            }
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::SendMassMessage {
                        text,
                        urgent_popup: true,
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        main_window.on_transfer_accept(move |id| {
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::RespondFileOffer {
                        transfer_id: id as u64,
                        accept: true,
                        reject_reason: None,
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        main_window.on_transfer_reject(move |id| {
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::RespondFileOffer {
                        transfer_id: id as u64,
                        accept: false,
                        reject_reason: Some("Rechazado por usuario".to_string()),
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        main_window.on_transfer_toggle_pause(move |id| {
            let mut next_paused = true;
            if let Some(ui) = ui_weak.upgrade()
                && let Some(model) = ui
                    .get_transfers()
                    .as_any()
                    .downcast_ref::<VecModel<TransferItem>>()
            {
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i)
                        && row.transfer_id == id
                    {
                        next_paused = !row.is_paused;
                        row.is_paused = next_paused;
                        row.status_text = if next_paused {
                            "Pausada".into()
                        } else {
                            "Activa".into()
                        };
                        model.set_row_data(i, row);
                        break;
                    }
                }
            }
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::PauseTransfer {
                        transfer_id: id as u64,
                        paused: next_paused,
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        main_window.on_transfer_cancel(move |id| {
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::CancelTransfer {
                        transfer_id: id as u64,
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        main_window.on_clear_transfers_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if let Some(model) = ui
                .get_transfers()
                .as_any()
                .downcast_ref::<VecModel<TransferItem>>()
            {
                let mut i = model.row_count();
                while i > 0 {
                    i -= 1;
                    if let Some(row) = model.row_data(i)
                        && !row.is_active
                    {
                        if row.pending_decision {
                            let hc = h.clone();
                            let tid = row.transfer_id as u64;
                            rt_h.spawn(async move {
                                let _ = hc
                                    .send_command(NetCommand::RespondFileOffer {
                                        transfer_id: tid,
                                        accept: false,
                                        reject_reason: Some(
                                            "Descartado al limpiar lista".to_string(),
                                        ),
                                    })
                                    .await;
                            });
                        }
                        model.remove(i);
                    }
                }
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        main_window.on_remove_transfer_clicked(move |id| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if let Some(model) = ui
                .get_transfers()
                .as_any()
                .downcast_ref::<VecModel<TransferItem>>()
            {
                for i in 0..model.row_count() {
                    if let Some(row) = model.row_data(i)
                        && row.transfer_id == id
                        && !row.is_active
                    {
                        if row.pending_decision {
                            let hc = h.clone();
                            let tid = id as u64;
                            rt_h.spawn(async move {
                                let _ = hc
                                    .send_command(NetCommand::RespondFileOffer {
                                        transfer_id: tid,
                                        accept: false,
                                        reject_reason: Some(
                                            "Descartado por el usuario".to_string(),
                                        ),
                                    })
                                    .await;
                            });
                        }
                        model.remove(i);
                        break;
                    }
                }
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        main_window.on_rediscover_clicked(move || {
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc.send_command(NetCommand::RediscoverPeers).await;
            });
        });
    }

    {
        let ui_weak = main_window.as_weak();
        main_window.on_dismiss_mass_banner(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_mass_banner("".into());
            }
        });
    }

    let ui_weak_events = main_window.as_weak();
    let dir_events = peer_directory;
    let hist_events = history;
    let cfg_events = shared_config;
    let status_events = current_status;
    let vis_events = is_window_visible;
    let unread_events = unread_count;
    let tray_events = tray_ctrl.clone();
    let title_events = window_title;
    let prof_dir_events = paths.profile_dir;

    rt.spawn(async move {
        while let Some(ev) = net_rx.recv().await {
            let persisted_db_id: i32 = if let NetEvent::ChannelMessage {
                msg_id,
                ref from_peer,
                ref from_nick,
                ref channel,
                ref text,
                timestamp_unix_ms,
                ..
            } = ev
            {
                match hist_events.insert_message(&StoredMessage {
                    id: 0,
                    scope_type: "channel".to_string(),
                    scope_name: channel.clone(),
                    sender_peer_id: from_peer.short_hex(),
                    sender_nick: from_nick.clone(),
                    body: text.clone(),
                    is_system: false,
                    timestamp_unix_ms,
                    wire_msg_id: msg_id,
                    is_edited: false,
                }) {
                    Ok(id) => id as i32,
                    Err(err) => {
                        error!(
                            channel = %channel,
                            error = %err,
                            "Error guardando mensaje entrante de canal"
                        );
                        0
                    }
                }
            } else if let NetEvent::PrivateMessage {
                msg_id,
                ref from_peer,
                ref from_nick,
                ref text,
                timestamp_unix_ms,
                ..
            } = ev
            {
                match hist_events.insert_message(&StoredMessage {
                    id: 0,
                    scope_type: "private".to_string(),
                    scope_name: from_peer.short_hex(),
                    sender_peer_id: from_peer.short_hex(),
                    sender_nick: from_nick.clone(),
                    body: text.clone(),
                    is_system: false,
                    timestamp_unix_ms,
                    wire_msg_id: msg_id,
                    is_edited: false,
                }) {
                    Ok(id) => id as i32,
                    Err(err) => {
                        error!(error = %err, "Error guardando mensaje privado entrante");
                        0
                    }
                }
            } else if let NetEvent::FileTransferCompleted {
                ref peer_id,
                ref from_nick,
                ref scope,
                ref summary_name,
                ref saved_path,
                outbound: false,
                ..
            } = ev
                && let Some(path) = saved_path
                && is_image_file_ext(summary_name)
            {
                let short = peer_id.short_hex();
                let (scope_type, scope_name) = match scope {
                    ChatScope::Channel(ch) | ChatScope::Group(ch) => ("channel", ch.clone()),
                    ChatScope::Private => ("private", short.clone()),
                };
                match hist_events.insert_message(&StoredMessage {
                    id: 0,
                    scope_type: scope_type.to_string(),
                    scope_name,
                    sender_peer_id: short,
                    sender_nick: from_nick.clone(),
                    body: encode_image_body(path, ""),
                    is_system: false,
                    timestamp_unix_ms: now_unix_ms(),
                    wire_msg_id: 0,
                    is_edited: false,
                }) {
                    Ok(id) => id as i32,
                    Err(err) => {
                        error!(error = %err, "Error guardando imagen recibida en historial");
                        0
                    }
                }
            } else {
                0
            };

            if let NetEvent::MessageEdited {
                ref from_peer,
                target_msg_id,
                ref new_text,
                ..
            } = ev
            {
                if let Err(err) = hist_events.update_message_by_wire(
                    &from_peer.short_hex(),
                    target_msg_id,
                    new_text,
                ) {
                    warn!(error = %err, "Error actualizando edición remota en SQLite");
                }
            } else if let NetEvent::MessageDeleted {
                ref from_peer,
                target_msg_id,
                ..
            } = ev
            {
                if let Err(err) =
                    hist_events.delete_message_by_wire(&from_peer.short_hex(), target_msg_id)
                {
                    warn!(error = %err, "Error aplicando eliminación remota en SQLite");
                }
            } else if let NetEvent::FileTransferFailed {
                transfer_id,
                ref reason,
            } = ev
            {
                error!(transfer_id, reason = %reason, "Transferencia de archivo fallida");
            } else if let NetEvent::DiscoveryWarning(ref msg) = ev {
                warn!(warning = %msg, "Advertencia de descubrimiento P2P");
            }

            let peer_avatar_update_path: Option<(String, Option<PathBuf>)> =
                if let NetEvent::PeerAvatarUpdated {
                    ref peer_id,
                    ref image_bytes,
                } = ev
                {
                    let short = peer_id.short_hex();
                    let av_dir = prof_dir_events.join("peer_avatars");
                    if let Err(err) = std::fs::create_dir_all(&av_dir) {
                        warn!(path = %av_dir.display(), error = %err, "No se pudo crear directorio peer_avatars");
                    }
                    for old_ext in ["png", "jpg", "jpeg", "gif", "bmp", "webp"] {
                        let old_p = av_dir.join(format!("{short}.{old_ext}"));
                        if old_p.exists() {
                            let _ = std::fs::remove_file(old_p);
                        }
                    }
                    let path_opt = if !image_bytes.is_empty() {
                        let ext = detect_image_ext(image_bytes);
                        let p = av_dir.join(format!("{short}.{ext}"));
                        match std::fs::write(&p, image_bytes) {
                            Ok(()) => Some(p),
                            Err(err) => {
                                warn!(path = %p.display(), error = %err, "Error guardando avatar de par");
                                None
                            }
                        }
                    } else {
                        None
                    };
                    Some((short, path_opt))
                } else {
                    None
                };

            if let NetEvent::PeerConnected(ref p) = ev
                && let Ok(mut g) = dir_events.lock()
            {
                g.insert(
                    p.peer_id.short_hex(),
                    PeerDirEntry {
                        peer_id: p.peer_id,
                        ed25519_pubkey: p.ed25519_pubkey,
                        nickname: p.nickname.clone(),
                    },
                );
            } else if let NetEvent::PeerUpdated(ref p) = ev
                && let Ok(mut g) = dir_events.lock()
            {
                g.insert(
                    p.peer_id.short_hex(),
                    PeerDirEntry {
                        peer_id: p.peer_id,
                        ed25519_pubkey: p.ed25519_pubkey,
                        nickname: p.nickname.clone(),
                    },
                );
            } else if let NetEvent::PeerDisconnected { peer_id, .. } = ev
                && let Ok(mut g) = dir_events.lock()
            {
                g.remove(&peer_id.short_hex());
            }

            let is_dnd = status_events
                .lock()
                .map(|s| *s == PresenceStatus::DoNotDisturb)
                .unwrap_or(false);
            if let Ok(cfg) = cfg_events.lock() {
                let muted_by_dnd = cfg.notifications.respect_windows_dnd && is_dnd;
                if !muted_by_dnd {
                    match &ev {
                        NetEvent::ChannelMessage {
                            from_nick,
                            channel,
                            text,
                            ..
                        } => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::PublicMessage);
                            if cfg.notifications.enable_toast && !vis_events.load(Ordering::SeqCst)
                            {
                                let title = if cfg.notifications.toast_show_channel {
                                    format!("{from_nick} en {channel}")
                                } else {
                                    from_nick.clone()
                                };
                                let body = if cfg.notifications.toast_show_preview {
                                    text.as_str()
                                } else {
                                    "Nuevo mensaje recibido"
                                };
                                show_toast_notification(&title, body);
                            }
                        }
                        NetEvent::PrivateMessage {
                            from_nick, text, ..
                        } => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::PrivateMessage);
                            if cfg.notifications.enable_toast && !vis_events.load(Ordering::SeqCst)
                            {
                                let body = if cfg.notifications.toast_show_preview {
                                    text.as_str()
                                } else {
                                    "Nuevo mensaje privado"
                                };
                                show_toast_notification(&format!("Privado · {from_nick}"), body);
                            }
                        }
                        NetEvent::NudgeReceived { from_nick } => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::Nudge);
                            flash_taskbar_by_title(&title_events);
                            shake_window_by_title(&title_events);
                            if cfg.notifications.enable_toast {
                                show_toast_notification(
                                    "Zumbido",
                                    &format!("{from_nick} te envió un zumbido"),
                                );
                            }
                        }
                        NetEvent::MassMessageReceived {
                            from_nick, text, ..
                        } => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::MassMessage);
                            flash_taskbar_by_title(&title_events);
                            if cfg.notifications.enable_toast {
                                let body = if cfg.notifications.toast_show_preview {
                                    text.as_str()
                                } else {
                                    "Nuevo aviso prioritario"
                                };
                                show_toast_notification(&format!("AVISO · {from_nick}"), body);
                            }
                        }
                        NetEvent::IncomingFileOffer {
                            from_nick,
                            summary_name,
                            ..
                        } => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::FileTransfer);
                            if cfg.notifications.enable_toast {
                                let body = if cfg.notifications.toast_show_preview {
                                    summary_name.as_str()
                                } else {
                                    "Transferencia entrante"
                                };
                                show_toast_notification(
                                    &format!("Archivo de {from_nick}"),
                                    body,
                                );
                            }
                        }
                        NetEvent::PeerConnected(_) | NetEvent::PeerDisconnected { .. } => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::PeerPresence);
                        }
                        _ => {}
                    }
                }
            }

            let unread_tooltip = if matches!(
                ev,
                NetEvent::ChannelMessage { .. }
                    | NetEvent::PrivateMessage { .. }
                    | NetEvent::MassMessageReceived { .. }
            ) && !vis_events.load(Ordering::SeqCst)
            {
                Some(unread_events.fetch_add(1, Ordering::SeqCst) + 1)
            } else {
                None
            };

            if let Some(count) = unread_tooltip {
                tray_events.update_tooltip(count);
            }

            let ui_weak = ui_weak_events.clone();
            let prof_dir_ui = prof_dir_events.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                if let Some((av_short, av_path_opt)) = peer_avatar_update_path {
                    let loaded = av_path_opt.as_deref().and_then(load_slint_image);
                    if let Some(model) =
                        ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
                    {
                        for i in 0..model.row_count() {
                            if let Some(mut row) = model.row_data(i)
                                && row.peer_id.as_str() == av_short
                            {
                                row.has_avatar = loaded.is_some();
                                row.avatar = loaded.unwrap_or_default();
                                model.set_row_data(i, row);
                                break;
                            }
                        }
                    }
                    return;
                }
                match ev {
                    NetEvent::Listening { bind_addr } => {
                        system_chat(
                            &ui,
                            "Sistema",
                            format!("Escuchando QUIC/TLS 1.3 en {bind_addr}"),
                        );
                    }
                    NetEvent::PeerConnected(peer) => {
                        let short = peer.peer_id.short_hex();
                        let cached_img = find_cached_peer_avatar(&prof_dir_ui, &short)
                            .and_then(|p| load_slint_image(&p));
                        if let Some(model) =
                            ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
                        {
                            model.push(PeerItem {
                                peer_id: short.into(),
                                nickname: peer.nickname.clone().into(),
                                addr: peer.remote_addr.to_string().into(),
                                trust: peer.trust.label().into(),
                                status: status_label(peer.status).into(),
                                status_message: peer.status_message.clone().into(),
                                has_avatar: cached_img.is_some(),
                                avatar: cached_img.unwrap_or_default(),
                            });
                        }
                        system_chat(
                            &ui,
                            "Sistema",
                            format!("{} se conectó ({})", peer.nickname, peer.remote_addr),
                        );
                    }
                    NetEvent::PeerUpdated(peer) => {
                        let short = peer.peer_id.short_hex();
                        if let Some(model) =
                            ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
                        {
                            for i in 0..model.row_count() {
                                if let Some(row) = model.row_data(i)
                                    && row.peer_id.as_str() == short
                                {
                                    model.set_row_data(
                                        i,
                                        PeerItem {
                                            peer_id: short.clone().into(),
                                            nickname: peer.nickname.clone().into(),
                                            addr: peer.remote_addr.to_string().into(),
                                            trust: peer.trust.label().into(),
                                            status: status_label(peer.status).into(),
                                            status_message: peer.status_message.into(),
                                            avatar: row.avatar,
                                            has_avatar: row.has_avatar,
                                        },
                                    );
                                    break;
                                }
                            }
                        }
                        if ui.get_private_target_id().as_str() == short {
                            ui.set_private_target_nick(peer.nickname.clone().into());
                        }
                        if let Some(tabs) = ui
                            .get_chat_tabs()
                            .as_any()
                            .downcast_ref::<VecModel<ChatTabItem>>()
                        {
                            for i in 0..tabs.row_count() {
                                if let Some(mut row) = tabs.row_data(i)
                                    && row.kind.as_str() == "private"
                                    && row.id.as_str() == short
                                {
                                    row.title = peer.nickname.into();
                                    tabs.set_row_data(i, row);
                                    break;
                                }
                            }
                        }
                    }
                    NetEvent::PeerDisconnected { peer_id, reason } => {
                        if let Some(model) =
                            ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
                        {
                            let short = peer_id.short_hex();
                            for i in 0..model.row_count() {
                                if let Some(row) = model.row_data(i)
                                    && row.peer_id.as_str() == short
                                {
                                    model.remove(i);
                                    break;
                                }
                            }
                        }
                        system_chat(
                            &ui,
                            "Sistema",
                            format!("Par {} desconectado: {reason}", peer_id.short_hex()),
                        );
                    }
                    NetEvent::ChannelMessage {
                        msg_id,
                        from_nick,
                        channel,
                        text,
                        reply_to_msg_id,
                        timestamp_unix_ms,
                        ..
                    } => {
                        let ch_kind = if channel == "#Main" {
                            "main"
                        } else {
                            "channel"
                        };
                        ensure_channel_listed(&ui, &channel);
                        ensure_chat_tab(&ui, &channel, &channel, ch_kind);
                        if ui.get_private_target_id().is_empty()
                            && ui.get_active_channel().as_str() == channel
                        {
                            let settings = ui.get_settings();
                            let show_ts = settings.show_timestamps;
                            let short_ts = settings.short_timestamps;
                            let display_text = if let Some(rid) = reply_to_msg_id {
                                format!("[Resp #{rid}] {text}")
                            } else {
                                text
                            };
                            let url = extract_first_url(&display_text);
                            push_chat_item(
                                &ui,
                                ChatMessageItem {
                                    msg_id: msg_id as i32,
                                    db_id: persisted_db_id,
                                    wire_id: msg_id.to_string().into(),
                                    sender: from_nick.into(),
                                    timestamp: if show_ts {
                                        format_ts_from_ms(timestamp_unix_ms, short_ts).into()
                                    } else {
                                        "".into()
                                    },
                                    text: display_text.into(),
                                    link_url: url.into(),
                                    image: slint::Image::default(),
                                    has_image: false,
                                    is_system: false,
                                    is_own: false,
                                    is_edited: false,
                                },
                            );
                        } else {
                            increment_tab_unread(&ui, &channel, ch_kind);
                        }
                    }
                    NetEvent::PrivateMessage {
                        msg_id,
                        from_peer,
                        from_nick,
                        text,
                        reply_to_msg_id,
                        timestamp_unix_ms,
                    } => {
                        let short = from_peer.short_hex();
                        ensure_chat_tab(&ui, &short, &from_nick, "private");
                        if ui.get_private_target_id().as_str() == short {
                            let settings = ui.get_settings();
                            let show_ts = settings.show_timestamps;
                            let short_ts = settings.short_timestamps;
                            let display_text = if let Some(rid) = reply_to_msg_id {
                                format!("[Resp #{rid}] {text}")
                            } else {
                                text
                            };
                            let url = extract_first_url(&display_text);
                            push_chat_item(
                                &ui,
                                ChatMessageItem {
                                    msg_id: msg_id as i32,
                                    db_id: persisted_db_id,
                                    wire_id: msg_id.to_string().into(),
                                    sender: from_nick.into(),
                                    timestamp: if show_ts {
                                        format_ts_from_ms(timestamp_unix_ms, short_ts).into()
                                    } else {
                                        "".into()
                                    },
                                    text: display_text.into(),
                                    link_url: url.into(),
                                    image: slint::Image::default(),
                                    has_image: false,
                                    is_system: false,
                                    is_own: false,
                                    is_edited: false,
                                },
                            );
                        } else {
                            increment_tab_unread(&ui, &short, "private");
                        }
                    }
                    NetEvent::MessageEdited {
                        from_peer,
                        scope,
                        target_msg_id,
                        new_text,
                    } => {
                        let same_scope = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                ui.get_private_target_id().is_empty()
                                    && ui.get_active_channel().as_str() == ch
                            }
                            ChatScope::Private => {
                                ui.get_private_target_id().as_str() == from_peer.short_hex()
                            }
                        };
                        if same_scope
                            && let Some(model) = ui
                                .get_messages()
                                .as_any()
                                .downcast_ref::<VecModel<ChatMessageItem>>()
                        {
                            let target_str = target_msg_id.to_string();
                            let url = extract_first_url(&new_text);
                            for i in 0..model.row_count() {
                                if let Some(mut row) = model.row_data(i)
                                    && !row.is_own
                                    && row.wire_id.as_str() == target_str
                                {
                                    row.text = new_text.clone().into();
                                    row.link_url = url.into();
                                    row.is_edited = true;
                                    model.set_row_data(i, row);
                                    break;
                                }
                            }
                        }
                    }
                    NetEvent::MessageDeleted {
                        from_peer,
                        scope,
                        target_msg_id,
                    } => {
                        let same_scope = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                ui.get_private_target_id().is_empty()
                                    && ui.get_active_channel().as_str() == ch
                            }
                            ChatScope::Private => {
                                ui.get_private_target_id().as_str() == from_peer.short_hex()
                            }
                        };
                        if same_scope
                            && let Some(model) = ui
                                .get_messages()
                                .as_any()
                                .downcast_ref::<VecModel<ChatMessageItem>>()
                        {
                            let target_str = target_msg_id.to_string();
                            for i in 0..model.row_count() {
                                if let Some(row) = model.row_data(i)
                                    && !row.is_own
                                    && row.wire_id.as_str() == target_str
                                {
                                    model.remove(i);
                                    break;
                                }
                            }
                        }
                    }
                    NetEvent::ChannelTopicChanged {
                        channel,
                        topic,
                        by_nick,
                    } => {
                        if ui.get_active_channel().as_str() == channel {
                            ui.set_channel_topic(topic.clone().into());
                        }
                        system_chat(
                            &ui,
                            "Topic",
                            format!("{by_nick} cambió tema de {channel}: {topic}"),
                        );
                    }
                    NetEvent::NudgeReceived { from_nick } => {
                        let _ = ui.show();
                        ui.window().set_minimized(false);
                        system_chat(&ui, "ZUMBIDO", format!("¡{from_nick} envió un zumbido!"));
                    }
                    NetEvent::MassMessageReceived {
                        from_nick,
                        text,
                        urgent_popup,
                    } => {
                        ui.set_mass_banner(format!("{from_nick}: {text}").into());
                        if urgent_popup && ui.get_settings().allow_mass_popups {
                            let _ = ui.show();
                            ui.window().set_minimized(false);
                        }
                    }
                    NetEvent::TypingReceived {
                        from_nick,
                        is_typing,
                    } => {
                        if is_typing {
                            ui.set_typing_hint(format!("{from_nick} está escribiendo...").into());
                        } else {
                            ui.set_typing_hint("".into());
                        }
                    }
                    NetEvent::IncomingFileOffer {
                        transfer_id,
                        from_nick,
                        summary_name,
                        file_count,
                        total_bytes,
                        auto_accepted,
                    } => {
                        let is_inline_img =
                            auto_accepted && file_count == 1 && is_image_file_ext(&summary_name);
                        upsert_transfer(
                            &ui,
                            TransferItem {
                                transfer_id: transfer_id as i32,
                                title: format!("{summary_name} ({file_count} arch.)").into(),
                                progress_percent: 0,
                                status_text: format!(
                                    "De {from_nick} · {total_bytes} bytes{}",
                                    if auto_accepted {
                                        " (Auto-aceptado)"
                                    } else {
                                        ""
                                    }
                                )
                                .into(),
                                pending_decision: !auto_accepted,
                                is_paused: false,
                                is_active: auto_accepted,
                            },
                        );
                        if !is_inline_img {
                            ui.set_details_tab(1);
                            ui.set_show_details_panel(true);
                        }
                    }
                    NetEvent::FileTransferProgress {
                        transfer_id,
                        file_name,
                        bytes_transferred,
                        total_bytes,
                        outbound,
                    } => {
                        let pct = bytes_transferred
                            .saturating_mul(100)
                            .checked_div(total_bytes)
                            .unwrap_or(100)
                            .min(100) as i32;
                        upsert_transfer(
                            &ui,
                            TransferItem {
                                transfer_id: transfer_id as i32,
                                title: file_name.into(),
                                progress_percent: pct,
                                status_text: if outbound {
                                    "Enviando...".into()
                                } else {
                                    "Descargando...".into()
                                },
                                pending_decision: false,
                                is_paused: false,
                                is_active: true,
                            },
                        );
                    }
                    NetEvent::PeerAvatarUpdated { .. } => {}
                    NetEvent::FileTransferCompleted {
                        transfer_id,
                        peer_id,
                        from_nick,
                        scope,
                        summary_name,
                        saved_path,
                        outbound,
                    } => {
                        upsert_transfer(
                            &ui,
                            TransferItem {
                                transfer_id: transfer_id as i32,
                                title: summary_name.clone().into(),
                                progress_percent: 100,
                                status_text: if outbound {
                                    "Enviado (BLAKE3 OK)".into()
                                } else {
                                    "Completado (BLAKE3 OK)".into()
                                },
                                pending_decision: false,
                                is_paused: false,
                                is_active: false,
                            },
                        );
                        if !outbound {
                            let short = peer_id.short_hex();
                            let (tab_id, tab_title, tab_kind, is_ch) = match &scope {
                                ChatScope::Channel(ch) | ChatScope::Group(ch) => (
                                    ch.clone(),
                                    ch.clone(),
                                    if ch == "#Main" { "main" } else { "channel" },
                                    true,
                                ),
                                ChatScope::Private => {
                                    (short.clone(), from_nick.clone(), "private", false)
                                }
                            };
                            if is_ch {
                                ensure_channel_listed(&ui, &tab_id);
                            }
                            ensure_chat_tab(&ui, &tab_id, &tab_title, tab_kind);
                            let is_viewing = match &scope {
                                ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                    ui.get_private_target_id().is_empty()
                                        && ui.get_active_channel().as_str() == ch
                                }
                                ChatScope::Private => ui.get_private_target_id().as_str() == short,
                            };

                            if is_image_file_ext(&summary_name)
                                && let Some(ref path) = saved_path
                            {
                                if is_viewing {
                                    let settings = ui.get_settings();
                                    let ts_str = if settings.show_timestamps {
                                        format_ts_from_ms(now_unix_ms(), settings.short_timestamps)
                                    } else {
                                        String::new()
                                    };
                                    let body = encode_image_body(path, "");
                                    let item = build_chat_item(
                                        0,
                                        persisted_db_id,
                                        "",
                                        &from_nick,
                                        ts_str,
                                        &body,
                                        false,
                                        false,
                                        false,
                                    );
                                    push_chat_item(&ui, item);
                                } else {
                                    increment_tab_unread(&ui, &tab_id, tab_kind);
                                }
                            } else if let Some(ref path) = saved_path {
                                if is_viewing {
                                    system_chat(
                                        &ui,
                                        "Archivo",
                                        format!(
                                            "{from_nick} envió {summary_name} (guardado en {})",
                                            path.display()
                                        ),
                                    );
                                } else {
                                    increment_tab_unread(&ui, &tab_id, tab_kind);
                                }
                            }
                        }
                    }
                    NetEvent::FileTransferFailed {
                        transfer_id,
                        reason,
                    } => {
                        upsert_transfer(
                            &ui,
                            TransferItem {
                                transfer_id: transfer_id as i32,
                                title: format!("Transferencia #{transfer_id}").into(),
                                progress_percent: 0,
                                status_text: reason.into(),
                                pending_decision: false,
                                is_paused: false,
                                is_active: false,
                            },
                        );
                    }
                    NetEvent::DiscoveryWarning(msg) => {
                        system_chat(&ui, "Aviso", msg);
                    }
                }
            });
        }
    });

    if args.minimized || config.general.start_minimized {
        let _ = main_window.hide();
        if let Err(err) = slint::run_event_loop_until_quit() {
            error!(error = %err, "Error en event loop Slint");
            return Err(err.into());
        }
    } else if let Err(err) = main_window.run() {
        error!(error = %err, "El loop de eventos Slint finalizó con error");
        return Err(err.into());
    }

    let _ = rt.block_on(p2p_handle.send_command(NetCommand::Shutdown));
    tray_ctrl.shutdown();
    Ok(())
}

fn main() {
    core::debug_log::install_panic_hook();
    if let Err(err) = run() {
        record_fatal_error(&err);
        eprintln!("Error fatal en LanEco: {err:#}");
        std::process::exit(1);
    }
}
