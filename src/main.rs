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
use core::net::{
    NetCommand, NetEvent, P2pEngine, is_audio_file_ext, is_image_file_ext, list_network_interfaces,
};
use core::protocol::{ChatScope, PeerId, PresenceStatus};
use core::storage::{HistoryStore, StoredMessage};
use platform::audio::{
    SoundEvent, VoicePlayer, format_duration_mm_ss, play_sound_for_event, wav_duration_secs,
};
use platform::tray::{TrayAction, TrayController};
use platform::windows::{
    WinSystemEvent, acquire_profile_mutex, attach_or_alloc_console, cancel_voice_recording,
    copy_text_to_clipboard, enable_drag_drop_by_title, flash_taskbar_by_title, idle_seconds,
    is_firewall_rule_present, is_windows_dark_mode, is_windows_reduced_motion, open_external_url,
    open_local_file, open_native_emoji_picker, register_windows_toast_identity,
    request_firewall_rule_uac, resolve_profile_paths, reveal_in_explorer,
    save_clipboard_image_to_temp, set_windows_startup, shake_window_by_title,
    show_toast_notification, start_system_event_listener, start_voice_recording,
    stop_and_save_voice_recording,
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
const FOLDER_BODY_PREFIX: &str = "[[FOLDER:";
const FILE_BODY_PREFIX: &str = "[[FILE:";
const AUDIO_BODY_PREFIX: &str = "[[AUDIO:";
const QUOTE_BODY_PREFIX: &str = "[[QUOTE:";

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

fn sanitize_token(s: &str, max_chars: usize) -> String {
    let cleaned = s
        .replace(['|', '\r', '\n'], " ")
        .replace("]]", "]")
        .trim()
        .to_string();
    cleaned.chars().take(max_chars).collect()
}

fn count_dir_files(dir: &Path) -> usize {
    let mut stack = vec![dir.to_path_buf()];
    let mut total = 0usize;
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.is_file() {
                total = total.saturating_add(1);
                if total >= 50_000 {
                    return total;
                }
            }
        }
    }
    total
}

fn format_bytes_human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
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

fn encode_folder_body(path: &Path, file_count: usize, name: &str) -> String {
    let p = path.to_string_lossy();
    let safe_name = sanitize_token(name, 160);
    format!("{FOLDER_BODY_PREFIX}{p}|{file_count}|{safe_name}]]")
}

fn parse_folder_body(body: &str) -> Option<(PathBuf, usize, String)> {
    let rest = body.strip_prefix(FOLDER_BODY_PREFIX)?;
    let end_idx = rest.find("]]")?;
    let inner = &rest[..end_idx];
    let mut parts = inner.splitn(3, '|');
    let path_str = parts.next()?;
    let count = parts
        .next()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let name = parts
        .next()
        .map(ToString::to_string)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            Path::new(path_str)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Carpeta".to_string())
        });
    Some((PathBuf::from(path_str), count, name))
}

fn encode_file_body(path: &Path, meta: &str, name: &str) -> String {
    let p = path.to_string_lossy();
    let safe_meta = sanitize_token(meta, 80);
    let safe_name = sanitize_token(name, 160);
    format!("{FILE_BODY_PREFIX}{p}|{safe_meta}|{safe_name}]]")
}

fn parse_file_body(body: &str) -> Option<(PathBuf, String, String)> {
    let rest = body.strip_prefix(FILE_BODY_PREFIX)?;
    let end_idx = rest.find("]]")?;
    let inner = &rest[..end_idx];
    let mut parts = inner.splitn(3, '|');
    let path_str = parts.next()?;
    let meta = parts.next().unwrap_or_default().to_string();
    let name = parts
        .next()
        .map(ToString::to_string)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            Path::new(path_str)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Archivo".to_string())
        });
    Some((PathBuf::from(path_str), meta, name))
}

fn encode_audio_body(path: &Path, duration_secs: u32) -> String {
    let p = path.to_string_lossy();
    format!("{AUDIO_BODY_PREFIX}{p}|{duration_secs}]]")
}

fn parse_audio_body(body: &str) -> Option<(PathBuf, u32)> {
    let rest = body.strip_prefix(AUDIO_BODY_PREFIX)?;
    let end_idx = rest.find("]]")?;
    let inner = &rest[..end_idx];
    let mut parts = inner.splitn(2, '|');
    let path_str = parts.next()?;
    let secs = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    Some((PathBuf::from(path_str), secs))
}

fn encode_quote_prefix(sender: &str, preview: &str, body: &str) -> String {
    let s = sanitize_token(sender, 48);
    let p = sanitize_token(preview, 140);
    format!("{QUOTE_BODY_PREFIX}{s}|{p}]]\n{body}")
}

fn extract_quote_prefix(body: &str) -> (String, String, &str) {
    if let Some(rest) = body.strip_prefix(QUOTE_BODY_PREFIX)
        && let Some(end_idx) = rest.find("]]")
    {
        let header = &rest[..end_idx];
        let clean = rest[end_idx + 2..].trim_start_matches(['\r', '\n']);
        if let Some((snd, prv)) = header.split_once('|') {
            return (snd.trim().to_string(), prv.trim().to_string(), clean);
        }
        return (String::new(), header.trim().to_string(), clean);
    }
    if let Some(rest) = body.strip_prefix("[Cita: ")
        && let Some(end_idx) = rest.find("] ")
    {
        let inner = &rest[..end_idx];
        let clean = &rest[end_idx + 2..];
        if let Some((snd, prv)) = inner.split_once(": ") {
            return (snd.trim().to_string(), prv.trim().to_string(), clean);
        }
        return (String::new(), inner.trim().to_string(), clean);
    }
    if let Some(rest) = body.strip_prefix("[Resp #")
        && let Some(end_idx) = rest.find("] ")
    {
        let num = &rest[..end_idx];
        let clean = &rest[end_idx + 2..];
        return (
            format!("Mensaje #{num}"),
            "Respuesta al mensaje citado".to_string(),
            clean,
        );
    }
    (String::new(), String::new(), body)
}

fn resolve_sender_avatar(
    ui: &MainWindow,
    prof_dir: Option<&Path>,
    sender_id: &str,
    is_own: bool,
) -> (slint::Image, bool) {
    if is_own {
        if ui.get_has_avatar() {
            return (ui.get_avatar_image(), true);
        }
        return (slint::Image::default(), false);
    }
    if !sender_id.is_empty()
        && let Some(peers) = ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
    {
        for i in 0..peers.row_count() {
            if let Some(p) = peers.row_data(i)
                && p.peer_id.as_str() == sender_id
            {
                return (p.avatar, p.has_avatar);
            }
        }
    }
    if let Some(pdir) = prof_dir
        && !sender_id.is_empty()
        && let Some(cached) = find_cached_peer_avatar(pdir, sender_id)
        && let Some(img) = load_slint_image(&cached)
    {
        return (img, true);
    }
    (slint::Image::default(), false)
}

fn refresh_chat_avatars(
    ui: &MainWindow,
    target_short: Option<&str>,
    new_avatar: Option<slint::Image>,
) {
    if let Some(model) = ui
        .get_messages()
        .as_any()
        .downcast_ref::<VecModel<ChatMessageItem>>()
    {
        let has_av = new_avatar.is_some();
        for i in 0..model.row_count() {
            if let Some(mut row) = model.row_data(i) {
                let matches = match target_short {
                    None => row.is_own,
                    Some(short) => !row.is_own && row.sender_id.as_str() == short,
                };
                if matches && !row.is_system {
                    row.has_avatar = has_av;
                    row.avatar = new_avatar.clone().unwrap_or_default();
                    model.set_row_data(i, row);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_chat_item(
    msg_id: i32,
    db_id: i32,
    wire_id: &str,
    sender_id: &str,
    sender: &str,
    timestamp: String,
    body: &str,
    is_system: bool,
    is_own: bool,
    is_edited: bool,
    avatar: slint::Image,
    has_avatar: bool,
    playing_audio_path: &str,
) -> ChatMessageItem {
    let (reply_sender, reply_text, inner_body) = if is_system {
        (String::new(), String::new(), body)
    } else {
        extract_quote_prefix(body)
    };

    if !is_system && let Some((folder_path, count, folder_name)) = parse_folder_body(inner_body) {
        let meta = if count > 0 {
            format!("Carpeta · {count} archivo(s)")
        } else {
            "Carpeta".to_string()
        };
        return ChatMessageItem {
            msg_id,
            db_id,
            wire_id: wire_id.into(),
            sender_id: sender_id.into(),
            sender: sender.into(),
            timestamp: timestamp.into(),
            text: folder_name.into(),
            reply_sender: reply_sender.into(),
            reply_text: reply_text.into(),
            link_url: folder_path.to_string_lossy().as_ref().into(),
            image: slint::Image::default(),
            has_image: false,
            avatar,
            has_avatar,
            has_audio: false,
            audio_duration: "".into(),
            audio_playing: false,
            has_folder: true,
            has_file: false,
            file_meta: meta.into(),
            is_system: false,
            is_own,
            is_edited,
        };
    }

    if !is_system && let Some((audio_path, secs)) = parse_audio_body(inner_body) {
        let path_str = audio_path.to_string_lossy().into_owned();
        let file_name = audio_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Nota de voz".to_string());
        let dur = if secs > 0 {
            format_duration_mm_ss(secs)
        } else if let Some(measured) = wav_duration_secs(&audio_path) {
            format_duration_mm_ss(measured)
        } else {
            "Audio".to_string()
        };
        let is_playing = !playing_audio_path.is_empty() && playing_audio_path == path_str;
        return ChatMessageItem {
            msg_id,
            db_id,
            wire_id: wire_id.into(),
            sender_id: sender_id.into(),
            sender: sender.into(),
            timestamp: timestamp.into(),
            text: file_name.into(),
            reply_sender: reply_sender.into(),
            reply_text: reply_text.into(),
            link_url: path_str.into(),
            image: slint::Image::default(),
            has_image: false,
            avatar,
            has_avatar,
            has_audio: true,
            audio_duration: dur.into(),
            audio_playing: is_playing,
            has_folder: false,
            has_file: false,
            file_meta: "".into(),
            is_system: false,
            is_own,
            is_edited,
        };
    }

    if !is_system && let Some((file_path, meta, file_name)) = parse_file_body(inner_body) {
        return ChatMessageItem {
            msg_id,
            db_id,
            wire_id: wire_id.into(),
            sender_id: sender_id.into(),
            sender: sender.into(),
            timestamp: timestamp.into(),
            text: file_name.into(),
            reply_sender: reply_sender.into(),
            reply_text: reply_text.into(),
            link_url: file_path.to_string_lossy().as_ref().into(),
            image: slint::Image::default(),
            has_image: false,
            avatar,
            has_avatar,
            has_audio: false,
            audio_duration: "".into(),
            audio_playing: false,
            has_folder: false,
            has_file: true,
            file_meta: meta.into(),
            is_system: false,
            is_own,
            is_edited,
        };
    }

    if !is_system && let Some((img_path, caption)) = parse_image_body(inner_body) {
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
            sender_id: sender_id.into(),
            sender: sender.into(),
            timestamp: timestamp.into(),
            text: display_text.into(),
            reply_sender: reply_sender.into(),
            reply_text: reply_text.into(),
            link_url: img_path.to_string_lossy().as_ref().into(),
            image: img_opt.unwrap_or_default(),
            has_image,
            avatar,
            has_avatar,
            has_audio: false,
            audio_duration: "".into(),
            audio_playing: false,
            has_folder: false,
            has_file: false,
            file_meta: "".into(),
            is_system: false,
            is_own,
            is_edited,
        };
    }

    let url = extract_first_url(inner_body);
    ChatMessageItem {
        msg_id,
        db_id,
        wire_id: wire_id.into(),
        sender_id: sender_id.into(),
        sender: sender.into(),
        timestamp: timestamp.into(),
        text: inner_body.into(),
        reply_sender: reply_sender.into(),
        reply_text: reply_text.into(),
        link_url: url.into(),
        image: slint::Image::default(),
        has_image: false,
        avatar,
        has_avatar,
        has_audio: false,
        audio_duration: "".into(),
        audio_playing: false,
        has_folder: false,
        has_file: false,
        file_meta: "".into(),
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

    if targets.is_empty() && !target_short.is_empty() {
        system_chat(
            ui,
            source_label,
            "El contacto seleccionado no está conectado en este momento.".to_string(),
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

    let is_viewing_scope = if !target_short.is_empty() {
        ui.get_private_target_id().as_str() == target_short
    } else {
        ui.get_private_target_id().is_empty() && ui.get_active_channel().as_str() == scope_name
    };

    let (own_av, has_own_av) = resolve_sender_avatar(ui, None, local_short, true);
    let mut batch_files = Vec::new();

    for p in paths {
        let now_ms = now_unix_ms();
        let ts_str = if show_ts {
            format_ts_from_ms(now_ms, short_ts)
        } else {
            String::new()
        };

        let body = if p.is_dir() {
            let folder_name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Carpeta".to_string());
            let file_count = count_dir_files(&p);
            encode_folder_body(&p, file_count, &folder_name)
        } else if p.is_file() && is_image_file_ext(&p.to_string_lossy()) {
            encode_image_body(&p, "")
        } else if p.is_file() && is_audio_file_ext(&p.to_string_lossy()) {
            let secs = wav_duration_secs(&p).unwrap_or(0);
            encode_audio_body(&p, secs)
        } else if p.is_file() {
            let fname = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Archivo".to_string());
            let sz = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            encode_file_body(&p, &format_bytes_human(sz), &fname)
        } else {
            continue;
        };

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
                error!(error = %err, "Error guardando adjunto saliente en historial");
                0
            }
        };

        if is_viewing_scope {
            let item = build_chat_item(
                0,
                db_id,
                "",
                local_short,
                &my_nick,
                ts_str,
                &body,
                false,
                true,
                false,
                own_av.clone(),
                has_own_av,
                "",
            );
            push_chat_item(ui, item);
        }

        if p.is_dir()
            || is_image_file_ext(&p.to_string_lossy())
            || is_audio_file_ext(&p.to_string_lossy())
        {
            for target_peer in &targets {
                let hc = handle.clone();
                let sc = scope.clone();
                let tp = *target_peer;
                let ps = vec![p.clone()];
                rt_handle.spawn(async move {
                    if let Err(err) = hc
                        .send_command(NetCommand::OfferFiles {
                            target_peer: tp,
                            scope: sc,
                            paths: ps,
                        })
                        .await
                    {
                        error!(error = %err, "Error enviando oferta P2P");
                    }
                });
            }
        } else {
            batch_files.push(p);
        }
    }

    if !batch_files.is_empty() && !targets.is_empty() {
        for target_peer in targets {
            let hc = handle.clone();
            let sc = scope.clone();
            let ps = batch_files.clone();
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

fn build_nic_picker_options(
    preferred: Option<&str>,
) -> (Vec<slint::SharedString>, Vec<Option<String>>, i32, String) {
    let mut labels = vec![slint::SharedString::from("Automática (Predeterminada)")];
    let mut raw_names: Vec<Option<String>> = vec![None];
    let mut summary_parts = Vec::new();

    for n in list_network_interfaces()
        .into_iter()
        .filter(|n| !n.is_loopback)
    {
        let tag = if n.is_likely_virtual {
            " [virtual]"
        } else {
            ""
        };
        let label = format!("{} ({}){tag}", n.name, n.ip);
        summary_parts.push(label.clone());
        labels.push(label.into());
        raw_names.push(Some(n.name));
    }

    let mut selected_idx: i32 = 0;
    if let Some(pref) = preferred.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(pos) = raw_names
            .iter()
            .position(|entry| entry.as_deref() == Some(pref))
        {
            selected_idx = pos as i32;
        } else {
            selected_idx = labels.len() as i32;
            labels.push(format!("{pref} (desconectada)").into());
            raw_names.push(Some(pref.to_string()));
        }
    }

    (labels, raw_names, selected_idx, summary_parts.join(", "))
}

fn to_settings_data(
    cfg: &AppConfig,
    downloads_fallback: &std::path::Path,
    preferred_nic_index: i32,
) -> SettingsData {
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
        preferred_nic_index,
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
            MessageLayout::WhatsApp => 4,
            MessageLayout::Telegram => 5,
        },
        accent_index: i32::from(cfg.appearance.accent_index),
        show_avatars_in_chat: cfg.appearance.show_avatars_in_chat,
        message_density: i32::from(cfg.appearance.message_density),
        bubble_radius: i32::from(cfg.appearance.bubble_radius),
        glass_effect: cfg.appearance.glass_effect,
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
            sender_id: "".into(),
            sender: sender.into(),
            timestamp: format_hms_from_ms(now_unix_ms()).into(),
            text: text.into(),
            reply_sender: "".into(),
            reply_text: "".into(),
            link_url: url.into(),
            image: slint::Image::default(),
            has_image: false,
            avatar: slint::Image::default(),
            has_avatar: false,
            has_audio: false,
            audio_duration: "".into(),
            audio_playing: false,
            has_folder: false,
            has_file: false,
            file_meta: "".into(),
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
    prof_dir: Option<&Path>,
    scope_type: &str,
    scope_name: &str,
    playing_audio_path: &str,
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
                    let (av_img, has_av) = if m.is_system {
                        (slint::Image::default(), false)
                    } else {
                        resolve_sender_avatar(ui, prof_dir, &m.sender_peer_id, is_own)
                    };
                    model.push(build_chat_item(
                        0,
                        m.id as i32,
                        &wire_str,
                        &m.sender_peer_id,
                        &m.sender_nick,
                        ts,
                        &m.body,
                        m.is_system,
                        is_own,
                        m.is_edited,
                        av_img,
                        has_av,
                        playing_audio_path,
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
    prof_dir: Option<&Path>,
    playing_audio_path: &str,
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
        load_scope_messages(
            ui,
            hist,
            local_short,
            prof_dir,
            "channel",
            "#Main",
            playing_audio_path,
        );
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

fn update_transfer_progress(
    ui: &MainWindow,
    transfer_id: i32,
    title: String,
    pct: i32,
    outbound: bool,
) {
    let status_text: slint::SharedString = if outbound {
        "Enviando...".into()
    } else {
        "Descargando...".into()
    };
    if let Some(model) = ui
        .get_transfers()
        .as_any()
        .downcast_ref::<VecModel<TransferItem>>()
    {
        for i in 0..model.row_count() {
            if let Some(mut row) = model.row_data(i)
                && row.transfer_id == transfer_id
            {
                row.title = title.into();
                row.progress_percent = pct;
                row.status_text = status_text;
                row.pending_decision = false;
                row.is_paused = false;
                row.is_active = true;
                model.set_row_data(i, row);
                return;
            }
        }
        model.push(TransferItem {
            transfer_id,
            title: title.into(),
            progress_percent: pct,
            status_text,
            saved_path: "".into(),
            is_folder: false,
            pending_decision: false,
            is_paused: false,
            is_active: true,
        });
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

    let (nic_labels, nic_raw_list, init_nic_index, nics_summary) =
        build_nic_picker_options(config.network.preferred_interface.as_deref());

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
    main_window.set_nic_options(ModelRc::new(VecModel::from(nic_labels)));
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
            MessageLayout::WhatsApp => 4,
            MessageLayout::Telegram => 5,
        },
        config.appearance.show_avatars_in_chat,
        i32::from(config.appearance.message_density),
        i32::from(config.appearance.bubble_radius),
        config.appearance.glass_effect,
    );
    main_window.set_settings(to_settings_data(
        &config,
        &paths.downloads_dir,
        init_nic_index,
    ));
    let init_os_dark = is_windows_dark_mode();
    main_window.invoke_set_os_dark_mode(init_os_dark);
    main_window.invoke_set_reduced_motion(is_windows_reduced_motion());
    match config.appearance.theme {
        ThemeMode::Light => main_window.invoke_apply_theme_mode(1),
        ThemeMode::Dark => main_window.invoke_apply_theme_mode(2),
        ThemeMode::System => main_window.invoke_apply_theme_mode(0),
    }

    if config.general.check_firewall_on_startup && !is_firewall_rule_present() {
        main_window.set_show_firewall_banner(true);
    }

    let toast_seq = Arc::new(AtomicUsize::new(0));
    let client_wire_seq = Arc::new(AtomicU64::new((now_unix_ms() << 20).max(1)));
    let voice_player = VoicePlayer::new();
    let playing_audio_path = Arc::new(Mutex::new(String::new()));
    let playing_audio_seq = Arc::new(AtomicUsize::new(0));
    let is_recording = Arc::new(AtomicBool::new(false));
    let recording_started = Arc::new(Mutex::new(None::<Instant>));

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
            let own_av = if main_window.get_has_avatar() {
                Some(main_window.get_avatar_image())
            } else {
                None
            };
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
                let (av_img, has_av) = if m.is_system {
                    (slint::Image::default(), false)
                } else if is_own {
                    (own_av.clone().unwrap_or_default(), own_av.is_some())
                } else if let Some(cached) =
                    find_cached_peer_avatar(&paths.profile_dir, &m.sender_peer_id)
                    && let Some(img) = load_slint_image(&cached)
                {
                    (img, true)
                } else {
                    (slint::Image::default(), false)
                };
                messages_model.push(build_chat_item(
                    0,
                    m.id as i32,
                    &wire_str,
                    &m.sender_peer_id,
                    &m.sender_nick,
                    ts,
                    &m.body,
                    m.is_system,
                    is_own,
                    m.is_edited,
                    av_img,
                    has_av,
                    "",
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
    let nic_raw_names = Arc::new(Mutex::new(nic_raw_list));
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
            let mut last_os_dark = is_windows_dark_mode();
            let mut last_reduced_motion = is_windows_reduced_motion();
            let mut sub_ticks: u32 = 0;
            let mut tick = tokio::time::interval(Duration::from_secs(4));
            loop {
                tick.tick().await;
                sub_ticks = sub_ticks.wrapping_add(1);
                let cur_os_dark = is_windows_dark_mode();
                let cur_reduced_motion = is_windows_reduced_motion();
                let theme_mode = cfg_away
                    .lock()
                    .map(|c| c.appearance.theme)
                    .unwrap_or(ThemeMode::System);
                if cur_os_dark != last_os_dark {
                    last_os_dark = cur_os_dark;
                    if theme_mode == ThemeMode::System {
                        let ui_w = ui_weak_away.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = ui_w.upgrade() {
                                ui.invoke_set_os_dark_mode(cur_os_dark);
                                ui.invoke_apply_theme_mode(0);
                            }
                        });
                    }
                }
                if cur_reduced_motion != last_reduced_motion {
                    last_reduced_motion = cur_reduced_motion;
                    let ui_w = ui_weak_away.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = ui_w.upgrade() {
                            ui.invoke_set_reduced_motion(cur_reduced_motion);
                        }
                    });
                }
                if !sub_ticks.is_multiple_of(3) {
                    continue;
                }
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
                    let is_away = status_away
                        .lock()
                        .map(|s| *s == PresenceStatus::Away)
                        .unwrap_or(false);
                    if is_away {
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
                    ui.set_avatar_image(img.clone());
                    ui.set_has_avatar(true);
                    refresh_chat_avatars(&ui, None, Some(img));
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
                refresh_chat_avatars(&ui, None, None);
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
        main_window.on_reveal_path_clicked(move |path| {
            if let Err(err) = reveal_in_explorer(Path::new(path.as_str())) {
                warn!(path = %path, error = %err, "Error abriendo ubicación en el Explorador");
                if let Some(ui) = ui_weak.upgrade() {
                    system_chat(&ui, "Ubicación", err.to_string());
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
        let prof_dir_join = paths.profile_dir.clone();
        let playing_join = playing_audio_path.clone();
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
                let cur_play = playing_join.lock().map(|g| g.clone()).unwrap_or_default();
                ensure_channel_listed(&ui, &channel);
                ensure_chat_tab(&ui, &channel, &channel, kind);
                reset_tab_unread(&ui, &channel, kind);
                ui.set_private_target_id("".into());
                ui.set_private_target_nick("".into());
                ui.set_active_channel(channel.clone().into());
                ui.set_typing_hint("".into());
                load_scope_messages(
                    &ui,
                    &hist,
                    &local_short_join,
                    Some(&prof_dir_join),
                    "channel",
                    &channel,
                    &cur_play,
                );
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
        let prof_dir_tab = paths.profile_dir.clone();
        let playing_tab = playing_audio_path.clone();
        main_window.on_select_chat_tab_clicked(move |tab_id, kind| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let id_str = tab_id.to_string();
            let kind_str = kind.to_string();
            let cur_play = playing_tab.lock().map(|g| g.clone()).unwrap_or_default();
            ui.set_typing_hint("".into());
            if kind_str == "private" {
                let title = find_tab_title(&ui, &id_str, "private");
                ensure_chat_tab(&ui, &id_str, &title, "private");
                reset_tab_unread(&ui, &id_str, "private");
                ui.set_private_target_id(id_str.clone().into());
                ui.set_private_target_nick(title.into());
                load_scope_messages(
                    &ui,
                    &hist,
                    &local_short_tab,
                    Some(&prof_dir_tab),
                    "private",
                    &id_str,
                    &cur_play,
                );
            } else {
                let ch_kind = if id_str == "#Main" { "main" } else { "channel" };
                ensure_channel_listed(&ui, &id_str);
                ensure_chat_tab(&ui, &id_str, &id_str, ch_kind);
                reset_tab_unread(&ui, &id_str, ch_kind);
                ui.set_private_target_id("".into());
                ui.set_private_target_nick("".into());
                ui.set_active_channel(id_str.clone().into());
                load_scope_messages(
                    &ui,
                    &hist,
                    &local_short_tab,
                    Some(&prof_dir_tab),
                    "channel",
                    &id_str,
                    &cur_play,
                );
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let local_short_leave = identity.peer_id().short_hex();
        let prof_dir_leave = paths.profile_dir.clone();
        let playing_leave = playing_audio_path.clone();
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ts = toast_seq.clone();
        main_window.on_leave_channel_clicked(move |ch| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let cur_play = playing_leave.lock().map(|g| g.clone()).unwrap_or_default();
            leave_channel_and_switch_to_main(
                &ui,
                &hist,
                &local_short_leave,
                Some(&prof_dir_leave),
                &cur_play,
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
        let prof_dir_close = paths.profile_dir.clone();
        let playing_close = playing_audio_path.clone();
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
                let cur_play = playing_close.lock().map(|g| g.clone()).unwrap_or_default();
                leave_channel_and_switch_to_main(
                    &ui,
                    &hist,
                    &local_short_close,
                    Some(&prof_dir_close),
                    &cur_play,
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
                let cur_play = playing_close.lock().map(|g| g.clone()).unwrap_or_default();
                reset_tab_unread(&ui, "#Main", "main");
                ui.set_private_target_id("".into());
                ui.set_private_target_nick("".into());
                ui.set_active_channel("#Main".into());
                ui.set_typing_hint("".into());
                load_scope_messages(
                    &ui,
                    &hist,
                    &local_short_close,
                    Some(&prof_dir_close),
                    "channel",
                    "#Main",
                    &cur_play,
                );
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

                    let (own_av, has_own_av) =
                        resolve_sender_avatar(&ui, None, &local_short_fwd, true);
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
                                    &local_short_fwd,
                                    &my_nick,
                                    ts_str,
                                    &body,
                                    false,
                                    true,
                                    false,
                                    own_av,
                                    has_own_av,
                                    "",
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
                                    &local_short_fwd,
                                    &my_nick,
                                    ts_str,
                                    &fwd_text,
                                    false,
                                    true,
                                    false,
                                    own_av,
                                    has_own_av,
                                    "",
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
                let (own_av, has_own_av) = resolve_sender_avatar(&ui, None, &local_short_fwd, true);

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
                                &local_short_fwd,
                                &my_nick,
                                ts_str,
                                &body,
                                false,
                                true,
                                false,
                                own_av,
                                has_own_av,
                                "",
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
                                &local_short_fwd,
                                &my_nick,
                                ts_str,
                                &fwd_text,
                                false,
                                true,
                                false,
                                own_av,
                                has_own_av,
                                "",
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
        let prof_dir_dm = paths.profile_dir.clone();
        let playing_dm = playing_audio_path.clone();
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
            let cur_play = playing_dm.lock().map(|g| g.clone()).unwrap_or_default();
            ensure_chat_tab(&ui, &id_str, &nick_str, "private");
            reset_tab_unread(&ui, &id_str, "private");
            ui.set_private_target_id(id_str.clone().into());
            ui.set_private_target_nick(nick_str.into());
            ui.set_typing_hint("".into());
            load_scope_messages(
                &ui,
                &hist,
                &local_short_dm,
                Some(&prof_dir_dm),
                "private",
                &id_str,
                &cur_play,
            );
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
        let ui_weak = main_window.as_weak();
        main_window.on_attach_audio_clicked(move |short_id| {
            let Some(files) = rfd::FileDialog::new()
                .add_filter("Audio", &["wav", "mp3", "ogg", "m4a", "flac", "aac"])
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
                    "Audio",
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
        let vp = voice_player.clone();
        let playing_path_arc = playing_audio_path.clone();
        let playing_seq_arc = playing_audio_seq.clone();
        main_window.on_toggle_audio_clicked(move |raw_path| {
            let path_str = raw_path.to_string();
            let path = Path::new(&path_str);
            if !path.is_file() {
                if let Some(ui) = ui_weak.upgrade() {
                    system_chat(
                        &ui,
                        "Audio",
                        "El archivo de audio local ya no existe.".to_string(),
                    );
                }
                return;
            }
            if !path_str.to_ascii_lowercase().ends_with(".wav") {
                if let Err(err) = open_local_file(path)
                    && let Some(ui) = ui_weak.upgrade()
                {
                    system_chat(&ui, "Audio", err.to_string());
                }
                return;
            }

            let my_seq = playing_seq_arc
                .fetch_add(1, Ordering::SeqCst)
                .wrapping_add(1);
            let ui_done = ui_weak.clone();
            let path_done = playing_path_arc.clone();
            let seq_done = playing_seq_arc.clone();
            match vp.toggle_play(path, move || {
                let _ = slint::invoke_from_event_loop(move || {
                    if seq_done.load(Ordering::SeqCst) != my_seq {
                        return;
                    }
                    if let Ok(mut g) = path_done.lock() {
                        g.clear();
                    }
                    if let Some(ui) = ui_done.upgrade()
                        && let Some(model) = ui
                            .get_messages()
                            .as_any()
                            .downcast_ref::<VecModel<ChatMessageItem>>()
                    {
                        for i in 0..model.row_count() {
                            if let Some(mut row) = model.row_data(i)
                                && row.audio_playing
                            {
                                row.audio_playing = false;
                                model.set_row_data(i, row);
                            }
                        }
                    }
                });
            }) {
                Ok(started) => {
                    if let Ok(mut g) = playing_path_arc.lock() {
                        if started {
                            *g = path_str.clone();
                        } else {
                            g.clear();
                        }
                    }
                    if let Some(ui) = ui_weak.upgrade()
                        && let Some(model) = ui
                            .get_messages()
                            .as_any()
                            .downcast_ref::<VecModel<ChatMessageItem>>()
                    {
                        for i in 0..model.row_count() {
                            if let Some(mut row) = model.row_data(i)
                                && row.has_audio
                            {
                                let should_play = started && row.link_url.as_str() == path_str;
                                if row.audio_playing != should_play {
                                    row.audio_playing = should_play;
                                    model.set_row_data(i, row);
                                }
                            }
                        }
                    }
                }
                Err(err) => {
                    warn!(path = %path_str, error = %err, "Error reproduciendo audio WAV");
                    if let Some(ui) = ui_weak.upgrade() {
                        system_chat(&ui, "Audio", err.to_string());
                    }
                }
            }
        });
    }

    let rec_timer = slint::Timer::default();
    {
        let ui_weak = main_window.as_weak();
        let is_rec = is_recording.clone();
        let rec_start = recording_started.clone();
        rec_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(500),
            move || {
                if !is_rec.load(Ordering::SeqCst) {
                    return;
                }
                let secs = rec_start
                    .lock()
                    .ok()
                    .and_then(|g| g.map(|t| t.elapsed().as_secs() as u32))
                    .unwrap_or(0);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_recording_duration(format_duration_mm_ss(secs).into());
                }
            },
        );
    }

    {
        let ui_weak = main_window.as_weak();
        let is_rec = is_recording.clone();
        let rec_start = recording_started.clone();
        let vp = voice_player.clone();
        main_window.on_start_voice_record(move || {
            if is_rec.load(Ordering::SeqCst) {
                return;
            }
            vp.stop();
            match start_voice_recording() {
                Ok(()) => {
                    if let Ok(mut g) = rec_start.lock() {
                        *g = Some(Instant::now());
                    }
                    is_rec.store(true, Ordering::SeqCst);
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.set_recording_duration("0:00".into());
                        ui.set_is_recording(true);
                    }
                }
                Err(err) => {
                    warn!(error = %err, "No se pudo iniciar grabación de voz");
                    if let Some(ui) = ui_weak.upgrade() {
                        system_chat(&ui, "Nota de voz", err.to_string());
                    }
                }
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let is_rec = is_recording.clone();
        let rec_start = recording_started.clone();
        main_window.on_cancel_voice_record(move || {
            is_rec.store(false, Ordering::SeqCst);
            if let Ok(mut g) = rec_start.lock() {
                *g = None;
            }
            cancel_voice_recording();
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_is_recording(false);
                ui.set_recording_duration("0:00".into());
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let dir_arc = peer_directory.clone();
        let cfg_arc = shared_config.clone();
        let hist_arc = history.clone();
        let local_short_rec = identity.peer_id().short_hex();
        let prof_dir_rec = paths.profile_dir.clone();
        let ui_weak = main_window.as_weak();
        let is_rec = is_recording.clone();
        let rec_start = recording_started.clone();
        main_window.on_stop_voice_record(move || {
            is_rec.store(false, Ordering::SeqCst);
            if let Ok(mut g) = rec_start.lock() {
                *g = None;
            }
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_is_recording(false);
                ui.set_recording_duration("0:00".into());
            }
            let dest = prof_dir_rec
                .join("voice_notes")
                .join(format!("nota_voz_{}.wav", now_unix_ms()));
            match stop_and_save_voice_recording(&dest) {
                Ok(()) => {
                    if let Some(ui) = ui_weak.upgrade() {
                        let priv_id = ui.get_private_target_id().to_string();
                        dispatch_outbound_paths(
                            &ui,
                            &dir_arc,
                            &cfg_arc,
                            &hist_arc,
                            &local_short_rec,
                            &h,
                            &rt_h,
                            &priv_id,
                            vec![dest],
                            "Nota de voz",
                        );
                    }
                }
                Err(err) => {
                    warn!(error = %err, "Error guardando nota de voz");
                    if let Some(ui) = ui_weak.upgrade() {
                        system_chat(&ui, "Nota de voz", err.to_string());
                    }
                }
            }
        });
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
        let cfg_open = shared_config.clone();
        let dl_open = paths.downloads_dir.clone();
        let nic_open = nic_raw_names.clone();
        let ui_weak = main_window.as_weak();
        main_window.on_open_settings_requested(move || {
            if let Ok(cfg) = cfg_open.lock() {
                let (labels, raw_list, nic_idx, summary) =
                    build_nic_picker_options(cfg.network.preferred_interface.as_deref());
                if let Ok(mut guard) = nic_open.lock() {
                    *guard = raw_list;
                }
                let (trusted_sum, blocked_sum) = summarize_privacy(&cfg);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_nic_options(ModelRc::new(VecModel::from(labels)));
                    ui.set_available_nics_text(if summary.is_empty() {
                        "Solo loopback".into()
                    } else {
                        summary.into()
                    });
                    ui.set_trusted_peers_summary(trusted_sum.into());
                    ui.set_blocked_peers_summary(blocked_sum.into());
                    ui.set_settings(to_settings_data(&cfg, &dl_open, nic_idx));
                }
            }
        });
    }

    {
        let cfg_save = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let dl_save = paths.downloads_dir.clone();
        let nic_save = nic_raw_names.clone();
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
                cfg.network.preferred_interface = nic_save.lock().ok().and_then(|list| {
                    usize::try_from(s.preferred_nic_index)
                        .ok()
                        .and_then(|idx| list.get(idx).cloned())
                        .flatten()
                });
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
                    4 => MessageLayout::WhatsApp,
                    5 => MessageLayout::Telegram,
                    _ => MessageLayout::Bubbles,
                };
                cfg.appearance.accent_index = s.accent_index.clamp(0, 4) as u8;
                cfg.appearance.show_avatars_in_chat = s.show_avatars_in_chat;
                cfg.appearance.message_density = s.message_density.clamp(0, 2) as u8;
                cfg.appearance.bubble_radius = s.bubble_radius.clamp(0, 2) as u8;
                cfg.appearance.glass_effect = s.glass_effect;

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
                let glass_on = cfg.appearance.glass_effect;
                let os_dark_now = is_windows_dark_mode();
                let theme_idx_save = match cfg.appearance.theme {
                    ThemeMode::System => 0,
                    ThemeMode::Light => 1,
                    ThemeMode::Dark => 2,
                };
                let status_now = st_save
                    .lock()
                    .map(|g| *g)
                    .unwrap_or(PresenceStatus::Available);
                let (nic_labels, raw_list, saved_nic_idx, nic_summary) =
                    build_nic_picker_options(cfg.network.preferred_interface.as_deref());
                if let Ok(mut guard) = nic_save.lock() {
                    *guard = raw_list;
                }
                let saved_settings = to_settings_data(&cfg, &dl_save, saved_nic_idx);

                let mut status_msg = String::new();
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_nic_options(ModelRc::new(VecModel::from(nic_labels)));
                    ui.set_available_nics_text(if nic_summary.is_empty() {
                        "Solo loopback".into()
                    } else {
                        nic_summary.into()
                    });
                    ui.set_settings(saved_settings);
                    ui.set_nickname(new_nick.clone().into());
                    ui.set_chat_font_px(font_px);
                    ui.invoke_set_os_dark_mode(os_dark_now);
                    ui.invoke_apply_theme_mode(theme_idx_save);
                    ui.invoke_apply_appearance(
                        accent_idx,
                        s.layout_index,
                        show_av,
                        density,
                        radius,
                        glass_on,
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
        let prof_dir_send = paths.profile_dir.clone();
        let playing_send = playing_audio_path.clone();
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
                        if let Some((q_sender, q_prev)) = reply_preview.split_once(": ") {
                            encode_quote_prefix(q_sender, q_prev, &text)
                        } else {
                            encode_quote_prefix("", &reply_preview, &text)
                        }
                    } else {
                        text
                    };
                    let (own_av, has_own_av) = resolve_sender_avatar(&ui, None, &local_short, true);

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
                                build_chat_item(
                                    0,
                                    db_id,
                                    &wire_id.to_string(),
                                    &local_short,
                                    &my_nick,
                                    ts_str.to_string(),
                                    &final_text,
                                    false,
                                    true,
                                    false,
                                    own_av,
                                    has_own_av,
                                    "",
                                ),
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
                        build_chat_item(
                            0,
                            db_id,
                            &wire_id.to_string(),
                            &local_short,
                            &my_nick,
                            ts_str.to_string(),
                            &final_text,
                            false,
                            true,
                            false,
                            own_av,
                            has_own_av,
                            "",
                        ),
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
                                let (own_av, has_own_av) =
                                    resolve_sender_avatar(&ui, None, &local_short, true);
                                push_chat_item(
                                    &ui,
                                    build_chat_item(
                                        0,
                                        db_id,
                                        &wire_id.to_string(),
                                        &local_short,
                                        &my_nick,
                                        ts_str.to_string(),
                                        &text,
                                        false,
                                        true,
                                        false,
                                        own_av,
                                        has_own_av,
                                        "",
                                    ),
                                );
                            } else {
                                reset_tab_unread(&ui, &target_short, "private");
                                ui.set_private_target_id(target_short.clone().into());
                                ui.set_private_target_nick(target_nick.into());
                                let cur_play =
                                    playing_send.lock().map(|g| g.clone()).unwrap_or_default();
                                load_scope_messages(
                                    &ui,
                                    &hist,
                                    &local_short,
                                    Some(&prof_dir_send),
                                    "private",
                                    &target_short,
                                    &cur_play,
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
                        let cur_play = playing_send.lock().map(|g| g.clone()).unwrap_or_default();
                        load_scope_messages(
                            &ui,
                            &hist,
                            &local_short,
                            Some(&prof_dir_send),
                            "channel",
                            &channel,
                            &cur_play,
                        );
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::JoinChannel { channel, password })
                                .await;
                        });
                    }
                    IrcCommand::Leave { channel } => {
                        let target_ch = channel.unwrap_or(active_channel);
                        let cur_play = playing_send.lock().map(|g| g.clone()).unwrap_or_default();
                        leave_channel_and_switch_to_main(
                            &ui,
                            &hist,
                            &local_short,
                            Some(&prof_dir_send),
                            &cur_play,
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
                file_count,
                is_folder,
                ref saved_path,
                outbound: false,
                ..
            } = ev
                && let Some(path) = saved_path
            {
                let short = peer_id.short_hex();
                let (scope_type, scope_name) = match scope {
                    ChatScope::Channel(ch) | ChatScope::Group(ch) => ("channel", ch.clone()),
                    ChatScope::Private => ("private", short.clone()),
                };
                let body = if is_folder {
                    encode_folder_body(path, file_count, summary_name)
                } else if is_image_file_ext(summary_name) {
                    encode_image_body(path, "")
                } else if is_audio_file_ext(summary_name) {
                    let secs = wav_duration_secs(path).unwrap_or(0);
                    encode_audio_body(path, secs)
                } else {
                    let sz = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    encode_file_body(path, &format_bytes_human(sz), summary_name)
                };
                match hist_events.insert_message(&StoredMessage {
                    id: 0,
                    scope_type: scope_type.to_string(),
                    scope_name,
                    sender_peer_id: short,
                    sender_nick: from_nick.clone(),
                    body,
                    is_system: false,
                    timestamp_unix_ms: now_unix_ms(),
                    wire_msg_id: 0,
                    is_edited: false,
                }) {
                    Ok(id) => id as i32,
                    Err(err) => {
                        error!(error = %err, "Error guardando archivo recibido en historial");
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
                                row.avatar = loaded.clone().unwrap_or_default();
                                model.set_row_data(i, row);
                                break;
                            }
                        }
                    }
                    refresh_chat_avatars(&ui, Some(&av_short), loaded);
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
                        from_peer,
                        from_nick,
                        channel,
                        text,
                        reply_to_msg_id,
                        timestamp_unix_ms,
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
                            let ts_str = if show_ts {
                                format_ts_from_ms(timestamp_unix_ms, short_ts)
                            } else {
                                String::new()
                            };
                            let display_text = if let Some(rid) = reply_to_msg_id
                                && !text.starts_with(QUOTE_BODY_PREFIX)
                                && !text.starts_with("[Cita: ")
                            {
                                format!("[Resp #{rid}] {text}")
                            } else {
                                text
                            };
                            let short = from_peer.short_hex();
                            let (av_img, has_av) =
                                resolve_sender_avatar(&ui, Some(&prof_dir_ui), &short, false);
                            push_chat_item(
                                &ui,
                                build_chat_item(
                                    msg_id as i32,
                                    persisted_db_id,
                                    &msg_id.to_string(),
                                    &short,
                                    &from_nick,
                                    ts_str,
                                    &display_text,
                                    false,
                                    false,
                                    false,
                                    av_img,
                                    has_av,
                                    "",
                                ),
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
                            let ts_str = if show_ts {
                                format_ts_from_ms(timestamp_unix_ms, short_ts)
                            } else {
                                String::new()
                            };
                            let display_text = if let Some(rid) = reply_to_msg_id
                                && !text.starts_with(QUOTE_BODY_PREFIX)
                                && !text.starts_with("[Cita: ")
                            {
                                format!("[Resp #{rid}] {text}")
                            } else {
                                text
                            };
                            let (av_img, has_av) =
                                resolve_sender_avatar(&ui, Some(&prof_dir_ui), &short, false);
                            push_chat_item(
                                &ui,
                                build_chat_item(
                                    msg_id as i32,
                                    persisted_db_id,
                                    &msg_id.to_string(),
                                    &short,
                                    &from_nick,
                                    ts_str,
                                    &display_text,
                                    false,
                                    false,
                                    false,
                                    av_img,
                                    has_av,
                                    "",
                                ),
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
                        is_folder,
                        auto_accepted,
                    } => {
                        let is_inline_media = auto_accepted
                            && !is_folder
                            && file_count == 1
                            && (is_image_file_ext(&summary_name)
                                || is_audio_file_ext(&summary_name));
                        upsert_transfer(
                            &ui,
                            TransferItem {
                                transfer_id: transfer_id as i32,
                                title: if is_folder || file_count > 1 {
                                    format!("{summary_name} ({file_count} arch.)").into()
                                } else {
                                    summary_name.clone().into()
                                },
                                progress_percent: 0,
                                status_text: format!(
                                    "De {from_nick} · {}{}",
                                    format_bytes_human(total_bytes),
                                    if auto_accepted {
                                        " (Auto-aceptado)"
                                    } else {
                                        ""
                                    }
                                )
                                .into(),
                                saved_path: "".into(),
                                is_folder,
                                pending_decision: !auto_accepted,
                                is_paused: false,
                                is_active: auto_accepted,
                            },
                        );
                        if !is_inline_media {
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
                        update_transfer_progress(&ui, transfer_id as i32, file_name, pct, outbound);
                    }
                    NetEvent::PeerAvatarUpdated { .. } => {}
                    NetEvent::FileTransferCompleted {
                        transfer_id,
                        peer_id,
                        from_nick,
                        scope,
                        summary_name,
                        file_count,
                        is_folder,
                        saved_path,
                        outbound,
                    } => {
                        let saved_path_str = saved_path
                            .as_ref()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_default();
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
                                saved_path: saved_path_str.into(),
                                is_folder,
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

                            if let Some(ref path) = saved_path {
                                if is_viewing {
                                    let settings = ui.get_settings();
                                    let ts_str = if settings.show_timestamps {
                                        format_ts_from_ms(now_unix_ms(), settings.short_timestamps)
                                    } else {
                                        String::new()
                                    };
                                    let body = if is_folder {
                                        encode_folder_body(path, file_count, &summary_name)
                                    } else if is_image_file_ext(&summary_name) {
                                        encode_image_body(path, "")
                                    } else if is_audio_file_ext(&summary_name) {
                                        let secs = wav_duration_secs(path).unwrap_or(0);
                                        encode_audio_body(path, secs)
                                    } else {
                                        let sz =
                                            std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                                        encode_file_body(
                                            path,
                                            &format_bytes_human(sz),
                                            &summary_name,
                                        )
                                    };
                                    let (av_img, has_av) = resolve_sender_avatar(
                                        &ui,
                                        Some(&prof_dir_ui),
                                        &short,
                                        false,
                                    );
                                    let item = build_chat_item(
                                        0,
                                        persisted_db_id,
                                        "",
                                        &short,
                                        &from_nick,
                                        ts_str,
                                        &body,
                                        false,
                                        false,
                                        false,
                                        av_img,
                                        has_av,
                                        "",
                                    );
                                    push_chat_item(&ui, item);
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
                                saved_path: "".into(),
                                is_folder: false,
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
