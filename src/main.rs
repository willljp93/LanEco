#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod core;
mod message_codec;
mod platform;
mod snapshot;

use anyhow::{Context, Result};
use clap::Parser;
use cli::CliArgs;
use core::commands::{
    EMOJI_CATALOG, IrcCommand, ParsedInput, SLASH_COMMANDS, complete_mention_in_draft,
    completion_text_for_usage, extract_active_mention_query, filter_emojis, filter_slash_commands,
    format_help_summary, parse_chat_input, text_mentions_nick,
};
use core::config::{
    AccentSource, AppConfig, AppLanguage, FileConflictPolicy, MediaAutoDownload, MessageLayout,
    MonitorRect, PerformanceProfile, ThemeMode, TimeFormat, TransferAcceptPolicy, TrustedPeerEntry,
    WindowCloseDecision, clamp_pill_position, decide_window_close_action, default_pill_position,
    normalize_channel_name, pill_bounds_for_mode, validate_window_geometry,
};
use core::crypto::{NodeIdentity, TofuDecision, bytes_to_hex, is_peer_trust_strictly_verified};
use core::debug_log::{
    export_debug_log, init_debug_logging, log_startup_banner, record_fatal_error,
};
use core::files::{
    is_dangerous_executable, is_path_contained_in_roots, is_unc_path, sweep_stale_laneco_part_files,
};
use core::markdown::parse_markdown_message;
use core::net::{
    NetCommand, NetEvent, P2pEngine, is_audio_file_ext, is_image_file_ext, list_network_interfaces,
};
use core::protocol::{CAP_REMOTE_DESKTOP, ChatScope, PeerId, PresenceStatus, VoiceSignalKind};
use core::remote::{
    AccelPreference, AdaptiveFeedback, AdaptiveVideoController, ClipboardSyncTracker, CodecCaps,
    CodecPreference, FirstFrameWatchdog, FramePushOutcome, NegotiatedCodec, REMOTE_FLAG_KEYFRAME,
    REMOTE_FLAG_RAW_FALLBACK, REMOTE_FLAG_SW_FALLBACK, RemoteControlPayload,
    RemoteControlPermissions, RemoteControlState, RemoteCursorShape, RemoteDiagInput,
    RemoteDropStats, RemoteElevationReason, RemoteFrameHeader, RemoteInputCoalescer,
    RemoteInputEvent, RemoteQuality, RemoteRequestKind, RemoteSessionController,
    RemoteSessionState, RemoteSourceInfo, RemoteSourceKind, RemoteStatsDetailInput,
    RemoteStopReason, RemoteSystemCombo, StaleFrameSlot, UacRelaunchConfirmState, VideoCodec,
    WatchdogAction, available_manual_codec_options, codec_option_label, explain_codec_negotiation,
    format_codec_probe_summary, format_duration_mmss, format_remote_diagnostics,
    format_remote_stats, format_remote_stats_detailed, format_remote_telemetry_suffix,
    map_canonical_key_to_win32, map_viewer_pointer_to_norm, negotiate_codec, norm_u16_to_f32,
    parse_viewer_mouse_button, verify_full_peer_id_match,
};
use core::storage::{
    DELIVERY_ACKED, DELIVERY_QUEUED, DELIVERY_SENT, HistoryStore, PollRecord, ReactionSummary,
    RemoteAuditEntry, StoredMessage, lookup_reactions,
};
use message_codec::*;
use platform::audio::{
    CallRingtonePlayer, LiveVoicePlayback, SoundEvent, VoicePlayer, format_duration_mm_ss,
    play_sound_for_event, wav_duration_secs,
};
use platform::remote_capture::{
    RemoteCapturePipeline, RemoteDecoderPipeline, detect_local_codec_caps, enumerate_monitors,
    enumerate_windows, is_window_minimized_err, reset_mft_negative_cache, sample_remote_cursor,
};
use platform::remote_input::{InputInjectOutcome, RemoteInputInjector};
use platform::tray::{TrayAction, TrayController, TrayPeerEntry};
use platform::windows::{
    LayeredPillEvent, LiveMicCapture, WinSystemEvent, apply_window_geometry_by_title,
    attach_or_alloc_console, cancel_voice_recording, clipboard_has_image, copy_image_to_clipboard,
    copy_text_to_clipboard, destroy_layered_pill, enable_drag_drop_by_title,
    enumerate_monitor_work_areas, flash_taskbar_by_title, focus_window_by_title,
    get_cursor_screen_pos, get_raw_window_rect_by_title, get_window_placement_by_title,
    hide_layered_pill, idle_seconds, is_current_process_elevated, is_firewall_rule_present,
    is_fullscreen_app_active, is_on_battery_saver, is_ptt_hotkey_pressed, is_windows_24h_time,
    is_windows_dark_mode, is_windows_high_contrast, is_windows_reduced_motion,
    is_windows_remote_session, is_windows_transparency_enabled, local_hour_24,
    local_utc_offset_secs, open_external_url, open_local_file, open_native_emoji_picker,
    parse_hotkey_spec, position_and_round_pill_window, read_clipboard_image_rgba,
    read_clipboard_text, register_windows_toast_identity, relaunch_self_as_admin,
    request_firewall_rule_uac, resolve_profile_paths, reveal_in_explorer,
    save_clipboard_image_to_temp, set_explorer_context_menu,
    set_remote_control_brake_hotkey_active, set_remote_stop_hotkey_active,
    set_window_appearance_by_title, set_window_icon_by_title, set_windows_startup,
    shake_window_by_title, show_fatal_error_dialog, show_layered_pill, show_toast_notification,
    start_system_event_listener, start_voice_recording, stop_and_save_voice_recording,
    system_ram_mb, try_acquire_profile_mutex, update_layered_pill, windows_accent_color_rgb,
};
use rand::Rng;
use rand::rand_core::UnwrapErr;
use rand::rngs::SysRng;
use slint::{
    CloseRequestResponse, ComponentHandle, Image, Model, ModelRc, PhysicalSize, Rgba8Pixel,
    SharedPixelBuffer, VecModel, Weak,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::{debug, error, info, warn};

slint::include_modules!();

#[derive(Clone)]
struct PeerDirEntry {
    peer_id: PeerId,
    ed25519_pubkey: [u8; 32],
    nickname: String,
    capabilities: u32,
    trust: TofuDecision,
}

#[derive(Default)]
struct VoiceCallSession {
    state: i32, // 0=Idle, 1=RingingOut, 2=RingingIn, 3=Active
    call_id: u64,
    target_peer: Option<PeerId>,
    target_short: String,
    target_nick: String,
    scope: Option<ChatScope>,
    started_at: Option<Instant>,
    muted: bool,
    ptt_mode: bool,
    ptt_held: bool,
    seq: u32,
    mic: Option<LiveMicCapture>,
    peer_speaking_until: Option<Instant>,
}

struct RemoteDecodeJob {
    from_peer: PeerId,
    header: RemoteFrameHeader,
    payload: Vec<u8>,
}

struct RemoteDecodeQueue {
    state: Mutex<(VecDeque<RemoteDecodeJob>, bool)>,
    cv: std::sync::Condvar,
}

impl RemoteDecodeQueue {
    fn new() -> Self {
        Self {
            state: Mutex::new((VecDeque::new(), false)),
            cv: std::sync::Condvar::new(),
        }
    }

    fn push(&self, job: RemoteDecodeJob) -> bool {
        let Ok(mut guard) = self.state.lock() else {
            return false;
        };
        let is_kf = (job.header.flags & REMOTE_FLAG_KEYFRAME) != 0;
        if is_kf && guard.0.len() >= 2 {
            // Descartar frames pendientes previos si llega un keyframe para evitar cola obsoleta.
            guard.0.clear();
        } else if !is_kf && guard.0.len() >= 8 {
            return true;
        }
        guard.0.push_back(job);
        self.cv.notify_one();
        false
    }

    fn len(&self) -> usize {
        self.state.lock().map(|g| g.0.len()).unwrap_or(0)
    }

    fn clear(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.0.clear();
        }
    }

    fn pop_blocking(&self) -> Option<RemoteDecodeJob> {
        let mut guard = self.state.lock().ok()?;
        loop {
            if let Some(job) = guard.0.pop_front() {
                return Some(job);
            }
            if guard.1 {
                return None;
            }
            guard = self.cv.wait(guard).ok()?;
        }
    }

    fn shutdown(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.1 = true;
            self.cv.notify_all();
        }
    }
}

const KEYFRAME_REQ_COOLDOWN: Duration = Duration::from_millis(750);

struct RemoteShared {
    ctrl: RemoteSessionController,
    capture_stop: Arc<AtomicBool>,
    capture_quality: Arc<AtomicU8>,
    force_keyframe: Arc<AtomicBool>,
    force_h264_sw: Arc<AtomicBool>,
    first_frame_watchdog: Option<FirstFrameWatchdog>,
    decoder: Arc<Mutex<Option<RemoteDecoderPipeline>>>,
    decode_queue: Arc<RemoteDecodeQueue>,
    decoded_slot: StaleFrameSlot<(Vec<u8>, u32, u32, u32, bool)>,
    ui_frame_pending: Arc<AtomicBool>,
    adaptive: AdaptiveVideoController,
    drops: RemoteDropStats,
    decode_ms_ema: f32,
    decode_warmup_frames: u8,
    last_feedback_sent: Option<Instant>,
    expected_seq: u32,
    rx_frames: u64,
    rx_keyframes: u64,
    decoded_frames: u64,
    decode_none: u64,
    decode_errors: u64,
    last_kf_req: Option<Instant>,
    sources_cache: Vec<RemoteSourceInfo>,
    pending_viewer_caps: Option<CodecCaps>,
    active_peer_id: Option<PeerId>,
    viewer_quality: RemoteQuality,
    viewer_detached: bool,
    show_indicator: bool,
    fps_window_start: Instant,
    fps_window_frames: u32,
    last_fps: u32,
    last_codec: VideoCodec,
    last_enc_hw: bool,
    last_dec_hw: bool,
    last_codec_summary: String,
    probe_summary: String,
    last_stats_text: String,
    last_res_label: String,
    capture_backend: String,
    last_diag_error: String,
    diag_summary: String,
    viewer_weak: Option<Weak<RemoteViewerWindow>>,
    pill_weak: Option<Weak<RemoteSharePill>>,
    tray: Option<TrayController>,
    audit_store: Option<HistoryStore>,
    active_audit_row_id: Option<i64>,
    input_injector: RemoteInputInjector,
    active_share_source: Option<RemoteSourceInfo>,
    active_share_negotiated: Option<NegotiatedCodec>,
    share_seq: Arc<AtomicU32>,
    capture_thread: Option<std::thread::JoinHandle<()>>,
    clipboard_tracker: ClipboardSyncTracker,
    input_coalescer: RemoteInputCoalescer,
    clipboard_auto_sync: bool,
    control_pending: bool,
    last_frame_w: u32,
    last_frame_h: u32,
    last_rtt_ms: u32,
    pending_move_flush: Arc<AtomicBool>,
    viewer_monitor_count: usize,
    viewer_monitor_idx: usize,
    pending_monitor_switch_src: Option<RemoteSourceInfo>,
    uac_confirm: UacRelaunchConfirmState,
}

impl Default for RemoteShared {
    fn default() -> Self {
        Self {
            ctrl: RemoteSessionController::new(),
            capture_stop: Arc::new(AtomicBool::new(true)),
            capture_quality: Arc::new(AtomicU8::new(0)),
            force_keyframe: Arc::new(AtomicBool::new(false)),
            force_h264_sw: Arc::new(AtomicBool::new(false)),
            first_frame_watchdog: None,
            decoder: Arc::new(Mutex::new(None)),
            decode_queue: Arc::new(RemoteDecodeQueue::new()),
            decoded_slot: StaleFrameSlot::default(),
            ui_frame_pending: Arc::new(AtomicBool::new(false)),
            adaptive: AdaptiveVideoController::new(Instant::now()),
            drops: RemoteDropStats::default(),
            decode_ms_ema: 0.0,
            decode_warmup_frames: 0,
            last_feedback_sent: None,
            expected_seq: 0,
            rx_frames: 0,
            rx_keyframes: 0,
            decoded_frames: 0,
            decode_none: 0,
            decode_errors: 0,
            last_kf_req: None,
            sources_cache: Vec::new(),
            pending_viewer_caps: None,
            active_peer_id: None,
            viewer_quality: RemoteQuality::Auto,
            viewer_detached: false,
            show_indicator: true,
            fps_window_start: Instant::now(),
            fps_window_frames: 0,
            last_fps: 0,
            last_codec: VideoCodec::H264,
            last_enc_hw: false,
            last_dec_hw: false,
            last_codec_summary: String::new(),
            probe_summary: String::new(),
            last_stats_text: String::new(),
            last_res_label: String::new(),
            capture_backend: String::new(),
            last_diag_error: String::new(),
            diag_summary: String::new(),
            viewer_weak: None,
            pill_weak: None,
            tray: None,
            audit_store: None,
            active_audit_row_id: None,
            input_injector: RemoteInputInjector::new(),
            active_share_source: None,
            active_share_negotiated: None,
            share_seq: Arc::new(AtomicU32::new(0)),
            capture_thread: None,
            clipboard_tracker: ClipboardSyncTracker::new(),
            input_coalescer: RemoteInputCoalescer::default(),
            clipboard_auto_sync: false,
            control_pending: false,
            last_frame_w: 0,
            last_frame_h: 0,
            last_rtt_ms: 0,
            pending_move_flush: Arc::new(AtomicBool::new(false)),
            viewer_monitor_count: 0,
            viewer_monitor_idx: 0,
            pending_monitor_switch_src: None,
            uac_confirm: UacRelaunchConfirmState::default(),
        }
    }
}

fn should_show_peer_in_online_list(status: PresenceStatus) -> bool {
    status != PresenceStatus::Invisible
}

fn format_remote_blocked_summary(cfg: &AppConfig) -> String {
    if cfg.remote.blocked_peer_ids.is_empty() {
        "Ninguno".to_string()
    } else {
        let short_list: Vec<String> = cfg
            .remote
            .blocked_peer_ids
            .iter()
            .map(|id| id.chars().take(12).collect())
            .collect();
        short_list.join(", ")
    }
}

fn remote_matches_peer_and_session(rs: &RemoteShared, from_peer: PeerId, session_id: u64) -> bool {
    verify_full_peer_id_match(rs.active_peer_id, from_peer)
        && rs.ctrl.active_session_id() == Some(session_id)
}

fn clear_remote_ui_and_hide(ui: &MainWindow, remote: &Arc<Mutex<RemoteShared>>) {
    set_remote_stop_hotkey_active(false);
    set_remote_control_brake_hotkey_active(false);
    let (vw, pw, tray_opt) = if let Ok(mut rs) = remote.lock() {
        rs.input_injector.release_all_pressed();
        rs.input_injector.clear_elevation_state();
        rs.active_share_source = None;
        rs.active_share_negotiated = None;
        rs.clipboard_tracker.reset();
        rs.input_coalescer.clear();
        rs.clipboard_auto_sync = false;
        rs.control_pending = false;
        rs.last_frame_w = 0;
        rs.last_frame_h = 0;
        rs.last_rtt_ms = 0;
        rs.pending_move_flush.store(false, Ordering::Release);
        rs.viewer_monitor_count = 0;
        rs.viewer_monitor_idx = 0;
        rs.pending_monitor_switch_src = None;
        rs.uac_confirm.cancel();
        rs.input_injector.release_all_pressed();
        rs.input_injector.clear_elevation_state();
        rs.input_injector.reset_emergency_brake();
        rs.capture_stop.store(true, Ordering::SeqCst);
        let _ = rs.capture_thread.take();
        rs.force_keyframe.store(false, Ordering::Relaxed);
        rs.force_h264_sw.store(false, Ordering::Relaxed);
        rs.first_frame_watchdog = None;
        if let Ok(mut dec) = rs.decoder.lock() {
            *dec = None;
        }
        rs.decoded_slot = StaleFrameSlot::default();
        rs.ui_frame_pending.store(false, Ordering::Release);
        rs.adaptive = AdaptiveVideoController::new(Instant::now());
        rs.drops = RemoteDropStats::default();
        rs.decode_ms_ema = 0.0;
        rs.decode_warmup_frames = 0;
        rs.last_feedback_sent = None;
        rs.expected_seq = 0;
        rs.last_kf_req = None;
        rs.pending_viewer_caps = None;
        rs.active_peer_id = None;
        rs.viewer_detached = false;
        rs.fps_window_frames = 0;
        rs.last_fps = 0;
        rs.last_enc_hw = false;
        rs.last_dec_hw = false;
        rs.last_codec_summary.clear();
        rs.probe_summary.clear();
        rs.last_stats_text.clear();
        rs.last_res_label.clear();
        rs.capture_backend.clear();
        rs.last_diag_error.clear();
        rs.diag_summary.clear();
        (
            rs.viewer_weak.clone(),
            rs.pill_weak.clone(),
            rs.tray.clone(),
        )
    } else {
        (None, None, None)
    };
    ui.set_remote_active(false);
    ui.set_remote_is_viewing(false);
    ui.set_remote_is_sharing(false);
    ui.set_remote_share_peer("".into());
    ui.set_remote_share_duration("00:00".into());
    ui.set_remote_viewer_detached(false);
    ui.set_remote_viewer_title("".into());
    ui.set_remote_viewer_status("".into());
    ui.set_remote_viewer_stats("".into());
    ui.set_remote_viewer_image(Image::default());
    ui.set_remote_consent_visible(false);
    ui.set_remote_control_consent_visible(false);
    ui.set_remote_control_allow_clipboard(false);
    ui.set_remote_control_active(false);
    ui.set_remote_control_pending(false);
    ui.set_remote_clipboard_allowed(false);
    ui.set_remote_clipboard_auto_sync(false);
    ui.set_remote_input_captured(false);
    ui.set_remote_multi_monitor(false);
    ui.set_remote_monitor_switch_consent_visible(false);
    ui.set_remote_monitor_switch_consent_peer("".into());
    ui.set_remote_monitor_switch_consent_monitor("".into());
    ui.set_remote_control_banner("".into());
    ui.set_remote_uac_blocked(false);
    ui.set_remote_can_relaunch_admin(false);
    ui.set_remote_relaunch_confirm_visible(false);
    ui.set_remote_cursor_x(0.0);
    ui.set_remote_cursor_y(0.0);
    ui.set_remote_cursor_visible(false);
    ui.set_remote_cursor_shape(0);
    ui.set_remote_frame_w(0.0);
    ui.set_remote_frame_h(0.0);
    ui.set_remote_picker_visible(false);
    ui.set_remote_menu_open(false);
    if let Ok(rs) = remote.lock() {
        rs.decode_queue.clear();
    }
    if let Some(w) = vw.and_then(|x| x.upgrade()) {
        w.set_control_active(false);
        w.set_control_pending(false);
        w.set_clipboard_allowed(false);
        w.set_clipboard_auto_sync(false);
        w.set_input_captured(false);
        w.set_multi_monitor(false);
        w.set_control_banner("".into());
        w.set_uac_blocked(false);
        w.set_cursor_x(0.0);
        w.set_cursor_y(0.0);
        w.set_cursor_visible(false);
        w.set_cursor_shape(0);
        w.set_frame_w(0.0);
        w.set_frame_h(0.0);
        if w.get_is_fullscreen() {
            w.set_is_fullscreen(false);
            w.window().set_fullscreen(false);
        }
        let _ = w.hide();
    }
    hide_layered_pill();
    if let Some(p) = pw.and_then(|x| x.upgrade()) {
        p.set_control_active(false);
        let _ = p.hide();
    }
    if let Some(tc) = tray_opt {
        tc.set_remote_sharing(None);
    }
}

#[derive(Default)]
struct TransferIdRegistry {
    next_ui_id: i32,
    ui_to_wire: HashMap<i32, u64>,
    wire_to_ui: HashMap<u64, i32>,
}

impl TransferIdRegistry {
    fn alloc_ephemeral_ui_id(&mut self) -> i32 {
        loop {
            self.next_ui_id = self.next_ui_id.wrapping_add(1);
            if self.next_ui_id <= 0 {
                self.next_ui_id = 1;
            }
            if !self.ui_to_wire.contains_key(&self.next_ui_id) {
                return self.next_ui_id;
            }
        }
    }

    fn register_or_get(&mut self, wire_id: u64) -> i32 {
        if let Some(&ui_id) = self.wire_to_ui.get(&wire_id) {
            return ui_id;
        }
        let ui_id = self.alloc_ephemeral_ui_id();
        self.ui_to_wire.insert(ui_id, wire_id);
        self.wire_to_ui.insert(wire_id, ui_id);
        ui_id
    }

    fn resolve(&self, ui_id: i32) -> Option<u64> {
        self.ui_to_wire.get(&ui_id).copied()
    }

    fn remove_ui(&mut self, ui_id: i32) -> Option<u64> {
        let wire_id = self.ui_to_wire.remove(&ui_id)?;
        self.wire_to_ui.remove(&wire_id);
        Some(wire_id)
    }
}

fn stop_remote_session_clean(
    ui: &MainWindow,
    remote: &Arc<Mutex<RemoteShared>>,
    p2p: &core::net::P2pHandle,
    rt: &tokio::runtime::Handle,
    reason: RemoteStopReason,
    notify_peer: bool,
) {
    let info = if let Ok(mut rs) = remote.lock() {
        let peer_opt = rs.active_peer_id;
        let audit_row_id = rs.active_audit_row_id.take();
        let audit_store = rs.audit_store.clone();
        let stopped = rs.ctrl.stop(reason.clone(), Instant::now());
        stopped.map(|(sid, short, secs)| (sid, short, secs, peer_opt, audit_row_id, audit_store))
    } else {
        None
    };
    clear_remote_ui_and_hide(ui, remote);
    reset_mft_negative_cache();
    if let Some((sid, _short, secs, peer_opt, audit_row_id, audit_store)) = info {
        if let (Some(row_id), Some(store)) = (audit_row_id, audit_store) {
            if let Err(err) =
                store.finish_remote_session(row_id, now_unix_ms(), secs, reason.chat_label())
            {
                warn!(error = %err, "No se pudo cerrar el registro de auditoría remota");
            }
            sync_remote_audit_to_ui(ui, &store);
        }
        let hc_auth = p2p.clone();
        rt.spawn(async move {
            let _ = hc_auth
                .send_command(NetCommand::SetAuthorizedRemoteInput(None))
                .await;
            let _ = hc_auth
                .send_command(NetCommand::SetAuthorizedRemoteSession(None))
                .await;
        });
        if notify_peer && let Some(tp) = peer_opt {
            let hc = p2p.clone();
            let reason_txt = reason.chat_label().to_string();
            rt.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::SendRemoteControl {
                        target_peer: tp,
                        payload: RemoteControlPayload::Stop {
                            session_id: sid,
                            reason: reason_txt,
                        },
                    })
                    .await;
            });
        }
        let dur_note = if secs > 0 {
            format!(" ({})", format_duration_mmss(secs))
        } else {
            String::new()
        };
        info!(
            session_id = sid,
            duration_secs = secs,
            reason = %reason.chat_label(),
            notify_peer,
            "Sesión remota finalizada"
        );
        system_chat(
            ui,
            "Asistencia remota",
            format!("Sesión {}{dur_note}.", reason.chat_label()),
        );
    }
}

fn revoke_remote_control_clean(
    ui: &MainWindow,
    remote: &Arc<Mutex<RemoteShared>>,
    p2p: &core::net::P2pHandle,
    rt: &tokio::runtime::Handle,
    reason_text: &str,
) {
    set_remote_control_brake_hotkey_active(false);
    let rev_res = match remote.lock() {
        Ok(mut rs) => {
            rs.input_injector.release_all_pressed();
            rs.input_injector.clear_elevation_state();
            rs.input_injector.reset_emergency_brake();
            rs.clipboard_tracker.reset();
            rs.input_coalescer.clear();
            rs.clipboard_auto_sync = false;
            rs.control_pending = false;
            let had_control_or_pending = !matches!(
                rs.ctrl.control_state(),
                None | Some(RemoteControlState::None)
            );
            let sid_opt = rs.ctrl.active_session_id();
            let tp_opt = rs.active_peer_id;
            let revoked = sid_opt.and_then(|sid| rs.ctrl.revoke_control(sid));
            let ok = !had_control_or_pending || revoked.is_some();
            if ok {
                info!(
                    session_id = ?sid_opt,
                    reason = %reason_text,
                    "Control remoto revocado en controlador de sesión"
                );
                Ok((
                    sid_opt.zip(tp_opt).filter(|_| revoked.is_some()),
                    rs.viewer_weak.clone(),
                    rs.pill_weak.clone(),
                ))
            } else {
                Err("No se pudo revocar el control en la sesión activa.")
            }
        }
        Err(_) => Err("No se pudo bloquear el estado remoto para revocar el control."),
    };
    let (info, vw, pw) = match rev_res {
        Ok(res) => res,
        Err(msg) => {
            // Revocación atómica: si falla, NO mostrar «Solo ver» ni ocultar la advertencia.
            error!(reason = %msg, "Revocación de control remoto fallida; manteniendo estado de alerta");
            ui.set_remote_control_banner(
                "No se pudo confirmar la revocación del control. Pulsa Desconectar o Ctrl+Alt+Fin."
                    .into(),
            );
            if let Ok(rs) = remote.lock()
                && let Some(w) = rs.viewer_weak.clone().and_then(|x| x.upgrade())
            {
                w.set_control_banner(
                    "No se pudo confirmar la revocación del control. Pulsa Desconectar o Ctrl+Alt+Fin."
                        .into(),
                );
            }
            system_chat(
                ui,
                "Asistencia remota",
                format!("No se pudo revocar el control: {msg}"),
            );
            return;
        }
    };
    ui.set_remote_control_consent_visible(false);
    ui.set_remote_control_allow_clipboard(false);
    ui.set_remote_control_active(false);
    ui.set_remote_control_pending(false);
    ui.set_remote_clipboard_allowed(false);
    ui.set_remote_clipboard_auto_sync(false);
    ui.set_remote_input_captured(false);
    ui.set_remote_control_banner("".into());
    ui.set_remote_uac_blocked(false);
    ui.set_remote_can_relaunch_admin(false);
    ui.set_remote_relaunch_confirm_visible(false);
    if let Some(w) = vw.and_then(|x| x.upgrade()) {
        w.set_control_active(false);
        w.set_control_pending(false);
        w.set_clipboard_allowed(false);
        w.set_clipboard_auto_sync(false);
        w.set_input_captured(false);
        w.set_control_banner("".into());
        w.set_uac_blocked(false);
    }
    if let Some(p) = pw.and_then(|x| x.upgrade()) {
        p.set_control_active(false);
    }
    if ui.get_remote_is_sharing() && ui.get_remote_active() {
        let pill_peer = ui.get_remote_share_peer().to_string();
        let dur = ui.get_remote_share_duration().to_string();
        let pill_dark = match ui.get_settings().theme_index {
            2 => true,
            1 => false,
            _ => is_windows_dark_mode(),
        };
        update_layered_pill(&pill_peer, &dur, pill_dark, false);
    }
    if let Some((sid, tp)) = info {
        let hc = p2p.clone();
        let reason = reason_text.to_string();
        rt.spawn(async move {
            let _ = hc
                .send_command(NetCommand::FlushRemoteInput {
                    target_peer: tp,
                    session_id: sid,
                })
                .await;
            if let Err(err) = hc
                .send_command(NetCommand::SetAuthorizedRemoteInput(None))
                .await
            {
                warn!(error = %err, "No se pudo cerrar la puerta de entrada remota al revocar");
            }
            let _ = hc
                .send_command(NetCommand::SendRemoteControl {
                    target_peer: tp,
                    payload: RemoteControlPayload::ControlRevoke {
                        session_id: sid,
                        reason,
                    },
                })
                .await;
        });
        system_chat(
            ui,
            "Asistencia remota",
            format!("Control remoto detenido ({reason_text}). La sesión continúa en Solo ver."),
        );
    }
}

fn send_remote_input_events(
    remote: &Arc<Mutex<RemoteShared>>,
    p2p: &core::net::P2pHandle,
    rt: &tokio::runtime::Handle,
    events: impl IntoIterator<Item = RemoteInputEvent>,
) {
    let now = Instant::now();
    let batch = remote.lock().ok().and_then(|mut rs| {
        if !matches!(rs.ctrl.state(), RemoteSessionState::ActiveViewing { .. })
            || !rs.ctrl.active_permissions().allow_input
        {
            return None;
        }
        let sid = rs.ctrl.active_session_id()?;
        let tp = rs.active_peer_id?;
        for ev in events {
            rs.input_coalescer.push_timed(ev, now);
        }
        let out = rs.input_coalescer.take_batch_timed(now);
        rs.pending_move_flush
            .store(rs.input_coalescer.has_pending_move(), Ordering::Release);
        out.map(|(seq, batch_events)| (sid, tp, seq, batch_events))
    });
    if let Some((sid, tp, seq, batch_events)) = batch {
        let hc = p2p.clone();
        rt.spawn(async move {
            let _ = hc
                .send_command(NetCommand::SendRemoteInput {
                    target_peer: tp,
                    session_id: sid,
                    seq,
                    events: batch_events,
                })
                .await;
        });
    }
}

fn send_remote_release_all(
    remote: &Arc<Mutex<RemoteShared>>,
    p2p: &core::net::P2pHandle,
    rt: &tokio::runtime::Handle,
) {
    let now = Instant::now();
    let info = remote.lock().ok().and_then(|mut rs| {
        rs.input_coalescer.clear();
        rs.pending_move_flush.store(false, Ordering::Release);
        if !matches!(rs.ctrl.state(), RemoteSessionState::ActiveViewing { .. })
            || !rs.ctrl.active_permissions().allow_input
        {
            return None;
        }
        let sid = rs.ctrl.active_session_id()?;
        let tp = rs.active_peer_id?;
        rs.input_coalescer
            .push_timed(RemoteInputEvent::ReleaseAll, now);
        let (seq, batch_events) = rs.input_coalescer.take_batch_timed(now)?;
        Some((sid, tp, seq, batch_events))
    });
    if let Some((sid, tp, seq, batch_events)) = info {
        let hc = p2p.clone();
        rt.spawn(async move {
            let _ = hc
                .send_command(NetCommand::FlushRemoteInput {
                    target_peer: tp,
                    session_id: sid,
                })
                .await;
            let _ = hc
                .send_command(NetCommand::SendRemoteInput {
                    target_peer: tp,
                    session_id: sid,
                    seq,
                    events: batch_events,
                })
                .await;
        });
    }
}

fn send_remote_clipboard_if_changed(
    ui: &MainWindow,
    remote: &Arc<Mutex<RemoteShared>>,
    p2p: &core::net::P2pHandle,
    rt: &tokio::runtime::Handle,
    manual: bool,
) {
    let allowed = remote
        .lock()
        .ok()
        .is_some_and(|rs| rs.ctrl.active_permissions().allow_clipboard);
    if !allowed {
        if manual {
            info!("Envío manual de portapapeles remoto bloqueado: sin permiso activo");
            system_chat(
                ui,
                "Asistencia remota",
                "El portapapeles compartido no está habilitado en esta sesión.".to_string(),
            );
        }
        return;
    }
    let text_opt = read_clipboard_text().ok().filter(|t| !t.trim().is_empty());
    if let Some(text) = text_opt {
        let send_info = remote.lock().ok().and_then(|mut rs| {
            if !rs.ctrl.active_permissions().allow_clipboard {
                return None;
            }
            let sid = rs.ctrl.active_session_id()?;
            let tp = rs.active_peer_id?;
            match rs.clipboard_tracker.prepare_outgoing(&text) {
                Ok(Some(clean)) => Some(Ok((sid, tp, clean))),
                Ok(None) => None,
                Err(msg) => Some(Err(msg)),
            }
        });
        match send_info {
            Some(Ok((sid, tp, clean))) => {
                let bytes = clean.len();
                let hc = p2p.clone();
                rt.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::SendRemoteControl {
                            target_peer: tp,
                            payload: RemoteControlPayload::ClipboardSync {
                                session_id: sid,
                                text: clean,
                            },
                        })
                        .await;
                });
                info!(
                    session_id = sid,
                    peer = %tp.short_hex(),
                    bytes,
                    manual,
                    "Portapapeles de texto sincronizado al equipo remoto"
                );
                if manual {
                    system_chat(
                        ui,
                        "Asistencia remota",
                        "Portapapeles de texto enviado al equipo remoto.".to_string(),
                    );
                }
            }
            Some(Err(msg)) if manual => {
                warn!(
                    err = msg,
                    "No se pudo preparar portapapeles de texto remoto"
                );
                system_chat(ui, "Asistencia remota", msg.to_string());
            }
            Some(Err(_)) | None => {}
        }
        return;
    }

    match read_clipboard_image_rgba() {
        Ok(img) => {
            let send_img = remote.lock().ok().and_then(|mut rs| {
                if !rs.ctrl.active_permissions().allow_clipboard {
                    return None;
                }
                let sid = rs.ctrl.active_session_id()?;
                let tp = rs.active_peer_id?;
                match rs
                    .clipboard_tracker
                    .prepare_outgoing_image(img.width, img.height, &img.rgba)
                {
                    Ok(Some((w, h, rle_rgba))) => Some(Ok((sid, tp, w, h, rle_rgba))),
                    Ok(None) => None,
                    Err(msg) => Some(Err(msg)),
                }
            });
            match send_img {
                Some(Ok((sid, tp, width, height, rle_rgba))) => {
                    let wire_bytes = rle_rgba.len();
                    let hc = p2p.clone();
                    rt.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::SendRemoteControl {
                                target_peer: tp,
                                payload: RemoteControlPayload::ClipboardImageSync {
                                    session_id: sid,
                                    width,
                                    height,
                                    rle_rgba,
                                },
                            })
                            .await;
                    });
                    info!(
                        session_id = sid,
                        peer = %tp.short_hex(),
                        width,
                        height,
                        wire_bytes,
                        manual,
                        "Imagen del portapapeles sincronizada al equipo remoto"
                    );
                    if manual {
                        system_chat(
                            ui,
                            "Asistencia remota",
                            format!(
                                "Imagen del portapapeles ({width}x{height}) enviada al equipo remoto."
                            ),
                        );
                    }
                }
                Some(Err(msg)) if manual => {
                    warn!(err = %msg, "No se pudo preparar imagen del portapapeles remoto");
                    system_chat(ui, "Asistencia remota", msg);
                }
                Some(Err(_)) | None => {}
            }
        }
        Err(err) => {
            if manual {
                warn!(error = %err, "Portapapeles local sin texto ni imagen para envío remoto");
                system_chat(
                    ui,
                    "Asistencia remota",
                    format!("No hay texto ni imagen válidos en el portapapeles local: {err}"),
                );
            }
        }
    }
}

fn handle_remote_request_control(
    ui: &MainWindow,
    remote: &Arc<Mutex<RemoteShared>>,
    p2p: &core::net::P2pHandle,
    rt: &tokio::runtime::Handle,
) {
    let req = remote.lock().ok().and_then(|mut rs| {
        let sid = rs.ctrl.active_session_id()?;
        let tp = rs.active_peer_id?;
        match rs.ctrl.request_control(sid, true, Instant::now()) {
            Ok(()) => {
                rs.control_pending = true;
                Some(Ok((sid, tp, rs.viewer_weak.clone())))
            }
            Err(e) => Some(Err(e)),
        }
    });
    match req {
        Some(Ok((sid, tp, vw))) => {
            ui.set_remote_control_pending(true);
            if let Some(w) = vw.and_then(|x| x.upgrade()) {
                w.set_control_pending(true);
            }
            info!(
                session_id = sid,
                peer = %tp.short_hex(),
                "Solicitud de control remoto enviada desde el visor"
            );
            let hc = p2p.clone();
            rt.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::SendRemoteControl {
                        target_peer: tp,
                        payload: RemoteControlPayload::ControlRequest {
                            session_id: sid,
                            want_clipboard: true,
                        },
                    })
                    .await;
            });
            system_chat(
                ui,
                "Asistencia remota",
                "Solicitud de control remoto enviada. Esperando aceptación...".to_string(),
            );
        }
        Some(Err(e)) => {
            warn!(err = %e, "No se pudo solicitar control remoto");
            system_chat(ui, "Asistencia remota", e);
        }
        None => {}
    }
}

fn handle_remote_switch_monitor(
    remote: &Arc<Mutex<RemoteShared>>,
    p2p: &core::net::P2pHandle,
    rt: &tokio::runtime::Handle,
) {
    let req = remote.lock().ok().and_then(|mut rs| {
        if !matches!(rs.ctrl.state(), RemoteSessionState::ActiveViewing { .. })
            || rs.viewer_monitor_count < 2
        {
            return None;
        }
        let sid = rs.ctrl.active_session_id()?;
        let tp = rs.active_peer_id?;
        rs.viewer_monitor_idx = (rs.viewer_monitor_idx + 1) % rs.viewer_monitor_count;
        let next_idx = rs.viewer_monitor_idx;
        Some((sid, tp, format!("mon:{next_idx}")))
    });
    if let Some((sid, tp, source_id)) = req {
        let hc = p2p.clone();
        rt.spawn(async move {
            let _ = hc
                .send_command(NetCommand::SendRemoteControl {
                    target_peer: tp,
                    payload: RemoteControlPayload::SwitchMonitorRequest {
                        session_id: sid,
                        source_id,
                    },
                })
                .await;
        });
    }
}

struct RemotePointerCtx<'a> {
    ui: &'a MainWindow,
    remote: &'a Arc<Mutex<RemoteShared>>,
    p2p: &'a core::net::P2pHandle,
    rt: &'a tokio::runtime::Handle,
    px: f32,
    py: f32,
    view_w: f32,
    view_h: f32,
}

fn handle_remote_pointer_moved(ctx: RemotePointerCtx<'_>) {
    let fit_mode = ctx.ui.get_remote_viewer_fit();
    let norm = ctx.remote.lock().ok().and_then(|rs| {
        if !matches!(rs.ctrl.state(), RemoteSessionState::ActiveViewing { .. })
            || !rs.ctrl.active_permissions().allow_input
        {
            return None;
        }
        map_viewer_pointer_to_norm(
            ctx.px,
            ctx.py,
            ctx.view_w,
            ctx.view_h,
            rs.last_frame_w as f32,
            rs.last_frame_h as f32,
            fit_mode,
        )
    });
    if let Some((x_norm, y_norm)) = norm {
        send_remote_input_events(
            ctx.remote,
            ctx.p2p,
            ctx.rt,
            [RemoteInputEvent::MouseMove { x_norm, y_norm }],
        );
    }
}

fn handle_remote_pointer_button(ctx: RemotePointerCtx<'_>, btn_name: &str, pressed: bool) {
    let Some(button) = parse_viewer_mouse_button(btn_name) else {
        return;
    };
    let fit_mode = ctx.ui.get_remote_viewer_fit();
    let norm = ctx.remote.lock().ok().and_then(|rs| {
        if !matches!(rs.ctrl.state(), RemoteSessionState::ActiveViewing { .. })
            || !rs.ctrl.active_permissions().allow_input
        {
            return None;
        }
        map_viewer_pointer_to_norm(
            ctx.px,
            ctx.py,
            ctx.view_w,
            ctx.view_h,
            rs.last_frame_w as f32,
            rs.last_frame_h as f32,
            fit_mode,
        )
    });
    if let Some((x_norm, y_norm)) = norm {
        send_remote_input_events(
            ctx.remote,
            ctx.p2p,
            ctx.rt,
            [RemoteInputEvent::MouseButton {
                button,
                pressed,
                x_norm,
                y_norm,
            }],
        );
    }
}

fn handle_remote_pointer_wheel(
    remote: &Arc<Mutex<RemoteShared>>,
    p2p: &core::net::P2pHandle,
    rt: &tokio::runtime::Handle,
    dx: f32,
    dy: f32,
) {
    let scale = |v: f32| -> i16 {
        if !v.is_finite() || v == 0.0 {
            return 0;
        }
        let scaled = (v * 3.0).round().clamp(-32000.0, 32000.0) as i16;
        if scaled == 0 {
            if v > 0.0 { 120 } else { -120 }
        } else {
            scaled
        }
    };
    let delta_x = scale(dx);
    let delta_y = scale(dy);
    if delta_x == 0 && delta_y == 0 {
        return;
    }
    send_remote_input_events(
        remote,
        p2p,
        rt,
        [RemoteInputEvent::MouseWheel { delta_x, delta_y }],
    );
}

fn handle_remote_key_event(
    remote: &Arc<Mutex<RemoteShared>>,
    p2p: &core::net::P2pHandle,
    rt: &tokio::runtime::Handle,
    code: &str,
    pressed: bool,
) {
    let Some((scancode, virtual_key, extended)) = map_canonical_key_to_win32(code) else {
        return;
    };
    send_remote_input_events(
        remote,
        p2p,
        rt,
        [RemoteInputEvent::Key {
            scancode,
            virtual_key,
            extended,
            pressed,
        }],
    );
}

fn handle_remote_send_combo(
    remote: &Arc<Mutex<RemoteShared>>,
    p2p: &core::net::P2pHandle,
    rt: &tokio::runtime::Handle,
    combo_id: &str,
) {
    let Some(combo) = RemoteSystemCombo::from_id(combo_id) else {
        return;
    };
    debug!(combo = combo.label(), "Enviando combinación rápida remota");
    send_remote_input_events(remote, p2p, rt, combo.to_events());
}

fn set_remote_uac_state_both(
    ui: &MainWindow,
    remote: &Arc<Mutex<RemoteShared>>,
    active: bool,
    allow_relaunch: bool,
    banner: &str,
) {
    let confirm_pending = if let Ok(mut rs) = remote.lock() {
        if !active || !allow_relaunch {
            rs.uac_confirm.cancel();
        }
        rs.uac_confirm.is_pending()
    } else {
        false
    };
    ui.set_remote_uac_blocked(active);
    ui.set_remote_can_relaunch_admin(active && allow_relaunch);
    ui.set_remote_relaunch_confirm_visible(active && allow_relaunch && confirm_pending);
    ui.set_remote_control_banner(banner.into());
    if let Some(w) = remote
        .lock()
        .ok()
        .and_then(|rs| rs.viewer_weak.clone())
        .and_then(|x| x.upgrade())
    {
        w.set_uac_blocked(active);
        w.set_control_banner(banner.into());
    }
}

fn build_remote_sources_cache() -> Vec<RemoteSourceInfo> {
    let mut out = enumerate_monitors();
    out.extend(enumerate_windows());
    out
}

const PILL_WINDOW_TITLE: &str = "Compartiendo pantalla";

fn clean_remote_source_title(raw: &str, width: u32, height: u32, is_window: bool) -> String {
    let mut s = raw.trim();
    let res_suffix = format!(" · {width}x{height}");
    if let Some(stripped) = s.strip_suffix(&res_suffix) {
        s = stripped.trim();
    }
    if is_window {
        if let Some(stripped) = s.strip_prefix("Ventana:") {
            s = stripped.trim();
        }
    } else if let Some(stripped) = s.strip_suffix("(Principal)") {
        s = stripped.trim();
    }
    if s.is_empty() {
        raw.trim().to_string()
    } else {
        s.to_string()
    }
}

fn avatar_initials(nick: &str) -> String {
    let parts: Vec<&str> = nick
        .split(|c: char| c.is_whitespace() || c == '_' || c == '-')
        .filter(|p| !p.is_empty())
        .collect();
    let mut out = String::new();
    if parts.len() >= 2 {
        for p in parts.iter().take(2) {
            if let Some(ch) = p.chars().next() {
                for up in ch.to_uppercase() {
                    out.push(up);
                }
            }
        }
    } else if let Some(p) = parts.first() {
        for ch in p.chars().take(2) {
            for up in ch.to_uppercase() {
                out.push(up);
            }
        }
    }
    if out.is_empty() { "?".to_string() } else { out }
}

fn primary_work_area() -> MonitorRect {
    enumerate_monitor_work_areas()
        .into_iter()
        .next()
        .unwrap_or(MonitorRect {
            left: 0,
            top: 0,
            right: 1366,
            bottom: 728,
        })
}

fn work_area_for_point(x: i32, y: i32) -> MonitorRect {
    let mons = enumerate_monitor_work_areas();
    mons.iter()
        .copied()
        .find(|m| x >= m.left && x < m.right && y >= m.top && y < m.bottom)
        .or_else(|| mons.into_iter().next())
        .unwrap_or(MonitorRect {
            left: 0,
            top: 0,
            right: 1366,
            bottom: 728,
        })
}

fn apply_pill_bounds_at(x: Option<i32>, y: Option<i32>, minimized: bool) -> (i32, i32, u32, u32) {
    let (w, h) = pill_bounds_for_mode(minimized);
    let (px, py) = match (x, y) {
        (Some(sx), Some(sy)) => {
            let work = work_area_for_point(sx, sy);
            clamp_pill_position(sx, sy, w, h, work)
        }
        _ => default_pill_position(w, h, primary_work_area()),
    };
    position_and_round_pill_window(PILL_WINDOW_TITLE, px, py, w, h, h / 2);
    (px, py, w, h)
}

fn sync_detached_viewer_appearance(remote: &Arc<Mutex<RemoteShared>>, mat: u8, is_dark: bool) {
    let vw = remote
        .lock()
        .ok()
        .and_then(|rs| rs.viewer_weak.clone())
        .and_then(|w| w.upgrade());
    let Some(w) = vw else {
        return;
    };
    let raw_title = w.get_viewer_title().to_string();
    let hwnd_title = if raw_title.is_empty() {
        "LanEco — Visor remoto".to_string()
    } else {
        raw_title
    };
    let rep = set_window_appearance_by_title(&hwnd_title, mat, is_dark, true);
    w.set_backdrop_applied(rep.effective_material > 0);
}

fn collect_online_tray_peers(ui: &MainWindow) -> Vec<TrayPeerEntry> {
    let peers = ui.get_peers();
    let Some(model) = peers.as_any().downcast_ref::<VecModel<PeerItem>>() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(model.row_count());
    for i in 0..model.row_count() {
        if let Some(row) = model.row_data(i) {
            out.push(TrayPeerEntry {
                peer_id: row.peer_id.to_string(),
                nickname: row.nickname.to_string(),
            });
        }
    }
    out
}

const EXPLORER_IPC_FILE: &str = "instance.ipc";

struct InstanceIpcGuard {
    path: PathBuf,
}

impl Drop for InstanceIpcGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[derive(Default)]
struct ExplorerQueueState {
    pending_paths: Vec<PathBuf>,
    debounce_seq: u64,
    selected_ids: HashSet<String>,
}

fn generate_ipc_token() -> String {
    let mut bytes = [0u8; 16];
    UnwrapErr(SysRng).fill_bytes(&mut bytes);
    bytes_to_hex(&bytes)
}

fn format_explorer_summary(paths: &[PathBuf]) -> String {
    if paths.is_empty() {
        return String::new();
    }
    let name_of = |p: &Path| -> String {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| p.to_string_lossy().into_owned())
    };
    if paths.len() == 1 {
        let p = &paths[0];
        let kind = if p.is_dir() { "Carpeta" } else { "Archivo" };
        let label = name_of(p);
        return format!("{kind}: {label}");
    }
    let first = name_of(&paths[0]);
    format!("{} elementos listos para enviar ({first}, …)", paths.len())
}

fn enqueue_explorer_paths(target: &mut Vec<PathBuf>, incoming: Vec<PathBuf>) -> usize {
    let mut seen: HashSet<String> = target
        .iter()
        .map(|p| p.to_string_lossy().to_lowercase())
        .collect();
    let mut added = 0;
    for path in incoming {
        let raw = path.to_string_lossy();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = trimmed.to_lowercase();
        if seen.insert(key) {
            target.push(PathBuf::from(trimmed));
            added += 1;
        }
    }
    added
}

fn write_ipc_descriptor(path: &Path, port: u16, token: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(path, format!("{port}\n{token}\n"))
}

fn read_ipc_descriptor(path: &Path) -> Option<(u16, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let port = lines.next()?.trim().parse::<u16>().ok()?;
    let token = lines.next()?.trim().to_string();
    if token.is_empty() {
        None
    } else {
        Some((port, token))
    }
}

fn try_send_ipc_once(ipc_path: &Path, paths: &[PathBuf]) -> bool {
    let Some((port, token)) = read_ipc_descriptor(ipc_path) else {
        return false;
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(600)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    if paths.is_empty() {
        if writeln!(stream, "{token}\tFOCUS").is_err() {
            return false;
        }
    } else {
        for p in paths {
            let clean = p
                .to_string_lossy()
                .replace(['\r', '\n', '\t'], " ")
                .trim()
                .to_string();
            if !clean.is_empty() && writeln!(stream, "{token}\tSEND\t{clean}").is_err() {
                return false;
            }
        }
    }
    let _ = writeln!(stream, "{token}\tDONE");
    let _ = stream.flush();
    let mut resp = String::new();
    let mut reader = BufReader::new(stream);
    reader.read_line(&mut resp).is_ok() && resp.trim() == "OK"
}

fn forward_args_to_running_instance(ipc_path: &Path, paths: &[PathBuf]) -> bool {
    for attempt in 0..15 {
        if try_send_ipc_once(ipc_path, paths) {
            return true;
        }
        if attempt < 14 {
            std::thread::sleep(Duration::from_millis(120));
        }
    }
    false
}

fn start_profile_ipc_server(
    profile_dir: &Path,
    on_msg: Arc<dyn Fn(Vec<PathBuf>, bool) + Send + Sync>,
) -> Result<InstanceIpcGuard> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .context("No se pudo abrir socket local de instancia única")?;
    let port = listener
        .local_addr()
        .context("No se pudo consultar puerto local IPC")?
        .port();
    let token = generate_ipc_token();
    let ipc_path = profile_dir.join(EXPLORER_IPC_FILE);
    write_ipc_descriptor(&ipc_path, port, &token)
        .context("No se pudo escribir descriptor de instancia local")?;
    std::thread::Builder::new()
        .name("laneco-ipc".to_string())
        .spawn(move || {
            for conn in listener.incoming() {
                let Ok(stream) = conn else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let mut write_sock = match stream.try_clone() {
                    Ok(s) => s,
                    Err(_) => continue,
                };
                let mut reader = BufReader::new(stream);
                let mut batch = Vec::new();
                let mut should_focus = false;
                let mut authorized = false;
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let trimmed = line.trim_end_matches(['\r', '\n']);
                            let mut parts = trimmed.splitn(3, '\t');
                            let Some(tok) = parts.next() else {
                                break;
                            };
                            if tok != token {
                                break;
                            }
                            authorized = true;
                            match parts.next() {
                                Some("SEND") => {
                                    if let Some(raw_p) = parts.next() {
                                        let clean = raw_p.trim();
                                        if !clean.is_empty() {
                                            batch.push(PathBuf::from(clean));
                                        }
                                    }
                                    should_focus = true;
                                }
                                Some("FOCUS") => {
                                    should_focus = true;
                                }
                                Some("DONE") => break,
                                _ => {}
                            }
                        }
                    }
                }
                if authorized {
                    let _ = writeln!(write_sock, "OK");
                    let _ = write_sock.flush();
                    on_msg(batch, should_focus);
                }
            }
        })
        .context("No se pudo iniciar hilo receptor de Explorer")?;
    Ok(InstanceIpcGuard { path: ipc_path })
}

fn sync_explorer_peers_model(ui: &MainWindow, selected: &mut HashSet<String>) {
    let mut online = collect_online_tray_peers(ui);
    online.sort_by(|a, b| {
        a.nickname
            .to_lowercase()
            .cmp(&b.nickname.to_lowercase())
            .then_with(|| a.peer_id.cmp(&b.peer_id))
    });
    let online_ids: HashSet<&str> = online.iter().map(|p| p.peer_id.as_str()).collect();
    selected.retain(|id| online_ids.contains(id.as_str()));
    if selected.is_empty() {
        let active_priv = ui.get_private_target_id().to_string();
        if !active_priv.is_empty() && online_ids.contains(active_priv.as_str()) {
            selected.insert(active_priv);
        } else if online.len() == 1 {
            selected.insert(online[0].peer_id.clone());
        }
    }
    let items: Vec<ExplorerPeerItem> = online
        .into_iter()
        .map(|p| ExplorerPeerItem {
            selected: selected.contains(&p.peer_id),
            peer_id: p.peer_id.into(),
            nickname: p.nickname.into(),
        })
        .collect();
    let has_sel = items.iter().any(|it| it.selected);
    ui.set_explorer_peers(ModelRc::new(VecModel::from(items)));
    ui.set_explorer_has_selection(has_sel);
}

fn resolve_tray_peer_nick(
    ui: &MainWindow,
    dir: &Arc<Mutex<HashMap<String, PeerDirEntry>>>,
    peer_id: &str,
) -> String {
    if let Some(model) = ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>() {
        for i in 0..model.row_count() {
            if let Some(row) = model.row_data(i)
                && row.peer_id.as_str() == peer_id
            {
                let n = row.nickname.to_string();
                if !n.trim().is_empty() {
                    return n;
                }
            }
        }
    }
    if let Some(nick) = dir
        .lock()
        .ok()
        .and_then(|g| g.get(peer_id).map(|e| e.nickname.clone()))
        && !nick.trim().is_empty()
    {
        return nick;
    }
    let from_tab = find_tab_title(ui, peer_id, "private");
    if !from_tab.trim().is_empty() {
        from_tab
    } else {
        peer_id.to_string()
    }
}

fn sync_remote_sources_to_ui(ui: &MainWindow, sources: &[RemoteSourceInfo]) {
    let items: Vec<RemoteSourceItem> = sources
        .iter()
        .map(|s| {
            let is_win = s.kind == RemoteSourceKind::Window;
            RemoteSourceItem {
                id: s.id.clone().into(),
                name: clean_remote_source_title(&s.name, s.width, s.height, is_win).into(),
                resolution: format!("{}x{}", s.width, s.height).into(),
                is_window: is_win,
                is_primary: s.is_primary,
            }
        })
        .collect();
    ui.set_remote_sources(ModelRc::new(VecModel::from(items)));
    ui.set_remote_selected_source_idx(0);
}

fn format_remote_audit_role(role: &str, had_control: bool) -> &'static str {
    match (role, had_control) {
        ("viewer", true) => "Controlaste",
        ("sharer", true) => "Te controlaron",
        ("viewer", false) => "Viste pantalla",
        ("sharer", false) => "Compartiste",
        _ => "Sesión",
    }
}

fn format_remote_audit_access(access_level: &str) -> &'static str {
    match access_level {
        "control_input_clipboard" => "Ratón, teclado y portapapeles",
        "control_input" => "Ratón y teclado",
        "control_clipboard" => "Solo portapapeles",
        _ => "Solo ver",
    }
}

fn sync_remote_audit_to_ui(ui: &MainWindow, hist: &HistoryStore) {
    let entries = hist.load_recent_remote_audit(30).unwrap_or_default();
    let items: Vec<RemoteAuditItem> = entries
        .into_iter()
        .map(|e| {
            let had_control = e.allow_input || e.allow_clipboard;
            RemoteAuditItem {
                peer_nick: e.peer_nick.into(),
                peer_short_id: e.peer_short_id.into(),
                role_label: format_remote_audit_role(&e.role, had_control).into(),
                access_label: format_remote_audit_access(&e.access_level).into(),
                time_label: format_full_datetime_local(e.started_at_ms).into(),
                duration_label: format_duration_mmss(e.duration_secs).into(),
                stop_reason: e.stop_reason.into(),
                had_control,
            }
        })
        .collect();
    ui.set_remote_audit_entries(ModelRc::new(VecModel::from(items)));
}

struct RemoteCaptureLaunch {
    session_id: u64,
    target_peer: PeerId,
    source: RemoteSourceInfo,
    negotiated: NegotiatedCodec,
    stop_flag: Arc<AtomicBool>,
    quality_atom: Arc<AtomicU8>,
    force_keyframe: Arc<AtomicBool>,
    force_h264_sw: Arc<AtomicBool>,
    seq_atom: Arc<AtomicU32>,
    prev_thread: Option<std::thread::JoinHandle<()>>,
    p2p: core::net::P2pHandle,
    rt_handle: tokio::runtime::Handle,
    remote_arc: Arc<Mutex<RemoteShared>>,
    ui_weak: Weak<MainWindow>,
}

fn send_remote_notice(
    rt_handle: &tokio::runtime::Handle,
    p2p: &core::net::P2pHandle,
    target_peer: PeerId,
    session_id: u64,
    message: String,
) {
    let hc = p2p.clone();
    rt_handle.spawn(async move {
        let _ = hc
            .send_command(NetCommand::SendRemoteControl {
                target_peer,
                payload: RemoteControlPayload::Notice {
                    session_id,
                    message,
                },
            })
            .await;
    });
}

fn spawn_remote_capture_thread(cfg: RemoteCaptureLaunch) -> Option<std::thread::JoinHandle<()>> {
    let RemoteCaptureLaunch {
        session_id,
        target_peer,
        source,
        negotiated,
        stop_flag,
        quality_atom,
        force_keyframe,
        force_h264_sw,
        seq_atom,
        prev_thread,
        p2p,
        rt_handle,
        remote_arc,
        ui_weak,
    } = cfg;
    std::thread::Builder::new()
        .name("laneco-remote-cap".to_string())
        .spawn(move || {
            if let Some(prev) = prev_thread {
                let _ = prev.join();
            }
            if stop_flag.load(Ordering::Acquire) {
                return;
            }
            let src_w = source.width;
            let src_h = source.height;
            let cursor_source = source.clone();
            let mut active_negotiated = negotiated.clone();
            let init_q = RemoteQuality::from_index(quality_atom.load(Ordering::Relaxed) as i32);
            let mut pipeline = RemoteCapturePipeline::new(source, negotiated, init_q);
            info!(
                session_id,
                backend = %pipeline.capture_backend_label(),
                codec = %pipeline.active_codec().label(),
                enc_hw = pipeline.active_encode_hw(),
                src_w,
                src_h,
                "Iniciada captura remota"
            );
            let flush_notices = |pipe: &mut RemoteCapturePipeline,
                                 active_neg: &mut NegotiatedCodec| {
                if let Some(gdi_msg) = pipe.take_gdi_fallback_notice() {
                    warn!(session_id, msg = %gdi_msg, "Captura remota en respaldo GDI");
                    send_remote_notice(&rt_handle, &p2p, target_peer, session_id, gdi_msg.clone());
                    let ui_w = ui_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = ui_w.upgrade() {
                            system_chat(&ui, "Asistencia remota", gdi_msg);
                        }
                    });
                }
                if let Some((sw_neg, notice)) = pipe.take_codec_switch_notice() {
                    warn!(
                        session_id,
                        codec = %sw_neg.codec.label(),
                        enc_hw = sw_neg.encode_hw,
                        msg = %notice,
                        "Cambio automático de códec en asistencia remota"
                    );
                    *active_neg = sw_neg.clone();
                    let summary = sw_neg.summary_label();
                    if let Ok(mut rs) = remote_arc.lock() {
                        rs.last_codec = sw_neg.codec;
                        rs.last_enc_hw = sw_neg.encode_hw;
                        rs.last_dec_hw = sw_neg.decode_hw;
                        rs.last_codec_summary = summary;
                        rs.last_diag_error = pipe.last_error().to_string();
                        rs.active_share_negotiated = Some(sw_neg.clone());
                    }
                    let hc = p2p.clone();
                    let note_send = notice.clone();
                    rt_handle.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::SendRemoteControl {
                                target_peer,
                                payload: RemoteControlPayload::CodecSwitch {
                                    session_id,
                                    negotiated: sw_neg,
                                    notice: note_send,
                                },
                            })
                            .await;
                    });
                    let ui_w = ui_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = ui_w.upgrade() {
                            system_chat(&ui, "Asistencia remota", notice);
                        }
                    });
                }
            };
            flush_notices(&mut pipeline, &mut active_negotiated);
            let start_instant = Instant::now();
            let mut diag_window_start = Instant::now();
            let mut diag_window_frames: u32 = 0;
            let mut last_logged_diag_key = String::new();
            let mut first_frame_logged = false;
            let mut seq: u32 = seq_atom.load(Ordering::Acquire);
            let mut emitted_here: u32 = 0;
            let mut black_streak: u32 = 0;
            let mut black_notified = false;
            let mut raw_notified = false;
            let mut last_cursor: Option<(u16, u16, bool, RemoteCursorShape)> = None;
            let mut last_cursor_sent = Instant::now() - Duration::from_secs(1);
            let mut minimized_paused = false;
            let mut minimized_notice_sent = false;
            while !stop_flag.load(Ordering::Relaxed) {
                let tick_start = Instant::now();
                if !minimized_paused && last_cursor_sent.elapsed() >= Duration::from_millis(16) {
                    let cur = sample_remote_cursor(&cursor_source);
                    if last_cursor != Some(cur) {
                        let (x_norm, y_norm, visible, shape) = cur;
                        if p2p
                            .try_send_command(NetCommand::SendRemoteControl {
                                target_peer,
                                payload: RemoteControlPayload::CursorState {
                                    session_id,
                                    x_norm,
                                    y_norm,
                                    visible,
                                    shape,
                                },
                            })
                            .is_ok()
                        {
                            last_cursor = Some(cur);
                            last_cursor_sent = Instant::now();
                        }
                    }
                }
                if force_h264_sw.swap(false, Ordering::AcqRel) {
                    pipeline.force_software_h264("El visor solicitó H.264 por software");
                    flush_notices(&mut pipeline, &mut active_negotiated);
                }
                let q = RemoteQuality::from_index(quality_atom.load(Ordering::Relaxed) as i32);
                let (base_w, base_h, base_fps, base_kbps) =
                    q.profile_limits_for_source(&active_negotiated, src_w, src_h);
                let is_hw_pair = active_negotiated.encode_hw && active_negotiated.decode_hw;
                // El controlador adaptativo aplica también en perfiles manuales (siempre acotado por el perfil elegido).
                let (max_w, max_h, fps, kbps) = remote_arc
                    .lock()
                    .map(|rs| {
                        rs.adaptive
                            .scale_limits(base_w, base_h, base_fps, base_kbps, is_hw_pair)
                    })
                    .unwrap_or((base_w, base_h, base_fps, base_kbps));
                // Pacing exacto en nanosegundos para 60 fps reales (16.666 ms sin deriva).
                let frame_budget = Duration::from_nanos(1_000_000_000 / fps.clamp(1, 60) as u64);
                let enc_recreated = pipeline.reconfigure_quality(max_w, max_h, fps, kbps);

                let periodic_kf = seq.is_multiple_of(fps.max(10) * 5);
                let force_kf = emitted_here == 0
                    || force_keyframe.swap(false, Ordering::AcqRel)
                    || periodic_kf
                    || enc_recreated;
                let inflight_limit = if force_kf { 4 } else { 3 };
                if p2p.remote_in_flight() >= inflight_limit {
                    std::thread::sleep(Duration::from_millis(2));
                    if p2p.remote_in_flight() >= inflight_limit {
                        if let Ok(mut rs) = remote_arc.lock() {
                            rs.drops.net = rs.drops.net.saturating_add(1);
                        }
                        if force_kf {
                            force_keyframe.store(true, Ordering::Release);
                        }
                        continue;
                    }
                }
                let pts_100ns = start_instant.elapsed().as_micros() as i64 * 10;

                match pipeline.capture_and_encode(pts_100ns, force_kf) {
                    Ok(Some((enc, all_black))) => {
                        if minimized_paused {
                            minimized_paused = false;
                            minimized_notice_sent = false;
                            if (enc.flags & REMOTE_FLAG_KEYFRAME) == 0 {
                                force_keyframe.store(true, Ordering::Release);
                            }
                            send_remote_notice(
                                &rt_handle,
                                &p2p,
                                target_peer,
                                session_id,
                                String::new(),
                            );
                            info!(
                                session_id,
                                "Ventana compartida restaurada; captura remota reanudada"
                            );
                        }
                        flush_notices(&mut pipeline, &mut active_negotiated);
                        let active_codec = pipeline.active_codec();
                        let enc_hw = (enc.flags & REMOTE_FLAG_SW_FALLBACK) == 0
                            && pipeline.active_encode_hw();
                        if !first_frame_logged {
                            first_frame_logged = true;
                            info!(
                                session_id,
                                backend = %pipeline.capture_backend_label(),
                                codec = %active_codec.label(),
                                enc_hw,
                                raw_fallback = enc.used_raw_fallback,
                                width = enc.width,
                                height = enc.height,
                                bytes = enc.payload.len(),
                                "Primera imagen capturada y codificada"
                            );
                        }
                        if enc.used_raw_fallback && !raw_notified {
                            raw_notified = true;
                            let msg = "Codificador Media Foundation no disponible; usando \
                                       respaldo compatible."
                                .to_string();
                            send_remote_notice(&rt_handle, &p2p, target_peer, session_id, msg);
                        }
                        if all_black {
                            black_streak = black_streak.saturating_add(1);
                            if black_streak >= 3 && !black_notified {
                                black_notified = true;
                                let msg = "Pantalla en negro o bloqueada (UAC, pantalla de \
                                           bloqueo o contenido protegido)."
                                    .to_string();
                                send_remote_notice(&rt_handle, &p2p, target_peer, session_id, msg);
                            }
                        } else {
                            black_streak = 0;
                            black_notified = false;
                        }

                        diag_window_frames = diag_window_frames.saturating_add(1);
                        let res_label = format!("{}x{}", enc.width, enc.height);
                        let diag_el = diag_window_start.elapsed();
                        if diag_el >= Duration::from_secs(2) {
                            let real_fps =
                                (diag_window_frames as f32 / diag_el.as_secs_f32()).round() as u32;
                            diag_window_frames = 0;
                            diag_window_start = Instant::now();
                            let backend = pipeline.capture_backend_label();
                            let err_txt = pipeline.last_error();
                            let diag = format_remote_diagnostics(RemoteDiagInput {
                                capture_backend: backend,
                                codec: active_codec,
                                enc_hw,
                                dec_hw: active_negotiated.decode_hw,
                                res_label: &res_label,
                                real_fps,
                                last_error: err_txt,
                            });
                            let diag_state_key = format!(
                                "{backend}|{}|{enc_hw}|{}|{res_label}|{err_txt}|{}",
                                active_codec.label(),
                                active_negotiated.decode_hw,
                                u8::from(real_fps > 0)
                            );
                            if diag_state_key != last_logged_diag_key {
                                last_logged_diag_key = diag_state_key;
                                info!(session_id, diag = %diag, "Diagnóstico emisor remoto");
                            }
                            if let Ok(mut rs) = remote_arc.lock() {
                                rs.capture_backend = backend.to_string();
                                rs.last_codec = active_codec;
                                rs.last_enc_hw = enc_hw;
                                rs.last_res_label = res_label;
                                rs.last_diag_error = err_txt.to_string();
                                rs.diag_summary = diag;
                            }
                        }

                        let ts_ms = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        let header = RemoteFrameHeader {
                            session_id,
                            seq,
                            timestamp_ms: ts_ms,
                            width: enc.width as u16,
                            height: enc.height as u16,
                            codec: active_codec,
                            flags: enc.flags,
                            payload_len: enc.payload.len() as u32,
                        };
                        match p2p.try_send_command(NetCommand::SendRemoteFrame {
                            target_peer,
                            header,
                            payload: enc.payload,
                        }) {
                            Ok(()) => {
                                seq = seq.wrapping_add(1);
                                seq_atom.store(seq, Ordering::Release);
                                emitted_here = emitted_here.saturating_add(1);
                            }
                            Err(_) => {
                                if let Ok(mut rs) = remote_arc.lock() {
                                    rs.drops.net = rs.drops.net.saturating_add(1);
                                }
                                force_keyframe.store(true, Ordering::Release);
                            }
                        }
                    }
                    Ok(None) => {
                        if pipeline.last_empty_was_busy()
                            && let Ok(mut rs) = remote_arc.lock()
                        {
                            rs.drops.encoder_busy = rs.drops.encoder_busy.saturating_add(1);
                        }
                        flush_notices(&mut pipeline, &mut active_negotiated);
                    }
                    Err(err) => {
                        if stop_flag.load(Ordering::Acquire) {
                            break;
                        }
                        if is_window_minimized_err(&err) {
                            if !minimized_paused {
                                minimized_paused = true;
                                force_keyframe.store(true, Ordering::Release);
                                if let Ok(mut rs) = remote_arc.lock() {
                                    rs.input_injector.release_all_pressed();
                                }
                                let _ = p2p.try_send_command(NetCommand::FlushRemoteInput {
                                    target_peer,
                                    session_id,
                                });
                                let hidden = (0, 0, false, RemoteCursorShape::Arrow);
                                if last_cursor != Some(hidden)
                                    && p2p
                                        .try_send_command(NetCommand::SendRemoteControl {
                                            target_peer,
                                            payload: RemoteControlPayload::CursorState {
                                                session_id,
                                                x_norm: 0,
                                                y_norm: 0,
                                                visible: false,
                                                shape: RemoteCursorShape::Arrow,
                                            },
                                        })
                                        .is_ok()
                                {
                                    last_cursor = Some(hidden);
                                    last_cursor_sent = Instant::now();
                                }
                                if !minimized_notice_sent {
                                    minimized_notice_sent = true;
                                    send_remote_notice(
                                        &rt_handle,
                                        &p2p,
                                        target_peer,
                                        session_id,
                                        "Ventana compartida minimizada; esperando restauración..."
                                            .to_string(),
                                    );
                                }
                                info!(
                                    session_id,
                                    "Ventana compartida minimizada; pausa no destructiva activa"
                                );
                            }
                            let mut rem = Duration::from_millis(120);
                            while !rem.is_zero() && !stop_flag.load(Ordering::Relaxed) {
                                let slice = rem.min(Duration::from_millis(10));
                                std::thread::sleep(slice);
                                rem = rem.saturating_sub(slice);
                            }
                            continue;
                        }
                        stop_flag.store(true, Ordering::SeqCst);
                        let err_msg = format!("No se pudo capturar la pantalla: {err}");
                        error!(session_id, error = %err, "Fallo en captura remota");
                        let hc = p2p.clone();
                        let em = err_msg.clone();
                        rt_handle.spawn(async move {
                            let _ = hc
                                .send_command(NetCommand::SendRemoteControl {
                                    target_peer,
                                    payload: RemoteControlPayload::Stop {
                                        session_id,
                                        reason: em,
                                    },
                                })
                                .await;
                        });
                        let ui_w = ui_weak.clone();
                        let r_arc = remote_arc.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = ui_w.upgrade() {
                                if let Ok(mut rs) = r_arc.lock() {
                                    let _ = rs.ctrl.stop(
                                        RemoteStopReason::PeerStopped(err_msg.clone()),
                                        Instant::now(),
                                    );
                                }
                                clear_remote_ui_and_hide(&ui, &r_arc);
                                system_chat(&ui, "Asistencia remota", err_msg);
                            }
                        });
                        break;
                    }
                }

                let elapsed = tick_start.elapsed();
                if elapsed < frame_budget {
                    let mut rem = frame_budget - elapsed;
                    while !rem.is_zero() && !stop_flag.load(Ordering::Relaxed) {
                        let slice = rem.min(Duration::from_millis(5));
                        std::thread::sleep(slice);
                        rem = rem.saturating_sub(slice);
                    }
                }
            }
        })
        .ok()
}

fn compute_auto_dnd(cfg: &AppConfig, own_title: &str) -> bool {
    if cfg.general.dnd_auto_fullscreen && is_fullscreen_app_active(own_title) {
        return true;
    }
    if cfg.general.dnd_schedule_enabled {
        let now_h = local_hour_24() % 24;
        let start_h = cfg.general.dnd_start_hour % 24;
        let end_h = cfg.general.dnd_end_hour % 24;
        if start_h < end_h {
            if now_h >= start_h && now_h < end_h {
                return true;
            }
        } else if start_h > end_h && (now_h >= start_h || now_h < end_h) {
            return true;
        }
    }
    false
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

static TIME_FORMAT_MODE: AtomicU8 = AtomicU8::new(0); // 0=System, 1=H24, 2=H12
static LOCAL_UTC_OFFSET_SECS: AtomicI64 = AtomicI64::new(0);
static SYS_IS_24H_TIME: AtomicBool = AtomicBool::new(true);
static FORCE_SHORT_TS: AtomicBool = AtomicBool::new(false);

fn time_format_to_code(mode: TimeFormat) -> u8 {
    match mode {
        TimeFormat::System => 0,
        TimeFormat::H24 => 1,
        TimeFormat::H12 => 2,
    }
}

fn time_format_from_code(code: u8) -> TimeFormat {
    match code {
        1 => TimeFormat::H24,
        2 => TimeFormat::H12,
        _ => TimeFormat::System,
    }
}

fn sync_clock_prefs(cfg: &AppConfig) {
    TIME_FORMAT_MODE.store(
        time_format_to_code(cfg.appearance.time_format),
        Ordering::Relaxed,
    );
    LOCAL_UTC_OFFSET_SECS.store(local_utc_offset_secs(), Ordering::Relaxed);
    SYS_IS_24H_TIME.store(is_windows_24h_time(), Ordering::Relaxed);
    FORCE_SHORT_TS.store(true, Ordering::Relaxed);
}

fn format_local_time_from_ms(
    ms: u64,
    short: bool,
    mode: TimeFormat,
    offset_secs: i64,
    sys_is_24h: bool,
) -> String {
    let local_secs = (ms / 1000) as i64 + offset_secs;
    let day_secs = local_secs.rem_euclid(86_400);
    let h24 = (day_secs / 3_600) as u32;
    let m = ((day_secs % 3_600) / 60) as u32;
    let s = (day_secs % 60) as u32;
    let use_24h = match mode {
        TimeFormat::H24 => true,
        TimeFormat::H12 => false,
        TimeFormat::System => sys_is_24h,
    };
    if use_24h {
        if short {
            format!("{h24:02}:{m:02}")
        } else {
            format!("{h24:02}:{m:02}:{s:02}")
        }
    } else {
        let is_pm = h24 >= 12;
        let h12 = match h24 % 12 {
            0 => 12,
            v => v,
        };
        let suffix = if is_pm { "p. m." } else { "a. m." };
        if short {
            format!("{h12}:{m:02} {suffix}")
        } else {
            format!("{h12}:{m:02}:{s:02} {suffix}")
        }
    }
}

fn format_full_datetime_from_ms(
    ms: u64,
    mode: TimeFormat,
    offset_secs: i64,
    sys_is_24h: bool,
) -> String {
    let local_secs = (ms / 1000) as i64 + offset_secs;
    let local_day = local_secs.div_euclid(86_400);
    let (y, mo, d) = civil_from_days(local_day);
    let t = format_local_time_from_ms(ms, true, mode, offset_secs, sys_is_24h);
    format!("{d:02}/{mo:02}/{y:04} {t}")
}

fn format_ts_from_ms(ms: u64, short: bool) -> String {
    let mode = time_format_from_code(TIME_FORMAT_MODE.load(Ordering::Relaxed));
    let offset = LOCAL_UTC_OFFSET_SECS.load(Ordering::Relaxed);
    let sys_24h = SYS_IS_24H_TIME.load(Ordering::Relaxed);
    let eff_short = short || FORCE_SHORT_TS.load(Ordering::Relaxed);
    format_local_time_from_ms(ms, eff_short, mode, offset, sys_24h)
}

fn format_full_datetime_local(ms: u64) -> String {
    let mode = time_format_from_code(TIME_FORMAT_MODE.load(Ordering::Relaxed));
    let offset = LOCAL_UTC_OFFSET_SECS.load(Ordering::Relaxed);
    let sys_24h = SYS_IS_24H_TIME.load(Ordering::Relaxed);
    format_full_datetime_from_ms(ms, mode, offset, sys_24h)
}

fn format_hms_from_ms(ms: u64) -> String {
    format_ts_from_ms(ms, false)
}

fn author_color_rgb(key: &str) -> (u8, u8, u8) {
    const PALETTE: &[(u8, u8, u8)] = &[
        (0x0E, 0xA5, 0xE9), // Celeste
        (0x10, 0xB9, 0x81), // Esmeralda
        (0x8B, 0x5C, 0xF6), // Violeta
        (0xF5, 0x9E, 0x0B), // Ámbar
        (0xF4, 0x3F, 0x5E), // Coral
        (0x14, 0xB8, 0xA6), // Turquesa
        (0xEC, 0x48, 0x99), // Rosa
        (0x63, 0x66, 0xF1), // Índigo
        (0x84, 0xCC, 0x16), // Lima
        (0xEA, 0x58, 0x0C), // Naranja
    ];
    let mut hash: u32 = 2_166_136_261;
    for b in key.as_bytes() {
        hash ^= u32::from(b.to_ascii_lowercase());
        hash = hash.wrapping_mul(16_777_619);
    }
    PALETTE[(hash as usize) % PALETTE.len()]
}

fn slint_rgb(c: (u8, u8, u8)) -> slint::Color {
    slint::Color::from_rgb_u8(c.0, c.1, c.2)
}

fn relative_luminance(c: (u8, u8, u8)) -> f32 {
    let ch = |v: u8| -> f32 {
        let s = f32::from(v) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c.0) + 0.7152 * ch(c.1) + 0.0722 * ch(c.2)
}

fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let k = t.clamp(0.0, 1.0);
    let blend = |x: u8, y: u8| -> u8 {
        (f32::from(x) * (1.0 - k) + f32::from(y) * k)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (blend(a.0, b.0), blend(a.1, b.1), blend(a.2, b.2))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AccentVariants {
    base: (u8, u8, u8),
    ink_light: (u8, u8, u8),
    ink_dark: (u8, u8, u8),
    base_light: (u8, u8, u8),
    base_dark: (u8, u8, u8),
}

/// Deriva variantes de alto contraste para texto/borde y relleno en modo claro y oscuro.
fn compute_accent_variants(base: (u8, u8, u8)) -> AccentVariants {
    let lum = relative_luminance(base);
    let ink_light = if lum > 0.32 {
        mix_rgb(base, (0, 0, 0), ((lum - 0.18) * 1.15).clamp(0.25, 0.62))
    } else if lum > 0.18 {
        mix_rgb(base, (0, 0, 0), 0.16)
    } else {
        base
    };
    let ink_dark = if lum < 0.28 {
        let factor = ((0.46 - lum) * 1.05).clamp(0.25, 0.60);
        mix_rgb(base, (255, 255, 255), factor)
    } else if lum < 0.42 {
        mix_rgb(base, (255, 255, 255), 0.20)
    } else {
        base
    };
    let base_light = if lum > 0.28 {
        mix_rgb(base, (0, 0, 0), 0.24)
    } else {
        base
    };
    let base_dark = if lum < 0.14 {
        mix_rgb(base, (255, 255, 255), 0.22)
    } else {
        base
    };
    AccentVariants {
        base,
        ink_light,
        ink_dark,
        base_light,
        base_dark,
    }
}

fn apply_system_accent_to_ui(ui: &MainWindow, rgb: (u8, u8, u8)) {
    let v = compute_accent_variants(rgb);
    ui.invoke_set_system_accent(
        slint_rgb(v.base),
        slint_rgb(v.ink_light),
        slint_rgb(v.ink_dark),
        slint_rgb(v.base_light),
        slint_rgb(v.base_dark),
    );
}

fn parse_full_ts_day_and_minutes(ts: &str) -> Option<((u32, u32, u32), i32)> {
    let mut parts = ts.split_whitespace();
    let date_part = parts.next()?;
    let time_part = parts.next()?;
    let mer_1 = parts.next().unwrap_or("");
    let mer_2 = parts.next().unwrap_or("");
    let mut d_it = date_part.split('/');
    let day = d_it.next()?.parse::<u32>().ok()?;
    let month = d_it.next()?.parse::<u32>().ok()?;
    let year = d_it.next()?.parse::<u32>().ok()?;
    let mut t_it = time_part.split(':');
    let mut hour = t_it.next()?.parse::<i32>().ok()?;
    let minute = t_it.next()?.parse::<i32>().ok()?;
    let is_pm = mer_1.starts_with('p') || mer_1.starts_with('P') || mer_2.starts_with('p');
    let is_am = mer_1.starts_with('a') || mer_1.starts_with('A') || mer_2.starts_with('a');
    if is_pm && hour < 12 {
        hour += 12;
    } else if is_am && hour == 12 {
        hour = 0;
    }
    Some(((year, month, day), hour * 60 + minute))
}

fn same_author_row(a: &ChatMessageItem, b: &ChatMessageItem) -> bool {
    if a.is_own != b.is_own {
        return false;
    }
    if !a.sender_id.is_empty() && !b.sender_id.is_empty() {
        a.sender_id == b.sender_id
    } else {
        a.sender == b.sender
    }
}

fn can_group_adjacent(prev: &ChatMessageItem, cur: &ChatMessageItem) -> bool {
    if prev.is_system || cur.is_system || prev.is_deleted || cur.is_deleted {
        return false;
    }
    if !cur.date_label.is_empty() || !same_author_row(prev, cur) {
        return false;
    }
    match (
        parse_full_ts_day_and_minutes(prev.full_timestamp.as_str()),
        parse_full_ts_day_and_minutes(cur.full_timestamp.as_str()),
    ) {
        (Some((d1, m1)), Some((d2, m2))) => d1 == d2 && (0..=5).contains(&(m2 - m1)),
        _ => false,
    }
}

fn normalize_quote_needle(s: &str) -> String {
    s.trim()
        .trim_end_matches('…')
        .trim_end_matches("...")
        .trim()
        .to_lowercase()
}

fn recompute_message_groups(model: &VecModel<ChatMessageItem>, is_channel: bool, own_nick: &str) {
    let count = model.row_count();
    if count == 0 {
        return;
    }
    let rows: Vec<ChatMessageItem> = (0..count).filter_map(|i| model.row_data(i)).collect();
    let len = rows.len();
    let mut author_keys: HashMap<String, String> = HashMap::new();
    for r in &rows {
        if !r.is_system && !r.sender.is_empty() {
            let key = if !r.sender_id.is_empty() {
                r.sender_id.to_string()
            } else {
                r.sender.to_string()
            };
            author_keys.entry(r.sender.to_string()).or_insert(key);
        }
    }

    let mut updates: Vec<(usize, ChatMessageItem)> = Vec::new();
    for i in 0..len {
        let same_as_prev = i > 0 && can_group_adjacent(&rows[i - 1], &rows[i]);
        let same_as_next = i + 1 < len && can_group_adjacent(&rows[i], &rows[i + 1]);
        let is_group_first = !same_as_prev;
        let is_group_last = !same_as_next;

        let akey = if !rows[i].sender_id.is_empty() {
            rows[i].sender_id.as_str()
        } else {
            rows[i].sender.as_str()
        };
        let acolor = slint_rgb(author_color_rgb(akey));

        let mut rcolor = slint_rgb(author_color_rgb(rows[i].reply_sender.as_str()));
        let mut rtarget: i32 = 0;
        if !rows[i].reply_sender.is_empty() {
            if let Some(mapped) = author_keys.get(rows[i].reply_sender.as_str()) {
                rcolor = slint_rgb(author_color_rgb(mapped));
            }
            let needle = normalize_quote_needle(rows[i].reply_text.as_str());
            if !needle.is_empty() {
                for j in (0..i).rev() {
                    let cand = &rows[j];
                    if cand.is_system || cand.is_deleted {
                        continue;
                    }
                    if cand.sender != rows[i].reply_sender {
                        continue;
                    }
                    let hay = cand.text.to_lowercase();
                    if hay.starts_with(&needle) || hay.contains(&needle) {
                        rtarget = if cand.db_id > 0 {
                            cand.db_id
                        } else {
                            cand.msg_id
                        };
                        let ckey = if !cand.sender_id.is_empty() {
                            cand.sender_id.as_str()
                        } else {
                            cand.sender.as_str()
                        };
                        rcolor = slint_rgb(author_color_rgb(ckey));
                        break;
                    }
                }
            }
        }

        let has_mention = !rows[i].is_system
            && !rows[i].is_own
            && !rows[i].is_deleted
            && text_mentions_nick(rows[i].text.as_str(), own_nick);

        let cur = &rows[i];
        let changed = cur.is_group_first != is_group_first
            || cur.is_group_last != is_group_last
            || cur.is_channel_scope != is_channel
            || cur.author_color != acolor
            || cur.reply_author_color != rcolor
            || cur.reply_target_id != rtarget
            || cur.has_mention != has_mention;
        if changed {
            let mut next = cur.clone();
            next.is_group_first = is_group_first;
            next.is_group_last = is_group_last;
            next.is_channel_scope = is_channel;
            next.author_color = acolor;
            next.reply_author_color = rcolor;
            next.reply_target_id = rtarget;
            next.has_mention = has_mention;
            updates.push((i, next));
        }
    }
    for (idx, item) in updates {
        model.set_row_data(idx, item);
    }
}

fn recompute_message_groups_for_ui(ui: &MainWindow) {
    let is_channel = ui.get_private_target_id().is_empty();
    let own_nick = ui.get_nickname().to_string();
    if let Some(model) = ui
        .get_messages()
        .as_any()
        .downcast_ref::<VecModel<ChatMessageItem>>()
    {
        recompute_message_groups(model, is_channel, &own_nick);
    }
}

fn sync_emoji_recents_model(ui: &MainWindow, recents: &[String]) {
    let items: Vec<EmojiItem> = recents
        .iter()
        .take(24)
        .map(|em| {
            let label = EMOJI_CATALOG
                .iter()
                .find(|spec| spec.emoji == em.as_str())
                .and_then(|spec| spec.keywords.split_whitespace().next())
                .unwrap_or(em.as_str());
            EmojiItem {
                emoji: em.as_str().into(),
                label: label.into(),
            }
        })
        .collect();
    ui.set_emoji_recents(ModelRc::new(VecModel::from(items)));
}

fn sync_emoji_results_model(ui: &MainWindow, query: &str) {
    let items: Vec<EmojiItem> = filter_emojis(query, None)
        .into_iter()
        .take(84)
        .map(|spec| EmojiItem {
            emoji: spec.emoji.into(),
            label: spec.keywords.split_whitespace().next().unwrap_or("").into(),
        })
        .collect();
    ui.set_emoji_results(ModelRc::new(VecModel::from(items)));
}

const DEFAULT_MAIN_TOPIC: &str = "Conversación general de la red";
const DEFAULT_CHANNEL_TOPIC: &str = "Canal del equipo · sin tema";
const PEER_NOTICE_COOLDOWN_SECS: u64 = 60;

fn default_topic_for_channel(channel: &str) -> &'static str {
    if channel == "#Main" {
        DEFAULT_MAIN_TOPIC
    } else {
        DEFAULT_CHANNEL_TOPIC
    }
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

fn format_day_label_with_offset(ts_ms: u64, now_ms: u64, offset_secs: i64) -> String {
    let msg_day = ((ts_ms / 1000) as i64 + offset_secs).div_euclid(86_400);
    let now_day = ((now_ms / 1000) as i64 + offset_secs).div_euclid(86_400);
    if msg_day == now_day {
        "Hoy".to_string()
    } else if now_day == msg_day + 1 {
        "Ayer".to_string()
    } else {
        let (y, m, d) = civil_from_days(msg_day);
        format!("{d:02}/{m:02}/{y:04}")
    }
}

#[cfg(test)]
fn format_day_label(ts_ms: u64, now_ms: u64) -> String {
    format_day_label_with_offset(ts_ms, now_ms, 0)
}

fn format_day_label_local(ts_ms: u64, now_ms: u64) -> String {
    format_day_label_with_offset(ts_ms, now_ms, LOCAL_UTC_OFFSET_SECS.load(Ordering::Relaxed))
}

struct PeerNoticeTracker {
    last: HashMap<(String, String, bool), Instant>,
    cooldown: Duration,
}

impl PeerNoticeTracker {
    fn new(cooldown: Duration) -> Self {
        Self {
            last: HashMap::new(),
            cooldown,
        }
    }

    fn should_emit_at(&mut self, peer_short: &str, is_connect: bool, now: Instant) -> bool {
        self.should_emit_in_channel_at(peer_short, "#Main", is_connect, now)
    }

    fn should_emit_in_channel_at(
        &mut self,
        peer_short: &str,
        channel: &str,
        is_connect: bool,
        now: Instant,
    ) -> bool {
        let key = (peer_short.to_string(), channel.to_string(), is_connect);
        if let Some(prev) = self.last.get(&key)
            && now.duration_since(*prev) < self.cooldown
        {
            return false;
        }
        self.last.insert(key, now);
        true
    }
}

fn post_channel_leave_notice(
    ui: &MainWindow,
    hist: &HistoryStore,
    notice_tracker: &Arc<Mutex<PeerNoticeTracker>>,
    peer_short: &str,
    peer_nick: &str,
    channel: &str,
) {
    let settings = ui.get_settings();
    if !settings.show_channel_leave_notices {
        return;
    }
    let show_notice = notice_tracker
        .lock()
        .map(|mut t| t.should_emit_in_channel_at(peer_short, channel, false, Instant::now()))
        .unwrap_or(true);
    if !show_notice {
        return;
    }
    let text = format!("{peer_nick} salió del canal");
    let viewing =
        ui.get_private_target_id().is_empty() && ui.get_active_channel().as_str() == channel;
    if viewing {
        system_chat(ui, "Sistema", text.clone());
    }
    if settings.save_history && !settings.ephemeral_mode {
        let _ = hist.insert_message(&StoredMessage {
            id: 0,
            scope_type: "channel".to_string(),
            scope_name: channel.to_string(),
            sender_peer_id: String::new(),
            sender_peer_full: String::new(),
            sender_nick: "Sistema".to_string(),
            body: text,
            is_system: true,
            timestamp_unix_ms: now_unix_ms(),
            wire_msg_id: 0,
            is_edited: false,
            is_deleted: false,
            is_pinned: false,
            is_starred: false,
            delivery_status: DELIVERY_SENT,
        });
    }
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

fn play_ui_action_sound(cfg: &Arc<Mutex<AppConfig>>) {
    if let Ok(guard) = cfg.lock() {
        play_sound_for_event(&guard.notifications, SoundEvent::UiInteraction);
    }
}

fn clear_chat_selection(ui: &MainWindow) {
    if let Some(model) = ui
        .get_messages()
        .as_any()
        .downcast_ref::<VecModel<ChatMessageItem>>()
    {
        for i in 0..model.row_count() {
            if let Some(mut row) = model.row_data(i)
                && row.is_selected
            {
                row.is_selected = false;
                model.set_row_data(i, row);
            }
        }
    }
    ui.set_selected_count(0);
    ui.set_selection_mode(false);
}

fn sync_selection_counter(ui: &MainWindow) {
    let mut selected = 0i32;
    if let Some(model) = ui
        .get_messages()
        .as_any()
        .downcast_ref::<VecModel<ChatMessageItem>>()
    {
        for i in 0..model.row_count() {
            if let Some(row) = model.row_data(i)
                && row.is_selected
            {
                selected = selected.saturating_add(1);
            }
        }
    }
    ui.set_selected_count(selected);
    ui.set_selection_mode(selected > 0);
}

fn apply_tombstone_to_item(row: &mut ChatMessageItem, placeholder: &str) {
    row.is_deleted = true;
    row.is_forwarded = false;
    row.forward_sender = "".into();
    row.is_selected = false;
    row.is_edited = false;
    row.is_pinned = false;
    row.text = placeholder.into();
    row.display_text = placeholder.into();
    row.reply_sender = "".into();
    row.reply_text = "".into();
    row.display_reply_text = "".into();
    row.link_url = "".into();
    row.image = slint::Image::default();
    row.has_image = false;
    row.has_audio = false;
    row.audio_duration = "".into();
    row.audio_playing = false;
    row.has_folder = false;
    row.has_file = false;
    row.file_meta = "".into();
    row.has_code_block = false;
    row.code_lang = "".into();
    row.code_body = "".into();
    row.display_code_body = "".into();
    row.has_poll = false;
    row.poll_id = "".into();
    row.poll_question = "".into();
    apply_reactions_to_item(row, &[]);
}

const MAX_SLINT_IMAGE_BYTES: u64 = 25 * 1024 * 1024;

fn load_slint_image(path: &Path) -> Option<slint::Image> {
    if is_unc_path(path) {
        warn!(path = %path.display(), "Rechazada imagen en ruta UNC no segura");
        return None;
    }
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(err) => {
            warn!(path = %path.display(), error = %err, "No se pudo leer metadatos de imagen");
            return None;
        }
    };
    if !meta.is_file() || meta.len() > MAX_SLINT_IMAGE_BYTES {
        warn!(
            path = %path.display(),
            bytes = meta.len(),
            "Imagen omitida por no ser archivo regular o superar límite de tamaño"
        );
        return None;
    }
    match slint::Image::load_from_path(path) {
        Ok(img) => Some(img),
        Err(err) => {
            warn!(path = %path.display(), error = %err, "No se pudo cargar imagen en Slint");
            None
        }
    }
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

fn empty_chat_message_item() -> ChatMessageItem {
    ChatMessageItem {
        msg_id: 0,
        db_id: 0,
        wire_id: "".into(),
        sender_id: "".into(),
        sender_full_id: "".into(),
        sender: "".into(),
        timestamp: "".into(),
        date_label: "".into(),
        text: "".into(),
        display_text: "".into(),
        reply_sender: "".into(),
        reply_text: "".into(),
        display_reply_text: "".into(),
        link_url: "".into(),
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
        is_system: false,
        is_own: false,
        is_edited: false,
        is_deleted: false,
        is_forwarded: false,
        forward_sender: "".into(),
        is_selected: false,
        is_pinned: false,
        is_starred: false,
        is_search_match: false,
        is_search_active: false,
        is_group_first: true,
        is_group_last: true,
        is_channel_scope: true,
        author_color: slint_rgb(author_color_rgb("")),
        reply_author_color: slint_rgb(author_color_rgb("")),
        reply_target_id: 0,
        has_mention: false,
        full_timestamp: "".into(),
        delivery_status: i32::from(DELIVERY_SENT),
        has_code_block: false,
        code_lang: "".into(),
        code_body: "".into(),
        display_code_body: "".into(),
        react_0_emoji: "".into(),
        react_0_count: 0,
        react_0_mine: false,
        react_1_emoji: "".into(),
        react_1_count: 0,
        react_1_mine: false,
        react_2_emoji: "".into(),
        react_2_count: 0,
        react_2_mine: false,
        react_3_emoji: "".into(),
        react_3_count: 0,
        react_3_mine: false,
        react_more_count: 0,
        react_summary_text: "".into(),
        has_poll: false,
        poll_id: "".into(),
        poll_question: "".into(),
        poll_total_votes: 0,
        poll_allow_multiple: false,
        poll_opt_0_text: "".into(),
        poll_opt_0_votes: 0,
        poll_opt_0_pct: 0,
        poll_opt_0_mine: false,
        poll_opt_1_text: "".into(),
        poll_opt_1_votes: 0,
        poll_opt_1_pct: 0,
        poll_opt_1_mine: false,
        poll_opt_2_text: "".into(),
        poll_opt_2_votes: 0,
        poll_opt_2_pct: 0,
        poll_opt_2_mine: false,
        poll_opt_3_text: "".into(),
        poll_opt_3_votes: 0,
        poll_opt_3_pct: 0,
        poll_opt_3_mine: false,
    }
}

fn apply_reactions_to_item(item: &mut ChatMessageItem, list: &[ReactionSummary]) {
    item.react_0_emoji = "".into();
    item.react_0_count = 0;
    item.react_0_mine = false;
    item.react_1_emoji = "".into();
    item.react_1_count = 0;
    item.react_1_mine = false;
    item.react_2_emoji = "".into();
    item.react_2_count = 0;
    item.react_2_mine = false;
    item.react_3_emoji = "".into();
    item.react_3_count = 0;
    item.react_3_mine = false;

    if let Some(r) = list.first() {
        item.react_0_emoji = r.emoji.clone().into();
        item.react_0_count = r.count as i32;
        item.react_0_mine = r.includes_self;
    }
    if let Some(r) = list.get(1) {
        item.react_1_emoji = r.emoji.clone().into();
        item.react_1_count = r.count as i32;
        item.react_1_mine = r.includes_self;
    }
    if let Some(r) = list.get(2) {
        item.react_2_emoji = r.emoji.clone().into();
        item.react_2_count = r.count as i32;
        item.react_2_mine = r.includes_self;
    }
    if let Some(r) = list.get(3) {
        item.react_3_emoji = r.emoji.clone().into();
        item.react_3_count = r.count as i32;
        item.react_3_mine = r.includes_self;
    }
    item.react_more_count = list.len().saturating_sub(4) as i32;
    item.react_summary_text = list
        .iter()
        .map(|r| {
            if r.includes_self {
                format!("{} {} (tú)", r.emoji, r.count)
            } else {
                format!("{} {}", r.emoji, r.count)
            }
        })
        .collect::<Vec<_>>()
        .join("  ·  ")
        .into();
}

fn apply_poll_to_item(item: &mut ChatMessageItem, poll: &PollRecord) {
    let total = poll.total_votes.max(1);
    let pct = |votes: usize| -> i32 {
        if poll.total_votes == 0 {
            0
        } else {
            ((votes * 100) / total).min(100) as i32
        }
    };
    item.has_poll = true;
    item.poll_id = poll.poll_id.clone().into();
    item.poll_question = poll.question.clone().into();
    item.poll_total_votes = poll.total_votes as i32;
    item.poll_allow_multiple = poll.allow_multiple;

    if let Some(o) = poll.options.first() {
        item.poll_opt_0_text = o.text.clone().into();
        item.poll_opt_0_votes = o.votes as i32;
        item.poll_opt_0_pct = pct(o.votes);
        item.poll_opt_0_mine = o.voted_by_self;
    }
    if let Some(o) = poll.options.get(1) {
        item.poll_opt_1_text = o.text.clone().into();
        item.poll_opt_1_votes = o.votes as i32;
        item.poll_opt_1_pct = pct(o.votes);
        item.poll_opt_1_mine = o.voted_by_self;
    }
    if let Some(o) = poll.options.get(2) {
        item.poll_opt_2_text = o.text.clone().into();
        item.poll_opt_2_votes = o.votes as i32;
        item.poll_opt_2_pct = pct(o.votes);
        item.poll_opt_2_mine = o.voted_by_self;
    } else {
        item.poll_opt_2_text = "".into();
        item.poll_opt_2_votes = 0;
        item.poll_opt_2_pct = 0;
        item.poll_opt_2_mine = false;
    }
    if let Some(o) = poll.options.get(3) {
        item.poll_opt_3_text = o.text.clone().into();
        item.poll_opt_3_votes = o.votes as i32;
        item.poll_opt_3_pct = pct(o.votes);
        item.poll_opt_3_mine = o.voted_by_self;
    } else {
        item.poll_opt_3_text = "".into();
        item.poll_opt_3_votes = 0;
        item.poll_opt_3_pct = 0;
        item.poll_opt_3_mine = false;
    }
}

fn active_scope_tuple(ui: &MainWindow) -> (&'static str, String) {
    let priv_id = ui.get_private_target_id().to_string();
    if !priv_id.is_empty() {
        ("private", priv_id)
    } else {
        ("channel", ui.get_active_channel().to_string())
    }
}

fn format_pinned_banner_snippet(msg: &StoredMessage) -> String {
    let (_, _, unfwd) = extract_forward_prefix(&msg.body);
    let (_, _, clean) = extract_quote_prefix(unfwd);
    if parse_poll_body(clean).is_some() {
        "Encuesta fijada".to_string()
    } else {
        let first_line = clean.lines().next().unwrap_or(clean).trim();
        format!("{}: {}", msg.sender_nick, first_line)
    }
}

fn refresh_pinned_banner(ui: &MainWindow, hist: &HistoryStore, scope_type: &str, scope_name: &str) {
    match hist.load_pinned(scope_type, scope_name) {
        Ok(list) if !list.is_empty() => {
            let latest = &list[0];
            let snippet = format_pinned_banner_snippet(latest);
            ui.set_pinned_banner_text(snippet.into());
            ui.set_pinned_banner_count(list.len() as i32);
            ui.set_pinned_banner_db_id(latest.id as i32);
            ui.set_pinned_banner_wire_id(if latest.wire_msg_id > 0 {
                latest.wire_msg_id.to_string().into()
            } else {
                "".into()
            });
        }
        _ => {
            ui.set_pinned_banner_text("".into());
            ui.set_pinned_banner_count(0);
            ui.set_pinned_banner_db_id(0);
            ui.set_pinned_banner_wire_id("".into());
        }
    }
}

fn refresh_offline_queue_count(
    ui: &MainWindow,
    hist: &HistoryStore,
    scope_type: &str,
    scope_name: &str,
) {
    if scope_type == "private" {
        let cnt = hist
            .load_outbox_for_peer(scope_name)
            .map(|v| v.len() as i32)
            .unwrap_or(0);
        ui.set_offline_queue_count(cnt);
    } else {
        ui.set_offline_queue_count(0);
    }
}

fn row_matches_sender(row: &ChatMessageItem, sender_full: &str, sender_short: &str) -> bool {
    let row_full = row.sender_full_id.as_str();
    if !row_full.is_empty() && !sender_full.is_empty() {
        row_full == sender_full
    } else if !sender_short.is_empty() {
        row.sender_id.as_str() == sender_short
    } else {
        true
    }
}

fn resolve_row_sender_peer_id(
    ui: &MainWindow,
    dir: &Arc<Mutex<HashMap<String, PeerDirEntry>>>,
    local_peer: PeerId,
    db_id: i32,
    wire_str: &str,
) -> (String, String, Option<PeerId>) {
    let local_full = local_peer.to_string();
    let local_short = local_peer.short_hex();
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
                    if row.is_own {
                        return (local_full, local_short, Some(local_peer));
                    }
                    let r_full = row.sender_full_id.to_string();
                    let r_short = row.sender_id.to_string();
                    let parsed = PeerId::from_hex(&r_full).or_else(|| {
                        dir.lock()
                            .ok()
                            .and_then(|g| g.get(&r_short).map(|e| e.peer_id))
                    });
                    let key_full = if !r_full.is_empty() {
                        r_full
                    } else if let Some(pid) = parsed {
                        pid.to_string()
                    } else {
                        String::new()
                    };
                    return (key_full, r_short, parsed);
                }
            }
        }
    }
    (String::new(), String::new(), None)
}

fn refresh_scope_reactions_in_ui(
    ui: &MainWindow,
    hist: &HistoryStore,
    scope_type: &str,
    scope_name: &str,
    local_short: &str,
) {
    let Ok(map) = hist.load_reactions_for_scope(scope_type, scope_name, local_short) else {
        return;
    };
    if let Some(model) = ui
        .get_messages()
        .as_any()
        .downcast_ref::<VecModel<ChatMessageItem>>()
    {
        for i in 0..model.row_count() {
            if let Some(mut row) = model.row_data(i) {
                let key = row
                    .wire_id
                    .as_str()
                    .parse::<u64>()
                    .ok()
                    .or_else(|| (row.db_id > 0).then_some(row.db_id as u64))
                    .unwrap_or(0);
                if key > 0 {
                    let list = lookup_reactions(
                        &map,
                        row.sender_full_id.as_str(),
                        row.sender_id.as_str(),
                        key,
                    );
                    apply_reactions_to_item(&mut row, list);
                    model.set_row_data(i, row);
                }
            }
        }
    }
}

fn refresh_poll_in_ui(ui: &MainWindow, hist: &HistoryStore, poll_id: &str, local_short: &str) {
    let Ok(Some(poll)) = hist.load_poll(poll_id, local_short) else {
        return;
    };
    if let Some(model) = ui
        .get_messages()
        .as_any()
        .downcast_ref::<VecModel<ChatMessageItem>>()
    {
        for i in 0..model.row_count() {
            if let Some(mut row) = model.row_data(i)
                && row.has_poll
                && row.poll_id.as_str() == poll_id
            {
                apply_poll_to_item(&mut row, &poll);
                model.set_row_data(i, row);
                break;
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
    sender_full_id: &str,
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
    build_chat_item_checked(
        msg_id,
        db_id,
        wire_id,
        sender_id,
        sender_full_id,
        sender,
        timestamp,
        body,
        is_system,
        is_own,
        is_edited,
        avatar,
        has_avatar,
        playing_audio_path,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_chat_item_checked(
    msg_id: i32,
    db_id: i32,
    wire_id: &str,
    sender_id: &str,
    sender_full_id: &str,
    sender: &str,
    timestamp: String,
    body: &str,
    is_system: bool,
    is_own: bool,
    is_edited: bool,
    avatar: slint::Image,
    has_avatar: bool,
    playing_audio_path: &str,
    allow_media_tags: bool,
) -> ChatMessageItem {
    let (is_forwarded, forward_sender, unfwd_body) = if is_system {
        (false, String::new(), body)
    } else {
        extract_forward_prefix(body)
    };
    let (reply_sender, reply_text, inner_body) = if is_system {
        (String::new(), String::new(), unfwd_body)
    } else {
        extract_quote_prefix(unfwd_body)
    };

    let mut item = empty_chat_message_item();
    item.msg_id = msg_id;
    item.db_id = db_id;
    item.wire_id = wire_id.into();
    item.sender_id = sender_id.into();
    item.sender_full_id = sender_full_id.into();
    item.sender = sender.into();
    item.timestamp = timestamp.into();
    item.reply_sender = reply_sender.into();
    item.display_reply_text = soft_wrap_long_tokens(&reply_text).into();
    item.reply_text = reply_text.into();
    item.avatar = avatar;
    item.has_avatar = has_avatar;
    item.is_system = is_system;
    item.is_own = is_own;
    item.is_edited = is_edited;
    item.is_forwarded = is_forwarded;
    item.forward_sender = forward_sender.into();
    let akey = if !sender_id.is_empty() {
        sender_id
    } else {
        sender
    };
    item.author_color = slint_rgb(author_color_rgb(akey));
    item.reply_author_color = slint_rgb(author_color_rgb(item.reply_sender.as_str()));

    let parse_media = !is_system && allow_media_tags;

    if parse_media && let Some(poll_id) = parse_poll_body(inner_body) {
        item.has_poll = true;
        item.poll_id = poll_id.into();
        item.poll_question = "Encuesta".into();
        return item;
    }

    if parse_media && let Some((folder_path, count, folder_name)) = parse_folder_body(inner_body) {
        let meta = if count > 0 {
            format!("Carpeta · {count} archivo(s)")
        } else {
            "Carpeta".to_string()
        };
        item.display_text = soft_wrap_long_tokens(&folder_name).into();
        item.text = folder_name.into();
        item.link_url = folder_path.to_string_lossy().as_ref().into();
        item.has_folder = true;
        item.file_meta = meta.into();
        return item;
    }

    if parse_media && let Some((audio_path, secs)) = parse_audio_body(inner_body) {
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
        item.display_text = soft_wrap_long_tokens(&file_name).into();
        item.text = file_name.into();
        item.link_url = path_str.clone().into();
        item.has_audio = true;
        item.audio_duration = dur.into();
        item.audio_playing = !playing_audio_path.is_empty() && playing_audio_path == path_str;
        return item;
    }

    if parse_media && let Some((file_path, meta, file_name)) = parse_file_body(inner_body) {
        item.display_text = soft_wrap_long_tokens(&file_name).into();
        item.text = file_name.into();
        item.link_url = file_path.to_string_lossy().as_ref().into();
        item.has_file = true;
        item.file_meta = meta.into();
        return item;
    }

    if parse_media && let Some((img_path, caption)) = parse_image_body(inner_body) {
        let img_opt = load_slint_image(&img_path);
        let has_image = img_opt.is_some();
        let display_text = if caption.is_empty() && !has_image {
            format!("[Imagen: {}]", img_path.display())
        } else {
            caption
        };
        item.display_text = soft_wrap_long_tokens(&display_text).into();
        item.text = display_text.into();
        item.link_url = img_path.to_string_lossy().as_ref().into();
        item.image = img_opt.unwrap_or_default();
        item.has_image = has_image;
        return item;
    }

    let url = extract_first_url(inner_body);
    item.link_url = url.into();
    if is_system {
        item.display_text = soft_wrap_long_tokens(inner_body).into();
        item.text = inner_body.into();
    } else {
        let md = parse_markdown_message(inner_body);
        item.display_text = soft_wrap_long_tokens(&md.prose_text).into();
        item.text = md.prose_text.into();
        item.has_code_block = md.has_code_block;
        item.code_lang = md.code_lang.into();
        item.display_code_body = soft_wrap_long_tokens(&md.code_body).into();
        item.code_body = md.code_body.into();
    }
    item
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
        warn!(
            target_short,
            source = source_label,
            "Envío de adjunto cancelado: el contacto no está conectado"
        );
        system_chat(
            ui,
            source_label,
            "El contacto seleccionado no está conectado en este momento.".to_string(),
        );
        return;
    }
    info!(
        source = source_label,
        path_count = paths.len(),
        target_count = targets.len(),
        private_target = !target_short.is_empty(),
        "Despachando archivo(s)/carpeta/imagen al chat y red P2P"
    );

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

        let local_full = ui.get_local_peer_full().to_string();
        let db_id = match hist.insert_message(&StoredMessage {
            id: 0,
            scope_type: scope_type.to_string(),
            scope_name: scope_name.clone(),
            sender_peer_id: local_short.to_string(),
            sender_peer_full: local_full.clone(),
            sender_nick: my_nick.clone(),
            body: body.clone(),
            is_system: false,
            timestamp_unix_ms: now_ms,
            wire_msg_id: 0,
            is_edited: false,
            is_deleted: false,
            is_pinned: false,
            is_starred: false,
            delivery_status: DELIVERY_SENT,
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
                &local_full,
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

fn resolve_is_dark(cfg: &AppConfig) -> bool {
    match cfg.appearance.theme {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => is_windows_dark_mode(),
    }
}

fn sync_window_geometry_to_config(window_title: &str, cfg_arc: &Arc<Mutex<AppConfig>>) -> bool {
    let Some(snap) = get_window_placement_by_title(window_title) else {
        return false;
    };
    let Ok(mut cfg) = cfg_arc.lock() else {
        return false;
    };
    let mut changed = false;
    if snap.is_normal_rect {
        let w = snap.width.max(core::config::MIN_WINDOW_WIDTH);
        let h = snap.height.max(core::config::MIN_WINDOW_HEIGHT);
        if cfg.window.width != w
            || cfg.window.height != h
            || cfg.window.x != Some(snap.x)
            || cfg.window.y != Some(snap.y)
            || cfg.window.maximized
        {
            cfg.window.width = w;
            cfg.window.height = h;
            cfg.window.x = Some(snap.x);
            cfg.window.y = Some(snap.y);
            cfg.window.maximized = false;
            changed = true;
        }
    } else if snap.maximized && !cfg.window.maximized {
        cfg.window.maximized = true;
        changed = true;
    }
    changed
}

fn flush_window_geometry(window_title: &str, cfg_arc: &Arc<Mutex<AppConfig>>, cfg_path: &Path) {
    let _ = sync_window_geometry_to_config(window_title, cfg_arc);
    if let Ok(cfg) = cfg_arc.lock()
        && let Err(err) = cfg.save(cfg_path)
    {
        warn!(error = %err, "Error guardando geometría de ventana");
    }
}

fn compute_effective_performance_profile(cfg: &AppConfig) -> (&'static str, bool, bool) {
    let sys_hc = is_windows_high_contrast();
    let sys_no_transp = !is_windows_transparency_enabled();
    let sys_reduced_motion = is_windows_reduced_motion();
    let ram_mb = system_ram_mb();
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    let rdp = is_windows_remote_session();
    let battery_saver = is_on_battery_saver();

    let profile = match cfg.appearance.performance_profile {
        PerformanceProfile::Full => PerformanceProfile::Full,
        PerformanceProfile::Balanced => PerformanceProfile::Balanced,
        PerformanceProfile::Lite => PerformanceProfile::Lite,
        PerformanceProfile::Auto => {
            if rdp || battery_saver || sys_hc || (ram_mb > 0 && ram_mb < 4_096) || cores <= 2 {
                PerformanceProfile::Lite
            } else if sys_no_transp || sys_reduced_motion || (ram_mb > 0 && ram_mb < 8_192) {
                PerformanceProfile::Balanced
            } else {
                PerformanceProfile::Full
            }
        }
    };

    let (label, force_solid, force_no_anim) = match profile {
        PerformanceProfile::Full => ("Completo", false, false),
        PerformanceProfile::Balanced => ("Equilibrado", false, false),
        PerformanceProfile::Lite => ("Ligero", true, true),
        PerformanceProfile::Auto => ("Automático", false, false),
    };
    let eff_no_transp =
        cfg.appearance.reduce_transparency || sys_hc || sys_no_transp || force_solid;
    let eff_no_anim = cfg.appearance.reduce_animations || sys_reduced_motion || force_no_anim;
    (label, eff_no_transp, eff_no_anim)
}

fn apply_saved_appearance(ui: &MainWindow, cfg: &AppConfig, window_title: &str) {
    let os_dark = is_windows_dark_mode();
    let is_dark = match cfg.appearance.theme {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => os_dark,
    };
    sync_clock_prefs(cfg);
    let (profile_label, eff_no_transp, eff_no_anim) = compute_effective_performance_profile(cfg);
    ui.set_performance_profile_status(profile_label.into());
    ui.invoke_set_high_contrast(is_windows_high_contrast());
    ui.invoke_set_reduce_transparency(eff_no_transp);
    ui.invoke_set_reduced_motion(eff_no_anim);
    let layout_idx = match cfg.appearance.message_layout {
        MessageLayout::Compact => 0,
        MessageLayout::Bubbles => 1,
        MessageLayout::Cards => 2,
        MessageLayout::Irc => 3,
        MessageLayout::Messenger => 4,
    };
    let accent_source_idx = match cfg.appearance.accent_source {
        AccentSource::System => 0,
        AccentSource::Preset => 1,
    };
    let theme_idx = match cfg.appearance.theme {
        ThemeMode::System => 0,
        ThemeMode::Light => 1,
        ThemeMode::Dark => 2,
    };
    apply_system_accent_to_ui(ui, windows_accent_color_rgb());
    ui.invoke_set_os_dark_mode(os_dark);
    ui.invoke_apply_theme_mode(theme_idx);
    ui.invoke_apply_appearance(
        accent_source_idx,
        i32::from(cfg.appearance.accent_index),
        layout_idx,
        cfg.appearance.show_avatars_in_chat,
        i32::from(cfg.appearance.message_density),
        i32::from(cfg.appearance.bubble_radius),
        i32::from(cfg.appearance.chat_bg_preset),
        parse_hex_color(&cfg.appearance.chat_bg_custom, is_dark),
    );
    ui.invoke_set_overlay_sidebars(cfg.appearance.overlay_sidebars);
    let req_material = if eff_no_transp {
        0
    } else {
        cfg.appearance.window_material
    };
    let report = set_window_appearance_by_title(window_title, req_material, is_dark, false);
    ui.invoke_apply_material_settings(
        i32::from(cfg.appearance.window_material),
        i32::from(report.effective_material),
        f32::from(cfg.appearance.surface_tint) / 100.0,
        f32::from(cfg.appearance.floating_opacity) / 100.0,
    );
    ui.invoke_set_backdrop_status(i32::from(report.effective_material), report.message.into());
}

fn build_codec_picker_options(
    caps: &CodecCaps,
    current: CodecPreference,
) -> (Vec<slint::SharedString>, Vec<CodecPreference>, i32, String) {
    let (prefs, note) = available_manual_codec_options(caps);
    let labels = prefs
        .iter()
        .map(|p| slint::SharedString::from(codec_option_label(*p)))
        .collect();
    let idx = prefs.iter().position(|p| *p == current).unwrap_or(0) as i32;
    (labels, prefs, idx, note)
}

fn to_settings_data(
    cfg: &AppConfig,
    downloads_fallback: &std::path::Path,
    preferred_nic_index: i32,
    remote_codec_index: i32,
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
        explorer_context_menu: cfg.general.explorer_context_menu,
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
        snd_call_enabled: cfg.notifications.sounds.incoming_call.enabled,
        snd_call_wav: path_to_string(&cfg.notifications.sounds.incoming_call.custom_wav_path)
            .into(),
        snd_ui_enabled: cfg.notifications.sounds.ui_interactions.enabled,
        snd_ui_wav: path_to_string(&cfg.notifications.sounds.ui_interactions.custom_wav_path)
            .into(),
        snd_remote_request_enabled: cfg.notifications.sounds.remote_request.enabled,
        snd_remote_request_wav: path_to_string(
            &cfg.notifications.sounds.remote_request.custom_wav_path,
        )
        .into(),
        save_history: cfg.privacy.save_history,
        ephemeral_mode: cfg.privacy.ephemeral_mode,
        send_typing: cfg.privacy.send_typing_indicator,
        show_deleted_placeholder: cfg.privacy.show_deleted_placeholder,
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
        time_format_index: i32::from(time_format_to_code(cfg.appearance.time_format)),
        layout_index: match cfg.appearance.message_layout {
            MessageLayout::Compact => 0,
            MessageLayout::Bubbles => 1,
            MessageLayout::Cards => 2,
            MessageLayout::Irc => 3,
            MessageLayout::Messenger => 4,
        },
        accent_source_index: match cfg.appearance.accent_source {
            AccentSource::System => 0,
            AccentSource::Preset => 1,
        },
        accent_index: i32::from(cfg.appearance.accent_index),
        show_avatars_in_chat: cfg.appearance.show_avatars_in_chat,
        message_density: i32::from(cfg.appearance.message_density),
        bubble_radius: i32::from(cfg.appearance.bubble_radius),
        window_material: i32::from(cfg.appearance.window_material),
        surface_tint: f32::from(cfg.appearance.surface_tint),
        floating_opacity: f32::from(cfg.appearance.floating_opacity),
        overlay_sidebars: cfg.appearance.overlay_sidebars,
        show_channel_leave_notices: cfg.notifications.show_channel_leave_notices,
        chat_bg_preset: i32::from(cfg.appearance.chat_bg_preset),
        chat_bg_custom: cfg.appearance.chat_bg_custom.clone().into(),
        ptt_hotkey: cfg.general.ptt_hotkey.clone().into(),
        dnd_schedule_enabled: cfg.general.dnd_schedule_enabled,
        dnd_start_hour: cfg.general.dnd_start_hour.to_string().into(),
        dnd_end_hour: cfg.general.dnd_end_hour.to_string().into(),
        dnd_auto_fullscreen: cfg.general.dnd_auto_fullscreen,
        dnd_allow_trusted_urgent: cfg.general.dnd_allow_trusted_urgent,
        enable_shared_dropzone: cfg.transfers.enable_shared_dropzone,
        enable_shared_clipboard: cfg.transfers.enable_shared_clipboard,
        dropzone_max_mb: cfg.transfers.dropzone_max_mb.to_string().into(),
        enter_to_send: cfg.general.enter_to_send,
        media_auto_download_index: match cfg.transfers.media_auto_download {
            MediaAutoDownload::Never => 0,
            MediaAutoDownload::TrustedOnly => 1,
            MediaAutoDownload::Always => 2,
        },
        reduce_transparency: cfg.appearance.reduce_transparency,
        reduce_animations: cfg.appearance.reduce_animations,
        performance_profile_index: match cfg.appearance.performance_profile {
            PerformanceProfile::Auto => 0,
            PerformanceProfile::Full => 1,
            PerformanceProfile::Balanced => 2,
            PerformanceProfile::Lite => 3,
        },
        remote_enabled: cfg.remote.enabled,
        remote_codec_index,
        remote_accel_index: cfg.remote.accel_preference.to_index(),
        remote_quality_index: cfg.remote.default_quality.to_index(),
        remote_show_stats: cfg.remote.show_stats_by_default,
        remote_show_indicator: cfg.remote.show_watching_indicator,
    }
}

fn sync_muted_channels_to_ui(ui: &MainWindow, cfg: &AppConfig) {
    let list: Vec<slint::SharedString> = cfg
        .notifications
        .muted_channels
        .iter()
        .map(|ch| slint::SharedString::from(ch.as_str()))
        .collect();
    let channels_rc = ui.get_channels();
    let mut flags = Vec::with_capacity(channels_rc.row_count());
    for i in 0..channels_rc.row_count() {
        let muted = channels_rc.row_data(i).is_some_and(|ch| {
            cfg.notifications
                .muted_channels
                .iter()
                .any(|m| m.eq_ignore_ascii_case(ch.as_str()))
        });
        flags.push(muted);
    }
    ui.set_muted_channels(ModelRc::new(VecModel::from(list)));
    ui.set_channel_muted_flags(ModelRc::new(VecModel::from(flags)));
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

fn block_peer_in_config(cfg: &mut AppConfig, peer_hex: &str) {
    if !cfg
        .privacy
        .blocked_peer_ids
        .iter()
        .any(|id| id.eq_ignore_ascii_case(peer_hex))
    {
        cfg.privacy.blocked_peer_ids.push(peer_hex.to_string());
    }
    cfg.privacy
        .trusted_peers
        .retain(|t| !t.peer_id.eq_ignore_ascii_case(peer_hex));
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

fn jump_chat_to_search_target(ui: &MainWindow) {
    ui.invoke_scroll_chat_to_search_target();
    let ui_weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(45), move || {
        if let Some(u) = ui_weak.upgrade() {
            u.invoke_scroll_chat_to_search_target();
        }
    });
}

static NEXT_LOCAL_ROW_ID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);
static JUMP_HIGHLIGHT_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn ensure_row_selectable_id(item: &mut ChatMessageItem) {
    if !item.is_system && item.msg_id == 0 && item.db_id == 0 && item.wire_id.is_empty() {
        let next = NEXT_LOCAL_ROW_ID.fetch_add(1, Ordering::Relaxed);
        item.msg_id = if next > 0 { next } else { 1 };
    }
}

fn push_chat_item(ui: &MainWindow, mut item: ChatMessageItem) {
    ensure_row_selectable_id(&mut item);
    if item.full_timestamp.is_empty() {
        item.full_timestamp = format_full_datetime_local(now_unix_ms()).into();
    }
    if let Some(model) = ui
        .get_messages()
        .as_any()
        .downcast_ref::<VecModel<ChatMessageItem>>()
    {
        model.push(item);
        recompute_message_groups(
            model,
            ui.get_private_target_id().is_empty(),
            ui.get_nickname().as_str(),
        );
        scroll_chat_to_bottom(ui);
    }
}

fn system_chat(ui: &MainWindow, sender: &str, text: String) {
    let url = extract_first_url(&text);
    let mut item = empty_chat_message_item();
    item.sender = sender.into();
    item.timestamp = format_hms_from_ms(now_unix_ms()).into();
    item.full_timestamp = format_full_datetime_local(now_unix_ms()).into();
    item.display_text = soft_wrap_long_tokens(&text).into();
    item.text = text.into();
    item.link_url = url.into();
    item.is_system = true;
    push_chat_item(ui, item);
}

fn ensure_channel_listed(ui: &MainWindow, channel: &str) {
    let mut added = false;
    if let Some(model) = ui
        .get_channels()
        .as_any()
        .downcast_ref::<VecModel<slint::SharedString>>()
    {
        for i in 0..model.row_count() {
            if let Some(existing) = model.row_data(i)
                && existing.as_str().eq_ignore_ascii_case(channel)
            {
                return;
            }
        }
        model.push(channel.into());
        added = true;
    }
    if added
        && let Some(flags) = ui
            .get_channel_muted_flags()
            .as_any()
            .downcast_ref::<VecModel<bool>>()
    {
        let muted_rc = ui.get_muted_channels();
        let mut is_muted = false;
        for i in 0..muted_rc.row_count() {
            if let Some(m) = muted_rc.row_data(i)
                && m.as_str().eq_ignore_ascii_case(channel)
            {
                is_muted = true;
                break;
            }
        }
        flags.push(is_muted);
    }
}

fn remove_channel_listed(ui: &MainWindow, channel: &str) {
    if channel == "#Main" {
        return;
    }
    let mut removed_idx = None;
    if let Some(model) = ui
        .get_channels()
        .as_any()
        .downcast_ref::<VecModel<slint::SharedString>>()
    {
        for i in 0..model.row_count() {
            if let Some(existing) = model.row_data(i)
                && existing.as_str().eq_ignore_ascii_case(channel)
            {
                model.remove(i);
                removed_idx = Some(i);
                break;
            }
        }
    }
    if let Some(idx) = removed_idx
        && let Some(flags) = ui
            .get_channel_muted_flags()
            .as_any()
            .downcast_ref::<VecModel<bool>>()
        && idx < flags.row_count()
    {
        flags.remove(idx);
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
            is_typing: false,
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

fn set_tab_typing(ui: &MainWindow, id: &str, kind: &str, is_typing: bool) {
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
                if row.is_typing != is_typing {
                    row.is_typing = is_typing;
                    model.set_row_data(i, row);
                }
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

#[allow(clippy::too_many_arguments)]
fn load_scope_messages_with_target(
    ui: &MainWindow,
    hist: &HistoryStore,
    local_short: &str,
    prof_dir: Option<&Path>,
    scope_type: &str,
    scope_name: &str,
    playing_audio_path: &str,
    target_db_id: Option<i64>,
) {
    ui.set_show_in_chat_search(false);
    ui.set_in_chat_search_query("".into());
    ui.set_in_chat_match_count(0);
    ui.set_in_chat_current_match(0);
    ui.set_active_search_index(-1);
    ui.set_selected_count(0);
    ui.set_selection_mode(false);
    JUMP_HIGHLIGHT_GEN.fetch_add(1, Ordering::Relaxed);
    let mut target_idx: Option<i32> = None;

    if let Some(model) = ui
        .get_messages()
        .as_any()
        .downcast_ref::<VecModel<ChatMessageItem>>()
    {
        model.clear();
        let settings = ui.get_settings();
        let show_ts = settings.show_timestamps;
        let short_ts = settings.short_timestamps;
        let reactions_map = hist
            .load_reactions_for_scope(scope_type, scope_name, local_short)
            .unwrap_or_default();
        let local_full = ui.get_local_peer_full().to_string();
        match hist.load_recent_including(scope_type, scope_name, target_db_id, 100) {
            Ok(saved) => {
                let now_ms = now_unix_ms();
                let mut prev_day_label = String::new();
                for m in saved {
                    let is_own = !m.is_system
                        && (m.sender_peer_id == local_short
                            || (!local_full.is_empty() && m.sender_peer_full == local_full));
                    let ts = if show_ts {
                        format_ts_from_ms(m.timestamp_unix_ms, short_ts)
                    } else {
                        String::new()
                    };
                    let day_lbl = format_day_label_local(m.timestamp_unix_ms, now_ms);
                    let row_date_label = if day_lbl != prev_day_label {
                        prev_day_label = day_lbl.clone();
                        day_lbl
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
                    let mut item = build_chat_item(
                        0,
                        m.id as i32,
                        &wire_str,
                        &m.sender_peer_id,
                        &m.sender_peer_full,
                        &m.sender_nick,
                        ts,
                        &m.body,
                        m.is_system,
                        is_own,
                        m.is_edited,
                        av_img,
                        has_av,
                        playing_audio_path,
                    );
                    item.date_label = row_date_label.into();
                    item.is_deleted = m.is_deleted;
                    if m.is_deleted {
                        item.link_url = "".into();
                    }
                    item.is_pinned = m.is_pinned && !m.is_deleted;
                    item.is_starred = m.is_starred && !m.is_deleted;
                    item.full_timestamp = format_full_datetime_local(m.timestamp_unix_ms).into();
                    item.delivery_status = i32::from(m.delivery_status);
                    if target_db_id == Some(m.id) {
                        item.is_search_match = true;
                        item.is_search_active = true;
                        target_idx = Some(model.row_count() as i32);
                    }
                    let rkey = if m.wire_msg_id > 0 {
                        m.wire_msg_id
                    } else {
                        m.id.max(0) as u64
                    };
                    let rlist = lookup_reactions(
                        &reactions_map,
                        &m.sender_peer_full,
                        &m.sender_peer_id,
                        rkey,
                    );
                    if !rlist.is_empty() {
                        apply_reactions_to_item(&mut item, rlist);
                    }
                    if item.has_poll
                        && let Ok(Some(poll)) = hist.load_poll(item.poll_id.as_str(), local_short)
                    {
                        apply_poll_to_item(&mut item, &poll);
                    }
                    model.push(item);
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
    recompute_message_groups_for_ui(ui);
    refresh_pinned_banner(ui, hist, scope_type, scope_name);
    refresh_offline_queue_count(ui, hist, scope_type, scope_name);
    if let Some(idx) = target_idx {
        ui.set_active_search_index(idx);
        jump_chat_to_search_target(ui);
    } else {
        scroll_chat_to_bottom(ui);
    }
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
    load_scope_messages_with_target(
        ui,
        hist,
        local_short,
        prof_dir,
        scope_type,
        scope_name,
        playing_audio_path,
        None,
    );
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
        ui.set_channel_topic(DEFAULT_MAIN_TOPIC.into());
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

    if let Some(ui) = ui_weak.upgrade() {
        system_chat(&ui, "Zumbido", "Enviaste un zumbido.".to_string());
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
    if let Some(snapshot_dir) = args.snapshot.as_deref() {
        return snapshot::run_snapshots(snapshot_dir);
    }

    let paths = resolve_profile_paths(args.portable, &args.profile)?;
    let initial_send_paths = args.collected_send_paths();
    let (_log_guard, debug_log_path) = init_debug_logging(&paths.logs_dir, args.console);
    let ipc_desc_path = paths.profile_dir.join(EXPLORER_IPC_FILE);
    let _instance_guard = match try_acquire_profile_mutex(&paths.profile_name)? {
        Some(guard) => guard,
        None => {
            if forward_args_to_running_instance(&ipc_desc_path, &initial_send_paths) {
                return Ok(());
            }
            anyhow::bail!(
                "Ya existe una instancia activa de LanEco para el perfil '{}'.",
                paths.profile_name
            );
        }
    };

    let (mut config, config_warning) =
        AppConfig::load_or_create_with_warning(&paths.config_path, &paths.downloads_dir)?;
    if let Some(ref warn_msg) = config_warning {
        warn!(warning = %warn_msg, "Configuración recuperada");
    }
    if let Some(port) = args.port {
        config.network.quic_port = port;
    }
    if let Some(ref nick) = args.nick {
        config.general.nickname = nick.clone();
    }
    register_windows_toast_identity("LanEco");
    if let Err(err) = set_explorer_context_menu(
        config.general.explorer_context_menu,
        &paths.profile_name,
        args.portable,
    ) {
        debug!(
            error = %err,
            "Aviso configurando menú contextual del Explorador"
        );
    }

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

    let tokio_workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(2, 4);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(tokio_workers)
        .enable_all()
        .thread_name("laneco-tokio")
        .build()
        .context("No se pudo iniciar el runtime Tokio")?;

    let removed_parts =
        sweep_stale_laneco_part_files(&paths.downloads_dir, Duration::from_secs(24 * 3600));
    if removed_parts > 0 {
        info!(
            removed = removed_parts,
            "Archivos parciales huérfanos eliminados al iniciar"
        );
    }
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
    let restored_geom = validate_window_geometry(&config.window, &enumerate_monitor_work_areas());
    main_window
        .window()
        .set_size(PhysicalSize::new(restored_geom.width, restored_geom.height));
    let initial_geom_applied = Arc::new(AtomicBool::new(false));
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
    main_window.set_app_build_label(env!("LANECO_BUILD_LABEL").into());
    if let Some(warn_msg) = config_warning {
        main_window.set_config_warning_banner(warn_msg.into());
    }
    sync_muted_channels_to_ui(&main_window, &config);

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
        "Solo equipo local".into()
    } else {
        nics_summary.into()
    });
    main_window.set_trusted_peers_summary(trusted_summary.into());
    main_window.set_blocked_peers_summary(blocked_summary.into());
    let local_codec_caps = detect_local_codec_caps(CodecPreference::Auto, AccelPreference::Auto);
    let (codec_labels, codec_raw_list, init_codec_index, codec_note) =
        build_codec_picker_options(&local_codec_caps, config.remote.preferred_codec);
    main_window.set_remote_codec_options(ModelRc::new(VecModel::from(codec_labels)));
    main_window.set_remote_codec_note(codec_note.into());
    main_window.set_remote_blocked_summary(format_remote_blocked_summary(&config).into());
    main_window.set_chat_font_px(f32::from(config.appearance.chat_font_size.clamp(10, 26)));
    let init_os_dark = is_windows_dark_mode();
    let init_bg_dark = match config.appearance.theme {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => init_os_dark,
    };
    sync_clock_prefs(&config);
    apply_system_accent_to_ui(&main_window, windows_accent_color_rgb());
    main_window.invoke_apply_appearance(
        match config.appearance.accent_source {
            AccentSource::System => 0,
            AccentSource::Preset => 1,
        },
        i32::from(config.appearance.accent_index),
        match config.appearance.message_layout {
            MessageLayout::Compact => 0,
            MessageLayout::Bubbles => 1,
            MessageLayout::Cards => 2,
            MessageLayout::Irc => 3,
            MessageLayout::Messenger => 4,
        },
        config.appearance.show_avatars_in_chat,
        i32::from(config.appearance.message_density),
        i32::from(config.appearance.bubble_radius),
        i32::from(config.appearance.chat_bg_preset),
        parse_hex_color(&config.appearance.chat_bg_custom, init_bg_dark),
    );
    main_window.invoke_apply_material_settings(
        i32::from(config.appearance.window_material),
        i32::from(config.appearance.window_material),
        f32::from(config.appearance.surface_tint) / 100.0,
        f32::from(config.appearance.floating_opacity) / 100.0,
    );
    main_window.invoke_set_overlay_sidebars(config.appearance.overlay_sidebars);
    main_window.set_ptt_hotkey_label(config.general.ptt_hotkey.clone().into());
    main_window.set_settings(to_settings_data(
        &config,
        &paths.downloads_dir,
        init_nic_index,
        init_codec_index,
    ));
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
    let voice_player = VoicePlayer::new();
    let ringtone_player = CallRingtonePlayer::new();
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
        is_typing: false,
    }]));
    let peers_model = Rc::new(VecModel::<PeerItem>::default());
    let messages_model = Rc::new(VecModel::<ChatMessageItem>::default());
    let transfers_model = Rc::new(VecModel::<TransferItem>::default());
    let dropzone_model = Rc::new(VecModel::<DropzoneItem>::default());
    let search_results_model = Rc::new(VecModel::<SearchResultItem>::default());
    let local_short_init = identity.peer_id().short_hex();
    let local_full_init = identity.peer_id().to_string();
    let init_reactions = history
        .load_reactions_for_scope("channel", "#Main", &local_short_init)
        .unwrap_or_default();

    match history.load_recent("channel", "#Main", 100) {
        Ok(saved) => {
            let show_ts = config.appearance.show_timestamps;
            let short_ts = config.appearance.short_timestamps;
            let own_av = if main_window.get_has_avatar() {
                Some(main_window.get_avatar_image())
            } else {
                None
            };
            let now_ms = now_unix_ms();
            let mut prev_day_label = String::new();
            for m in saved {
                let is_own = !m.is_system
                    && (m.sender_peer_id == local_short_init
                        || m.sender_peer_full == local_full_init);
                let ts = if show_ts {
                    format_ts_from_ms(m.timestamp_unix_ms, short_ts)
                } else {
                    String::new()
                };
                let day_lbl = format_day_label_local(m.timestamp_unix_ms, now_ms);
                let row_date_label = if day_lbl != prev_day_label {
                    prev_day_label = day_lbl.clone();
                    day_lbl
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
                let mut item = build_chat_item(
                    0,
                    m.id as i32,
                    &wire_str,
                    &m.sender_peer_id,
                    &m.sender_peer_full,
                    &m.sender_nick,
                    ts,
                    &m.body,
                    m.is_system,
                    is_own,
                    m.is_edited,
                    av_img,
                    has_av,
                    "",
                );
                item.date_label = row_date_label.into();
                item.is_deleted = m.is_deleted;
                if m.is_deleted {
                    item.link_url = "".into();
                }
                item.is_pinned = m.is_pinned && !m.is_deleted;
                item.delivery_status = i32::from(m.delivery_status);
                let rkey = if m.wire_msg_id > 0 {
                    m.wire_msg_id
                } else {
                    m.id.max(0) as u64
                };
                let rlist = lookup_reactions(
                    &init_reactions,
                    &m.sender_peer_full,
                    &m.sender_peer_id,
                    rkey,
                );
                if !rlist.is_empty() {
                    apply_reactions_to_item(&mut item, rlist);
                }
                if item.has_poll
                    && let Ok(Some(poll)) =
                        history.load_poll(item.poll_id.as_str(), &local_short_init)
                {
                    apply_poll_to_item(&mut item, &poll);
                }
                messages_model.push(item);
            }
        }
        Err(err) => {
            error!(error = %err, "Error cargando historial inicial de #Main");
        }
    }

    recompute_message_groups(&messages_model, true, config.general.nickname.as_str());
    main_window.set_channels(ModelRc::from(channels_model));
    main_window.set_chat_tabs(ModelRc::from(chat_tabs_model));
    main_window.set_peers(ModelRc::from(peers_model));
    main_window.set_messages(ModelRc::from(messages_model));
    main_window.set_transfers(ModelRc::from(transfers_model));
    main_window.set_dropzone_items(ModelRc::from(dropzone_model));
    main_window.set_search_results(ModelRc::from(search_results_model));
    sync_emoji_recents_model(&main_window, &config.appearance.recent_emojis);
    sync_emoji_results_model(&main_window, "");
    refresh_pinned_banner(&main_window, &history, "channel", "#Main");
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
    let codec_raw_prefs = Arc::new(Mutex::new(codec_raw_list));
    let peer_directory: Arc<Mutex<HashMap<String, PeerDirEntry>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let local_dropzone_paths: Arc<Mutex<HashMap<String, PathBuf>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let channel_topics: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(HashMap::new()));
    let peer_notice_tracker: Arc<Mutex<PeerNoticeTracker>> = Arc::new(Mutex::new(
        PeerNoticeTracker::new(Duration::from_secs(PEER_NOTICE_COOLDOWN_SECS)),
    ));
    let dnd_auto_active = Arc::new(AtomicBool::new(false));
    let voice_state = Arc::new(Mutex::new(VoiceCallSession::default()));
    let live_voice_playback: Arc<Mutex<Option<LiveVoicePlayback>>> = Arc::new(Mutex::new(None));
    let remote_state = Arc::new(Mutex::new(RemoteShared {
        audit_store: Some(history.clone()),
        ..RemoteShared::default()
    }));
    sync_remote_audit_to_ui(&main_window, &history);
    let explorer_state = Arc::new(Mutex::new(ExplorerQueueState::default()));
    let transfer_ids: Arc<Mutex<TransferIdRegistry>> =
        Arc::new(Mutex::new(TransferIdRegistry::default()));
    let remote_viewer_owner: Rc<RefCell<Option<Rc<RemoteViewerWindow>>>> =
        Rc::new(RefCell::new(None));
    let remote_pill_owner: Rc<RefCell<Option<Rc<RemoteSharePill>>>> = Rc::new(RefCell::new(None));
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
    let geom_init_tray_cb = initial_geom_applied.clone();
    let remote_tray = remote_state.clone();
    let dir_tray = peer_directory.clone();
    let hist_tray = history.clone();
    let local_short_tray = identity.peer_id().short_hex();
    let prof_dir_tray = paths.profile_dir.clone();
    let playing_tray = playing_audio_path.clone();
    let tray_self_slot: Arc<Mutex<Option<TrayController>>> = Arc::new(Mutex::new(None));
    let tray_self_cb = tray_self_slot.clone();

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
            let rem_t = remote_tray.clone();
            let dir_t = dir_tray.clone();
            let hist_t = hist_tray.clone();
            let local_short_t = local_short_tray.clone();
            let prof_dir_t = prof_dir_tray.clone();
            let playing_t = playing_tray.clone();
            let tray_slot = tray_self_cb.clone();
            let geom_init_tray = geom_init_tray_cb.clone();

            let _ = slint::invoke_from_event_loop(move || {
                let restore_win = |ui: &MainWindow| {
                    let _ = ui.show();
                    ui.window().set_minimized(false);
                    enable_drag_drop_by_title(&title);
                    if !geom_init_tray.swap(true, Ordering::SeqCst) {
                        let gx = restored_geom.x.unwrap_or(100);
                        let gy = restored_geom.y.unwrap_or(100);
                        apply_window_geometry_by_title(
                            &title,
                            gx,
                            gy,
                            restored_geom.width,
                            restored_geom.height,
                            restored_geom.maximized,
                        );
                    }
                    if let Ok(g) = cfg_m.lock() {
                        let rep = set_window_appearance_by_title(
                            &title,
                            g.appearance.window_material,
                            resolve_is_dark(&g),
                            true,
                        );
                        ui.invoke_set_backdrop_status(
                            i32::from(rep.effective_material),
                            rep.message.into(),
                        );
                    }
                    vis.store(true, Ordering::SeqCst);
                    unread.store(0, Ordering::SeqCst);
                };

                match action {
                    TrayAction::ShowWindow => {
                        if let Some(ui) = ui_w.upgrade() {
                            restore_win(&ui);
                            if let Some(tc) = tray_slot.lock().ok().and_then(|g| g.clone()) {
                                tc.set_online_peers(collect_online_tray_peers(&ui));
                            }
                        }
                    }
                    TrayAction::OpenPrivateChat { peer_id } => {
                        if let Some(ui) = ui_w.upgrade() {
                            restore_win(&ui);
                            let nick = resolve_tray_peer_nick(&ui, &dir_t, &peer_id);
                            let cur_play = playing_t.lock().map(|g| g.clone()).unwrap_or_default();
                            ui.set_show_settings(false);
                            ui.set_show_global_search(false);
                            ensure_chat_tab(&ui, &peer_id, &nick, "private");
                            reset_tab_unread(&ui, &peer_id, "private");
                            ui.set_private_target_id(peer_id.clone().into());
                            ui.set_private_target_nick(nick.into());
                            if let Ok(cfg) = cfg_m.lock() {
                                ui.set_remote_peer_blocked(cfg.remote.is_peer_blocked(&peer_id));
                            }
                            ui.set_typing_hint("".into());
                            load_scope_messages(
                                &ui,
                                &hist_t,
                                &local_short_t,
                                Some(&prof_dir_t),
                                "private",
                                &peer_id,
                                &cur_play,
                            );
                            ui.invoke_focus_chat_composer();
                            let ui_f = ui.as_weak();
                            slint::Timer::single_shot(Duration::from_millis(60), move || {
                                if let Some(u) = ui_f.upgrade() {
                                    u.invoke_focus_chat_composer();
                                }
                            });
                            if let Some(tc) = tray_slot.lock().ok().and_then(|g| g.clone()) {
                                tc.set_online_peers(collect_online_tray_peers(&ui));
                            }
                        }
                    }
                    TrayAction::RefreshPeers => {
                        if let (Some(ui), Some(tc)) = (
                            ui_w.upgrade(),
                            tray_slot.lock().ok().and_then(|g| g.clone()),
                        ) {
                            tc.set_online_peers(collect_online_tray_peers(&ui));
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
                    TrayAction::StopRemoteShare => {
                        if let Some(ui) = ui_w.upgrade() {
                            stop_remote_session_clean(
                                &ui,
                                &rem_t,
                                &h,
                                &rt_h,
                                RemoteStopReason::UserButton,
                                true,
                            );
                        }
                    }
                    TrayAction::Quit => {
                        if let Some(ui) = ui_w.upgrade() {
                            stop_remote_session_clean(
                                &ui,
                                &rem_t,
                                &h,
                                &rt_h,
                                RemoteStopReason::UserButton,
                                true,
                            );
                        }
                        let _ = slint::quit_event_loop();
                    }
                }
            });
        },
    )?;
    if let Ok(mut slot) = tray_self_slot.lock() {
        *slot = Some(tray_ctrl.clone());
    }
    if let Ok(mut rs) = remote_state.lock() {
        rs.tray = Some(tray_ctrl.clone());
    }

    let _ipc_guard = {
        let ui_ipc = main_window.as_weak();
        let exp_ipc = explorer_state.clone();
        let vis_ipc = is_window_visible.clone();
        let unread_ipc = unread_count.clone();
        let title_ipc = window_title.clone();
        let geom_init_ipc = initial_geom_applied.clone();
        let cfg_ipc = shared_config.clone();
        let tray_ipc = tray_ctrl.clone();
        match start_profile_ipc_server(
            &paths.profile_dir,
            Arc::new(move |incoming_paths, should_focus| {
                let ui_w = ui_ipc.clone();
                let exp_q = exp_ipc.clone();
                let vis = vis_ipc.clone();
                let unread = unread_ipc.clone();
                let title = title_ipc.clone();
                let geom_init = geom_init_ipc.clone();
                let cfg_m = cfg_ipc.clone();
                let tc = tray_ipc.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = ui_w.upgrade() else {
                        return;
                    };
                    if should_focus || !incoming_paths.is_empty() {
                        let _ = ui.show();
                        ui.window().set_minimized(false);
                        enable_drag_drop_by_title(&title);
                        if !geom_init.swap(true, Ordering::SeqCst) {
                            let gx = restored_geom.x.unwrap_or(100);
                            let gy = restored_geom.y.unwrap_or(100);
                            apply_window_geometry_by_title(
                                &title,
                                gx,
                                gy,
                                restored_geom.width,
                                restored_geom.height,
                                restored_geom.maximized,
                            );
                        }
                        if let Ok(g) = cfg_m.lock() {
                            let rep = set_window_appearance_by_title(
                                &title,
                                g.appearance.window_material,
                                resolve_is_dark(&g),
                                true,
                            );
                            ui.invoke_set_backdrop_status(
                                i32::from(rep.effective_material),
                                rep.message.into(),
                            );
                        }
                        focus_window_by_title(&title);
                        vis.store(true, Ordering::SeqCst);
                        unread.store(0, Ordering::SeqCst);
                        tc.set_online_peers(collect_online_tray_peers(&ui));
                    }
                    if !incoming_paths.is_empty() {
                        let (summary, seq) = if let Ok(mut st) = exp_q.lock() {
                            enqueue_explorer_paths(&mut st.pending_paths, incoming_paths);
                            st.debounce_seq = st.debounce_seq.wrapping_add(1);
                            let sum = format_explorer_summary(&st.pending_paths);
                            sync_explorer_peers_model(&ui, &mut st.selected_ids);
                            (sum, st.debounce_seq)
                        } else {
                            return;
                        };
                        ui.set_explorer_send_summary(summary.into());
                        ui.set_explorer_send_visible(true);
                        let ui_deb = ui.as_weak();
                        let exp_deb = exp_q.clone();
                        let title_deb = title.clone();
                        slint::Timer::single_shot(Duration::from_millis(220), move || {
                            let Some(u) = ui_deb.upgrade() else {
                                return;
                            };
                            if let Ok(mut st) = exp_deb.lock()
                                && st.debounce_seq == seq
                                && !st.pending_paths.is_empty()
                            {
                                let sum = format_explorer_summary(&st.pending_paths);
                                sync_explorer_peers_model(&u, &mut st.selected_ids);
                                u.set_explorer_send_summary(sum.into());
                                u.set_explorer_send_visible(true);
                                focus_window_by_title(&title_deb);
                            }
                        });
                    }
                });
            }),
        ) {
            Ok(g) => Some(g),
            Err(err) => {
                warn!(error = %err, "No se pudo iniciar canal local para menú contextual");
                None
            }
        }
    };

    if !initial_send_paths.is_empty() {
        if let Ok(mut st) = explorer_state.lock() {
            enqueue_explorer_paths(&mut st.pending_paths, initial_send_paths);
        }
        let ui_init_exp = main_window.as_weak();
        let exp_init = explorer_state.clone();
        let title_init = window_title.clone();
        slint::Timer::single_shot(Duration::from_millis(280), move || {
            let Some(ui) = ui_init_exp.upgrade() else {
                return;
            };
            let summary = if let Ok(mut st) = exp_init.lock() {
                if st.pending_paths.is_empty() {
                    return;
                }
                sync_explorer_peers_model(&ui, &mut st.selected_ids);
                format_explorer_summary(&st.pending_paths)
            } else {
                return;
            };
            let _ = ui.show();
            ui.window().set_minimized(false);
            focus_window_by_title(&title_init);
            ui.set_explorer_send_summary(summary.into());
            ui.set_explorer_send_visible(true);
        });
    }

    {
        let ui_w = main_window.as_weak();
        let exp_s = explorer_state.clone();
        main_window.on_explorer_toggle_peer(move |peer_id| {
            let Some(ui) = ui_w.upgrade() else {
                return;
            };
            if let Ok(mut st) = exp_s.lock() {
                let id = peer_id.to_string();
                if !st.selected_ids.remove(&id) {
                    st.selected_ids.insert(id);
                }
                sync_explorer_peers_model(&ui, &mut st.selected_ids);
            }
        });
    }
    {
        let ui_w = main_window.as_weak();
        let exp_s = explorer_state.clone();
        main_window.on_explorer_cancel_send(move || {
            if let Ok(mut st) = exp_s.lock() {
                st.pending_paths.clear();
                st.selected_ids.clear();
            }
            if let Some(ui) = ui_w.upgrade() {
                ui.set_explorer_send_visible(false);
                ui.set_explorer_send_summary("".into());
                ui.set_explorer_has_selection(false);
            }
        });
    }
    {
        let ui_w = main_window.as_weak();
        let exp_s = explorer_state.clone();
        let dir_e = peer_directory.clone();
        let cfg_e = shared_config.clone();
        let hist_e = history.clone();
        let local_short_e = identity.peer_id().short_hex();
        let h_e = p2p_handle.clone();
        let rt_e = rt.handle().clone();
        let ts_e = toast_seq.clone();
        let play_e = playing_audio_path.clone();
        let prof_e = paths.profile_dir.clone();
        main_window.on_explorer_confirm_send(move || {
            let Some(ui) = ui_w.upgrade() else {
                return;
            };
            let mut targets = Vec::new();
            let model_rc = ui.get_explorer_peers();
            if let Some(model) = model_rc
                .as_any()
                .downcast_ref::<VecModel<ExplorerPeerItem>>()
            {
                for i in 0..model.row_count() {
                    if let Some(row) = model.row_data(i)
                        && row.selected
                    {
                        targets.push((row.peer_id.to_string(), row.nickname.to_string()));
                    }
                }
            }
            if targets.is_empty() {
                show_ui_toast(&ui, &ts_e, "Selecciona al menos un equipo conectado.");
                return;
            }
            let paths_to_send = if let Ok(mut st) = exp_s.lock() {
                let taken = std::mem::take(&mut st.pending_paths);
                st.selected_ids.clear();
                taken
            } else {
                Vec::new()
            };
            ui.set_explorer_send_visible(false);
            ui.set_explorer_send_summary("".into());
            ui.set_explorer_has_selection(false);
            if paths_to_send.is_empty() {
                return;
            }
            if targets.len() == 1 {
                let (pid, nick) = &targets[0];
                let cur_play = play_e.lock().map(|g| g.clone()).unwrap_or_default();
                ensure_chat_tab(&ui, pid, nick, "private");
                reset_tab_unread(&ui, pid, "private");
                ui.set_private_target_id(pid.clone().into());
                ui.set_private_target_nick(nick.clone().into());
                load_scope_messages(
                    &ui,
                    &hist_e,
                    &local_short_e,
                    Some(&prof_e),
                    "private",
                    pid,
                    &cur_play,
                );
            }
            let count_paths = paths_to_send.len();
            let count_targets = targets.len();
            for (pid, _) in &targets {
                dispatch_outbound_paths(
                    &ui,
                    &dir_e,
                    &cfg_e,
                    &hist_e,
                    &local_short_e,
                    &h_e,
                    &rt_e,
                    pid,
                    paths_to_send.clone(),
                    "Enviar con LanEco",
                );
            }
            let toast_msg =
                format!("Enviando {count_paths} elemento(s) a {count_targets} destinatario(s).");
            show_ui_toast(&ui, &ts_e, &toast_msg);
        });
    }

    {
        let cfg_close = shared_config.clone();
        let cfg_path_close = paths.config_path.clone();
        let title_close = window_title.clone();
        let ui_weak_close = main_window.as_weak();
        let vis_close = is_window_visible.clone();
        let rem_close = remote_state.clone();
        let p2p_close = p2p_handle.clone();
        let rt_close = rt.handle().clone();
        main_window.window().on_close_requested(move || {
            flush_window_geometry(&title_close, &cfg_close, &cfg_path_close);
            let (close_to_tray, notice_shown) = cfg_close
                .lock()
                .map(|c| {
                    let g = &c.general;
                    (g.close_to_tray, g.close_to_tray_notice_shown)
                })
                .unwrap_or((false, false));
            match decide_window_close_action(close_to_tray, notice_shown) {
                WindowCloseDecision::MinimizeToTray {
                    show_first_time_notice,
                } => {
                    vis_close.store(false, Ordering::SeqCst);
                    if show_first_time_notice {
                        if let Ok(mut c) = cfg_close.lock() {
                            c.general.close_to_tray_notice_shown = true;
                            let _ = c.save(&cfg_path_close);
                        }
                        show_toast_notification(
                            "LanEco sigue en la bandeja",
                            "LanEco se minimizó al área de notificaciones. Haz doble clic en su \
                             icono para abrirlo o clic derecho para salir.",
                        );
                    }
                    CloseRequestResponse::HideWindow
                }
                WindowCloseDecision::QuitApp => {
                    if let Some(ui) = ui_weak_close.upgrade() {
                        stop_remote_session_clean(
                            &ui,
                            &rem_close,
                            &p2p_close,
                            &rt_close,
                            RemoteStopReason::UserButton,
                            true,
                        );
                    }
                    let _ = slint::quit_event_loop();
                    CloseRequestResponse::HideWindow
                }
            }
        });
    }

    let (win_tx, win_rx) = std::sync::mpsc::channel::<WinSystemEvent>();
    start_system_event_listener(config.general.global_hotkey.clone(), win_tx);

    if !(args.minimized || config.general.start_minimized) {
        let title_geom = window_title.clone();
        let geom_init_timer = initial_geom_applied.clone();
        slint::Timer::single_shot(Duration::from_millis(60), move || {
            if !geom_init_timer.swap(true, Ordering::SeqCst) {
                let gx = restored_geom.x.unwrap_or(100);
                let gy = restored_geom.y.unwrap_or(100);
                apply_window_geometry_by_title(
                    &title_geom,
                    gx,
                    gy,
                    restored_geom.width,
                    restored_geom.height,
                    restored_geom.maximized,
                );
            }
        });

        let title_dd = window_title.clone();
        let init_mat = config.appearance.window_material;
        let init_dark_dwm = init_bg_dark;
        let init_tint = f32::from(config.appearance.surface_tint) / 100.0;
        let init_float = f32::from(config.appearance.floating_opacity) / 100.0;
        let ui_weak_dwm = main_window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(320), move || {
            enable_drag_drop_by_title(&title_dd);
            let rep = set_window_appearance_by_title(&title_dd, init_mat, init_dark_dwm, true);
            if let Some(ui) = ui_weak_dwm.upgrade() {
                ui.invoke_apply_material_settings(
                    i32::from(init_mat),
                    i32::from(rep.effective_material),
                    init_tint,
                    init_float,
                );
                ui.invoke_set_backdrop_status(
                    i32::from(rep.effective_material),
                    rep.message.into(),
                );
            }
        });
    }

    let _geom_poll_timer = {
        let timer = slint::Timer::default();
        let title_poll = window_title.clone();
        let cfg_poll = shared_config.clone();
        let cfg_path_poll = paths.config_path.clone();
        let vis_poll = is_window_visible.clone();
        let geom_ready = initial_geom_applied.clone();
        let last_dirty: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(750),
            move || {
                if !geom_ready.load(Ordering::SeqCst) || !vis_poll.load(Ordering::SeqCst) {
                    return;
                }
                let changed = sync_window_geometry_to_config(&title_poll, &cfg_poll);
                if let Ok(mut dirty_guard) = last_dirty.lock() {
                    if changed {
                        *dirty_guard = Some(Instant::now());
                    } else if let Some(ts) = *dirty_guard
                        && ts.elapsed() >= Duration::from_millis(900)
                    {
                        if let Ok(cfg) = cfg_poll.lock()
                            && let Err(err) = cfg.save(&cfg_path_poll)
                        {
                            warn!(error = %err, "Error guardando geometría de ventana");
                        }
                        *dirty_guard = None;
                    }
                }
            },
        );
        timer
    };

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
        let geom_init_bridge = initial_geom_applied.clone();
        let remote_hk = remote_state.clone();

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
                            let cfg_hk = cfg_dd.clone();
                            let geom_init_hk = geom_init_bridge.clone();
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
                                    if !geom_init_hk.swap(true, Ordering::SeqCst) {
                                        let gx = restored_geom.x.unwrap_or(100);
                                        let gy = restored_geom.y.unwrap_or(100);
                                        apply_window_geometry_by_title(
                                            &title,
                                            gx,
                                            gy,
                                            restored_geom.width,
                                            restored_geom.height,
                                            restored_geom.maximized,
                                        );
                                    }
                                    if let Ok(g) = cfg_hk.lock() {
                                        let rep = set_window_appearance_by_title(
                                            &title,
                                            g.appearance.window_material,
                                            resolve_is_dark(&g),
                                            true,
                                        );
                                        ui.invoke_set_backdrop_status(
                                            i32::from(rep.effective_material),
                                            rep.message.into(),
                                        );
                                    }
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
                        WinSystemEvent::RemoteStopHotkey => {
                            let ui_w = ui_weak_hk.clone();
                            let r_hk = remote_hk.clone();
                            let h = h_hk.clone();
                            let rt_h = rt_hk.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = ui_w.upgrade() {
                                    stop_remote_session_clean(
                                        &ui,
                                        &r_hk,
                                        &h,
                                        &rt_h,
                                        RemoteStopReason::EmergencyHotkey,
                                        true,
                                    );
                                }
                            });
                        }
                        WinSystemEvent::RemoteControlBrakeHotkey => {
                            let ui_w = ui_weak_hk.clone();
                            let r_hk = remote_hk.clone();
                            let h = h_hk.clone();
                            let rt_h = rt_hk.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = ui_w.upgrade() {
                                    revoke_remote_control_clean(
                                        &ui,
                                        &r_hk,
                                        &h,
                                        &rt_h,
                                        "Freno de emergencia Ctrl+Alt+Shift+L",
                                    );
                                }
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
        let dnd_auto_loop = dnd_auto_active.clone();
        let title_away = window_title.clone();
        let remote_away = remote_state.clone();
        rt.spawn(async move {
            let mut auto_away_active = false;
            let mut last_os_dark = is_windows_dark_mode();
            let mut last_os_accent = windows_accent_color_rgb();
            let mut last_os_24h = is_windows_24h_time();
            let mut last_utc_offset = local_utc_offset_secs();
            let mut last_reduced_motion = is_windows_reduced_motion();
            let mut last_auto_dnd = false;
            let mut sub_ticks: u32 = 0;
            let mut tick = tokio::time::interval(Duration::from_secs(4));
            loop {
                tick.tick().await;
                sub_ticks = sub_ticks.wrapping_add(1);
                let cur_os_dark = is_windows_dark_mode();
                let cur_os_accent = windows_accent_color_rgb();
                let cur_os_24h = is_windows_24h_time();
                let cur_utc_offset = local_utc_offset_secs();
                let cur_reduced_motion = is_windows_reduced_motion();
                let (theme_mode, win_material, cur_auto_dnd) = cfg_away
                    .lock()
                    .map(|c| {
                        (
                            c.appearance.theme,
                            c.appearance.window_material,
                            compute_auto_dnd(&c, &title_away),
                        )
                    })
                    .unwrap_or((ThemeMode::System, 1, false));
                if cur_auto_dnd != last_auto_dnd {
                    last_auto_dnd = cur_auto_dnd;
                    dnd_auto_loop.store(cur_auto_dnd, Ordering::SeqCst);
                    let ui_w = ui_weak_away.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = ui_w.upgrade() {
                            ui.set_dnd_auto_active(cur_auto_dnd);
                        }
                    });
                }
                if cur_os_dark != last_os_dark {
                    last_os_dark = cur_os_dark;
                    if theme_mode == ThemeMode::System {
                        let ui_w = ui_weak_away.clone();
                        let t_theme = title_away.clone();
                        let r_theme = remote_away.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = ui_w.upgrade() {
                                ui.invoke_set_os_dark_mode(cur_os_dark);
                                ui.invoke_apply_theme_mode(0);
                                let rep = set_window_appearance_by_title(
                                    &t_theme,
                                    win_material,
                                    cur_os_dark,
                                    false,
                                );
                                sync_detached_viewer_appearance(
                                    &r_theme,
                                    win_material,
                                    cur_os_dark,
                                );
                                ui.invoke_set_backdrop_status(
                                    i32::from(rep.effective_material),
                                    rep.message.into(),
                                );
                            }
                        });
                    }
                }
                if cur_os_accent != last_os_accent {
                    last_os_accent = cur_os_accent;
                    let ui_w = ui_weak_away.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = ui_w.upgrade() {
                            apply_system_accent_to_ui(&ui, cur_os_accent);
                        }
                    });
                }
                if cur_os_24h != last_os_24h || cur_utc_offset != last_utc_offset {
                    last_os_24h = cur_os_24h;
                    last_utc_offset = cur_utc_offset;
                    SYS_IS_24H_TIME.store(cur_os_24h, Ordering::Relaxed);
                    LOCAL_UTC_OFFSET_SECS.store(cur_utc_offset, Ordering::Relaxed);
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
        let hist = history.clone();
        let cfg_s = shared_config.clone();
        let dir_s = peer_directory.clone();
        let local_peer_s = identity.peer_id();
        let ts_s = toast_seq.clone();
        main_window.on_star_message_clicked(move |db_id, wire_id_str, starred| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let (stype, sname) = active_scope_tuple(&ui);
            let wire_str = wire_id_str.trim().to_string();
            let wire_id = wire_str.parse::<u64>().unwrap_or(0);
            let (target_sender_full, target_sender_short, _) =
                resolve_row_sender_peer_id(&ui, &dir_s, local_peer_s, db_id, &wire_str);
            if db_id > 0 {
                let _ = hist.set_message_starred(i64::from(db_id), starred);
            } else if wire_id > 0 {
                let _ = hist.set_message_starred_by_wire(
                    stype,
                    &sname,
                    &target_sender_full,
                    &target_sender_short,
                    wire_id,
                    starred,
                );
            }
            if let Some(model) = ui
                .get_messages()
                .as_any()
                .downcast_ref::<VecModel<ChatMessageItem>>()
            {
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i) {
                        let matches_db = db_id > 0 && row.db_id == db_id;
                        let matches_wire = !wire_str.is_empty()
                            && row.wire_id.as_str() == wire_str
                            && row_matches_sender(&row, &target_sender_full, &target_sender_short);
                        if matches_db || matches_wire {
                            row.is_starred = starred;
                            model.set_row_data(i, row);
                            break;
                        }
                    }
                }
            }
            play_ui_action_sound(&cfg_s);
            show_ui_toast(
                &ui,
                &ts_s,
                if starred {
                    "Mensaje destacado."
                } else {
                    "Se quitó de destacados."
                },
            );
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let ts_qj = toast_seq.clone();
        main_window.on_quote_jump_requested(move |target_id, sender| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let mut found_idx: Option<i32> = None;
            if let Some(model) = ui
                .get_messages()
                .as_any()
                .downcast_ref::<VecModel<ChatMessageItem>>()
            {
                for i in 0..model.row_count() {
                    if let Some(row) = model.row_data(i) {
                        let id_match =
                            target_id > 0 && (row.db_id == target_id || row.msg_id == target_id);
                        if id_match && !row.is_deleted {
                            found_idx = Some(i as i32);
                            break;
                        }
                    }
                }
                if found_idx.is_none() && !sender.is_empty() {
                    for i in (0..model.row_count()).rev() {
                        if let Some(row) = model.row_data(i)
                            && !row.is_system
                            && !row.is_deleted
                            && row.sender == sender
                        {
                            found_idx = Some(i as i32);
                            break;
                        }
                    }
                }
            }
            if let Some(idx) = found_idx {
                let generation = JUMP_HIGHLIGHT_GEN
                    .fetch_add(1, Ordering::SeqCst)
                    .wrapping_add(1);
                ui.set_quote_highlight_index(idx);
                jump_chat_to_search_target(&ui);
                let ui_clear = ui.as_weak();
                slint::Timer::single_shot(Duration::from_millis(2000), move || {
                    if JUMP_HIGHLIGHT_GEN.load(Ordering::SeqCst) == generation
                        && let Some(u) = ui_clear.upgrade()
                    {
                        u.set_quote_highlight_index(-1);
                    }
                });
            } else {
                show_ui_toast(
                    &ui,
                    &ts_qj,
                    "El mensaje original no está visible en el historial actual.",
                );
            }
        });
    }

    {
        let cfg_em = shared_config.clone();
        let cfg_path_em = paths.config_path.clone();
        let ui_weak = main_window.as_weak();
        main_window.on_emoji_used(move |emoji| {
            let em = emoji.trim().to_string();
            if em.is_empty() {
                return;
            }
            let recents = if let Ok(mut cfg) = cfg_em.lock() {
                cfg.appearance.recent_emojis.retain(|x| x != &em);
                cfg.appearance.recent_emojis.insert(0, em);
                cfg.appearance.recent_emojis.truncate(24);
                let _ = cfg.save(&cfg_path_em);
                cfg.appearance.recent_emojis.clone()
            } else {
                Vec::new()
            };
            if let Some(ui) = ui_weak.upgrade() {
                sync_emoji_recents_model(&ui, &recents);
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        main_window.on_emoji_search_changed(move |query| {
            if let Some(ui) = ui_weak.upgrade() {
                sync_emoji_results_model(&ui, query.as_str());
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let ts_nt = toast_seq.clone();
        main_window.on_notify_toast_requested(move |msg| {
            if let Some(ui) = ui_weak.upgrade() {
                show_ui_toast(&ui, &ts_nt, msg.as_str());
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
        let cfg_open = shared_config.clone();
        let dl_fallback = paths.downloads_dir.clone();
        let prof_dir = paths.profile_dir.clone();
        main_window.on_open_url_clicked(move |url| {
            let res = if url.starts_with("https://") || url.starts_with("http://") {
                open_external_url(&url)
            } else {
                let target_path = Path::new(url.as_str());
                let cfg_dl = cfg_open
                    .lock()
                    .ok()
                    .and_then(|c| c.transfers.download_dir.clone());
                let mut roots: Vec<&Path> = vec![dl_fallback.as_path(), prof_dir.as_path()];
                if let Some(ref custom_dl) = cfg_dl {
                    roots.push(custom_dl.as_path());
                }
                if is_unc_path(target_path) {
                    Err(anyhow::anyhow!(
                        "Por seguridad se bloqueó abrir una ruta de red UNC ({}).",
                        target_path.display()
                    ))
                } else if !is_path_contained_in_roots(target_path, &roots) {
                    Err(anyhow::anyhow!(
                        "Por seguridad se bloqueó abrir una ruta fuera de descargas o perfil."
                    ))
                } else if is_dangerous_executable(target_path) {
                    let _ = reveal_in_explorer(target_path);
                    Err(anyhow::anyhow!(
                        concat!(
                            "Archivo ejecutable o script ({}). ",
                            "Se abrió su carpeta para que decidas manualmente si ejecutarlo."
                        ),
                        target_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("archivo")
                    ))
                } else {
                    open_local_file(target_path)
                }
            };
            if let Err(err) = res {
                warn!(url = %url, error = %err, "Error abriendo enlace o archivo local");
                if let Some(ui) = ui_weak.upgrade() {
                    system_chat(&ui, "Seguridad", err.to_string());
                }
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let cfg_rev = shared_config.clone();
        let dl_fallback = paths.downloads_dir.clone();
        let prof_dir = paths.profile_dir.clone();
        main_window.on_reveal_path_clicked(move |path| {
            let target_path = Path::new(path.as_str());
            let cfg_dl = cfg_rev
                .lock()
                .ok()
                .and_then(|c| c.transfers.download_dir.clone());
            let mut roots: Vec<&Path> = vec![dl_fallback.as_path(), prof_dir.as_path()];
            if let Some(ref custom_dl) = cfg_dl {
                roots.push(custom_dl.as_path());
            }
            if is_unc_path(target_path) || !is_path_contained_in_roots(target_path, &roots) {
                let msg = "Por seguridad se bloqueó mostrar una ruta UNC o fuera de descargas.";
                warn!(path = %path, "{msg}");
                if let Some(ui) = ui_weak.upgrade() {
                    system_chat(&ui, "Seguridad", msg.to_string());
                }
                return;
            }
            if let Err(err) = reveal_in_explorer(target_path) {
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
                Ok(()) => "Identificador público copiado al portapapeles.".to_string(),
                Err(err) => {
                    warn!(error = %err, "Error copiando identificador al portapapeles");
                    format!("Error copiando identificador: {err}")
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
                error!(
                    path = %log_path.display(),
                    error = %err,
                    "No se pudo abrir laneco-debug.log"
                );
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
                    error!(
                        dest = %dest.display(),
                        error = %err,
                        "Error exportando log de depuración"
                    );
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
        let local_short_t = identity.peer_id().short_hex();
        main_window.on_typing_edited(move |val| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let matches = filter_slash_commands(&val);
            let trimmed = val.trim();
            let exact_cmd = if trimmed.starts_with('/') {
                let first = trimmed.split_whitespace().next().unwrap_or("");
                matches!(parse_chat_input(trimmed), ParsedInput::Command(_))
                    || SLASH_COMMANDS
                        .iter()
                        .any(|spec| spec.name.eq_ignore_ascii_case(first))
            } else {
                false
            };
            ui.set_draft_is_exact_command(exact_cmd);
            if matches.is_empty() {
                ui.set_show_slash_suggestions(false);
                ui.set_slash_suggestions(ModelRc::new(VecModel::<SlashCommandItem>::default()));
                ui.set_selected_slash_index(0);
            } else {
                let items: Vec<SlashCommandItem> = matches
                    .iter()
                    .map(|spec| SlashCommandItem {
                        name: spec.name.into(),
                        usage: spec.usage.into(),
                        desc: spec.desc.into(),
                    })
                    .collect();
                let count = items.len();
                let prev_idx = ui.get_selected_slash_index();
                if prev_idx < 0 || (prev_idx as usize) >= count {
                    ui.set_selected_slash_index(0);
                }
                ui.set_slash_suggestions(ModelRc::new(VecModel::from(items)));
                ui.set_show_slash_suggestions(true);
            }
            if let Some(mq) = extract_active_mention_query(&val) {
                let q_low = mq.to_lowercase();
                let own_nick_low = ui.get_nickname().to_lowercase();
                let peers_rc = ui.get_peers();
                let mut suggestions: Vec<MentionSuggestionItem> = Vec::new();
                let mut seen: Vec<String> = Vec::new();
                for i in 0..peers_rc.row_count() {
                    if let Some(peer) = peers_rc.row_data(i) {
                        let pid = peer.peer_id.as_str();
                        let nick = peer.nickname.as_str().trim();
                        if nick.is_empty()
                            || pid == local_short_t
                            || nick.to_lowercase() == own_nick_low
                        {
                            continue;
                        }
                        if !q_low.is_empty() && !nick.to_lowercase().contains(&q_low) {
                            continue;
                        }
                        if seen.iter().any(|s| s == nick) {
                            continue;
                        }
                        seen.push(nick.to_string());
                        suggestions.push(MentionSuggestionItem {
                            nickname: nick.into(),
                            peer_id: pid.into(),
                            status: peer.status.clone(),
                        });
                    }
                }
                suggestions.sort_by_key(|a| a.nickname.to_lowercase());
                suggestions.truncate(8);
                if suggestions.is_empty() {
                    ui.set_show_mention_suggestions(false);
                    ui.set_mention_suggestions(ModelRc::new(
                        VecModel::<MentionSuggestionItem>::default(),
                    ));
                    ui.set_selected_mention_index(0);
                } else {
                    let count = suggestions.len();
                    let prev_idx = ui.get_selected_mention_index();
                    if prev_idx < 0 || (prev_idx as usize) >= count {
                        ui.set_selected_mention_index(0);
                    }
                    ui.set_mention_suggestions(ModelRc::new(VecModel::from(suggestions)));
                    ui.set_show_mention_suggestions(true);
                }
            } else {
                ui.set_show_mention_suggestions(false);
                ui.set_mention_suggestions(ModelRc::new(
                    VecModel::<MentionSuggestionItem>::default(),
                ));
                ui.set_selected_mention_index(0);
            }
            if val.starts_with('/') {
                return;
            }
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
        let ui_weak = main_window.as_weak();
        main_window.on_slash_suggestion_selected(move |usage| {
            if let Some(ui) = ui_weak.upgrade() {
                let completed = completion_text_for_usage(&usage);
                ui.set_draft_text(completed.into());
                ui.set_show_slash_suggestions(false);
                ui.set_selected_slash_index(0);
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        main_window.on_mention_suggestion_selected(move |nick| {
            if let Some(ui) = ui_weak.upgrade() {
                let draft = ui.get_draft_text().to_string();
                let completed = complete_mention_in_draft(&draft, nick.as_str());
                ui.set_draft_text(completed.into());
                ui.set_show_mention_suggestions(false);
                ui.set_selected_mention_index(0);
            }
        });
    }

    {
        let cfg_mute = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let ui_weak = main_window.as_weak();
        let ts_mute = toast_seq.clone();
        main_window.on_toggle_channel_mute_clicked(move |ch| {
            let channel = ch.trim().to_string();
            if channel.is_empty() {
                return;
            }
            if let Ok(mut cfg) = cfg_mute.lock() {
                let muted = cfg.notifications.toggle_channel_mute(&channel);
                if let Err(err) = cfg.save(&cfg_path) {
                    warn!(error = %err, "Error guardando silencio de canal");
                }
                if let Some(ui) = ui_weak.upgrade() {
                    sync_muted_channels_to_ui(&ui, &cfg);
                    let msg = if muted {
                        format!("Notificaciones silenciadas en {channel}.")
                    } else {
                        format!("Notificaciones activadas en {channel}.")
                    };
                    show_ui_toast(&ui, &ts_mute, &msg);
                }
            }
        });
    }

    {
        let h_topic = p2p_handle.clone();
        let rt_topic = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let ts_topic = toast_seq.clone();
        let topics_set = channel_topics.clone();
        main_window.on_set_channel_topic_requested(move |ch, raw_topic| {
            let channel = ch.trim().to_string();
            let topic = raw_topic.trim().to_string();
            if channel.is_empty() {
                return;
            }
            if let Ok(mut map) = topics_set.lock() {
                if topic.is_empty() {
                    map.remove(&channel);
                } else {
                    map.insert(channel.clone(), topic.clone());
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                if ui.get_active_channel().as_str() == channel {
                    let display = if topic.is_empty() {
                        default_topic_for_channel(&channel).to_string()
                    } else {
                        topic.clone()
                    };
                    ui.set_channel_topic(display.into());
                }
                let msg = if topic.is_empty() {
                    format!("Tema restablecido en {channel}.")
                } else {
                    format!("Tema actualizado en {channel}.")
                };
                show_ui_toast(&ui, &ts_topic, &msg);
            }
            let hc = h_topic.clone();
            rt_topic.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::SetChannelTopic { channel, topic })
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
        let topics_join = channel_topics.clone();
        main_window.on_join_channel_clicked(move |raw_ch, raw_pass| {
            let Some(channel) = normalize_channel_name(raw_ch.as_str()) else {
                return;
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
                let topic_txt = topics_join
                    .lock()
                    .ok()
                    .and_then(|m| m.get(&channel).cloned())
                    .unwrap_or_else(|| default_topic_for_channel(&channel).to_string());
                ensure_channel_listed(&ui, &channel);
                ensure_chat_tab(&ui, &channel, &channel, kind);
                reset_tab_unread(&ui, &channel, kind);
                ui.set_private_target_id("".into());
                ui.set_private_target_nick("".into());
                ui.set_active_channel(channel.clone().into());
                ui.set_channel_topic(topic_txt.into());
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
                    " (grupo con contraseña)"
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
        let topics_tab = channel_topics.clone();
        let cfg_tab = shared_config.clone();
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
                if let Ok(cfg) = cfg_tab.lock() {
                    ui.set_remote_peer_blocked(cfg.remote.is_peer_blocked(&id_str));
                }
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
                let topic_txt = topics_tab
                    .lock()
                    .ok()
                    .and_then(|m| m.get(&id_str).cloned())
                    .unwrap_or_else(|| default_topic_for_channel(&id_str).to_string());
                ensure_channel_listed(&ui, &id_str);
                ensure_chat_tab(&ui, &id_str, &id_str, ch_kind);
                reset_tab_unread(&ui, &id_str, ch_kind);
                ui.set_private_target_id("".into());
                ui.set_private_target_nick("".into());
                ui.set_active_channel(id_str.clone().into());
                ui.set_channel_topic(topic_txt.into());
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
                ui.set_channel_topic(DEFAULT_MAIN_TOPIC.into());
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
        let cfg_cp = shared_config.clone();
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
                Ok(()) => {
                    play_ui_action_sound(&cfg_cp);
                    show_ui_toast(&ui, &ts, "Mensaje copiado al portapapeles.");
                }
                Err(err) => {
                    warn!(error = %err, "Error copiando mensaje");
                    system_chat(&ui, "Portapapeles", err.to_string());
                }
            }
        });
    }

    {
        struct ForwardItemInput {
            raw_text: String,
            orig_sender: String,
            link_url: String,
            code_lang: String,
            code_body: String,
            has_media_att: bool,
        }

        struct ForwardCtx<'a> {
            ui: &'a MainWindow,
            handle: &'a core::net::P2pHandle,
            rt_handle: &'a tokio::runtime::Handle,
            cfg: &'a Arc<Mutex<AppConfig>>,
            hist: &'a HistoryStore,
            dir: &'a Arc<Mutex<HashMap<String, PeerDirEntry>>>,
            local_short: &'a str,
            local_full: &'a str,
        }

        fn dispatch_forward_item(
            ctx: &ForwardCtx<'_>,
            kind_str: &str,
            id_str: &str,
            label_str: &str,
            payload: ForwardItemInput,
        ) -> Result<bool, String> {
            let text_str = payload.raw_text.trim().to_string();
            let sender_str = payload.orig_sender.trim().to_string();
            let link_str = payload.link_url.trim().to_string();

            let is_http = link_str.starts_with("http://") || link_str.starts_with("https://");
            let local_path = (!link_str.is_empty() && !is_http).then(|| PathBuf::from(&link_str));
            let local_exists = local_path.as_ref().is_some_and(|p| p.exists());

            if payload.has_media_att && !local_exists {
                return Err("El archivo multimedia original ya no existe en disco.".to_string());
            }

            let (my_nick, show_ts, short_ts) = ctx
                .cfg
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

            let (scope, scope_type, scope_name, private_target_peer) = if kind_str == "private" {
                let target_peer = ctx
                    .dir
                    .lock()
                    .ok()
                    .and_then(|g| g.get(id_str).map(|e| e.peer_id));
                let Some(tp) = target_peer else {
                    return Err(format!("{label_str} no está conectado en este momento."));
                };
                ensure_chat_tab(ctx.ui, id_str, label_str, "private");
                (ChatScope::Private, "private", id_str.to_string(), Some(tp))
            } else {
                let ch_name = if id_str.is_empty() {
                    "#Main".to_string()
                } else {
                    id_str.to_string()
                };
                let ch_kind = if ch_name == "#Main" {
                    "main"
                } else {
                    "channel"
                };
                ensure_channel_listed(ctx.ui, &ch_name);
                ensure_chat_tab(ctx.ui, &ch_name, &ch_name, ch_kind);
                (
                    ChatScope::Channel(ch_name.clone()),
                    "channel",
                    ch_name,
                    None,
                )
            };

            let is_viewing = if scope_type == "private" {
                ctx.ui.get_private_target_id().as_str() == scope_name
            } else {
                ctx.ui.get_private_target_id().is_empty()
                    && ctx.ui.get_active_channel().as_str() == scope_name
            };
            let (own_av, has_own_av) = resolve_sender_avatar(ctx.ui, None, ctx.local_short, true);

            if local_exists && let Some(path) = local_path {
                let fname = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let body = if path.is_dir() {
                    let folder_name = if fname.is_empty() {
                        "Carpeta".to_string()
                    } else {
                        fname
                    };
                    let file_count = count_dir_files(&path);
                    encode_folder_body(&path, file_count, &folder_name)
                } else if path.is_file() && is_image_file_ext(&link_str) {
                    let clean_caption = if text_str.is_empty()
                        || text_str == link_str
                        || text_str == fname
                        || text_str.starts_with("[Imagen:")
                    {
                        String::new()
                    } else {
                        text_str
                    };
                    encode_image_body(&path, &clean_caption)
                } else if path.is_file() && is_audio_file_ext(&link_str) {
                    let secs = wav_duration_secs(&path).unwrap_or(0);
                    encode_audio_body(&path, secs)
                } else if path.is_file() {
                    let file_name = if fname.is_empty() {
                        "Archivo".to_string()
                    } else {
                        fname
                    };
                    let sz = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    encode_file_body(&path, &format_bytes_human(sz), &file_name)
                } else {
                    return Ok(false);
                };

                let db_id = ctx
                    .hist
                    .insert_message(&StoredMessage {
                        id: 0,
                        scope_type: scope_type.to_string(),
                        scope_name: scope_name.clone(),
                        sender_peer_id: ctx.local_short.to_string(),
                        sender_peer_full: ctx.local_full.to_string(),
                        sender_nick: my_nick.clone(),
                        body: body.clone(),
                        is_system: false,
                        timestamp_unix_ms: now_ms,
                        wire_msg_id: 0,
                        is_edited: false,
                        is_deleted: false,
                        is_pinned: false,
                        is_starred: false,
                        delivery_status: DELIVERY_SENT,
                    })
                    .unwrap_or(0) as i32;
                if is_viewing {
                    push_chat_item(
                        ctx.ui,
                        build_chat_item(
                            0,
                            db_id,
                            "",
                            ctx.local_short,
                            ctx.local_full,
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
                let targets: Vec<PeerId> = if let Some(tp) = private_target_peer {
                    vec![tp]
                } else {
                    ctx.dir
                        .lock()
                        .map(|g| g.values().map(|e| e.peer_id).collect())
                        .unwrap_or_default()
                };
                for tp in targets {
                    let hc = ctx.handle.clone();
                    let sc = scope.clone();
                    let ps = vec![path.clone()];
                    ctx.rt_handle.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::OfferFiles {
                                target_peer: tp,
                                scope: sc,
                                paths: ps,
                            })
                            .await;
                    });
                }
                return Ok(true);
            }

            if local_path.is_some()
                && !local_exists
                && (text_str.is_empty() || text_str == link_str)
            {
                return Err("El archivo adjunto ya no existe en disco.".to_string());
            }

            let mut base_content = text_str;
            if !payload.code_body.trim().is_empty() {
                let fence = if payload.code_lang.trim().is_empty() {
                    format!("```\n{}\n```", payload.code_body)
                } else {
                    format!(
                        "```{}\n{}\n```",
                        payload.code_lang.trim(),
                        payload.code_body
                    )
                };
                if base_content.is_empty() {
                    base_content = fence;
                } else {
                    base_content = format!("{base_content}\n{fence}");
                }
            }
            if base_content.is_empty() && is_http {
                base_content = link_str;
            }
            if base_content.is_empty() {
                return Ok(false);
            }

            let (_, existing_fwd_sender, stripped_content) = extract_forward_prefix(&base_content);
            let fwd_sender = if !existing_fwd_sender.is_empty() {
                existing_fwd_sender
            } else {
                sender_str
            };
            let fwd_text = if stripped_content.trim().is_empty() {
                return Ok(false);
            } else if fwd_sender.is_empty() {
                format!("[Reenviado] {stripped_content}")
            } else {
                format!("[Reenviado de {fwd_sender}] {stripped_content}")
            };

            let wire_id = random_wire_id();
            let db_id = ctx
                .hist
                .insert_message(&StoredMessage {
                    id: 0,
                    scope_type: scope_type.to_string(),
                    scope_name: scope_name.clone(),
                    sender_peer_id: ctx.local_short.to_string(),
                    sender_peer_full: ctx.local_full.to_string(),
                    sender_nick: my_nick.clone(),
                    body: fwd_text.clone(),
                    is_system: false,
                    timestamp_unix_ms: now_ms,
                    wire_msg_id: wire_id,
                    is_edited: false,
                    is_deleted: false,
                    is_pinned: false,
                    is_starred: false,
                    delivery_status: DELIVERY_SENT,
                })
                .unwrap_or(0) as i32;
            if is_viewing {
                push_chat_item(
                    ctx.ui,
                    build_chat_item(
                        0,
                        db_id,
                        &wire_id.to_string(),
                        ctx.local_short,
                        ctx.local_full,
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
            let hc = ctx.handle.clone();
            if let Some(tp) = private_target_peer {
                ctx.rt_handle.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::SendPrivateMessage {
                            target_peer: tp,
                            text: fwd_text,
                            reply_to_msg_id: None,
                            client_msg_id: Some(wire_id),
                        })
                        .await;
                });
            } else {
                ctx.rt_handle.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::SendChannelMessage {
                            channel: scope_name,
                            text: fwd_text,
                            reply_to_msg_id: None,
                            client_msg_id: Some(wire_id),
                        })
                        .await;
                });
            }
            Ok(true)
        }

        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let cfg_fwd = shared_config.clone();
        let hist = history.clone();
        let dir_fwd = peer_directory.clone();
        let local_short_fwd = identity.peer_id().short_hex();
        let local_full_fwd = identity.peer_id().to_string();
        let ts = toast_seq.clone();
        main_window.on_forward_message_clicked(
            move |target_kind, target_id, target_label, raw_text, orig_sender, link_url| {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                let ctx = ForwardCtx {
                    ui: &ui,
                    handle: &h,
                    rt_handle: &rt_h,
                    cfg: &cfg_fwd,
                    hist: &hist,
                    dir: &dir_fwd,
                    local_short: &local_short_fwd,
                    local_full: &local_full_fwd,
                };
                let payload = ForwardItemInput {
                    raw_text: raw_text.to_string(),
                    orig_sender: orig_sender.to_string(),
                    link_url: link_url.to_string(),
                    code_lang: String::new(),
                    code_body: String::new(),
                    has_media_att: false,
                };
                match dispatch_forward_item(
                    &ctx,
                    target_kind.as_str(),
                    target_id.as_str(),
                    target_label.as_str(),
                    payload,
                ) {
                    Ok(true) => {
                        play_ui_action_sound(&cfg_fwd);
                        show_ui_toast(&ui, &ts, &format!("Reenviado a {target_label}."));
                    }
                    Ok(false) => {}
                    Err(msg) => show_ui_toast(&ui, &ts, &msg),
                }
            },
        );

        let h_b = p2p_handle.clone();
        let rt_b = rt.handle().clone();
        let ui_weak_b = main_window.as_weak();
        let cfg_b = shared_config.clone();
        let hist_b = history.clone();
        let dir_b = peer_directory.clone();
        let local_short_b = identity.peer_id().short_hex();
        let local_full_b = identity.peer_id().to_string();
        let ts_b = toast_seq.clone();
        main_window.on_forward_selected_clicked(move |target_kind, target_id, target_label| {
            let Some(ui) = ui_weak_b.upgrade() else {
                return;
            };
            let mut items = Vec::new();
            let msgs_rc = ui.get_messages();
            if let Some(model) = msgs_rc.as_any().downcast_ref::<VecModel<ChatMessageItem>>() {
                for i in 0..model.row_count() {
                    if let Some(row) = model.row_data(i)
                        && row.is_selected
                        && !row.is_system
                        && !row.is_deleted
                    {
                        let orig_sender = if row.is_forwarded {
                            row.forward_sender.to_string()
                        } else {
                            row.sender.to_string()
                        };
                        items.push(ForwardItemInput {
                            raw_text: row.text.to_string(),
                            orig_sender,
                            link_url: row.link_url.to_string(),
                            code_lang: row.code_lang.to_string(),
                            code_body: row.code_body.to_string(),
                            has_media_att: row.has_image
                                || row.has_audio
                                || row.has_file
                                || row.has_folder,
                        });
                    }
                }
            }
            if items.is_empty() {
                clear_chat_selection(&ui);
                return;
            }
            let ctx = ForwardCtx {
                ui: &ui,
                handle: &h_b,
                rt_handle: &rt_b,
                cfg: &cfg_b,
                hist: &hist_b,
                dir: &dir_b,
                local_short: &local_short_b,
                local_full: &local_full_b,
            };
            let mut sent_cnt = 0usize;
            let mut last_err: Option<String> = None;
            for item in items {
                match dispatch_forward_item(
                    &ctx,
                    target_kind.as_str(),
                    target_id.as_str(),
                    target_label.as_str(),
                    item,
                ) {
                    Ok(true) => sent_cnt += 1,
                    Ok(false) => {}
                    Err(err) => {
                        last_err = Some(err);
                        if target_kind.as_str() == "private" {
                            break;
                        }
                    }
                }
            }
            clear_chat_selection(&ui);
            if sent_cnt > 0 {
                play_ui_action_sound(&cfg_b);
                show_ui_toast(
                    &ui,
                    &ts_b,
                    &format!("{sent_cnt} mensaje(s) reenviado(s) a {target_label}."),
                );
            } else if let Some(err) = last_err {
                show_ui_toast(&ui, &ts_b, &err);
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let cfg_sel = shared_config.clone();
        main_window.on_toggle_select_message(move |msg_id, db_id, wire_id| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let wire_str = wire_id.trim().to_string();
            let msgs_rc = ui.get_messages();
            if let Some(model) = msgs_rc.as_any().downcast_ref::<VecModel<ChatMessageItem>>() {
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i) {
                        let matches_db = db_id > 0 && row.db_id == db_id;
                        let matches_wire = !wire_str.is_empty() && row.wire_id.as_str() == wire_str;
                        let matches_msg =
                            db_id == 0 && wire_str.is_empty() && msg_id > 0 && row.msg_id == msg_id;
                        if (matches_db || matches_wire || matches_msg) && !row.is_system {
                            row.is_selected = !row.is_selected;
                            model.set_row_data(i, row);
                            break;
                        }
                    }
                }
            }
            sync_selection_counter(&ui);
            play_ui_action_sound(&cfg_sel);
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let cfg_sa = shared_config.clone();
        main_window.on_select_all_messages(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let msgs_rc = ui.get_messages();
            if let Some(model) = msgs_rc.as_any().downcast_ref::<VecModel<ChatMessageItem>>() {
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i)
                        && !row.is_system
                        && !row.is_selected
                    {
                        row.is_selected = true;
                        model.set_row_data(i, row);
                    }
                }
            }
            sync_selection_counter(&ui);
            play_ui_action_sound(&cfg_sa);
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let cfg_cl = shared_config.clone();
        main_window.on_clear_selection(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            clear_chat_selection(&ui);
            play_ui_action_sound(&cfg_cl);
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let cfg_cs = shared_config.clone();
        let ts_cs = toast_seq.clone();
        main_window.on_copy_selected_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let mut entries = Vec::new();
            let msgs_rc = ui.get_messages();
            if let Some(model) = msgs_rc.as_any().downcast_ref::<VecModel<ChatMessageItem>>() {
                for i in 0..model.row_count() {
                    if let Some(row) = model.row_data(i)
                        && row.is_selected
                        && !row.is_system
                        && !row.is_deleted
                    {
                        let mut body = row.text.trim().to_string();
                        if !row.code_body.trim().is_empty() {
                            let fence = if row.code_lang.trim().is_empty() {
                                format!("```\n{}\n```", row.code_body)
                            } else {
                                format!("```{}\n{}\n```", row.code_lang.trim(), row.code_body)
                            };
                            if body.is_empty() {
                                body = fence;
                            } else {
                                body = format!("{body}\n{fence}");
                            }
                        } else if body.is_empty() && !row.link_url.is_empty() {
                            body = row.link_url.to_string();
                        }
                        if !body.is_empty() {
                            entries.push((row.timestamp.to_string(), row.sender.to_string(), body));
                        }
                    }
                }
            }
            if entries.is_empty() {
                clear_chat_selection(&ui);
                return;
            }
            let combined = if entries.len() == 1 {
                entries.into_iter().next().map(|e| e.2).unwrap_or_default()
            } else {
                entries
                    .into_iter()
                    .map(|(ts, sender, body)| {
                        if ts.is_empty() {
                            format!("{sender}: {body}")
                        } else {
                            format!("[{ts}] {sender}: {body}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            match copy_text_to_clipboard(&combined) {
                Ok(()) => {
                    play_ui_action_sound(&cfg_cs);
                    clear_chat_selection(&ui);
                    show_ui_toast(&ui, &ts_cs, "Mensajes copiados al portapapeles.");
                }
                Err(err) => {
                    warn!(error = %err, "Error copiando selección");
                    system_chat(&ui, "Portapapeles", err.to_string());
                }
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let cfg_ed = shared_config.clone();
        let dir_edit = peer_directory.clone();
        let local_short_edit = identity.peer_id().short_hex();
        let local_full_edit = identity.peer_id().to_string();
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
                && let Err(err) = hist.update_message_by_wire(
                    &local_full_edit,
                    &local_short_edit,
                    wire_id,
                    &new_text,
                )
            {
                error!(wire_id, error = %err, "Error actualizando mensaje editado por wire_id");
            }

            if let Some(model) = ui
                .get_messages()
                .as_any()
                .downcast_ref::<VecModel<ChatMessageItem>>()
            {
                let url = extract_first_url(&new_text);
                let md = parse_markdown_message(&new_text);
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i) {
                        let matches_db = db_id > 0 && row.db_id == db_id;
                        let matches_wire = !wire_str.is_empty()
                            && row.wire_id.as_str() == wire_str
                            && (row.is_own
                                || row_matches_sender(&row, &local_full_edit, &local_short_edit));
                        if matches_db || matches_wire {
                            row.display_text = soft_wrap_long_tokens(&md.prose_text).into();
                            row.text = md.prose_text.clone().into();
                            row.has_code_block = md.has_code_block;
                            row.code_lang = md.code_lang.clone().into();
                            row.display_code_body = soft_wrap_long_tokens(&md.code_body).into();
                            row.code_body = md.code_body.clone().into();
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
            play_ui_action_sound(&cfg_ed);
            show_ui_toast(&ui, &ts, "Mensaje editado.");
        });
    }

    {
        struct DeleteCtx<'a> {
            ui: &'a MainWindow,
            handle: &'a core::net::P2pHandle,
            rt_handle: &'a tokio::runtime::Handle,
            hist: &'a HistoryStore,
            cfg: &'a Arc<Mutex<AppConfig>>,
            dir: &'a Arc<Mutex<HashMap<String, PeerDirEntry>>>,
            local_short: &'a str,
            local_full: &'a str,
        }

        fn perform_row_delete(
            ctx: &DeleteCtx<'_>,
            row_idx: usize,
            db_id: i32,
            wire_str: &str,
            is_own: bool,
        ) {
            let show_placeholder = ctx
                .cfg
                .lock()
                .map(|c| c.privacy.show_deleted_placeholder)
                .unwrap_or(true);
            let wire_id = wire_str.trim().parse::<u64>().unwrap_or(0);
            let msgs_rc = ctx.ui.get_messages();
            let already_deleted = msgs_rc
                .as_any()
                .downcast_ref::<VecModel<ChatMessageItem>>()
                .and_then(|m| m.row_data(row_idx))
                .is_some_and(|r| r.is_deleted);

            if show_placeholder && !already_deleted {
                let placeholder = if is_own {
                    "Eliminaste este mensaje"
                } else {
                    "Se eliminó este mensaje"
                };
                if db_id > 0 {
                    if let Err(err) = ctx.hist.mark_message_deleted(i64::from(db_id), placeholder) {
                        error!(db_id, error = %err, "Error marcando mensaje eliminado en SQLite");
                    }
                } else if wire_id > 0
                    && is_own
                    && let Err(err) = ctx.hist.mark_message_deleted_by_wire(
                        ctx.local_full,
                        ctx.local_short,
                        wire_id,
                        placeholder,
                    )
                {
                    error!(wire_id, error = %err, "Error marcando mensaje eliminado por wire_id");
                }
                if let Some(model) = msgs_rc.as_any().downcast_ref::<VecModel<ChatMessageItem>>()
                    && let Some(mut row) = model.row_data(row_idx)
                {
                    apply_tombstone_to_item(&mut row, placeholder);
                    model.set_row_data(row_idx, row);
                }
            } else {
                if db_id > 0 {
                    if let Err(err) = ctx.hist.delete_message(i64::from(db_id)) {
                        error!(db_id, error = %err, "Error eliminando mensaje de SQLite");
                    }
                } else if wire_id > 0
                    && is_own
                    && let Err(err) =
                        ctx.hist
                            .delete_message_by_wire(ctx.local_full, ctx.local_short, wire_id)
                {
                    error!(wire_id, error = %err, "Error eliminando mensaje por wire_id");
                }
                if let Some(model) = msgs_rc.as_any().downcast_ref::<VecModel<ChatMessageItem>>()
                    && row_idx < model.row_count()
                {
                    model.remove(row_idx);
                    recompute_message_groups(
                        model,
                        ctx.ui.get_private_target_id().is_empty(),
                        ctx.ui.get_nickname().as_str(),
                    );
                }
            }

            if is_own && wire_id > 0 && !already_deleted {
                let priv_id = ctx.ui.get_private_target_id().to_string();
                let active_ch = ctx.ui.get_active_channel().to_string();
                let (scope, target_peer) = if !priv_id.is_empty() {
                    let tp = ctx
                        .dir
                        .lock()
                        .ok()
                        .and_then(|g| g.get(&priv_id).map(|e| e.peer_id));
                    (ChatScope::Private, tp)
                } else {
                    (ChatScope::Channel(active_ch), None)
                };
                if !matches!(scope, ChatScope::Private) || target_peer.is_some() {
                    let hc = ctx.handle.clone();
                    ctx.rt_handle.spawn(async move {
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
        }

        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let cfg_del = shared_config.clone();
        let dir_del = peer_directory.clone();
        let local_short_del = identity.peer_id().short_hex();
        let local_full_del = identity.peer_id().to_string();
        let ts = toast_seq.clone();
        main_window.on_delete_message_clicked(move |db_id, wire_id_str, is_own| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let wire_str = wire_id_str.trim().to_string();
            let ctx = DeleteCtx {
                ui: &ui,
                handle: &h,
                rt_handle: &rt_h,
                hist: &hist,
                cfg: &cfg_del,
                dir: &dir_del,
                local_short: &local_short_del,
                local_full: &local_full_del,
            };
            let mut found_idx = None;
            let msgs_rc = ui.get_messages();
            if let Some(model) = msgs_rc.as_any().downcast_ref::<VecModel<ChatMessageItem>>() {
                for i in 0..model.row_count() {
                    if let Some(row) = model.row_data(i) {
                        let matches_db = db_id > 0 && row.db_id == db_id;
                        let matches_wire = !wire_str.is_empty()
                            && row.wire_id.as_str() == wire_str
                            && row.is_own == is_own;
                        if matches_db || matches_wire {
                            found_idx = Some(i);
                            break;
                        }
                    }
                }
            }
            if let Some(idx) = found_idx {
                perform_row_delete(&ctx, idx, db_id, &wire_str, is_own);
            }
            let (stype, sname) = active_scope_tuple(&ui);
            refresh_pinned_banner(&ui, &hist, stype, &sname);
            play_ui_action_sound(&cfg_del);
            show_ui_toast(&ui, &ts, "Mensaje eliminado.");
        });

        let h_ds = p2p_handle.clone();
        let rt_ds = rt.handle().clone();
        let ui_weak_ds = main_window.as_weak();
        let hist_ds = history.clone();
        let cfg_ds = shared_config.clone();
        let dir_ds = peer_directory.clone();
        let local_short_ds = identity.peer_id().short_hex();
        let local_full_ds = identity.peer_id().to_string();
        let ts_ds = toast_seq.clone();
        main_window.on_delete_selected_clicked(move || {
            let Some(ui) = ui_weak_ds.upgrade() else {
                return;
            };
            let mut targets = Vec::new();
            let msgs_rc = ui.get_messages();
            if let Some(model) = msgs_rc.as_any().downcast_ref::<VecModel<ChatMessageItem>>() {
                for i in (0..model.row_count()).rev() {
                    if let Some(row) = model.row_data(i)
                        && row.is_selected
                        && !row.is_system
                    {
                        targets.push((i, row.db_id, row.wire_id.to_string(), row.is_own));
                    }
                }
            }
            let count = targets.len();
            if count == 0 {
                clear_chat_selection(&ui);
                return;
            }
            let ctx = DeleteCtx {
                ui: &ui,
                handle: &h_ds,
                rt_handle: &rt_ds,
                hist: &hist_ds,
                cfg: &cfg_ds,
                dir: &dir_ds,
                local_short: &local_short_ds,
                local_full: &local_full_ds,
            };
            for (idx, db_id, wire_str, is_own) in targets {
                perform_row_delete(&ctx, idx, db_id, &wire_str, is_own);
            }
            clear_chat_selection(&ui);
            let (stype, sname) = active_scope_tuple(&ui);
            refresh_pinned_banner(&ui, &hist_ds, stype, &sname);
            play_ui_action_sound(&cfg_ds);
            show_ui_toast(&ui, &ts_ds, &format!("{count} mensaje(s) eliminado(s)."));
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let ts = toast_seq.clone();
        main_window.on_test_toast_clicked(move |_raw_app_name| {
            const FIXED_TOAST_APP_NAME: &str = "LanEco";
            register_windows_toast_identity(FIXED_TOAST_APP_NAME);
            show_toast_notification(
                "LanEco · Notificación de prueba",
                "Alerta de escritorio activa.",
            );
            if let Some(ui) = ui_weak.upgrade() {
                show_ui_toast(
                    &ui,
                    &ts,
                    &format!("Notificación enviada como «{FIXED_TOAST_APP_NAME}»."),
                );
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let local_short_dm = identity.peer_id().short_hex();
        let prof_dir_dm = paths.profile_dir.clone();
        let playing_dm = playing_audio_path.clone();
        let cfg_dm = shared_config.clone();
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
            if let Ok(cfg) = cfg_dm.lock() {
                ui.set_remote_peer_blocked(cfg.remote.is_peer_blocked(&id_str));
            }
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
            let (scope_type, scope_name) = if !priv_id.is_empty() {
                ("private", priv_id.as_str())
            } else {
                ("channel", active_ch.as_str())
            };
            let res = hist.clear_scope(scope_type, scope_name);
            if let Err(err) = res {
                error!(error = %err, "Error limpiando historial de chat");
            }
            refresh_pinned_banner(&ui, &hist, scope_type, scope_name);
            refresh_offline_queue_count(&ui, &hist, scope_type, scope_name);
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
                    info!(
                        private_target = !short_id.is_empty(),
                        "Imagen del portapapeles adjuntada desde botón Pegar captura"
                    );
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
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let dir_arc = peer_directory.clone();
        let cfg_arc = shared_config.clone();
        let hist_arc = history.clone();
        let local_short_att = identity.peer_id().short_hex();
        let prof_dir = paths.profile_dir.clone();
        let ui_weak = main_window.as_weak();
        main_window.on_try_paste_clipboard_image(move |short_id| {
            if !clipboard_has_image() {
                return false;
            }
            match save_clipboard_image_to_temp(&prof_dir) {
                Ok(img_path) => {
                    info!(
                        private_target = !short_id.is_empty(),
                        "Imagen del portapapeles pegada con Ctrl+V en barra de mensajes"
                    );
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
                            vec![img_path],
                            "Portapapeles",
                        );
                    }
                    true
                }
                Err(err) => {
                    warn!(error = %err, "No se pudo guardar imagen del portapapeles con Ctrl+V");
                    if let Some(ui) = ui_weak.upgrade() {
                        system_chat(&ui, "Portapapeles", err.to_string());
                    }
                    false
                }
            }
        });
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
                .add_filter("Archivos de audio", &["wav"])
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
                    6 => s.snd_call_wav = path_str,
                    7 => s.snd_ui_wav = path_str,
                    8 => s.snd_remote_request_wav = path_str,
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
        let codec_open = codec_raw_prefs.clone();
        let caps_open = local_codec_caps.clone();
        let ui_weak = main_window.as_weak();
        let title_open = window_title.clone();
        main_window.on_open_settings_requested(move || {
            if let Ok(cfg) = cfg_open.lock() {
                let (labels, raw_list, nic_idx, summary) =
                    build_nic_picker_options(cfg.network.preferred_interface.as_deref());
                if let Ok(mut guard) = nic_open.lock() {
                    *guard = raw_list;
                }
                let (c_labels, c_prefs, codec_idx, c_note) =
                    build_codec_picker_options(&caps_open, cfg.remote.preferred_codec);
                if let Ok(mut guard) = codec_open.lock() {
                    *guard = c_prefs;
                }
                let (trusted_sum, blocked_sum) = summarize_privacy(&cfg);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_nic_options(ModelRc::new(VecModel::from(labels)));
                    ui.set_available_nics_text(if summary.is_empty() {
                        "Solo equipo local".into()
                    } else {
                        summary.into()
                    });
                    ui.set_remote_codec_options(ModelRc::new(VecModel::from(c_labels)));
                    ui.set_remote_codec_note(c_note.into());
                    ui.set_trusted_peers_summary(trusted_sum.into());
                    ui.set_blocked_peers_summary(blocked_sum.into());
                    ui.set_settings(to_settings_data(&cfg, &dl_open, nic_idx, codec_idx));
                    apply_saved_appearance(&ui, &cfg, &title_open);
                }
            }
        });
    }

    {
        let cfg_save = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let dl_save = paths.downloads_dir.clone();
        let nic_save = nic_raw_names.clone();
        let codec_save = codec_raw_prefs.clone();
        let caps_save = local_codec_caps.clone();
        let prof_name = paths.profile_name.clone();
        let tray_save = tray_ctrl.clone();
        let h_save = p2p_handle.clone();
        let rt_save = rt.handle().clone();
        let rem_save = remote_state.clone();
        let ui_weak = main_window.as_weak();
        let st_save = current_status.clone();
        let ts_save = toast_seq.clone();
        let dnd_auto_save = dnd_auto_active.clone();
        let title_save = window_title.clone();
        let hist_save = history.clone();
        let local_short_save = identity.peer_id().short_hex();
        let prof_dir_save = paths.profile_dir.clone();
        let playing_save = playing_audio_path.clone();
        let is_portable_save = args.portable;

        main_window.on_save_settings(move |s| {
            let global_spec = s.global_hotkey.trim();
            if !global_spec.is_empty()
                && let Err(err) = parse_hotkey_spec(global_spec)
            {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_settings_error_text(
                        format!("Atajo global inválido («{global_spec}»): {err}").into(),
                    );
                }
                return;
            }
            let ptt_spec = s.ptt_hotkey.trim();
            let ptt_effective = if ptt_spec.is_empty() { "F9" } else { ptt_spec };
            if let Err(err) = parse_hotkey_spec(ptt_effective) {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_settings_error_text(
                        format!("Tecla para hablar inválida («{ptt_effective}»): {err}").into(),
                    );
                }
                return;
            }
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
                cfg.general.explorer_context_menu = s.explorer_context_menu;
                cfg.general.global_hotkey = global_spec.to_string();
                cfg.general.enter_to_send = s.enter_to_send;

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
                cfg.notifications.show_channel_leave_notices = s.show_channel_leave_notices;
                cfg.notifications.mute_all = s.mute_all;
                if let Ok(cd) = s.nudge_cooldown_secs.trim().parse::<u64>() {
                    cfg.notifications.nudge_cooldown_secs = cd;
                }
                cfg.notifications.toast_app_name = "LanEco".to_string();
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
                cfg.notifications.sounds.incoming_call.enabled = s.snd_call_enabled;
                cfg.notifications.sounds.incoming_call.custom_wav_path =
                    string_to_opt_path(&s.snd_call_wav);
                cfg.notifications.sounds.ui_interactions.enabled = s.snd_ui_enabled;
                cfg.notifications.sounds.ui_interactions.custom_wav_path =
                    string_to_opt_path(&s.snd_ui_wav);
                cfg.notifications.sounds.remote_request.enabled = s.snd_remote_request_enabled;
                cfg.notifications.sounds.remote_request.custom_wav_path =
                    string_to_opt_path(&s.snd_remote_request_wav);
                tray_save.set_muted_checked(s.mute_all);

                cfg.privacy.save_history = s.save_history;
                cfg.privacy.ephemeral_mode = s.ephemeral_mode;
                cfg.privacy.send_typing_indicator = s.send_typing;
                cfg.privacy.show_deleted_placeholder = s.show_deleted_placeholder;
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
                cfg.appearance.time_format =
                    time_format_from_code(s.time_format_index.clamp(0, 2) as u8);
                cfg.appearance.message_layout = match s.layout_index {
                    0 => MessageLayout::Compact,
                    2 => MessageLayout::Cards,
                    3 => MessageLayout::Irc,
                    4 => MessageLayout::Messenger,
                    _ => MessageLayout::Bubbles,
                };
                cfg.appearance.accent_source = if s.accent_source_index == 0 {
                    AccentSource::System
                } else {
                    AccentSource::Preset
                };
                cfg.appearance.accent_index = s.accent_index.clamp(0, 4) as u8;
                cfg.appearance.show_avatars_in_chat = s.show_avatars_in_chat;
                cfg.appearance.message_density = s.message_density.clamp(0, 2) as u8;
                cfg.appearance.bubble_radius = s.bubble_radius.clamp(0, 2) as u8;
                cfg.appearance.window_material = s.window_material.clamp(0, 3) as u8;
                cfg.appearance.surface_tint = s.surface_tint.clamp(10.0, 90.0).round() as u8;
                cfg.appearance.floating_opacity =
                    s.floating_opacity.clamp(50.0, 100.0).round() as u8;
                cfg.appearance.overlay_sidebars = s.overlay_sidebars;
                cfg.appearance.chat_bg_preset = s.chat_bg_preset.clamp(0, 10) as u8;
                let bg_hex_clean = s.chat_bg_custom.trim().trim_start_matches('#');
                if bg_hex_clean.len() == 6 && bg_hex_clean.chars().all(|c| c.is_ascii_hexdigit()) {
                    let upper_hex = bg_hex_clean.to_ascii_uppercase();
                    cfg.appearance.chat_bg_custom = format!("#{upper_hex}");
                } else {
                    cfg.appearance.chat_bg_custom = "#1E293B".to_string();
                }

                let ptt_clean = s.ptt_hotkey.trim();
                cfg.general.ptt_hotkey = if ptt_clean.is_empty() {
                    "F9".to_string()
                } else {
                    ptt_clean.to_string()
                };
                cfg.general.dnd_schedule_enabled = s.dnd_schedule_enabled;
                if let Ok(sh) = s.dnd_start_hour.trim().parse::<u8>() {
                    cfg.general.dnd_start_hour = sh.min(23);
                }
                if let Ok(eh) = s.dnd_end_hour.trim().parse::<u8>() {
                    cfg.general.dnd_end_hour = eh.min(23);
                }
                cfg.general.dnd_auto_fullscreen = s.dnd_auto_fullscreen;
                cfg.general.dnd_allow_trusted_urgent = s.dnd_allow_trusted_urgent;
                cfg.transfers.enable_shared_dropzone = s.enable_shared_dropzone;
                cfg.transfers.enable_shared_clipboard = s.enable_shared_clipboard;
                if let Ok(dz_mb) = s.dropzone_max_mb.trim().parse::<u64>() {
                    cfg.transfers.dropzone_max_mb = dz_mb.max(1);
                }
                cfg.transfers.media_auto_download = match s.media_auto_download_index {
                    1 => MediaAutoDownload::TrustedOnly,
                    2 => MediaAutoDownload::Always,
                    _ => MediaAutoDownload::Never,
                };
                cfg.appearance.reduce_transparency = s.reduce_transparency;
                cfg.appearance.reduce_animations = s.reduce_animations;
                cfg.appearance.performance_profile = match s.performance_profile_index {
                    1 => PerformanceProfile::Full,
                    2 => PerformanceProfile::Balanced,
                    3 => PerformanceProfile::Lite,
                    _ => PerformanceProfile::Auto,
                };
                cfg.remote.enabled = s.remote_enabled;
                cfg.remote.preferred_codec = codec_save
                    .lock()
                    .ok()
                    .and_then(|list| {
                        usize::try_from(s.remote_codec_index)
                            .ok()
                            .and_then(|i| list.get(i).copied())
                    })
                    .unwrap_or(CodecPreference::Auto);
                cfg.remote.accel_preference = AccelPreference::from_index(s.remote_accel_index);
                cfg.remote.default_quality = RemoteQuality::from_index(s.remote_quality_index);
                cfg.remote.show_stats_by_default = s.remote_show_stats;
                cfg.remote.show_watching_indicator = s.remote_show_indicator;
                let pill_weak_to_hide = if let Ok(mut rs) = rem_save.lock() {
                    rs.show_indicator = s.remote_show_indicator;
                    if !s.remote_show_indicator {
                        rs.pill_weak.clone()
                    } else {
                        None
                    }
                } else {
                    None
                };
                if !s.remote_show_indicator {
                    hide_layered_pill();
                    if let Some(p) = pill_weak_to_hide.and_then(|x| x.upgrade()) {
                        let _ = p.hide();
                    }
                }

                register_windows_toast_identity("LanEco");
                if let Err(err) = set_windows_startup(
                    cfg.general.launch_on_windows_startup,
                    &prof_name,
                    cfg.general.start_minimized,
                ) {
                    warn!(error = %err, "Error configurando inicio automático con Windows");
                }
                if let Err(err) = set_explorer_context_menu(
                    cfg.general.explorer_context_menu,
                    &prof_name,
                    is_portable_save,
                ) {
                    warn!(error = %err, "Error configurando menú contextual del Explorador");
                }
                let save_res = cfg.save(&cfg_path);
                if let Err(err) = save_res {
                    warn!(error = %err, "Error guardando config.toml");
                    if let Some(ui) = ui_weak.upgrade() {
                        ui.set_settings_error_text(
                            format!("No se pudo guardar la configuración: {err}").into(),
                        );
                    }
                    return;
                }

                let new_nick = cfg.general.nickname.clone();
                let new_ptt_label = cfg.general.ptt_hotkey.clone();
                let auto_dnd_now = compute_auto_dnd(&cfg, &title_save);
                dnd_auto_save.store(auto_dnd_now, Ordering::SeqCst);
                let font_px = f32::from(cfg.appearance.chat_font_size);
                let status_now = st_save
                    .lock()
                    .map(|g| *g)
                    .unwrap_or(PresenceStatus::Available);
                let (nic_labels, raw_list, saved_nic_idx, nic_summary) =
                    build_nic_picker_options(cfg.network.preferred_interface.as_deref());
                if let Ok(mut guard) = nic_save.lock() {
                    *guard = raw_list;
                }
                let (c_labels, c_prefs, saved_codec_idx, c_note) =
                    build_codec_picker_options(&caps_save, cfg.remote.preferred_codec);
                if let Ok(mut guard) = codec_save.lock() {
                    *guard = c_prefs;
                }
                let saved_settings =
                    to_settings_data(&cfg, &dl_save, saved_nic_idx, saved_codec_idx);

                let mut status_msg = String::new();
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_settings_error_text("".into());
                    ui.set_nic_options(ModelRc::new(VecModel::from(nic_labels)));
                    ui.set_available_nics_text(if nic_summary.is_empty() {
                        "Solo equipo local".into()
                    } else {
                        nic_summary.into()
                    });
                    ui.set_remote_codec_options(ModelRc::new(VecModel::from(c_labels)));
                    ui.set_remote_codec_note(c_note.into());
                    ui.set_settings(saved_settings);
                    ui.set_ptt_hotkey_label(new_ptt_label.into());
                    ui.set_dnd_auto_active(auto_dnd_now);
                    ui.set_nickname(new_nick.clone().into());
                    ui.set_chat_font_px(font_px);
                    apply_saved_appearance(&ui, &cfg, &title_save);
                    let (_, eff_no_transp, _) = compute_effective_performance_profile(&cfg);
                    let req_mat = if eff_no_transp {
                        0
                    } else {
                        cfg.appearance.window_material
                    };
                    sync_detached_viewer_appearance(&rem_save, req_mat, resolve_is_dark(&cfg));
                    ui.set_settings_dirty(false);
                    ui.set_show_settings(false);
                    let (stype, sname) = active_scope_tuple(&ui);
                    let cur_play = playing_save.lock().map(|g| g.clone()).unwrap_or_default();
                    load_scope_messages(
                        &ui,
                        &hist_save,
                        &local_short_save,
                        Some(&prof_dir_save),
                        stype,
                        &sname,
                        &cur_play,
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
        let title_op = window_title.clone();
        let ui_weak_op = main_window.as_weak();
        let rem_op = remote_state.clone();
        main_window.on_preview_window_appearance(
            move |mat, surface_tint, floating_op, theme_idx| {
                let clamped_mat = mat.clamp(0, 3) as u8;
                let clamped_tint = surface_tint.clamp(10.0, 90.0).round() as u8;
                let clamped_float = floating_op.clamp(50.0, 100.0).round() as u8;
                let is_dark = match theme_idx {
                    1 => false,
                    2 => true,
                    _ => is_windows_dark_mode(),
                };
                let report = set_window_appearance_by_title(&title_op, clamped_mat, is_dark, false);
                sync_detached_viewer_appearance(&rem_op, clamped_mat, is_dark);
                if let Some(ui) = ui_weak_op.upgrade() {
                    ui.invoke_apply_material_settings(
                        i32::from(clamped_mat),
                        i32::from(report.effective_material),
                        f32::from(clamped_tint) / 100.0,
                        f32::from(clamped_float) / 100.0,
                    );
                    ui.invoke_set_backdrop_status(
                        i32::from(report.effective_material),
                        report.message.into(),
                    );
                }
            },
        );
    }

    {
        let ui_weak_bg = main_window.as_weak();
        main_window.on_preview_chat_bg_custom(move |raw_hex| {
            let clean = raw_hex.trim().trim_start_matches('#');
            if clean.len() == 6
                && clean.chars().all(|c| c.is_ascii_hexdigit())
                && let Some(ui) = ui_weak_bg.upgrade()
            {
                let is_dark = match ui.get_settings().theme_index {
                    1 => false,
                    2 => true,
                    _ => is_windows_dark_mode(),
                };
                let parsed = parse_hex_color(&format!("#{clean}"), is_dark);
                ui.invoke_set_chat_bg_custom(parsed);
            }
        });
    }

    {
        let ui_weak_toast = main_window.as_weak();
        let ts_test = toast_seq.clone();
        main_window.on_preview_test_toast(move || {
            if let Some(ui) = ui_weak_toast.upgrade() {
                show_ui_toast(&ui, &ts_test, "Vista previa de capa flotante");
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
                    "Confianza",
                    format!(
                        "Contacto {} ({}) marcado como de confianza.",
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
        let tray_blk = tray_ctrl.clone();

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
                block_peer_in_config(&mut cfg, &hex);
                let _ = cfg.save(&cfg_path);
                let (trusted_sum, blocked_sum) = summarize_privacy(&cfg);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_trusted_peers_summary(trusted_sum.into());
                    ui.set_blocked_peers_summary(blocked_sum.into());
                    if let Some(peers_model) =
                        ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
                    {
                        let short_s = short_id.as_str();
                        for i in (0..peers_model.row_count()).rev() {
                            if let Some(row) = peers_model.row_data(i)
                                && row.peer_id.as_str() == short_s
                            {
                                peers_model.remove(i);
                            }
                        }
                    }
                    tray_blk.set_online_peers(collect_online_tray_peers(&ui));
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
                        "Contacto {} ({short_id}) bloqueado y desconectado.",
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
        let local_full = identity.peer_id().to_string();
        let prof_dir_send = paths.profile_dir.clone();
        let playing_send = playing_audio_path.clone();
        let dir_chat = peer_directory.clone();
        let topics_send = channel_topics.clone();
        let nudge_cd = last_outbound_nudge.clone();
        let ts_send = toast_seq.clone();
        let st_send = current_status.clone();
        let cfg_path_send = paths.config_path.clone();
        let voice_send = voice_state.clone();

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
                        let wire_id = random_wire_id();
                        ensure_chat_tab(&ui, &private_id, &private_nick, "private");
                        if let Some(target_peer) = dir_chat
                            .lock()
                            .ok()
                            .and_then(|g| g.get(&private_id).map(|e| e.peer_id))
                        {
                            let db_id = match hist.insert_message(&StoredMessage {
                                id: 0,
                                scope_type: "private".to_string(),
                                scope_name: private_id.clone(),
                                sender_peer_id: local_short.clone(),
                                sender_peer_full: local_full.clone(),
                                sender_nick: my_nick.clone(),
                                body: final_text.clone(),
                                is_system: false,
                                timestamp_unix_ms: now_ms,
                                wire_msg_id: wire_id,
                                is_edited: false,
                                is_deleted: false,
                                is_pinned: false,
                                is_starred: false,
                                delivery_status: DELIVERY_SENT,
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
                                    &local_full,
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
                            play_ui_action_sound(&cfg_chat);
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
                            let db_id = match hist.insert_message(&StoredMessage {
                                id: 0,
                                scope_type: "private".to_string(),
                                scope_name: private_id.clone(),
                                sender_peer_id: local_short.clone(),
                                sender_peer_full: local_full.clone(),
                                sender_nick: my_nick.clone(),
                                body: final_text.clone(),
                                is_system: false,
                                timestamp_unix_ms: now_ms,
                                wire_msg_id: wire_id,
                                is_edited: false,
                                is_deleted: false,
                                is_pinned: false,
                                is_starred: false,
                                delivery_status: DELIVERY_QUEUED,
                            }) {
                                Ok(id) => id as i32,
                                Err(err) => {
                                    error!(error = %err, "Error guardando mensaje privado en cola");
                                    0
                                }
                            };
                            if let Err(err) = hist.enqueue_outbox(
                                &private_id,
                                wire_id,
                                &final_text,
                                reply_to_msg_id,
                                now_ms,
                            ) {
                                warn!(error = %err, "No se pudo añadir mensaje a pending_outbox");
                            }
                            let mut item = build_chat_item(
                                0,
                                db_id,
                                &wire_id.to_string(),
                                &local_short,
                                &local_full,
                                &my_nick,
                                ts_str.to_string(),
                                &final_text,
                                false,
                                true,
                                false,
                                own_av,
                                has_own_av,
                                "",
                            );
                            item.delivery_status = i32::from(DELIVERY_QUEUED);
                            push_chat_item(&ui, item);
                            play_ui_action_sound(&cfg_chat);
                            refresh_offline_queue_count(&ui, &hist, "private", &private_id);
                            let msg_text = format!(
                                "{private_nick} está desconectado · mensaje en cola de envío."
                            );
                            show_ui_toast(&ui, &ts_send, &msg_text);
                        }
                        return;
                    }

                    let wire_id = random_wire_id();
                    let db_id = match hist.insert_message(&StoredMessage {
                        id: 0,
                        scope_type: "channel".to_string(),
                        scope_name: active_channel.clone(),
                        sender_peer_id: local_short.clone(),
                        sender_peer_full: local_full.clone(),
                        sender_nick: my_nick.clone(),
                        body: final_text.clone(),
                        is_system: false,
                        timestamp_unix_ms: now_ms,
                        wire_msg_id: wire_id,
                        is_edited: false,
                        is_deleted: false,
                        is_pinned: false,
                        is_starred: false,
                        delivery_status: DELIVERY_SENT,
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
                            &local_full,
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
                    play_ui_action_sound(&cfg_chat);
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
                        let wire_id = random_wire_id();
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
                            let wire_id = random_wire_id();
                            ensure_chat_tab(&ui, &target_short, &target_nick, "private");
                            let db_id = hist
                                .insert_message(&StoredMessage {
                                    id: 0,
                                    scope_type: "private".to_string(),
                                    scope_name: target_short.clone(),
                                    sender_peer_id: local_short.clone(),
                                    sender_peer_full: local_full.clone(),
                                    sender_nick: my_nick.clone(),
                                    body: text.clone(),
                                    is_system: false,
                                    timestamp_unix_ms: now_ms,
                                    wire_msg_id: wire_id,
                                    is_edited: false,
                                    is_deleted: false,
                                    is_pinned: false,
                                    is_starred: false,
                                    delivery_status: DELIVERY_SENT,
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
                                        &local_full,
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
                            system_chat(
                                &ui,
                                "Error",
                                format!("Contacto '{target}' no encontrado."),
                            );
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
                        if let Ok(mut map) = topics_send.lock() {
                            if topic.is_empty() {
                                map.remove(&active_channel);
                            } else {
                                map.insert(active_channel.clone(), topic.clone());
                            }
                        }
                        let display = if topic.is_empty() {
                            default_topic_for_channel(&active_channel).to_string()
                        } else {
                            topic.clone()
                        };
                        ui.set_channel_topic(display.into());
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
                        let topic_txt = topics_send
                            .lock()
                            .ok()
                            .and_then(|m| m.get(&channel).cloned())
                            .unwrap_or_else(|| default_topic_for_channel(&channel).to_string());
                        ensure_channel_listed(&ui, &channel);
                        ensure_chat_tab(&ui, &channel, &channel, ch_kind);
                        reset_tab_unread(&ui, &channel, ch_kind);
                        ui.set_private_target_id("".into());
                        ui.set_private_target_nick("".into());
                        ui.set_active_channel(channel.clone().into());
                        ui.set_channel_topic(topic_txt.into());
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
                            let mut info_txt = format!("No conectado: '{target}'.");
                            for i in 0..peers_model.row_count() {
                                if let Some(row) = peers_model.row_data(i)
                                    && (row.nickname.as_str().eq_ignore_ascii_case(&target)
                                        || row.peer_id.as_str() == target)
                                {
                                    info_txt = format!(
                                        "{} · ID: {} | Dirección: {} | {}",
                                        row.nickname, row.peer_id, row.addr, row.trust
                                    );
                                    break;
                                }
                            }
                            system_chat(&ui, "Contacto", info_txt);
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
                    IrcCommand::Poll { question, options } => {
                        let wire_id = random_wire_id();
                        let poll_id = format!("poll_{now_ms}_{wire_id}");
                        let (scope_type, scope_name, chat_scope, target_peer) =
                            if !private_id.is_empty() {
                                let tp = dir_chat
                                    .lock()
                                    .ok()
                                    .and_then(|g| g.get(&private_id).map(|e| e.peer_id));
                                ("private", private_id.clone(), ChatScope::Private, tp)
                            } else {
                                (
                                    "channel",
                                    active_channel.clone(),
                                    ChatScope::Channel(active_channel.clone()),
                                    None,
                                )
                            };
                        if let Err(err) = hist.create_poll(
                            &poll_id,
                            scope_type,
                            &scope_name,
                            &local_short,
                            &my_nick,
                            &question,
                            &options,
                            false,
                            now_ms,
                        ) {
                            warn!(error = %err, "Error creando encuesta en SQLite");
                        }
                        let body = encode_poll_body(&poll_id);
                        let db_id = hist
                            .insert_message(&StoredMessage {
                                id: 0,
                                scope_type: scope_type.to_string(),
                                scope_name,
                                sender_peer_id: local_short.clone(),
                                sender_peer_full: local_full.clone(),
                                sender_nick: my_nick.clone(),
                                body: body.clone(),
                                is_system: false,
                                timestamp_unix_ms: now_ms,
                                wire_msg_id: wire_id,
                                is_edited: false,
                                is_deleted: false,
                                is_pinned: false,
                                is_starred: false,
                                delivery_status: DELIVERY_SENT,
                            })
                            .unwrap_or(0) as i32;
                        let (own_av, has_own_av) =
                            resolve_sender_avatar(&ui, None, &local_short, true);
                        let mut item = build_chat_item(
                            0,
                            db_id,
                            &wire_id.to_string(),
                            &local_short,
                            &local_full,
                            &my_nick,
                            ts_str.to_string(),
                            &body,
                            false,
                            true,
                            false,
                            own_av,
                            has_own_av,
                            "",
                        );
                        if let Ok(Some(poll_rec)) = hist.load_poll(&poll_id, &local_short) {
                            apply_poll_to_item(&mut item, &poll_rec);
                        }
                        push_chat_item(&ui, item);
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::CreatePoll {
                                    scope: chat_scope,
                                    target_peer,
                                    wire_msg_id: wire_id,
                                    poll_id,
                                    question,
                                    options,
                                    allow_multiple: false,
                                })
                                .await;
                        });
                    }
                    IrcCommand::Dnd { minutes } => {
                        let currently_dnd = st_send
                            .lock()
                            .map(|s| *s == PresenceStatus::DoNotDisturb)
                            .unwrap_or(false);
                        let next_status = if currently_dnd && minutes.is_none() {
                            PresenceStatus::Available
                        } else {
                            PresenceStatus::DoNotDisturb
                        };
                        if let Ok(mut g) = st_send.lock() {
                            *g = next_status;
                        }
                        ui.set_status_index(index_from_status(next_status));
                        let msg_str = if next_status == PresenceStatus::DoNotDisturb {
                            if let Some(m) = minutes {
                                format!("No molestar ({m} min)")
                            } else {
                                "No molestar".to_string()
                            }
                        } else {
                            String::new()
                        };
                        ui.set_status_message(msg_str.clone().into());
                        if let Ok(mut cfg) = cfg_chat.lock() {
                            cfg.general.status = next_status;
                            cfg.general.status_message = msg_str.clone();
                            let _ = cfg.save(&cfg_path_send);
                        }
                        let h = handle.clone();
                        let nick_c = my_nick.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::UpdatePresence {
                                    nickname: nick_c,
                                    status: next_status,
                                    status_message: msg_str,
                                })
                                .await;
                        });
                        if let Some(m) = minutes
                            && m > 0
                            && next_status == PresenceStatus::DoNotDisturb
                        {
                            let ui_t = ui_weak.clone();
                            let st_t = st_send.clone();
                            let h_t = handle.clone();
                            let rt_t = rt_handle.clone();
                            let nick_t = my_nick.clone();
                            slint::Timer::single_shot(
                                Duration::from_secs(u64::from(m) * 60),
                                move || {
                                    if let Ok(mut g) = st_t.lock()
                                        && *g == PresenceStatus::DoNotDisturb
                                    {
                                        *g = PresenceStatus::Available;
                                        if let Some(u) = ui_t.upgrade() {
                                            u.set_status_index(0);
                                            u.set_status_message("".into());
                                        }
                                        let hc = h_t.clone();
                                        let nc = nick_t.clone();
                                        rt_t.spawn(async move {
                                            let _ = hc
                                                .send_command(NetCommand::UpdatePresence {
                                                    nickname: nc,
                                                    status: PresenceStatus::Available,
                                                    status_message: String::new(),
                                                })
                                                .await;
                                        });
                                    }
                                },
                            );
                        }
                        show_ui_toast(
                            &ui,
                            &ts_send,
                            if next_status == PresenceStatus::DoNotDisturb {
                                "Modo No molestar activado."
                            } else {
                                "Modo Disponible restaurado."
                            },
                        );
                    }
                    IrcCommand::Call => {
                        let cur_voice = voice_send.lock().map(|v| v.state).unwrap_or(0);
                        if cur_voice != 0 {
                            ui.invoke_hangup_voice_call_clicked();
                        } else {
                            let target = if !private_id.is_empty() {
                                private_id
                            } else {
                                ui.get_selected_peer_id().to_string()
                            };
                            if target.is_empty() {
                                system_chat(
                                    &ui,
                                    "Llamada",
                                    "Abre un chat privado o selecciona un usuario antes de \
                                     usar /call."
                                        .to_string(),
                                );
                            } else {
                                ui.invoke_start_voice_call_clicked(target.into());
                            }
                        }
                    }
                    IrcCommand::Search { query } => {
                        ui.set_global_search_query(query.clone().into());
                        ui.set_show_global_search(true);
                        ui.invoke_global_search_changed(query.into());
                    }
                    IrcCommand::ClipboardShare => {
                        ui.invoke_share_clipboard_clicked();
                    }
                    IrcCommand::Remote => {
                        if ui.get_private_target_id().is_empty() {
                            system_chat(
                                &ui,
                                "Asistencia remota",
                                "Abre un chat privado antes de usar /remote.".to_string(),
                            );
                        } else {
                            ui.set_remote_menu_open(true);
                        }
                    }
                    IrcCommand::Help => {
                        system_chat(&ui, "Ayuda", format_help_summary());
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
        let ui_weak = main_window.as_weak();
        let tid_map = transfer_ids.clone();
        main_window.on_transfer_accept(move |id| {
            let wire_id = tid_map.lock().ok().and_then(|r| r.resolve(id));
            let Some(transfer_id) = wire_id else {
                warn!(
                    ui_id = id,
                    "Botón Aceptar transferencia pulsado sin ID de red asociado"
                );
                return;
            };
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
                        row.pending_decision = false;
                        row.is_active = true;
                        row.is_paused = false;
                        row.status_text = "Aceptando...".into();
                        model.set_row_data(i, row);
                        break;
                    }
                }
            }
            info!(
                ui_id = id,
                transfer_id, "Botón Aceptar transferencia pulsado; enviando aceptación"
            );
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::RespondFileOffer {
                        transfer_id,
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
        let ui_weak = main_window.as_weak();
        let tid_map = transfer_ids.clone();
        main_window.on_transfer_reject(move |id| {
            let wire_id = tid_map.lock().ok().and_then(|r| r.resolve(id));
            let Some(transfer_id) = wire_id else {
                warn!(
                    ui_id = id,
                    "Botón Rechazar transferencia pulsado sin ID de red asociado"
                );
                return;
            };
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
                        row.pending_decision = false;
                        row.is_active = false;
                        row.is_paused = false;
                        row.status_text = "Rechazada por el usuario".into();
                        model.set_row_data(i, row);
                        break;
                    }
                }
            }
            info!(
                ui_id = id,
                transfer_id, "Botón Rechazar transferencia pulsado; enviando rechazo"
            );
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::RespondFileOffer {
                        transfer_id,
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
        let tid_map = transfer_ids.clone();
        main_window.on_transfer_toggle_pause(move |id| {
            let Some(transfer_id) = tid_map.lock().ok().and_then(|r| r.resolve(id)) else {
                warn!(ui_id = id, "Botón Pausar/Reanudar sin ID de red asociado");
                return;
            };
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
            info!(
                ui_id = id,
                transfer_id,
                paused = next_paused,
                "Botón Pausar/Reanudar transferencia pulsado"
            );
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::PauseTransfer {
                        transfer_id,
                        paused: next_paused,
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let tid_map = transfer_ids.clone();
        main_window.on_transfer_cancel(move |id| {
            let Some(transfer_id) = tid_map.lock().ok().and_then(|r| r.resolve(id)) else {
                warn!(
                    ui_id = id,
                    "Botón Cancelar transferencia sin ID de red asociado"
                );
                return;
            };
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
                        row.is_active = false;
                        row.pending_decision = false;
                        row.status_text = "Cancelando...".into();
                        model.set_row_data(i, row);
                        break;
                    }
                }
            }
            info!(
                ui_id = id,
                transfer_id, "Botón Cancelar transferencia pulsado"
            );
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::CancelTransfer { transfer_id })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let tid_map = transfer_ids.clone();
        main_window.on_clear_transfers_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let mut cleared = 0usize;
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
                        let wire_opt = tid_map
                            .lock()
                            .ok()
                            .and_then(|mut r| r.remove_ui(row.transfer_id));
                        if row.pending_decision
                            && let Some(tid) = wire_opt
                        {
                            let hc = h.clone();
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
                        cleared += 1;
                    }
                }
            }
            info!(cleared, "Lista de transferencias inactivas limpiada");
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let tid_map = transfer_ids.clone();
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
                        let wire_opt = tid_map.lock().ok().and_then(|mut r| r.remove_ui(id));
                        if row.pending_decision
                            && let Some(tid) = wire_opt
                        {
                            let hc = h.clone();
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
                        info!(
                            ui_id = id,
                            transfer_id = ?wire_opt,
                            pending_decision = row.pending_decision,
                            "Transferencia quitada de la lista"
                        );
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

    // 1) Búsqueda global (Ctrl+K) y en chat (Ctrl+F)
    {
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        main_window.on_global_search_changed(move |query| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let q = query.trim().to_string();
            let show_ts = ui.get_settings().show_timestamps;
            let short_ts = ui.get_settings().short_timestamps;
            if let Some(model) = ui
                .get_search_results()
                .as_any()
                .downcast_ref::<VecModel<SearchResultItem>>()
            {
                model.clear();
                let hits_res = if q.is_empty() {
                    hist.load_recent_global(12)
                } else {
                    hist.search_messages(&q, None, 40)
                };
                if let Ok(hits) = hits_res {
                    for m in hits {
                        let (scope_kind, scope_title) = if m.scope_type == "private" {
                            let title = find_tab_title(&ui, &m.scope_name, "private");
                            ("private", format!("Privado · {title}"))
                        } else {
                            let k = if m.scope_name == "#Main" {
                                "main"
                            } else {
                                "channel"
                            };
                            (k, m.scope_name.clone())
                        };
                        let (_, _, unfwd) = extract_forward_prefix(&m.body);
                        let (_, _, clean) = extract_quote_prefix(unfwd);
                        let snippet: String = clean.replace('\n', " ").chars().take(120).collect();
                        let ts = if show_ts {
                            format_ts_from_ms(m.timestamp_unix_ms, short_ts)
                        } else {
                            format_hms_from_ms(m.timestamp_unix_ms)
                        };
                        model.push(SearchResultItem {
                            db_id: m.id as i32,
                            scope_kind: scope_kind.into(),
                            scope_id: m.scope_name.into(),
                            scope_title: scope_title.into(),
                            sender: m.sender_nick.into(),
                            timestamp: ts.into(),
                            snippet: snippet.into(),
                        });
                    }
                }
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let local_short_sr = identity.peer_id().short_hex();
        let prof_dir_sr = paths.profile_dir.clone();
        let playing_sr = playing_audio_path.clone();
        main_window.on_search_result_clicked(move |scope_kind, scope_id, db_id| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            ui.set_show_global_search(false);
            let sid = scope_id.to_string();
            let target_id = i64::from(db_id).gt(&0).then_some(i64::from(db_id));
            let cur_play = playing_sr.lock().map(|g| g.clone()).unwrap_or_default();
            if scope_kind.as_str() == "private" {
                let mut nick = find_tab_title(&ui, &sid, "private");
                if nick == sid
                    && let Ok(recent) = hist.load_recent("private", &sid, 20)
                    && let Some(found) = recent.iter().find(|m| {
                        !m.is_system && m.sender_peer_id == sid && !m.sender_nick.is_empty()
                    })
                {
                    nick = found.sender_nick.clone();
                }
                ensure_chat_tab(&ui, &sid, &nick, "private");
                reset_tab_unread(&ui, &sid, "private");
                ui.set_private_target_id(sid.clone().into());
                ui.set_private_target_nick(nick.into());
                load_scope_messages_with_target(
                    &ui,
                    &hist,
                    &local_short_sr,
                    Some(&prof_dir_sr),
                    "private",
                    &sid,
                    &cur_play,
                    target_id,
                );
            } else {
                let kind = if sid == "#Main" { "main" } else { "channel" };
                ensure_channel_listed(&ui, &sid);
                ensure_chat_tab(&ui, &sid, &sid, kind);
                reset_tab_unread(&ui, &sid, kind);
                ui.set_private_target_id("".into());
                ui.set_private_target_nick("".into());
                ui.set_active_channel(sid.clone().into());
                load_scope_messages_with_target(
                    &ui,
                    &hist,
                    &local_short_sr,
                    Some(&prof_dir_sr),
                    "channel",
                    &sid,
                    &cur_play,
                    target_id,
                );
            }
        });
    }

    {
        fn apply_in_chat_search(ui: &MainWindow, query: &str, step_delta: Option<isize>) {
            let q = query.trim().to_ascii_lowercase();
            JUMP_HIGHLIGHT_GEN.fetch_add(1, Ordering::Relaxed);
            let msg_rc = ui.get_messages();
            let Some(model) = msg_rc.as_any().downcast_ref::<VecModel<ChatMessageItem>>() else {
                ui.set_in_chat_match_count(0);
                ui.set_in_chat_current_match(0);
                ui.set_active_search_index(-1);
                return;
            };

            if q.is_empty() {
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i)
                        && (row.is_search_match || row.is_search_active)
                    {
                        row.is_search_match = false;
                        row.is_search_active = false;
                        model.set_row_data(i, row);
                    }
                }
                ui.set_in_chat_match_count(0);
                ui.set_in_chat_current_match(0);
                ui.set_active_search_index(-1);
                return;
            }

            let mut matches: Vec<usize> = Vec::new();
            for i in 0..model.row_count() {
                if let Some(row) = model.row_data(i) {
                    let is_hit = row.text.to_ascii_lowercase().contains(&q)
                        || row.sender.to_ascii_lowercase().contains(&q)
                        || row.code_body.to_ascii_lowercase().contains(&q)
                        || row.poll_question.to_ascii_lowercase().contains(&q)
                        || row.reply_text.to_ascii_lowercase().contains(&q);
                    if is_hit {
                        matches.push(i);
                    }
                }
            }

            if matches.is_empty() {
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i)
                        && (row.is_search_match || row.is_search_active)
                    {
                        row.is_search_match = false;
                        row.is_search_active = false;
                        model.set_row_data(i, row);
                    }
                }
                ui.set_in_chat_match_count(0);
                ui.set_in_chat_current_match(0);
                ui.set_active_search_index(-1);
                return;
            }

            let cur_row = ui.get_active_search_index();
            let cur_pos = usize::try_from(cur_row)
                .ok()
                .and_then(|idx| matches.iter().position(|&m| m == idx));
            let next_pos = match (step_delta, cur_pos) {
                (Some(delta), Some(pos)) => {
                    let len = matches.len() as isize;
                    (pos as isize + delta).rem_euclid(len) as usize
                }
                (Some(delta), None) if delta < 0 => matches.len() - 1,
                (Some(_), None) => 0,
                (None, Some(pos)) => pos,
                (None, None) => matches.len() - 1,
            };
            let active_row = matches[next_pos];

            for i in 0..model.row_count() {
                if let Some(mut row) = model.row_data(i) {
                    let is_match = matches.binary_search(&i).is_ok();
                    let is_active = i == active_row;
                    if row.is_search_match != is_match || row.is_search_active != is_active {
                        row.is_search_match = is_match;
                        row.is_search_active = is_active;
                        model.set_row_data(i, row);
                    }
                }
            }

            ui.set_in_chat_match_count(matches.len() as i32);
            ui.set_in_chat_current_match((next_pos + 1) as i32);
            ui.set_active_search_index(active_row as i32);
            jump_chat_to_search_target(ui);
        }

        let ui_weak = main_window.as_weak();
        main_window.on_in_chat_search_changed(move |query| {
            if let Some(ui) = ui_weak.upgrade() {
                apply_in_chat_search(&ui, query.as_str(), None);
            }
        });

        let ui_weak_prev = main_window.as_weak();
        main_window.on_in_chat_search_prev(move || {
            if let Some(ui) = ui_weak_prev.upgrade() {
                let q = ui.get_in_chat_search_query().to_string();
                apply_in_chat_search(&ui, &q, Some(-1));
            }
        });

        let ui_weak_next = main_window.as_weak();
        main_window.on_in_chat_search_next(move || {
            if let Some(ui) = ui_weak_next.upgrade() {
                let q = ui.get_in_chat_search_query().to_string();
                apply_in_chat_search(&ui, &q, Some(1));
            }
        });
    }

    // 2) Reacciones, Mensajes fijados y Encuestas
    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let cfg_r = shared_config.clone();
        let dir_r = peer_directory.clone();
        let local_peer_r = identity.peer_id();
        let local_short_r = identity.peer_id().short_hex();
        main_window.on_react_message_clicked(move |db_id, wire_id_str, emoji| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let em = emoji.trim().to_string();
            if em.is_empty() {
                return;
            }
            let wire_str = wire_id_str.trim().to_string();
            let wire_id = wire_str
                .parse::<u64>()
                .ok()
                .or_else(|| (db_id > 0).then_some(db_id as u64))
                .unwrap_or(0);
            if wire_id == 0 {
                return;
            }
            let (target_sender_full, _, target_sender_peer) =
                resolve_row_sender_peer_id(&ui, &dir_r, local_peer_r, db_id, &wire_str);
            let (stype, sname) = active_scope_tuple(&ui);
            if let Err(err) = hist.toggle_reaction(
                stype,
                &sname,
                &target_sender_full,
                wire_id,
                &local_short_r,
                &em,
            ) {
                warn!(error = %err, "Error alternando reacción local");
            }
            refresh_scope_reactions_in_ui(&ui, &hist, stype, &sname, &local_short_r);
            play_ui_action_sound(&cfg_r);

            if let Some(target_sender_peer_id) = target_sender_peer {
                let (scope, target_peer) = if stype == "private" {
                    let tp = dir_r
                        .lock()
                        .ok()
                        .and_then(|g| g.get(&sname).map(|e| e.peer_id));
                    (ChatScope::Private, tp)
                } else {
                    (ChatScope::Channel(sname), None)
                };
                if !matches!(scope, ChatScope::Private) || target_peer.is_some() {
                    let hc = h.clone();
                    rt_h.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::ToggleReaction {
                                scope,
                                target_peer,
                                target_sender_peer_id,
                                target_msg_id: wire_id,
                                emoji: em,
                            })
                            .await;
                    });
                }
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let cfg_p = shared_config.clone();
        let dir_p = peer_directory.clone();
        let local_peer_p = identity.peer_id();
        let ts_p = toast_seq.clone();
        main_window.on_pin_message_clicked(move |db_id, wire_id_str, pinned| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let (stype, sname) = active_scope_tuple(&ui);
            let wire_str = wire_id_str.trim().to_string();
            let wire_id = wire_str.parse::<u64>().unwrap_or(0);
            let (target_sender_full, target_sender_short, target_sender_peer) =
                resolve_row_sender_peer_id(&ui, &dir_p, local_peer_p, db_id, &wire_str);
            if db_id > 0 {
                let _ = hist.set_message_pinned(i64::from(db_id), pinned);
            } else if wire_id > 0 {
                let _ = hist.set_message_pinned_by_wire(
                    stype,
                    &sname,
                    &target_sender_full,
                    &target_sender_short,
                    wire_id,
                    pinned,
                );
            }
            if let Some(model) = ui
                .get_messages()
                .as_any()
                .downcast_ref::<VecModel<ChatMessageItem>>()
            {
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i) {
                        let matches_db = db_id > 0 && row.db_id == db_id;
                        let matches_wire = !wire_str.is_empty()
                            && row.wire_id.as_str() == wire_str
                            && row_matches_sender(&row, &target_sender_full, &target_sender_short);
                        if matches_db || matches_wire {
                            row.is_pinned = pinned;
                            model.set_row_data(i, row);
                            break;
                        }
                    }
                }
            }
            refresh_pinned_banner(&ui, &hist, stype, &sname);
            play_ui_action_sound(&cfg_p);
            show_ui_toast(
                &ui,
                &ts_p,
                if pinned {
                    "Mensaje fijado en el canal."
                } else {
                    "Mensaje desfijado."
                },
            );
            if wire_id > 0
                && let Some(target_sender_peer_id) = target_sender_peer
            {
                let (scope, target_peer) = if stype == "private" {
                    let tp = dir_p
                        .lock()
                        .ok()
                        .and_then(|g| g.get(&sname).map(|e| e.peer_id));
                    (ChatScope::Private, tp)
                } else {
                    (ChatScope::Channel(sname), None)
                };
                if !matches!(scope, ChatScope::Private) || target_peer.is_some() {
                    let hc = h.clone();
                    rt_h.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::PinMessage {
                                scope,
                                target_peer,
                                target_sender_peer_id,
                                target_msg_id: wire_id,
                                pinned,
                            })
                            .await;
                    });
                }
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let cfg_jp = shared_config.clone();
        let local_short_jp = identity.peer_id().short_hex();
        let prof_dir_jp = paths.profile_dir.clone();
        let playing_jp = playing_audio_path.clone();
        main_window.on_jump_to_pinned_clicked(move |db_id, wire_id_str| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let (stype, sname) = active_scope_tuple(&ui);
            let Ok(pinned_list) = hist.load_pinned(stype, &sname) else {
                return;
            };
            if pinned_list.is_empty() {
                return;
            }

            let wire_trimmed = wire_id_str.trim();
            let cur_idx = pinned_list
                .iter()
                .position(|m| {
                    (db_id > 0 && m.id == i64::from(db_id))
                        || (!wire_trimmed.is_empty()
                            && m.wire_msg_id > 0
                            && m.wire_msg_id.to_string() == wire_trimmed)
                })
                .unwrap_or(0);

            let target_msg = &pinned_list[cur_idx];
            let target_db_id = target_msg.id;
            let target_wire = if target_msg.wire_msg_id > 0 {
                target_msg.wire_msg_id.to_string()
            } else {
                String::new()
            };

            // Estilo Telegram: si hay más de 1 mensaje fijado,
            // rotar banner al siguiente con cada clic
            if pinned_list.len() > 1 {
                let next_idx = (cur_idx + 1) % pinned_list.len();
                let next_msg = &pinned_list[next_idx];
                ui.set_pinned_banner_text(format_pinned_banner_snippet(next_msg).into());
                ui.set_pinned_banner_count(pinned_list.len() as i32);
                ui.set_pinned_banner_db_id(next_msg.id as i32);
                ui.set_pinned_banner_wire_id(if next_msg.wire_msg_id > 0 {
                    next_msg.wire_msg_id.to_string().into()
                } else {
                    "".into()
                });
            }

            let msgs_rc = ui.get_messages();
            let Some(model) = msgs_rc.as_any().downcast_ref::<VecModel<ChatMessageItem>>() else {
                return;
            };

            let mut found_row_idx: Option<usize> = None;
            for i in 0..model.row_count() {
                if let Some(row) = model.row_data(i) {
                    let matches_db = target_db_id > 0 && row.db_id == target_db_id as i32;
                    let matches_wire =
                        !target_wire.is_empty() && row.wire_id.as_str() == target_wire;
                    if matches_db || matches_wire {
                        found_row_idx = Some(i);
                        break;
                    }
                }
            }

            let row_idx = if let Some(idx) = found_row_idx {
                idx
            } else {
                let cur_play = playing_jp.lock().map(|g| g.clone()).unwrap_or_default();
                load_scope_messages_with_target(
                    &ui,
                    &hist,
                    &local_short_jp,
                    Some(&prof_dir_jp),
                    stype,
                    &sname,
                    &cur_play,
                    Some(target_db_id),
                );
                play_ui_action_sound(&cfg_jp);
                return;
            };

            let jump_generation = JUMP_HIGHLIGHT_GEN.fetch_add(1, Ordering::Relaxed) + 1;
            for i in 0..model.row_count() {
                if let Some(mut row) = model.row_data(i) {
                    let is_target = i == row_idx;
                    if is_target {
                        row.is_search_match = true;
                        row.is_search_active = true;
                        model.set_row_data(i, row);
                    } else if ui.get_in_chat_search_query().is_empty()
                        && (row.is_search_match || row.is_search_active)
                    {
                        row.is_search_match = false;
                        row.is_search_active = false;
                        model.set_row_data(i, row);
                    }
                }
            }

            ui.set_active_search_index(row_idx as i32);
            jump_chat_to_search_target(&ui);
            play_ui_action_sound(&cfg_jp);

            let ui_timer = ui_weak.clone();
            slint::Timer::single_shot(Duration::from_millis(1800), move || {
                if JUMP_HIGHLIGHT_GEN.load(Ordering::Relaxed) != jump_generation {
                    return;
                }
                let Some(u) = ui_timer.upgrade() else {
                    return;
                };
                if !u.get_in_chat_search_query().is_empty() {
                    return;
                }
                let msgs = u.get_messages();
                if let Some(m) = msgs.as_any().downcast_ref::<VecModel<ChatMessageItem>>()
                    && let Some(mut row) = m.row_data(row_idx)
                {
                    row.is_search_match = false;
                    row.is_search_active = false;
                    m.set_row_data(row_idx, row);
                }
                if u.get_active_search_index() == row_idx as i32 {
                    u.set_active_search_index(-1);
                }
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let cfg_poll = shared_config.clone();
        let dir_poll = peer_directory.clone();
        let local_short_poll = identity.peer_id().short_hex();
        let local_full_poll = identity.peer_id().to_string();
        main_window.on_create_poll_clicked(move |question, opt1, opt2, opt3, allow_multi| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let q = question.trim().to_string();
            let options: Vec<String> = [opt1.as_str(), opt2.as_str(), opt3.as_str()]
                .into_iter()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect();
            if q.is_empty() || options.len() < 2 {
                system_chat(
                    &ui,
                    "Encuesta",
                    "Escribe una pregunta y al menos 2 opciones.".to_string(),
                );
                return;
            }
            let (my_nick, show_ts, short_ts) = cfg_poll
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
            let wire_id = random_wire_id();
            let poll_id = format!("poll_{now_ms}_{wire_id}");
            let (stype, sname) = active_scope_tuple(&ui);
            let (chat_scope, target_peer) = if stype == "private" {
                let tp = dir_poll
                    .lock()
                    .ok()
                    .and_then(|g| g.get(&sname).map(|e| e.peer_id));
                (ChatScope::Private, tp)
            } else {
                (ChatScope::Channel(sname.clone()), None)
            };

            let _ = hist.create_poll(
                &poll_id,
                stype,
                &sname,
                &local_short_poll,
                &my_nick,
                &q,
                &options,
                allow_multi,
                now_ms,
            );
            let body = encode_poll_body(&poll_id);
            let db_id = hist
                .insert_message(&StoredMessage {
                    id: 0,
                    scope_type: stype.to_string(),
                    scope_name: sname,
                    sender_peer_id: local_short_poll.clone(),
                    sender_peer_full: local_full_poll.clone(),
                    sender_nick: my_nick.clone(),
                    body: body.clone(),
                    is_system: false,
                    timestamp_unix_ms: now_ms,
                    wire_msg_id: wire_id,
                    is_edited: false,
                    is_deleted: false,
                    is_pinned: false,
                    is_starred: false,
                    delivery_status: DELIVERY_SENT,
                })
                .unwrap_or(0) as i32;
            let ts_str = if show_ts {
                format_ts_from_ms(now_ms, short_ts)
            } else {
                String::new()
            };
            let (own_av, has_own_av) = resolve_sender_avatar(&ui, None, &local_short_poll, true);
            let mut item = build_chat_item(
                0,
                db_id,
                &wire_id.to_string(),
                &local_short_poll,
                &local_full_poll,
                &my_nick,
                ts_str,
                &body,
                false,
                true,
                false,
                own_av,
                has_own_av,
                "",
            );
            if let Ok(Some(poll_rec)) = hist.load_poll(&poll_id, &local_short_poll) {
                apply_poll_to_item(&mut item, &poll_rec);
            }
            push_chat_item(&ui, item);

            if !matches!(chat_scope, ChatScope::Private) || target_peer.is_some() {
                let hc = h.clone();
                rt_h.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::CreatePoll {
                            scope: chat_scope,
                            target_peer,
                            poll_id,
                            question: q,
                            options,
                            allow_multiple: allow_multi,
                            wire_msg_id: wire_id,
                        })
                        .await;
                });
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let hist = history.clone();
        let dir_v = peer_directory.clone();
        let local_short_v = identity.peer_id().short_hex();
        main_window.on_vote_poll_clicked(move |poll_id, option_idx| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let pid = poll_id.to_string();
            let oidx = option_idx.max(0) as u32;
            if let Err(err) = hist.cast_poll_vote(&pid, &local_short_v, oidx) {
                warn!(error = %err, "Error registrando voto local en encuesta");
            }
            refresh_poll_in_ui(&ui, &hist, &pid, &local_short_v);
            let (stype, sname) = active_scope_tuple(&ui);
            let (scope, target_peer) = if stype == "private" {
                let tp = dir_v
                    .lock()
                    .ok()
                    .and_then(|g| g.get(&sname).map(|e| e.peer_id));
                (ChatScope::Private, tp)
            } else {
                (ChatScope::Channel(sname), None)
            };
            if !matches!(scope, ChatScope::Private) || target_peer.is_some() {
                let hc = h.clone();
                rt_h.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::VotePoll {
                            scope,
                            target_peer,
                            poll_id: pid,
                            option_index: oidx,
                        })
                        .await;
                });
            }
        });
    }

    // 3) Llamadas de voz P2P y Push-to-Talk
    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let cfg_vc = shared_config.clone();
        let dir_vc = peer_directory.clone();
        let voice_vc = voice_state.clone();
        let ts_vc = toast_seq.clone();
        main_window.on_start_voice_call_clicked(move |target_short_raw| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let short = target_short_raw.trim().to_string();
            let Some((tp, tnick)) = dir_vc
                .lock()
                .ok()
                .and_then(|g| g.get(&short).map(|e| (e.peer_id, e.nickname.clone())))
            else {
                show_ui_toast(&ui, &ts_vc, "El par no está conectado para llamada de voz.");
                return;
            };
            let call_id = now_unix_ms() ^ 0x5A17_0001;
            if let Ok(mut vs) = voice_vc.lock() {
                if vs.state != 0 {
                    show_ui_toast(&ui, &ts_vc, "Ya hay una llamada de voz en curso.");
                    return;
                }
                vs.state = 1;
                vs.call_id = call_id;
                vs.target_peer = Some(tp);
                vs.target_short = short.clone();
                vs.target_nick = tnick.clone();
                vs.scope = Some(ChatScope::Private);
                vs.started_at = None;
                vs.seq = 0;
            }
            ui.set_voice_call_state(1);
            ui.set_voice_call_peer_nick(tnick.into());
            ui.set_voice_call_timer("0:00".into());
            ui.set_voice_peer_speaking(false);
            play_ui_action_sound(&cfg_vc);
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::SetAuthorizedVoiceCall(Some((tp, call_id))))
                    .await;
                let _ = hc
                    .send_command(NetCommand::SendVoiceSignal {
                        target_peer: Some(tp),
                        scope: ChatScope::Private,
                        call_id,
                        signal: VoiceSignalKind::Offer,
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let cfg_ac = shared_config.clone();
        let voice_ac = voice_state.clone();
        let live_voice_ac = live_voice_playback.clone();
        let vp_ac = voice_player.clone();
        let rt_ring_ac = ringtone_player.clone();
        main_window.on_accept_voice_call_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            rt_ring_ac.stop();
            vp_ac.stop();
            play_ui_action_sound(&cfg_ac);
            if let Ok(mut guard) = live_voice_ac.lock()
                && guard.is_none()
            {
                *guard = Some(LiveVoicePlayback::new());
            }
            let (call_id, tp, scope) = if let Ok(mut vs) = voice_ac.lock() {
                if vs.state != 2 {
                    return;
                }
                vs.state = 3;
                vs.started_at = Some(Instant::now());
                vs.seq = 0;
                (
                    vs.call_id,
                    vs.target_peer,
                    vs.scope.clone().unwrap_or(ChatScope::Private),
                )
            } else {
                return;
            };
            ui.set_voice_call_state(3);
            ui.set_voice_call_timer("0:00".into());
            let voice_mic = voice_ac.clone();
            let h_mic = h.clone();
            let rt_mic = rt_h.clone();
            match LiveMicCapture::start(move |pcm| {
                let seq = if let Ok(mut vs) = voice_mic.lock() {
                    if vs.state != 3
                        || vs.call_id != call_id
                        || vs.muted
                        || (vs.ptt_mode && !vs.ptt_held)
                    {
                        return;
                    }
                    vs.seq = vs.seq.wrapping_add(1);
                    vs.seq
                } else {
                    return;
                };
                let hc = h_mic.clone();
                rt_mic.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::SendVoiceFrame {
                            target_peer: tp,
                            call_id,
                            seq,
                            pcm_i16_le: pcm,
                        })
                        .await;
                });
            }) {
                Ok(cap) => {
                    if let Ok(mut vs) = voice_ac.lock() {
                        vs.mic = Some(cap);
                    }
                }
                Err(err) => {
                    system_chat(&ui, "Llamada", format!("Micrófono no disponible: {err}"));
                }
            }
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::SetAuthorizedVoiceCall(tp.map(|p| (p, call_id))))
                    .await;
                let _ = hc
                    .send_command(NetCommand::SendVoiceSignal {
                        target_peer: tp,
                        scope,
                        call_id,
                        signal: VoiceSignalKind::Accept,
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let cfg_rej = shared_config.clone();
        let voice_rej = voice_state.clone();
        let rt_ring_rej = ringtone_player.clone();
        let live_voice_rej = live_voice_playback.clone();
        let hist_rej = history.clone();
        main_window.on_reject_voice_call_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            rt_ring_rej.stop();
            if let Ok(mut guard) = live_voice_rej.lock() {
                *guard = None;
            }
            play_ui_action_sound(&cfg_rej);
            let (call_id, tp, scope, t_short, t_nick) = if let Ok(mut vs) = voice_rej.lock() {
                let info = (
                    vs.call_id,
                    vs.target_peer,
                    vs.scope.clone(),
                    vs.target_short.clone(),
                    vs.target_nick.clone(),
                );
                vs.mic = None;
                *vs = VoiceCallSession {
                    muted: vs.muted,
                    ptt_mode: vs.ptt_mode,
                    ..VoiceCallSession::default()
                };
                info
            } else {
                return;
            };
            let hc_clear = h.clone();
            rt_h.spawn(async move {
                let _ = hc_clear
                    .send_command(NetCommand::SetAuthorizedVoiceCall(None))
                    .await;
            });
            ui.set_voice_call_state(0);
            ui.set_voice_call_peer_nick("".into());
            ui.set_voice_call_timer("0:00".into());
            ui.set_voice_peer_speaking(false);
            if !t_short.is_empty() {
                let miss_txt = format!("Llamada de voz rechazada de {t_nick}");
                let (sc_type, sc_name) = match scope.as_ref() {
                    Some(ChatScope::Channel(ch)) => ("channel", ch.as_str()),
                    _ => ("private", t_short.as_str()),
                };
                let _ = hist_rej.insert_message(&StoredMessage {
                    id: 0,
                    scope_type: sc_type.to_string(),
                    scope_name: sc_name.to_string(),
                    sender_peer_id: t_short.clone(),
                    sender_peer_full: String::new(),
                    sender_nick: t_nick.clone(),
                    body: miss_txt.clone(),
                    is_system: true,
                    timestamp_unix_ms: now_unix_ms(),
                    wire_msg_id: 0,
                    is_edited: false,
                    is_deleted: false,
                    is_pinned: false,
                    is_starred: false,
                    delivery_status: DELIVERY_SENT,
                });
                if (sc_type == "private" && ui.get_private_target_id().as_str() == sc_name)
                    || (sc_type == "channel" && ui.get_active_channel().as_str() == sc_name)
                {
                    system_chat(&ui, "Sistema", miss_txt);
                }
            }
            if call_id > 0 {
                let hc = h.clone();
                rt_h.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::SendVoiceSignal {
                            target_peer: tp,
                            scope: scope.unwrap_or(ChatScope::Private),
                            call_id,
                            signal: VoiceSignalKind::Reject,
                        })
                        .await;
                });
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let cfg_hg = shared_config.clone();
        let voice_hg = voice_state.clone();
        let rt_ring_hg = ringtone_player.clone();
        let live_voice_hg = live_voice_playback.clone();
        let hist_hg = history.clone();
        main_window.on_hangup_voice_call_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            rt_ring_hg.stop();
            if let Ok(mut guard) = live_voice_hg.lock() {
                *guard = None;
            }
            play_ui_action_sound(&cfg_hg);
            let (call_id, tp, scope, prev_st, t_short, t_nick) = if let Ok(mut vs) = voice_hg.lock()
            {
                let info = (
                    vs.call_id,
                    vs.target_peer,
                    vs.scope.clone(),
                    vs.state,
                    vs.target_short.clone(),
                    vs.target_nick.clone(),
                );
                vs.mic = None;
                *vs = VoiceCallSession {
                    muted: vs.muted,
                    ptt_mode: vs.ptt_mode,
                    ..VoiceCallSession::default()
                };
                info
            } else {
                return;
            };
            let hc_clear = h.clone();
            rt_h.spawn(async move {
                let _ = hc_clear
                    .send_command(NetCommand::SetAuthorizedVoiceCall(None))
                    .await;
            });
            ui.set_voice_call_state(0);
            ui.set_voice_call_peer_nick("".into());
            ui.set_voice_call_timer("0:00".into());
            ui.set_voice_peer_speaking(false);
            ui.set_voice_call_ptt_held(false);
            if prev_st == 1 && !t_short.is_empty() {
                let canc_txt = format!("Llamada cancelada a {t_nick}");
                let (sc_type, sc_name) = match scope.as_ref() {
                    Some(ChatScope::Channel(ch)) => ("channel", ch.as_str()),
                    _ => ("private", t_short.as_str()),
                };
                let _ = hist_hg.insert_message(&StoredMessage {
                    id: 0,
                    scope_type: sc_type.to_string(),
                    scope_name: sc_name.to_string(),
                    sender_peer_id: "system".to_string(),
                    sender_peer_full: String::new(),
                    sender_nick: "Sistema".to_string(),
                    body: canc_txt.clone(),
                    is_system: true,
                    timestamp_unix_ms: now_unix_ms(),
                    wire_msg_id: 0,
                    is_edited: false,
                    is_deleted: false,
                    is_pinned: false,
                    is_starred: false,
                    delivery_status: DELIVERY_SENT,
                });
                if (sc_type == "private" && ui.get_private_target_id().as_str() == sc_name)
                    || (sc_type == "channel" && ui.get_active_channel().as_str() == sc_name)
                {
                    system_chat(&ui, "Sistema", canc_txt);
                }
            }
            if call_id > 0 {
                let hc = h.clone();
                rt_h.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::SendVoiceSignal {
                            target_peer: tp,
                            scope: scope.unwrap_or(ChatScope::Private),
                            call_id,
                            signal: VoiceSignalKind::Hangup,
                        })
                        .await;
                });
            }
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let cfg_m = shared_config.clone();
        let voice_m = voice_state.clone();
        main_window.on_toggle_voice_mute_clicked(move || {
            if let Ok(mut vs) = voice_m.lock() {
                vs.muted = !vs.muted;
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_voice_call_muted(vs.muted);
                }
            }
            play_ui_action_sound(&cfg_m);
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let cfg_pm = shared_config.clone();
        let voice_pm = voice_state.clone();
        main_window.on_toggle_voice_ptt_mode_clicked(move || {
            if let Ok(mut vs) = voice_pm.lock() {
                vs.ptt_mode = !vs.ptt_mode;
                if !vs.ptt_mode {
                    vs.ptt_held = false;
                }
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_voice_call_ptt_mode(vs.ptt_mode);
                    ui.set_voice_call_ptt_held(vs.ptt_held);
                }
            }
            play_ui_action_sound(&cfg_pm);
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let voice_ph = voice_state.clone();
        main_window.on_set_voice_ptt_held(move |held| {
            if let Ok(mut vs) = voice_ph.lock() {
                vs.ptt_held = held;
            }
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_voice_call_ptt_held(held);
            }
        });
    }

    let voice_timer = slint::Timer::default();
    {
        let ui_weak = main_window.as_weak();
        let voice_t = voice_state.clone();
        let cfg_t = shared_config.clone();
        let mut prev_hotkey_down = false;
        voice_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(200),
            move || {
                let ptt_spec = cfg_t
                    .lock()
                    .map(|c| c.general.ptt_hotkey.clone())
                    .unwrap_or_else(|_| "F9".to_string());
                let hotkey_down = is_ptt_hotkey_pressed(&ptt_spec);
                let (state, elapsed_secs, peer_speaking, ptt_mode) =
                    if let Ok(mut vs) = voice_t.lock() {
                        if vs.state != 3 {
                            prev_hotkey_down = false;
                            return;
                        }
                        if vs.ptt_mode && hotkey_down != prev_hotkey_down {
                            prev_hotkey_down = hotkey_down;
                            vs.ptt_held = hotkey_down;
                        }
                        let secs = vs
                            .started_at
                            .map(|t| t.elapsed().as_secs() as u32)
                            .unwrap_or(0);
                        let speaking = vs
                            .peer_speaking_until
                            .is_some_and(|until| Instant::now() < until);
                        if !speaking {
                            vs.peer_speaking_until = None;
                        }
                        (vs.state, secs, speaking, vs.ptt_mode)
                    } else {
                        return;
                    };
                if state == 3
                    && let Some(ui) = ui_weak.upgrade()
                {
                    ui.set_voice_call_timer(format_duration_mm_ss(elapsed_secs).into());
                    ui.set_voice_peer_speaking(peer_speaking);
                    if ptt_mode && prev_hotkey_down == hotkey_down {
                        ui.set_voice_call_ptt_held(hotkey_down);
                    }
                }
            },
        );
    }

    // 4) Buzón LAN compartido y Portapapeles TOFU
    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let cfg_dz = shared_config.clone();
        let dz_paths = local_dropzone_paths.clone();
        let local_short_dz = identity.peer_id().short_hex();
        let ts_dz = toast_seq.clone();
        main_window.on_dropzone_add_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let (enabled, max_mb, my_nick) = cfg_dz
                .lock()
                .map(|c| {
                    (
                        c.transfers.enable_shared_dropzone,
                        c.transfers.dropzone_max_mb,
                        c.general.nickname.clone(),
                    )
                })
                .unwrap_or((true, 250, "Usuario".to_string()));
            if !enabled {
                show_ui_toast(
                    &ui,
                    &ts_dz,
                    "El Buzón compartido está desactivado en Ajustes.",
                );
                return;
            }
            let Some(files) = rfd::FileDialog::new().pick_files() else {
                return;
            };
            for path in files {
                let fname = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Archivo".to_string());
                let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                if size_bytes > max_mb.saturating_mul(1024 * 1024) {
                    show_ui_toast(
                        &ui,
                        &ts_dz,
                        &format!("{fname} supera el límite de {max_mb} MB del Buzón compartido."),
                    );
                    continue;
                }
                let item_id = format!("dz_{}_{}", now_unix_ms(), fname);
                if let Ok(mut g) = dz_paths.lock() {
                    g.insert(item_id.clone(), path.clone());
                }
                if let Some(model) = ui
                    .get_dropzone_items()
                    .as_any()
                    .downcast_ref::<VecModel<DropzoneItem>>()
                {
                    model.push(DropzoneItem {
                        item_id: item_id.clone().into(),
                        owner_id: local_short_dz.clone().into(),
                        owner_nick: my_nick.clone().into(),
                        file_name: fname.clone().into(),
                        size_text: format_bytes_human(size_bytes).into(),
                        is_own: true,
                        is_folder: path.is_dir(),
                    });
                }
                ui.set_details_tab(2);
                ui.set_show_details_panel(true);
                let hc = h.clone();
                let p_hash = path.clone();
                rt_h.spawn(async move {
                    let (_, hash) = core::files::hash_file_streaming(&p_hash)
                        .await
                        .unwrap_or((size_bytes, [0u8; 32]));
                    let _ = hc
                        .send_command(NetCommand::BroadcastDropzoneOffer {
                            item_id,
                            name: fname,
                            size_bytes,
                            blake3_hash: hash,
                            is_clipboard: false,
                        })
                        .await;
                });
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let dz_paths = local_dropzone_paths.clone();
        main_window.on_dropzone_remove_clicked(move |item_id| {
            let iid = item_id.to_string();
            if let Ok(mut g) = dz_paths.lock() {
                g.remove(&iid);
            }
            if let Some(ui) = ui_weak.upgrade()
                && let Some(model) = ui
                    .get_dropzone_items()
                    .as_any()
                    .downcast_ref::<VecModel<DropzoneItem>>()
            {
                for i in 0..model.row_count() {
                    if let Some(row) = model.row_data(i)
                        && row.item_id.as_str() == iid
                    {
                        model.remove(i);
                        break;
                    }
                }
            }
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::BroadcastDropzoneRemove { item_id: iid })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let dir_dz = peer_directory.clone();
        let ts_dz = toast_seq.clone();
        main_window.on_dropzone_download_clicked(move |owner_id, item_id| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Some(tp) = dir_dz
                .lock()
                .ok()
                .and_then(|g| g.get(owner_id.as_str()).map(|e| e.peer_id))
            else {
                show_ui_toast(&ui, &ts_dz, "El propietario ya no está conectado.");
                return;
            };
            let iid = item_id.to_string();
            show_ui_toast(
                &ui,
                &ts_dz,
                "Solicitando descarga desde el Buzón compartido...",
            );
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::RequestDropzoneItem {
                        target_peer: tp,
                        item_id: iid,
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        let cfg_clip = shared_config.clone();
        let dir_clip = peer_directory.clone();
        let hist_clip = history.clone();
        let local_short_clip = identity.peer_id().short_hex();
        let prof_dir_clip = paths.profile_dir.clone();
        let ts_clip = toast_seq.clone();
        main_window.on_share_clipboard_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let (clip_on, has_trusted) = cfg_clip
                .lock()
                .map(|c| {
                    (
                        c.transfers.enable_shared_clipboard,
                        !c.privacy.trusted_peers.is_empty(),
                    )
                })
                .unwrap_or((false, false));
            if !clip_on {
                info!("Compartir portapapeles rechazado: opción desactivada en Ajustes");
                show_ui_toast(
                    &ui,
                    &ts_clip,
                    "Activa 'Portapapeles compartido' en Ajustes.",
                );
                return;
            }
            if !has_trusted {
                info!("Compartir portapapeles rechazado: sin contactos de confianza");
                show_ui_toast(
                    &ui,
                    &ts_clip,
                    "Marca primero un contacto como de confianza para compartir el portapapeles.",
                );
                return;
            }
            let text = read_clipboard_text().unwrap_or_default();
            if !text.trim().is_empty() {
                let text_bytes = text.len();
                ui.set_shared_clipboard_text(text.clone().into());
                ui.set_shared_clipboard_sender("Tú".into());
                ui.set_details_tab(2);
                ui.set_show_details_panel(true);
                show_ui_toast(
                    &ui,
                    &ts_clip,
                    "Portapapeles enviado a tus contactos de confianza.",
                );
                info!(
                    text_bytes,
                    "Compartir portapapeles de texto iniciado desde barra de detalles"
                );
                let hc = h.clone();
                rt_h.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::SendDropzoneClipboard { text })
                        .await;
                });
                return;
            }

            if clipboard_has_image() {
                match save_clipboard_image_to_temp(&prof_dir_clip) {
                    Ok(img_path) => {
                        let priv_target = ui.get_private_target_id().to_string();
                        info!(
                            private_target = !priv_target.is_empty(),
                            "Imagen del portapapeles compartida desde barra de detalles"
                        );
                        dispatch_outbound_paths(
                            &ui,
                            &dir_clip,
                            &cfg_clip,
                            &hist_clip,
                            &local_short_clip,
                            &h,
                            &rt_h,
                            &priv_target,
                            vec![img_path],
                            "Portapapeles",
                        );
                        ui.set_shared_clipboard_text("[Imagen enviada por chat]".into());
                        ui.set_shared_clipboard_sender("Tú".into());
                        show_ui_toast(&ui, &ts_clip, "Imagen del portapapeles enviada.");
                    }
                    Err(err) => {
                        warn!(error = %err, "Error guardando imagen del portapapeles para compartir");
                        show_ui_toast(
                            &ui,
                            &ts_clip,
                            "No se pudo leer la imagen del portapapeles local.",
                        );
                    }
                }
                return;
            }

            info!("Compartir portapapeles: portapapeles local sin texto ni imagen");
            show_ui_toast(
                &ui,
                &ts_clip,
                "No hay texto ni imagen en el portapapeles local.",
            );
        });
    }

    {
        let ui_weak = main_window.as_weak();
        let ts_clip = toast_seq.clone();
        main_window.on_copy_shared_clipboard_clicked(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let txt = ui.get_shared_clipboard_text().to_string();
            if txt.is_empty() {
                return;
            }
            if copy_text_to_clipboard(&txt).is_ok() {
                show_ui_toast(&ui, &ts_clip, "Portapapeles compartido copiado al equipo.");
            }
        });
    }

    let ui_weak_events = main_window.as_weak();
    let dir_events = peer_directory.clone();
    let hist_events = history;
    let cfg_events = shared_config.clone();
    let status_events = current_status;
    let vis_events = is_window_visible;
    let unread_events = unread_count;
    let tray_events = tray_ctrl.clone();
    let title_events = window_title.clone();
    let prof_dir_events = paths.profile_dir.clone();
    let p2p_events = p2p_handle.clone();
    let dz_paths_events = local_dropzone_paths.clone();
    let topics_events = channel_topics.clone();
    let notice_events = peer_notice_tracker.clone();
    let voice_events = voice_state.clone();
    let live_voice_events = live_voice_playback.clone();
    let ringtone_events = ringtone_player.clone();
    let dnd_auto_events = dnd_auto_active.clone();
    let local_short_events = identity.peer_id().short_hex();
    let local_full_events = identity.peer_id().to_string();
    let rt_events = rt.handle().clone();
    let remote_events = remote_state.clone();
    let exp_events = explorer_state;
    let transfer_ids_events = transfer_ids;

    // Asistencia remota (Fase 1: estrictamente solo ver, visor híbrido, Ctrl+Alt+Fin)
    {
        let ensure_viewer_win = {
            let viewer_owner = remote_viewer_owner.clone();
            let remote_vw = remote_state.clone();
            let ui_weak_vw = main_window.as_weak();
            let p2p_vw = p2p_handle.clone();
            let rt_vw = rt.handle().clone();
            Rc::new(move || -> Rc<RemoteViewerWindow> {
                if let Some(existing) = viewer_owner.borrow().clone() {
                    return existing;
                }
                let win = RemoteViewerWindow::new().expect("crear RemoteViewerWindow");
                let win = Rc::new(win);
                if let Ok(mut rs) = remote_vw.lock() {
                    rs.viewer_weak = Some(win.as_weak());
                }
                let vw_att = win.as_weak();
                let ui_att = ui_weak_vw.clone();
                let r_att = remote_vw.clone();
                win.on_attach_requested(move || {
                    if let Ok(mut rs) = r_att.lock() {
                        rs.viewer_detached = false;
                    }
                    if let Some(ui) = ui_att.upgrade() {
                        ui.set_remote_viewer_detached(false);
                    }
                    if let Some(w) = vw_att.upgrade() {
                        if w.get_is_fullscreen() {
                            w.set_is_fullscreen(false);
                            w.window().set_fullscreen(false);
                        }
                        let _ = w.hide();
                    }
                });
                let ui_st = ui_weak_vw.clone();
                let r_st = remote_vw.clone();
                let p_st = p2p_vw.clone();
                let rt_st = rt_vw.clone();
                win.on_stop_requested(move || {
                    if let Some(ui) = ui_st.upgrade() {
                        stop_remote_session_clean(
                            &ui,
                            &r_st,
                            &p_st,
                            &rt_st,
                            RemoteStopReason::UserButton,
                            true,
                        );
                    }
                });
                let ui_q = ui_weak_vw.clone();
                let r_q = remote_vw.clone();
                let p_q = p2p_vw.clone();
                let rt_q = rt_vw.clone();
                win.on_quality_changed(move |idx| {
                    let q = RemoteQuality::from_index(idx);
                    if let Some(ui) = ui_q.upgrade() {
                        ui.set_remote_viewer_quality_index(idx);
                    }
                    let req = if let Ok(mut rs) = r_q.lock() {
                        rs.viewer_quality = q;
                        if let RemoteSessionState::ActiveViewing { session_id, .. } =
                            rs.ctrl.state()
                        {
                            rs.active_peer_id.map(|tp| (*session_id, tp))
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some((sid, tp)) = req {
                        let hc = p_q.clone();
                        rt_q.spawn(async move {
                            let _ = hc
                                .send_command(NetCommand::SendRemoteControl {
                                    target_peer: tp,
                                    payload: RemoteControlPayload::QualityUpdate {
                                        session_id: sid,
                                        quality: q,
                                    },
                                })
                                .await;
                        });
                    }
                });
                let ui_ts = ui_weak_vw.clone();
                let vw_ts = win.as_weak();
                win.on_toggle_stats_requested(move || {
                    if let Some(ui) = ui_ts.upgrade() {
                        let next = !ui.get_remote_viewer_show_stats();
                        ui.set_remote_viewer_show_stats(next);
                        if let Some(w) = vw_ts.upgrade() {
                            w.set_show_stats(next);
                        }
                    }
                });
                let vw_fs = win.as_weak();
                win.on_toggle_fullscreen_requested(move || {
                    if let Some(w) = vw_fs.upgrade() {
                        let next = !w.get_is_fullscreen();
                        w.set_is_fullscreen(next);
                        w.window().set_fullscreen(next);
                    }
                });
                {
                    let ui_rc = ui_weak_vw.clone();
                    let r_rc = remote_vw.clone();
                    let p_rc = p2p_vw.clone();
                    let rt_rc = rt_vw.clone();
                    win.on_request_control_requested(move || {
                        if let Some(ui) = ui_rc.upgrade() {
                            handle_remote_request_control(&ui, &r_rc, &p_rc, &rt_rc);
                        }
                    });
                }
                {
                    let ui_rv = ui_weak_vw.clone();
                    let r_rv = remote_vw.clone();
                    let p_rv = p2p_vw.clone();
                    let rt_rv = rt_vw.clone();
                    win.on_revoke_control_requested(move || {
                        if let Some(ui) = ui_rv.upgrade() {
                            revoke_remote_control_clean(
                                &ui,
                                &r_rv,
                                &p_rv,
                                &rt_rv,
                                "Control detenido desde el visor",
                            );
                        }
                    });
                }
                {
                    let r_sm = remote_vw.clone();
                    let p_sm = p2p_vw.clone();
                    let rt_sm = rt_vw.clone();
                    win.on_switch_monitor_requested(move || {
                        handle_remote_switch_monitor(&r_sm, &p_sm, &rt_sm);
                    });
                }
                {
                    let ui_sc = ui_weak_vw.clone();
                    let r_sc = remote_vw.clone();
                    let p_sc = p2p_vw.clone();
                    let rt_sc = rt_vw.clone();
                    win.on_send_clipboard_requested(move || {
                        if let Some(ui) = ui_sc.upgrade() {
                            send_remote_clipboard_if_changed(&ui, &r_sc, &p_sc, &rt_sc, true);
                        }
                    });
                }
                {
                    let ui_tc = ui_weak_vw.clone();
                    let r_tc = remote_vw.clone();
                    win.on_toggle_clipboard_auto_requested(move |enabled| {
                        if let Ok(mut rs) = r_tc.lock() {
                            rs.clipboard_auto_sync =
                                enabled && rs.ctrl.active_permissions().allow_clipboard;
                        }
                        if let Some(ui) = ui_tc.upgrade() {
                            ui.set_remote_clipboard_auto_sync(enabled);
                        }
                    });
                }
                {
                    let r_cb = remote_vw.clone();
                    let p_cb = p2p_vw.clone();
                    let rt_cb = rt_vw.clone();
                    win.on_send_combo_requested(move |combo_id| {
                        handle_remote_send_combo(&r_cb, &p_cb, &rt_cb, &combo_id);
                    });
                }
                {
                    let ui_rl = ui_weak_vw.clone();
                    let r_rl = remote_vw.clone();
                    let p_rl = p2p_vw.clone();
                    let rt_rl = rt_vw.clone();
                    win.on_release_capture_requested(move || {
                        if let Some(ui) = ui_rl.upgrade() {
                            ui.set_remote_input_captured(false);
                        }
                        send_remote_release_all(&r_rl, &p_rl, &rt_rl);
                    });
                }
                {
                    let ui_pm = ui_weak_vw.clone();
                    let r_pm = remote_vw.clone();
                    let p_pm = p2p_vw.clone();
                    let rt_pm = rt_vw.clone();
                    win.on_pointer_moved(move |x, y, w, h| {
                        if let Some(ui) = ui_pm.upgrade() {
                            handle_remote_pointer_moved(RemotePointerCtx {
                                ui: &ui,
                                remote: &r_pm,
                                p2p: &p_pm,
                                rt: &rt_pm,
                                px: x,
                                py: y,
                                view_w: w,
                                view_h: h,
                            });
                        }
                    });
                }
                {
                    let ui_pb = ui_weak_vw.clone();
                    let r_pb = remote_vw.clone();
                    let p_pb = p2p_vw.clone();
                    let rt_pb = rt_vw.clone();
                    win.on_pointer_button(move |btn, pressed, x, y, w, h| {
                        if let Some(ui) = ui_pb.upgrade() {
                            handle_remote_pointer_button(
                                RemotePointerCtx {
                                    ui: &ui,
                                    remote: &r_pb,
                                    p2p: &p_pb,
                                    rt: &rt_pb,
                                    px: x,
                                    py: y,
                                    view_w: w,
                                    view_h: h,
                                },
                                &btn,
                                pressed,
                            );
                        }
                    });
                }
                {
                    let r_pw = remote_vw.clone();
                    let p_pw = p2p_vw.clone();
                    let rt_pw = rt_vw.clone();
                    win.on_pointer_wheel(move |dx, dy| {
                        handle_remote_pointer_wheel(&r_pw, &p_pw, &rt_pw, dx, dy);
                    });
                }
                {
                    let r_ke = remote_vw.clone();
                    let p_ke = p2p_vw.clone();
                    let rt_ke = rt_vw.clone();
                    win.on_key_event(move |code, pressed| {
                        handle_remote_key_event(&r_ke, &p_ke, &rt_ke, &code, pressed);
                    });
                }
                let ui_cl = ui_weak_vw.clone();
                let r_cl = remote_vw.clone();
                let p_cl = p2p_vw.clone();
                let rt_cl = rt_vw.clone();
                win.window().on_close_requested(move || {
                    if let Some(ui) = ui_cl.upgrade() {
                        stop_remote_session_clean(
                            &ui,
                            &r_cl,
                            &p_cl,
                            &rt_cl,
                            RemoteStopReason::UserButton,
                            true,
                        );
                    }
                    CloseRequestResponse::HideWindow
                });
                *viewer_owner.borrow_mut() = Some(win.clone());
                win
            })
        };

        let ensure_pill_win = {
            let pill_owner = remote_pill_owner.clone();
            let remote_pl = remote_state.clone();
            let ui_weak_pl = main_window.as_weak();
            let p2p_pl = p2p_handle.clone();
            let rt_pl = rt.handle().clone();
            let cfg_pl = shared_config.clone();
            let cfg_path_pl = paths.config_path.clone();
            Rc::new(move || -> Rc<RemoteSharePill> {
                if let Some(existing) = pill_owner.borrow().clone() {
                    return existing;
                }
                let pill = RemoteSharePill::new().expect("crear RemoteSharePill");
                let pill = Rc::new(pill);
                if let Ok(mut rs) = remote_pl.lock() {
                    rs.pill_weak = Some(pill.as_weak());
                }
                let pill_auto_expanded = Arc::new(AtomicBool::new(false));
                let set_pill_mode = {
                    let cfg_m = cfg_pl.clone();
                    let path_m = cfg_path_pl.clone();
                    let pill_w = pill.as_weak();
                    Rc::new(move |minimized: bool, persist: bool| {
                        let Some(p) = pill_w.upgrade() else {
                            return;
                        };
                        p.set_pill_minimized(minimized);
                        let cur = get_raw_window_rect_by_title(PILL_WINDOW_TITLE);
                        let (saved_x, saved_y) = cfg_m
                            .lock()
                            .map(|c| (c.remote.pill_x, c.remote.pill_y))
                            .unwrap_or((None, None));
                        let (new_w, _) = pill_bounds_for_mode(minimized);
                        let (anchor_x, anchor_y) = match cur {
                            Some((rx, ry, rw, _)) => {
                                let right = rx.saturating_add(i32::try_from(rw).unwrap_or(0));
                                let nw = i32::try_from(new_w).unwrap_or(0);
                                (Some(right.saturating_sub(nw)), Some(ry))
                            }
                            None => (saved_x, saved_y),
                        };
                        let (px, py, _, _) = apply_pill_bounds_at(anchor_x, anchor_y, minimized);
                        if persist && let Ok(mut c) = cfg_m.lock() {
                            c.remote.pill_x = Some(px);
                            c.remote.pill_y = Some(py);
                            c.remote.pill_minimized = minimized;
                            let _ = c.save(&path_m);
                        }
                        slint::Timer::single_shot(Duration::from_millis(40), move || {
                            let _ = apply_pill_bounds_at(Some(px), Some(py), minimized);
                        });
                    })
                };
                let pill_tg = pill.as_weak();
                let mode_tg = set_pill_mode.clone();
                let auto_tg = pill_auto_expanded.clone();
                pill.on_toggle_minimized_requested(move || {
                    auto_tg.store(false, Ordering::SeqCst);
                    if let Some(p) = pill_tg.upgrade() {
                        mode_tg(!p.get_pill_minimized(), true);
                    }
                });
                let pill_ex = pill.as_weak();
                let mode_ex = set_pill_mode.clone();
                let auto_ex = pill_auto_expanded.clone();
                pill.on_expand_requested(move || {
                    auto_ex.store(false, Ordering::SeqCst);
                    if let Some(p) = pill_ex.upgrade()
                        && p.get_pill_minimized()
                    {
                        mode_ex(false, true);
                    }
                });
                let pill_hx = pill.as_weak();
                let mode_hx = set_pill_mode.clone();
                let auto_hx = pill_auto_expanded.clone();
                pill.on_hover_expand_requested(move || {
                    if let Some(p) = pill_hx.upgrade()
                        && p.get_pill_minimized()
                    {
                        auto_hx.store(true, Ordering::SeqCst);
                        mode_hx(false, false);
                    }
                });
                let pill_hc = pill.as_weak();
                let mode_hc = set_pill_mode.clone();
                let auto_hc = pill_auto_expanded.clone();
                pill.on_hover_collapse_requested(move || {
                    if let Some(p) = pill_hc.upgrade()
                        && !p.get_pill_minimized()
                        && auto_hc.swap(false, Ordering::SeqCst)
                    {
                        mode_hc(true, false);
                    }
                });
                #[derive(Clone, Copy)]
                struct PillDragAnchor {
                    sx: i32,
                    sy: i32,
                    wx: i32,
                    wy: i32,
                }
                let drag_anchor: Arc<Mutex<Option<PillDragAnchor>>> = Arc::new(Mutex::new(None));
                let da_start = drag_anchor.clone();
                let auto_ds = pill_auto_expanded;
                pill.on_drag_started(move || {
                    auto_ds.store(false, Ordering::SeqCst);
                    if let (Some((cx, cy)), Some((wx, wy, _, _))) = (
                        get_cursor_screen_pos(),
                        get_raw_window_rect_by_title(PILL_WINDOW_TITLE),
                    ) && let Ok(mut g) = da_start.lock()
                    {
                        *g = Some(PillDragAnchor {
                            sx: cx,
                            sy: cy,
                            wx,
                            wy,
                        });
                    }
                });
                let da_move = drag_anchor.clone();
                let pill_mv = pill.as_weak();
                pill.on_drag_moved(move || {
                    let Some(anchor) = da_move.lock().ok().and_then(|g| *g) else {
                        return;
                    };
                    let Some((cx, cy)) = get_cursor_screen_pos() else {
                        return;
                    };
                    let minimized = pill_mv.upgrade().is_some_and(|p| p.get_pill_minimized());
                    let (w, h) = pill_bounds_for_mode(minimized);
                    let work = work_area_for_point(cx, cy);
                    let nx = anchor.wx.saturating_add(cx.saturating_sub(anchor.sx));
                    let ny = anchor.wy.saturating_add(cy.saturating_sub(anchor.sy));
                    let (px, py) = clamp_pill_position(nx, ny, w, h, work);
                    position_and_round_pill_window(PILL_WINDOW_TITLE, px, py, w, h, h / 2);
                });
                let da_end = drag_anchor.clone();
                let pill_end = pill.as_weak();
                let cfg_end = cfg_pl.clone();
                let path_end = cfg_path_pl.clone();
                pill.on_drag_ended(move || {
                    if let Ok(mut g) = da_end.lock() {
                        *g = None;
                    }
                    let minimized = pill_end.upgrade().is_some_and(|p| p.get_pill_minimized());
                    if let Some((rx, ry, _, _)) = get_raw_window_rect_by_title(PILL_WINDOW_TITLE) {
                        let (px, py, _, _) = apply_pill_bounds_at(Some(rx), Some(ry), minimized);
                        if let Ok(mut c) = cfg_end.lock() {
                            c.remote.pill_x = Some(px);
                            c.remote.pill_y = Some(py);
                            let _ = c.save(&path_end);
                        }
                    }
                });
                let ui_st = ui_weak_pl.clone();
                let r_st = remote_pl.clone();
                let p_st = p2p_pl.clone();
                let rt_st = rt_pl.clone();
                pill.on_stop_requested(move || {
                    if let Some(ui) = ui_st.upgrade() {
                        stop_remote_session_clean(
                            &ui,
                            &r_st,
                            &p_st,
                            &rt_st,
                            RemoteStopReason::UserButton,
                            true,
                        );
                    }
                });
                let ui_rv = ui_weak_pl.clone();
                let r_rv = remote_pl.clone();
                let p_rv = p2p_pl.clone();
                let rt_rv = rt_pl.clone();
                pill.on_revoke_control_requested(move || {
                    if let Some(ui) = ui_rv.upgrade() {
                        revoke_remote_control_clean(
                            &ui,
                            &r_rv,
                            &p_rv,
                            &rt_rv,
                            "Control detenido desde la píldora flotante",
                        );
                    }
                });
                let ui_cl = ui_weak_pl.clone();
                let r_cl = remote_pl.clone();
                let p_cl = p2p_pl.clone();
                let rt_cl = rt_pl.clone();
                pill.window().on_close_requested(move || {
                    if let Some(ui) = ui_cl.upgrade() {
                        stop_remote_session_clean(
                            &ui,
                            &r_cl,
                            &p_cl,
                            &rt_cl,
                            RemoteStopReason::UserButton,
                            true,
                        );
                    }
                    CloseRequestResponse::HideWindow
                });
                *pill_owner.borrow_mut() = Some(pill.clone());
                pill
            })
        };

        // Helper interno para iniciar petición (pedir ver u ofrecer compartir)
        let begin_remote_req = {
            let ui_w = main_window.as_weak();
            let cfg_r = shared_config.clone();
            let dir_r = peer_directory.clone();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            Rc::new(move |kind: RemoteRequestKind| {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                let short = ui.get_private_target_id().to_string();
                let nick = ui.get_private_target_nick().to_string();
                if short.is_empty() {
                    system_chat(
                        &ui,
                        "Asistencia remota",
                        "Abre un chat privado antes de iniciar asistencia remota.".to_string(),
                    );
                    return;
                }
                let entry_opt = dir_r.lock().ok().and_then(|d| d.get(&short).cloned());
                let Some(entry) = entry_opt else {
                    system_chat(
                        &ui,
                        "Asistencia remota",
                        "Tu contacto no está conectado ahora mismo.".to_string(),
                    );
                    return;
                };
                if (entry.capabilities & CAP_REMOTE_DESKTOP) == 0 {
                    system_chat(
                        &ui,
                        "Asistencia remota",
                        "Tu contacto usa una versión anterior que no admite asistencia remota."
                            .to_string(),
                    );
                    return;
                }
                let (enabled, blocked, manual, accel) = cfg_r
                    .lock()
                    .map(|c| {
                        (
                            c.remote.enabled,
                            c.remote.is_peer_blocked(&entry.peer_id.to_string())
                                || c.remote.is_peer_blocked(&short),
                            c.remote.preferred_codec,
                            c.remote.accel_preference,
                        )
                    })
                    .unwrap_or((false, false, CodecPreference::Auto, AccelPreference::Auto));
                let res = rem_r.lock().ok().map(|mut rs| {
                    let r = rs.ctrl.begin_outgoing(
                        enabled,
                        blocked,
                        &short,
                        &nick,
                        kind,
                        Instant::now(),
                    );
                    if r.is_ok() {
                        rs.active_peer_id = Some(entry.peer_id);
                    }
                    r
                });
                match res {
                    Some(Ok(sid)) => {
                        let req_viewer_caps = if kind == RemoteRequestKind::AskToView {
                            let caps = detect_local_codec_caps(manual, accel);
                            let ps = format_codec_probe_summary(&caps);
                            if let Ok(mut rs) = rem_r.lock() {
                                rs.probe_summary = ps;
                            }
                            Some(caps)
                        } else {
                            None
                        };
                        let hc = p2p_r.clone();
                        let tp = entry.peer_id;
                        rt_r.spawn(async move {
                            let _ = hc
                                .send_command(NetCommand::SendRemoteControl {
                                    target_peer: tp,
                                    payload: RemoteControlPayload::Request {
                                        session_id: sid,
                                        kind,
                                        viewer_caps: req_viewer_caps,
                                    },
                                })
                                .await;
                        });
                        let label = match kind {
                            RemoteRequestKind::AskToView => {
                                format!("Solicitud enviada a {nick} para ver su pantalla.")
                            }
                            RemoteRequestKind::OfferToShare => {
                                format!("Oferta enviada a {nick} para compartir tu pantalla.")
                            }
                        };
                        system_chat(&ui, "Asistencia remota", label);
                    }
                    Some(Err(msg)) => system_chat(&ui, "Asistencia remota", msg),
                    None => {}
                }
            })
        };

        let br_ask = begin_remote_req.clone();
        main_window.on_remote_request_view_clicked(move || {
            br_ask(RemoteRequestKind::AskToView);
        });
        let br_off = begin_remote_req.clone();
        main_window.on_remote_offer_share_clicked(move || {
            br_off(RemoteRequestKind::OfferToShare);
        });

        {
            let ui_w = main_window.as_weak();
            let cfg_r = shared_config.clone();
            let dir_r = peer_directory.clone();
            let cfg_path_r = paths.config_path.clone();
            main_window.on_remote_toggle_block_peer_clicked(move || {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                let short = ui.get_private_target_id().to_string();
                if short.is_empty() {
                    return;
                }
                let full = dir_r
                    .lock()
                    .ok()
                    .and_then(|d| d.get(&short).map(|e| e.peer_id.to_string()))
                    .unwrap_or_else(|| short.clone());
                if let Ok(mut cfg) = cfg_r.lock() {
                    let blocked = cfg.remote.toggle_peer_blocked(&full);
                    let _ = cfg.save(&cfg_path_r);
                    ui.set_remote_peer_blocked(blocked);
                    ui.set_remote_blocked_summary(format_remote_blocked_summary(&cfg).into());
                    let msg = if blocked {
                        "Peticiones de asistencia remota bloqueadas para este contacto."
                    } else {
                        "Peticiones de asistencia remota permitidas de nuevo para este contacto."
                    };
                    system_chat(&ui, "Asistencia remota", msg.to_string());
                }
            });
        }

        {
            let ui_w = main_window.as_weak();
            let cfg_r = shared_config.clone();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_accept_consent_clicked(move || {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                ui.set_remote_consent_visible(false);
                let (manual, accel) = cfg_r
                    .lock()
                    .map(|c| (c.remote.preferred_codec, c.remote.accel_preference))
                    .unwrap_or((CodecPreference::Auto, AccelPreference::Auto));
                let local_caps = detect_local_codec_caps(manual, accel);
                let local_probe_summary = format_codec_probe_summary(&local_caps);
                let accepted = rem_r.lock().ok().and_then(|mut rs| {
                    rs.probe_summary = local_probe_summary;
                    let sid = match rs.ctrl.state() {
                        RemoteSessionState::PendingIncoming { session_id, .. } => *session_id,
                        _ => return None,
                    };
                    let tp = rs.active_peer_id?;
                    match rs.ctrl.accept_incoming(sid, Instant::now()) {
                        Ok((_pid, pnick, kind)) => Some(Ok((sid, tp, pnick, kind))),
                        Err(e) => Some(Err(e)),
                    }
                });
                match accepted {
                    Some(Ok((sid, tp, pnick, kind))) => {
                        info!(
                            session_id = sid,
                            peer = %tp.short_hex(),
                            kind = ?kind,
                            "Consentimiento de asistencia remota aceptado"
                        );
                        let hc = p2p_r.clone();
                        let caps_send = local_caps;
                        rt_r.spawn(async move {
                            let _ = hc
                                .send_command(NetCommand::SendRemoteControl {
                                    target_peer: tp,
                                    payload: RemoteControlPayload::Accept {
                                        session_id: sid,
                                        viewer_caps: caps_send,
                                    },
                                })
                                .await;
                        });
                        if kind == RemoteRequestKind::AskToView {
                            let sources = build_remote_sources_cache();
                            if let Ok(mut rs) = rem_r.lock() {
                                rs.sources_cache = sources.clone();
                            }
                            sync_remote_sources_to_ui(&ui, &sources);
                            ui.set_remote_picker_peer(pnick.into());
                            ui.set_remote_picker_visible(true);
                        } else {
                            system_chat(
                                &ui,
                                "Asistencia remota",
                                format!("Esperando a que {pnick} elija qué compartir..."),
                            );
                        }
                    }
                    Some(Err(e)) => {
                        warn!(err = %e, "Error aceptando consentimiento de asistencia remota");
                        system_chat(&ui, "Asistencia remota", e);
                    }
                    None => {}
                }
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_reject_consent_clicked(move || {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                ui.set_remote_consent_visible(false);
                let info = rem_r.lock().ok().and_then(|mut rs| {
                    let tp = rs.active_peer_id;
                    let res = rs.ctrl.stop(RemoteStopReason::Rejected, Instant::now());
                    rs.active_peer_id = None;
                    res.map(|(sid, _, _)| (sid, tp))
                });
                if let Some((sid, Some(tp))) = info {
                    info!(
                        session_id = sid,
                        peer = %tp.short_hex(),
                        "Solicitud de asistencia remota rechazada por el usuario"
                    );
                    let hc = p2p_r.clone();
                    rt_r.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::SendRemoteControl {
                                target_peer: tp,
                                payload: RemoteControlPayload::Reject {
                                    session_id: sid,
                                    reason: "Solicitud rechazada".to_string(),
                                },
                            })
                            .await;
                    });
                }
                system_chat(&ui, "Asistencia remota", "Solicitud rechazada.".to_string());
            });
        }

        {
            let ui_w = main_window.as_weak();
            let cfg_r = shared_config.clone();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            let cfg_path_pill = paths.config_path.clone();
            let make_pill = ensure_pill_win.clone();
            main_window.on_remote_confirm_source_clicked(move |src_id| {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                ui.set_remote_picker_visible(false);
                let (manual, accel, def_q) = cfg_r
                    .lock()
                    .map(|c| {
                        (
                            c.remote.preferred_codec,
                            c.remote.accel_preference,
                            c.remote.default_quality,
                        )
                    })
                    .unwrap_or((
                        CodecPreference::Auto,
                        AccelPreference::Auto,
                        RemoteQuality::Auto,
                    ));
                let sharer_caps = detect_local_codec_caps(manual, accel);
                let prep = rem_r.lock().ok().and_then(|mut rs| {
                    let (sid, pnick) = match rs.ctrl.state() {
                        RemoteSessionState::SelectingSource {
                            session_id,
                            peer_nick,
                            ..
                        } => (*session_id, peer_nick.clone()),
                        _ => return None,
                    };
                    let tp = rs.active_peer_id?;
                    let src = rs
                        .sources_cache
                        .iter()
                        .find(|s| s.id == src_id.as_str())
                        .cloned()
                        .or_else(|| rs.sources_cache.first().cloned())?;
                    let viewer_caps = rs
                        .pending_viewer_caps
                        .clone()
                        .unwrap_or_else(|| sharer_caps.clone());
                    let neg = match negotiate_codec(&sharer_caps, &viewer_caps, def_q, 10) {
                        Ok(n) => n,
                        Err(e) => return Some(Err(e)),
                    };
                    let codec_explain =
                        explain_codec_negotiation(&sharer_caps, &viewer_caps, neg.codec);
                    info!(
                        session_id = sid,
                        chosen = %neg.summary_label(),
                        details = %codec_explain,
                        "Negociación de códec remoto"
                    );
                    let summary = neg.summary_label();
                    if let Err(e) =
                        rs.ctrl
                            .start_sharing(sid, src.clone(), summary.clone(), Instant::now())
                    {
                        return Some(Err(e));
                    }
                    let stop_flag = Arc::new(AtomicBool::new(false));
                    let q_atom = Arc::new(AtomicU8::new(def_q.to_index().max(0) as u8));
                    let kf_atom = Arc::new(AtomicBool::new(true));
                    let force_sw_atom = Arc::new(AtomicBool::new(false));
                    let seq_atom = Arc::new(AtomicU32::new(0));
                    let prev_thread = rs.capture_thread.take();
                    rs.capture_stop.store(true, Ordering::SeqCst);
                    rs.capture_stop = stop_flag.clone();
                    rs.capture_quality = q_atom.clone();
                    rs.force_keyframe = kf_atom.clone();
                    rs.force_h264_sw = force_sw_atom.clone();
                    rs.share_seq = seq_atom.clone();
                    rs.active_share_source = Some(src.clone());
                    rs.active_share_negotiated = Some(neg.clone());
                    rs.adaptive = AdaptiveVideoController::new(Instant::now());
                    rs.last_codec = neg.codec;
                    rs.last_enc_hw = neg.encode_hw;
                    rs.last_dec_hw = neg.decode_hw;
                    rs.last_codec_summary = summary;
                    rs.probe_summary = format_codec_probe_summary(&sharer_caps);
                    rs.capture_backend.clear();
                    rs.last_diag_error.clear();
                    rs.diag_summary.clear();
                    if let Some(store) = rs.audit_store.clone() {
                        let peer_short = tp.short_hex();
                        let entry = RemoteAuditEntry {
                            id: 0,
                            session_id: sid,
                            peer_id_full: tp.to_string(),
                            peer_short_id: peer_short,
                            peer_nick: pnick.clone(),
                            role: "sharer".to_string(),
                            access_level: RemoteControlPermissions::view_only()
                                .access_code()
                                .to_string(),
                            allow_input: false,
                            allow_clipboard: false,
                            started_at_ms: now_unix_ms(),
                            ended_at_ms: None,
                            duration_secs: 0,
                            stop_reason: String::new(),
                        };
                        match store.record_remote_session_start(&entry) {
                            Ok(row_id) if row_id > 0 => rs.active_audit_row_id = Some(row_id),
                            Ok(_) => {}
                            Err(err) => {
                                warn!(error = %err, "No se pudo registrar inicio de sesión compartida");
                            }
                        }
                    }
                    Some(Ok((
                        sid,
                        tp,
                        pnick,
                        src,
                        neg,
                        stop_flag,
                        q_atom,
                        kf_atom,
                        force_sw_atom,
                        seq_atom,
                        prev_thread,
                    )))
                });
                match prep {
                    Some(Ok((
                        sid,
                        tp,
                        pnick,
                        src,
                        neg,
                        stop_flag,
                        q_atom,
                        kf_atom,
                        force_sw_atom,
                        seq_atom,
                        prev_thread,
                    ))) => {
                        set_remote_stop_hotkey_active(true);
                        ui.set_remote_active(true);
                        ui.set_remote_is_viewing(false);
                        ui.set_remote_is_sharing(true);
                        ui.set_remote_share_peer(pnick.clone().into());
                        ui.set_remote_share_duration("00:00".into());
                        if let Ok(rs) = rem_r.lock()
                            && let Some(ref tc) = rs.tray
                        {
                            tc.set_remote_sharing(Some(pnick.clone()));
                        }
                        if let Some(store) = rem_r.lock().ok().and_then(|rs| rs.audit_store.clone())
                        {
                            sync_remote_audit_to_ui(&ui, &store);
                        }
                        let (pill_x, pill_y, pill_min, pill_dark, show_ind) = cfg_r
                            .lock()
                            .map(|c| {
                                let dark = match c.appearance.theme {
                                    ThemeMode::Dark => true,
                                    ThemeMode::Light => false,
                                    ThemeMode::System => is_windows_dark_mode(),
                                };
                                (
                                    c.remote.pill_x,
                                    c.remote.pill_y,
                                    c.remote.pill_minimized,
                                    dark,
                                    c.remote.show_watching_indicator,
                                )
                            })
                            .unwrap_or((None, None, false, is_windows_dark_mode(), true));
                        if let Ok(mut rs) = rem_r.lock() {
                            rs.show_indicator = show_ind;
                        }
                        if show_ind {
                            let pill_pos = pill_x.zip(pill_y);
                            let ui_lp = ui_w.clone();
                            let rem_lp = rem_r.clone();
                            let p2p_lp = p2p_r.clone();
                            let rt_lp = rt_r.clone();
                            let cfg_lp = cfg_r.clone();
                            let path_lp = cfg_path_pill.clone();
                            let native_ok = show_layered_pill(
                                &pnick,
                                "00:00",
                                pill_min,
                                pill_dark,
                                pill_pos,
                                enumerate_monitor_work_areas(),
                                Arc::new(move |ev| match ev {
                                    LayeredPillEvent::StopClicked => {
                                        let u = ui_lp.clone();
                                        let r = rem_lp.clone();
                                        let p = p2p_lp.clone();
                                        let rt_e = rt_lp.clone();
                                        let _ = slint::invoke_from_event_loop(move || {
                                            if let Some(ui) = u.upgrade() {
                                                stop_remote_session_clean(
                                                    &ui,
                                                    &r,
                                                    &p,
                                                    &rt_e,
                                                    RemoteStopReason::UserButton,
                                                    true,
                                                );
                                            }
                                        });
                                    }
                                    LayeredPillEvent::RevokeControlClicked => {
                                        let u = ui_lp.clone();
                                        let r = rem_lp.clone();
                                        let p = p2p_lp.clone();
                                        let rt_e = rt_lp.clone();
                                        let _ = slint::invoke_from_event_loop(move || {
                                            if let Some(ui) = u.upgrade() {
                                                revoke_remote_control_clean(
                                                    &ui,
                                                    &r,
                                                    &p,
                                                    &rt_e,
                                                    "Control detenido desde la píldora flotante",
                                                );
                                            }
                                        });
                                    }
                                    LayeredPillEvent::Moved { x, y } => {
                                        if let Ok(mut c) = cfg_lp.lock() {
                                            c.remote.pill_x = Some(x);
                                            c.remote.pill_y = Some(y);
                                            let _ = c.save(&path_lp);
                                        }
                                    }
                                    LayeredPillEvent::ModeChanged { minimized } => {
                                        if let Ok(mut c) = cfg_lp.lock() {
                                            c.remote.pill_minimized = minimized;
                                            let _ = c.save(&path_lp);
                                        }
                                    }
                                }),
                            );
                            if !native_ok {
                                let pill = make_pill();
                                pill.set_peer_nick(pnick.clone().into());
                                pill.set_duration_text("00:00".into());
                                pill.set_control_active(false);
                                pill.set_pill_minimized(pill_min);
                                let _ = pill.show();
                                let _ = apply_pill_bounds_at(pill_x, pill_y, pill_min);
                                slint::Timer::single_shot(Duration::from_millis(40), move || {
                                    let _ = apply_pill_bounds_at(pill_x, pill_y, pill_min);
                                });
                                slint::Timer::single_shot(Duration::from_millis(160), move || {
                                    let _ = apply_pill_bounds_at(pill_x, pill_y, pill_min);
                                });
                            }
                        } else {
                            hide_layered_pill();
                        }
                        let fallback_note = neg.fallback_notice.clone();
                        let monitors = enumerate_monitors();
                        let mon_layout = if src.kind == RemoteSourceKind::Monitor
                            && monitors.len() > 1
                        {
                            let count = monitors.len().min(u8::MAX as usize) as u8;
                            let active_idx = monitors
                                .iter()
                                .position(|m| m.id == src.id)
                                .unwrap_or(0)
                                .min(u8::MAX as usize) as u8;
                            Some((count, active_idx))
                        } else {
                            None
                        };
                        let hc = p2p_r.clone();
                        let sc = sharer_caps;
                        let neg_send = neg.clone();
                        let src_send = src.clone();
                        let note_send = fallback_note.clone();
                        rt_r.spawn(async move {
                            let _ = hc
                                .send_command(NetCommand::SendRemoteControl {
                                    target_peer: tp,
                                    payload: RemoteControlPayload::Start {
                                        session_id: sid,
                                        sharer_caps: sc,
                                        negotiated: neg_send,
                                        source: src_send,
                                    },
                                })
                                .await;
                            if let Some((monitor_count, active_index)) = mon_layout {
                                let _ = hc
                                    .send_command(NetCommand::SendRemoteControl {
                                        target_peer: tp,
                                        payload: RemoteControlPayload::MonitorLayout {
                                            session_id: sid,
                                            monitor_count,
                                            active_index,
                                        },
                                    })
                                    .await;
                            }
                            if let Some(message) = note_send {
                                let _ = hc
                                    .send_command(NetCommand::SendRemoteControl {
                                        target_peer: tp,
                                        payload: RemoteControlPayload::Notice {
                                            session_id: sid,
                                            message,
                                        },
                                    })
                                    .await;
                            }
                        });
                        if let Some(note) = fallback_note {
                            system_chat(&ui, "Asistencia remota", note);
                        }
                        let cap_handle = spawn_remote_capture_thread(RemoteCaptureLaunch {
                            session_id: sid,
                            target_peer: tp,
                            source: src,
                            negotiated: neg,
                            stop_flag,
                            quality_atom: q_atom,
                            force_keyframe: kf_atom,
                            force_h264_sw: force_sw_atom,
                            seq_atom,
                            prev_thread,
                            p2p: p2p_r.clone(),
                            rt_handle: rt_r.clone(),
                            remote_arc: rem_r.clone(),
                            ui_weak: ui_w.clone(),
                        });
                        if let Ok(mut rs) = rem_r.lock() {
                            rs.capture_thread = cap_handle;
                        }
                        system_chat(
                            &ui,
                            "Asistencia remota",
                            format!("Compartiendo pantalla con {pnick} (solo ver)."),
                        );
                    }
                    Some(Err(e)) => system_chat(&ui, "Asistencia remota", e),
                    None => {}
                }
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_cancel_source_clicked(move || {
                if let Some(ui) = ui_w.upgrade() {
                    ui.set_remote_picker_visible(false);
                    stop_remote_session_clean(
                        &ui,
                        &rem_r,
                        &p2p_r,
                        &rt_r,
                        RemoteStopReason::Cancelled,
                        true,
                    );
                }
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_stop_clicked(move || {
                if let Some(ui) = ui_w.upgrade() {
                    stop_remote_session_clean(
                        &ui,
                        &rem_r,
                        &p2p_r,
                        &rt_r,
                        RemoteStopReason::UserButton,
                        true,
                    );
                }
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let cfg_r = shared_config.clone();
            let make_viewer = ensure_viewer_win.clone();
            main_window.on_remote_detach_viewer_clicked(move || {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                if !ui.get_remote_active() || !ui.get_remote_is_viewing() {
                    return;
                }
                if let Ok(mut rs) = rem_r.lock() {
                    rs.viewer_detached = true;
                }
                ui.set_remote_viewer_detached(true);
                let title = ui.get_remote_viewer_title();
                let vw = make_viewer();
                vw.set_viewer_title(title.clone());
                vw.set_frame_image(ui.get_remote_viewer_image());
                vw.set_status_text(ui.get_remote_viewer_status());
                vw.set_stats_text(ui.get_remote_viewer_stats());
                vw.set_show_stats(ui.get_remote_viewer_show_stats());
                vw.set_quality_index(ui.get_remote_viewer_quality_index());
                vw.set_fit_mode(ui.get_remote_viewer_fit());
                vw.set_zoom_level(ui.get_remote_viewer_zoom());
                vw.set_control_active(ui.get_remote_control_active());
                vw.set_control_pending(ui.get_remote_control_pending());
                vw.set_clipboard_allowed(ui.get_remote_clipboard_allowed());
                vw.set_clipboard_auto_sync(ui.get_remote_clipboard_auto_sync());
                vw.set_input_captured(false);
                vw.set_control_banner(ui.get_remote_control_banner());
                vw.set_multi_monitor(ui.get_remote_multi_monitor());
                let _ = vw.show();
                let (mat, is_dark) = cfg_r
                    .lock()
                    .map(|c| {
                        let (_, eff_no_transp, _) = compute_effective_performance_profile(&c);
                        let req_mat = if eff_no_transp {
                            0
                        } else {
                            c.appearance.window_material
                        };
                        let dark = match c.appearance.theme {
                            ThemeMode::Dark => true,
                            ThemeMode::Light => false,
                            ThemeMode::System => is_windows_dark_mode(),
                        };
                        (req_mat, dark)
                    })
                    .unwrap_or((0, is_windows_dark_mode()));
                let title_str = if title.is_empty() {
                    "LanEco — Visor remoto".to_string()
                } else {
                    title.to_string()
                };
                let vw_ap = vw.as_weak();
                let title_r1 = title_str.clone();
                slint::Timer::single_shot(Duration::from_millis(80), move || {
                    let rep = set_window_appearance_by_title(&title_r1, mat, is_dark, true);
                    if let Some(w) = vw_ap.upgrade() {
                        w.set_backdrop_applied(rep.effective_material > 0);
                    }
                    set_window_icon_by_title(&title_r1);
                });
                let title_r2 = title_str;
                slint::Timer::single_shot(Duration::from_millis(260), move || {
                    set_window_icon_by_title(&title_r2);
                });
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            main_window.on_remote_attach_viewer_clicked(move || {
                let vw = if let Ok(mut rs) = rem_r.lock() {
                    rs.viewer_detached = false;
                    rs.viewer_weak.clone()
                } else {
                    None
                };
                if let Some(ui) = ui_w.upgrade() {
                    ui.set_remote_viewer_detached(false);
                }
                if let Some(w) = vw.and_then(|x| x.upgrade()) {
                    let _ = w.hide();
                }
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_quality_changed(move |idx| {
                let q = RemoteQuality::from_index(idx);
                if let Some(ui) = ui_w.upgrade() {
                    ui.set_remote_viewer_quality_index(idx);
                }
                let (req, vw) = if let Ok(mut rs) = rem_r.lock() {
                    rs.viewer_quality = q;
                    let rq = if let RemoteSessionState::ActiveViewing { session_id, .. } =
                        rs.ctrl.state()
                    {
                        rs.active_peer_id.map(|tp| (*session_id, tp))
                    } else {
                        None
                    };
                    (rq, rs.viewer_weak.clone())
                } else {
                    (None, None)
                };
                if let Some(w) = vw.and_then(|x| x.upgrade()) {
                    w.set_quality_index(idx);
                }
                info!(
                    quality = ?q,
                    has_session = req.is_some(),
                    "Calidad del visor remoto cambiada desde UI"
                );
                if let Some((sid, tp)) = req {
                    let hc = p2p_r.clone();
                    rt_r.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::SendRemoteControl {
                                target_peer: tp,
                                payload: RemoteControlPayload::QualityUpdate {
                                    session_id: sid,
                                    quality: q,
                                },
                            })
                            .await;
                    });
                }
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            main_window.on_remote_toggle_stats_clicked(move || {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                let next = !ui.get_remote_viewer_show_stats();
                ui.set_remote_viewer_show_stats(next);
                let vw = rem_r.lock().ok().and_then(|rs| rs.viewer_weak.clone());
                if let Some(w) = vw.and_then(|x| x.upgrade()) {
                    w.set_show_stats(next);
                }
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_accept_control_clicked(move |allow_clipboard| {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                ui.set_remote_control_consent_visible(false);
                ui.set_remote_control_allow_clipboard(false);
                let perms = RemoteControlPermissions {
                    allow_input: true,
                    allow_clipboard,
                };
                let granted = rem_r.lock().ok().and_then(|mut rs| {
                    let sid = rs.ctrl.active_session_id()?;
                    let tp = rs.active_peer_id?;
                    match rs.ctrl.grant_control_incoming(sid, perms, Instant::now()) {
                        Ok((pnick, gperms)) => {
                            if let (Some(row_id), Some(store)) =
                                (rs.active_audit_row_id, rs.audit_store.clone())
                                && let Err(err) = store.update_remote_session_permissions(
                                    row_id,
                                    gperms.access_code(),
                                    gperms.allow_input,
                                    gperms.allow_clipboard,
                                )
                            {
                                warn!(error = %err, "No se pudo actualizar auditoría al conceder control");
                            }
                            Some(Ok((sid, tp, pnick, gperms, rs.audit_store.clone())))
                        }
                        Err(e) => Some(Err(e)),
                    }
                });
                match granted {
                    Some(Ok((sid, tp, pnick, gperms, store_opt))) => {
                        set_remote_control_brake_hotkey_active(true);
                        ui.set_remote_control_active(true);
                        ui.set_remote_clipboard_allowed(gperms.allow_clipboard);
                        if let Ok(mut rs) = rem_r.lock() {
                            rs.input_injector.reset_emergency_brake();
                            rs.clipboard_tracker.reset();
                            rs.clipboard_auto_sync = false;
                            if let Some(p) = rs.pill_weak.clone().and_then(|x| x.upgrade()) {
                                p.set_control_active(true);
                            }
                        }
                        if ui.get_remote_is_sharing() && ui.get_remote_active() {
                            let pill_peer = ui.get_remote_share_peer().to_string();
                            let dur = ui.get_remote_share_duration().to_string();
                            let pill_dark = match ui.get_settings().theme_index {
                                2 => true,
                                1 => false,
                                _ => is_windows_dark_mode(),
                            };
                            update_layered_pill(&pill_peer, &dur, pill_dark, true);
                        }
                        if let Some(store) = store_opt {
                            sync_remote_audit_to_ui(&ui, &store);
                        }
                        let hc = p2p_r.clone();
                        let auth_input = if gperms.allow_input {
                            Some((tp, sid))
                        } else {
                            None
                        };
                        info!(
                            session_id = sid,
                            peer = %tp.short_hex(),
                            allow_input = gperms.allow_input,
                            allow_clipboard = gperms.allow_clipboard,
                            "Control remoto concedido por el usuario"
                        );
                        rt_r.spawn(async move {
                            let _ = hc
                                .send_command(NetCommand::SetAuthorizedRemoteInput(auth_input))
                                .await;
                            let _ = hc
                                .send_command(NetCommand::SendRemoteControl {
                                    target_peer: tp,
                                    payload: RemoteControlPayload::ControlGrant {
                                        session_id: sid,
                                        allow_input: gperms.allow_input,
                                        allow_clipboard: gperms.allow_clipboard,
                                    },
                                })
                                .await;
                        });
                        system_chat(
                            &ui,
                            "Asistencia remota",
                            format!(
                                "Control remoto concedido a {pnick} ({}). Pulsa Ctrl+Alt+Shift+L para frenar el control o Ctrl+Alt+Fin para detener la sesión.",
                                gperms.summary_label()
                            ),
                        );
                    }
                    Some(Err(e)) => {
                        warn!(err = %e, "Error concediendo control remoto");
                        system_chat(&ui, "Asistencia remota", e);
                    }
                    None => {}
                }
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_reject_control_clicked(move || {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                ui.set_remote_control_consent_visible(false);
                ui.set_remote_control_allow_clipboard(false);
                ui.set_remote_control_pending(false);
                ui.set_remote_clipboard_allowed(false);
                ui.set_remote_clipboard_auto_sync(false);
                set_remote_control_brake_hotkey_active(false);
                let info = rem_r.lock().ok().and_then(|mut rs| {
                    rs.input_injector.release_all_pressed();
                    rs.input_injector.clear_elevation_state();
                    rs.clipboard_tracker.reset();
                    rs.clipboard_auto_sync = false;
                    rs.control_pending = false;
                    let sid = rs.ctrl.active_session_id()?;
                    let tp = rs.active_peer_id?;
                    rs.ctrl.revoke_control(sid)?;
                    Some((sid, tp))
                });
                if let Some((sid, tp)) = info {
                    info!(
                        session_id = sid,
                        peer = %tp.short_hex(),
                        "Solicitud de control remoto rechazada; continúa en Solo ver"
                    );
                    let hc = p2p_r.clone();
                    rt_r.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::SetAuthorizedRemoteInput(None))
                            .await;
                        let _ = hc
                            .send_command(NetCommand::SendRemoteControl {
                                target_peer: tp,
                                payload: RemoteControlPayload::ControlRevoke {
                                    session_id: sid,
                                    reason: "Solicitud de control rechazada".to_string(),
                                },
                            })
                            .await;
                    });
                }
                system_chat(
                    &ui,
                    "Asistencia remota",
                    "Solicitud de control remoto rechazada. La sesión sigue en Solo ver."
                        .to_string(),
                );
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_revoke_control_clicked(move || {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                revoke_remote_control_clean(
                    &ui,
                    &rem_r,
                    &p2p_r,
                    &rt_r,
                    "Control revocado por el usuario",
                );
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            main_window.on_remote_relaunch_admin_clicked(move || {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                let pending = if let Ok(mut rs) = rem_r.lock() {
                    rs.uac_confirm.request_confirm();
                    rs.uac_confirm.is_pending()
                } else {
                    false
                };
                ui.set_remote_relaunch_confirm_visible(pending);
                ui.set_remote_control_banner(
                    "¿Reiniciar LanEco como administrador? Se cerrará la sesión y Windows pedirá permiso (UAC).".into(),
                );
            });
            let ui_wc = main_window.as_weak();
            let rem_rc = remote_state.clone();
            let p2p_rc = p2p_handle.clone();
            let rt_rc = rt.handle().clone();
            let prof_name_c = paths.profile_name.clone();
            let is_portable_c = args.portable;
            let ts_rc = toast_seq.clone();
            main_window.on_remote_relaunch_confirm_clicked(move || {
                let Some(ui) = ui_wc.upgrade() else {
                    return;
                };
                let confirmed = rem_rc
                    .lock()
                    .map(|mut rs| rs.uac_confirm.confirm_and_take())
                    .unwrap_or(false);
                ui.set_remote_relaunch_confirm_visible(false);
                if !confirmed {
                    return;
                }
                match relaunch_self_as_admin(&prof_name_c, is_portable_c) {
                    Ok(()) => {
                        stop_remote_session_clean(
                            &ui,
                            &rem_rc,
                            &p2p_rc,
                            &rt_rc,
                            RemoteStopReason::UserButton,
                            true,
                        );
                        let _ = slint::quit_event_loop();
                    }
                    Err(err) => {
                        warn!(error = %err, "Relanzamiento como administrador cancelado o fallido");
                        let msg = format!("No se pudo relanzar como administrador: {err}");
                        system_chat(&ui, "Asistencia remota", msg.clone());
                        show_ui_toast(&ui, &ts_rc, &msg);
                    }
                }
            });
            let ui_wx = main_window.as_weak();
            let rem_rx = remote_state.clone();
            main_window.on_remote_relaunch_cancel_clicked(move || {
                let Some(ui) = ui_wx.upgrade() else {
                    return;
                };
                if let Ok(mut rs) = rem_rx.lock() {
                    rs.uac_confirm.cancel();
                }
                ui.set_remote_relaunch_confirm_visible(false);
                ui.set_remote_control_banner(
                    "Ventana protegida o elevada: puedes seguir viendo, o reiniciar como administrador.".into(),
                );
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_request_control_clicked(move || {
                if let Some(ui) = ui_w.upgrade() {
                    handle_remote_request_control(&ui, &rem_r, &p2p_r, &rt_r);
                }
            });
        }

        {
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_switch_monitor_clicked(move || {
                handle_remote_switch_monitor(&rem_r, &p2p_r, &rt_r);
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_accept_monitor_switch_clicked(move || {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                ui.set_remote_monitor_switch_consent_visible(false);
                ui.set_remote_monitor_switch_consent_peer("".into());
                ui.set_remote_monitor_switch_consent_monitor("".into());
                let launch = rem_r.lock().ok().and_then(|mut rs| {
                    let sid = rs.ctrl.active_session_id()?;
                    let tp = rs.active_peer_id?;
                    let requested = rs.pending_monitor_switch_src.take()?;
                    let now = Instant::now();
                    let (pending_sid, pending_src_id) = rs.ctrl.pending_monitor_switch(now)?;
                    if pending_sid != sid || pending_src_id != requested.id {
                        return None;
                    }
                    // Verificar que el monitor sigue existiendo antes de aprobar; nunca cambiar a otro en silencio.
                    let monitors = enumerate_monitors();
                    let (next_idx, next_src) = monitors
                        .iter()
                        .enumerate()
                        .find(|(_, m)| m.id == requested.id)?;
                    let next_src = next_src.clone();
                    let mon_count = monitors.len().min(u8::MAX as usize) as u8;
                    rs.ctrl
                        .approve_monitor_switch_incoming(sid, next_src.clone(), now)
                        .ok()?;
                    rs.input_injector.release_all_pressed();
                    rs.capture_stop.store(true, Ordering::SeqCst);
                    let prev_thread = rs.capture_thread.take();
                    let stop_flag = Arc::new(AtomicBool::new(false));
                    let kf_atom = Arc::new(AtomicBool::new(true));
                    rs.capture_stop = stop_flag.clone();
                    rs.force_keyframe = kf_atom.clone();
                    let q_atom = rs.capture_quality.clone();
                    let force_sw_atom = rs.force_h264_sw.clone();
                    let seq_atom = rs.share_seq.clone();
                    let mut neg = rs.active_share_negotiated.clone()?;
                    neg.fallback_notice = None;
                    rs.active_share_source = Some(next_src.clone());
                    rs.last_diag_error.clear();
                    Some((
                        sid,
                        tp,
                        next_src,
                        neg,
                        stop_flag,
                        q_atom,
                        kf_atom,
                        force_sw_atom,
                        seq_atom,
                        prev_thread,
                        mon_count,
                        next_idx as u8,
                    ))
                });
                if let Some((
                    sid,
                    tp,
                    next_src,
                    neg,
                    stop_flag,
                    q_atom,
                    kf_atom,
                    force_sw_atom,
                    seq_atom,
                    prev_thread,
                    mon_count,
                    next_idx,
                )) = launch
                {
                    let cap_handle = spawn_remote_capture_thread(RemoteCaptureLaunch {
                        session_id: sid,
                        target_peer: tp,
                        source: next_src.clone(),
                        negotiated: neg,
                        stop_flag,
                        quality_atom: q_atom,
                        force_keyframe: kf_atom,
                        force_h264_sw: force_sw_atom,
                        seq_atom,
                        prev_thread,
                        p2p: p2p_r.clone(),
                        rt_handle: rt_r.clone(),
                        remote_arc: rem_r.clone(),
                        ui_weak: ui.as_weak(),
                    });
                    if let Ok(mut rs) = rem_r.lock() {
                        rs.capture_thread = cap_handle;
                    }
                    let hc = p2p_r.clone();
                    let s_name = next_src.name.clone();
                    rt_r.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::SendRemoteControl {
                                target_peer: tp,
                                payload: RemoteControlPayload::SourceChanged {
                                    session_id: sid,
                                    source: next_src,
                                },
                            })
                            .await;
                        let _ = hc
                            .send_command(NetCommand::SendRemoteControl {
                                target_peer: tp,
                                payload: RemoteControlPayload::MonitorLayout {
                                    session_id: sid,
                                    monitor_count: mon_count,
                                    active_index: next_idx,
                                },
                            })
                            .await;
                    });
                    system_chat(
                        &ui,
                        "Asistencia remota",
                        format!("Cambio de monitor autorizado: {s_name}."),
                    );
                } else {
                    system_chat(
                        &ui,
                        "Asistencia remota",
                        "No se pudo cambiar de monitor porque la pantalla solicitada ya no está disponible."
                            .to_string(),
                    );
                }
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_reject_monitor_switch_clicked(move || {
                let Some(ui) = ui_w.upgrade() else {
                    return;
                };
                ui.set_remote_monitor_switch_consent_visible(false);
                ui.set_remote_monitor_switch_consent_peer("".into());
                ui.set_remote_monitor_switch_consent_monitor("".into());
                let rejected = rem_r.lock().ok().and_then(|mut rs| {
                    rs.pending_monitor_switch_src = None;
                    let sid = rs.ctrl.active_session_id()?;
                    let tp = rs.active_peer_id?;
                    rs.ctrl.reject_monitor_switch_incoming(sid)?;
                    Some((sid, tp))
                });
                if let Some((sid, tp)) = rejected {
                    let hc = p2p_r.clone();
                    rt_r.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::SendRemoteControl {
                                target_peer: tp,
                                payload: RemoteControlPayload::Notice {
                                    session_id: sid,
                                    message: "El anfitrión rechazó el cambio de monitor."
                                        .to_string(),
                                },
                            })
                            .await;
                    });
                }
                system_chat(
                    &ui,
                    "Asistencia remota",
                    "Solicitud de cambio de monitor rechazada.".to_string(),
                );
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_send_clipboard_clicked(move || {
                if let Some(ui) = ui_w.upgrade() {
                    send_remote_clipboard_if_changed(&ui, &rem_r, &p2p_r, &rt_r, true);
                }
            });
        }

        {
            let rem_r = remote_state.clone();
            main_window.on_remote_toggle_clipboard_auto_clicked(move |enabled| {
                let vw = rem_r.lock().ok().and_then(|mut rs| {
                    rs.clipboard_auto_sync =
                        enabled && rs.ctrl.active_permissions().allow_clipboard;
                    rs.viewer_weak.clone()
                });
                if let Some(w) = vw.and_then(|x| x.upgrade()) {
                    w.set_clipboard_auto_sync(enabled);
                }
            });
        }

        {
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_send_combo_clicked(move |combo_id| {
                handle_remote_send_combo(&rem_r, &p2p_r, &rt_r, &combo_id);
            });
        }

        {
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_release_capture_clicked(move || {
                send_remote_release_all(&rem_r, &p2p_r, &rt_r);
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_pointer_moved(move |x, y, w, h| {
                if let Some(ui) = ui_w.upgrade() {
                    handle_remote_pointer_moved(RemotePointerCtx {
                        ui: &ui,
                        remote: &rem_r,
                        p2p: &p2p_r,
                        rt: &rt_r,
                        px: x,
                        py: y,
                        view_w: w,
                        view_h: h,
                    });
                }
            });
        }

        {
            let ui_w = main_window.as_weak();
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_pointer_button(move |btn, pressed, x, y, w, h| {
                if let Some(ui) = ui_w.upgrade() {
                    handle_remote_pointer_button(
                        RemotePointerCtx {
                            ui: &ui,
                            remote: &rem_r,
                            p2p: &p2p_r,
                            rt: &rt_r,
                            px: x,
                            py: y,
                            view_w: w,
                            view_h: h,
                        },
                        &btn,
                        pressed,
                    );
                }
            });
        }

        {
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_pointer_wheel(move |dx, dy| {
                handle_remote_pointer_wheel(&rem_r, &p2p_r, &rt_r, dx, dy);
            });
        }

        {
            let rem_r = remote_state.clone();
            let p2p_r = p2p_handle.clone();
            let rt_r = rt.handle().clone();
            main_window.on_remote_key_event(move |code, pressed| {
                handle_remote_key_event(&rem_r, &p2p_r, &rt_r, &code, pressed);
            });
        }
    }

    let _remote_move_flush_timer = {
        let timer = slint::Timer::default();
        let flag = remote_state
            .lock()
            .map(|rs| rs.pending_move_flush.clone())
            .unwrap_or_else(|_| Arc::new(AtomicBool::new(false)));
        let rem_m = remote_state.clone();
        let p2p_m = p2p_handle.clone();
        let rt_m = rt.handle().clone();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(16),
            move || {
                if !flag.load(Ordering::Acquire) {
                    return;
                }
                let now = Instant::now();
                let batch = rem_m.lock().ok().and_then(|mut rs| {
                    if !matches!(rs.ctrl.state(), RemoteSessionState::ActiveViewing { .. })
                        || !rs.ctrl.active_permissions().allow_input
                    {
                        rs.input_coalescer.clear();
                        rs.pending_move_flush.store(false, Ordering::Release);
                        return None;
                    }
                    let sid = rs.ctrl.active_session_id()?;
                    let tp = rs.active_peer_id?;
                    let out = rs.input_coalescer.flush_pending_move(now);
                    rs.pending_move_flush
                        .store(rs.input_coalescer.has_pending_move(), Ordering::Release);
                    out.map(|(seq, events)| (sid, tp, seq, events))
                });
                if let Some((sid, tp, seq, events)) = batch {
                    let hc = p2p_m.clone();
                    rt_m.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::SendRemoteInput {
                                target_peer: tp,
                                session_id: sid,
                                seq,
                                events,
                            })
                            .await;
                    });
                }
            },
        );
        timer
    };

    let _remote_timer = {
        let timer = slint::Timer::default();
        let ui_weak = main_window.as_weak();
        let rem_t = remote_state.clone();
        let p2p_t = p2p_handle.clone();
        let rt_t = rt.handle().clone();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(1),
            move || {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                let now = Instant::now();
                let (
                    expired,
                    rem_secs,
                    ctrl_exp,
                    ctrl_rem_secs,
                    share_info,
                    stats_info,
                    wd_event,
                    elev_event,
                ) =
                    if let Ok(mut rs) = rem_t.lock() {
                        if rs.ctrl.is_idle() {
                            return;
                        }
                        let exp = rs.ctrl.expire_if_needed(now);
                        let ctrl_exp = rs.ctrl.expire_control_if_needed(now);
                        let ctrl_secs = rs.ctrl.remaining_control_request_secs(now);
                        let secs = rs.ctrl.remaining_request_secs(now);
                        let sh = match rs.ctrl.state() {
                            RemoteSessionState::ActiveSharing { started_at, .. } => Some((
                                format_duration_mmss(now.duration_since(*started_at).as_secs()),
                                rs.pill_weak.clone(),
                                rs.show_indicator,
                                rs.ctrl.active_permissions().allow_input,
                            )),
                            _ => None,
                        };
                        let st = match rs.ctrl.state() {
                            RemoteSessionState::ActiveViewing { .. } => {
                                let base_label = if rs.rx_frames == 0 && rs.drops.total() == 0 {
                                    format_remote_stats(
                                        rs.last_codec,
                                        rs.last_enc_hw,
                                        rs.last_dec_hw,
                                        &rs.last_res_label,
                                        rs.last_fps,
                                        0,
                                    )
                                } else {
                                    format_remote_stats_detailed(RemoteStatsDetailInput {
                                        codec: rs.last_codec,
                                        enc_hw: rs.last_enc_hw,
                                        dec_hw: rs.last_dec_hw,
                                        res_label: &rs.last_res_label,
                                        real_fps: rs.last_fps,
                                        rx_frames: rs.rx_frames,
                                        decoded_frames: rs.decoded_frames,
                                        drops: rs.drops,
                                    })
                                };
                                let telemetry = format_remote_telemetry_suffix(
                                    rs.last_rtt_ms,
                                    (rs.decode_ms_ema.max(0.0) * 10.0).round() as u32,
                                    rs.adaptive.level(),
                                );
                                let mut label = base_label;
                                if !telemetry.is_empty() {
                                    label = format!("{label} · {telemetry}");
                                }
                                if !rs.probe_summary.is_empty() {
                                    label = format!("{label} · {}", rs.probe_summary);
                                }
                                if label != rs.last_stats_text {
                                    rs.last_stats_text = label.clone();
                                    Some((label, rs.viewer_weak.clone()))
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        let wd_ev =
                            if let RemoteSessionState::ActiveViewing { session_id, .. } =
                                rs.ctrl.state()
                            {
                                let sid = *session_id;
                                let tp_opt = rs.active_peer_id;
                                let action = rs
                                    .first_frame_watchdog
                                    .as_mut()
                                    .map(|w| w.poll(now))
                                    .unwrap_or(WatchdogAction::None);
                                match (action, tp_opt) {
                                    (WatchdogAction::RequestKeyframe, Some(tp)) => Some((
                                        sid,
                                        tp,
                                        WatchdogAction::RequestKeyframe,
                                        rs.viewer_weak.clone(),
                                    )),
                                    (WatchdogAction::RenegotiateH264, Some(tp)) => {
                                        rs.last_codec = VideoCodec::H264;
                                        rs.last_enc_hw = false;
                                        rs.last_dec_hw = false;
                                        rs.expected_seq = 0;
                                        rs.rx_frames = 0;
                                        rs.rx_keyframes = 0;
                                        rs.decoded_frames = 0;
                                        rs.decode_none = 0;
                                        rs.decode_errors = 0;
                                        rs.drops = RemoteDropStats::default();
                                        rs.decode_ms_ema = 0.0;
                                        rs.decode_warmup_frames = 0;
                                        rs.decoded_slot = StaleFrameSlot::default();
                                        rs.decode_queue.clear();
                                        rs.last_diag_error =
                                            "Sin imagen tras 6 s; renegociando a H.264 SW"
                                                .to_string();
                                        if let Ok(mut dec) = rs.decoder.lock() {
                                            *dec = Some(RemoteDecoderPipeline::new(
                                                VideoCodec::H264,
                                                false,
                                                1280,
                                                720,
                                            ));
                                        }
                                        Some((
                                            sid,
                                            tp,
                                            WatchdogAction::RenegotiateH264,
                                            rs.viewer_weak.clone(),
                                        ))
                                    }
                                    _ => None,
                                }
                            } else {
                                None
                            };
                        let elev_ev = if matches!(
                            rs.ctrl.state(),
                            RemoteSessionState::ActiveSharing { .. }
                        ) && rs.ctrl.active_permissions().allow_input
                        {
                            if rs.input_injector.poll_watchdog(now) {
                                warn!("Watchdog de entrada remota: teclas/botones retenidos liberados tras inactividad");
                            }
                            let prev_reason = rs.input_injector.last_elevation_reason();
                            rs.input_injector
                                .poll_elevation_state()
                                .and_then(|new_reason| {
                                    let sid = rs.ctrl.active_session_id()?;
                                    let tp = rs.active_peer_id?;
                                    Some((sid, tp, new_reason, prev_reason))
                                })
                        } else {
                            None
                        };
                        (exp, secs, ctrl_exp, ctrl_secs, sh, st, wd_ev, elev_ev)
                    } else {
                        return;
                    };
                if expired.is_some() {
                    stop_remote_session_clean(
                        &ui,
                        &rem_t,
                        &p2p_t,
                        &rt_t,
                        RemoteStopReason::Expired,
                        false,
                    );
                    system_chat(
                        &ui,
                        "Asistencia remota",
                        "La solicitud de asistencia remota expiró sin respuesta.".to_string(),
                    );
                    return;
                }
                if ctrl_exp.is_some() {
                    let had_sharing = ui.get_remote_is_sharing() && ui.get_remote_active();
                    if let Ok(mut rs) = rem_t.lock() {
                        rs.control_pending = false;
                        rs.pending_monitor_switch_src = None;
                        rs.input_injector.release_all_pressed();
                        rs.input_injector.clear_elevation_state();
                        rs.clipboard_auto_sync = false;
                        if let Some(w) = rs.viewer_weak.clone().and_then(|x| x.upgrade()) {
                            w.set_control_active(false);
                            w.set_control_pending(false);
                            w.set_clipboard_allowed(false);
                            w.set_clipboard_auto_sync(false);
                            w.set_input_captured(false);
                        }
                        if let Some(p) = rs.pill_weak.clone().and_then(|x| x.upgrade()) {
                            p.set_control_active(false);
                        }
                    }
                    set_remote_control_brake_hotkey_active(false);
                    ui.set_remote_control_consent_visible(false);
                    ui.set_remote_control_allow_clipboard(false);
                    ui.set_remote_control_active(false);
                    ui.set_remote_control_pending(false);
                    ui.set_remote_clipboard_allowed(false);
                    ui.set_remote_clipboard_auto_sync(false);
                    ui.set_remote_input_captured(false);
                    ui.set_remote_monitor_switch_consent_visible(false);
                    if had_sharing {
                        let pill_peer = ui.get_remote_share_peer().to_string();
                        let dur = ui.get_remote_share_duration().to_string();
                        let pill_dark = match ui.get_settings().theme_index {
                            2 => true,
                            1 => false,
                            _ => is_windows_dark_mode(),
                        };
                        update_layered_pill(&pill_peer, &dur, pill_dark, false);
                    }
                    let hc = p2p_t.clone();
                    rt_t.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::SetAuthorizedRemoteInput(None))
                            .await;
                    });
                    system_chat(
                        &ui,
                        "Asistencia remota",
                        "La solicitud o permiso de control remoto expiró. La sesión sigue en Solo ver."
                            .to_string(),
                    );
                }
                if ui.get_remote_monitor_switch_consent_visible() {
                    let still_pending = rem_t
                        .lock()
                        .ok()
                        .is_some_and(|rs| rs.ctrl.pending_monitor_switch(Instant::now()).is_some());
                    if !still_pending {
                        if let Ok(mut rs) = rem_t.lock() {
                            rs.pending_monitor_switch_src = None;
                        }
                        ui.set_remote_monitor_switch_consent_visible(false);
                        ui.set_remote_monitor_switch_consent_peer("".into());
                        ui.set_remote_monitor_switch_consent_monitor("".into());
                        system_chat(
                            &ui,
                            "Asistencia remota",
                            "La solicitud de cambio de monitor expiró sin respuesta.".to_string(),
                        );
                    }
                }
                if ui.get_remote_consent_visible() {
                    ui.set_remote_consent_secs(rem_secs as i32);
                }
                if ui.get_remote_control_consent_visible() {
                    ui.set_remote_control_consent_secs(ctrl_rem_secs as i32);
                }
                if let Some((dur, pw, show_ind, ctrl_active)) = share_info {
                    ui.set_remote_share_duration(dur.clone().into());
                    if show_ind {
                        let pill_peer = ui.get_remote_share_peer().to_string();
                        let pill_dark = match ui.get_settings().theme_index {
                            2 => true,
                            1 => false,
                            _ => is_windows_dark_mode(),
                        };
                        update_layered_pill(&pill_peer, &dur, pill_dark, ctrl_active);
                        if let Some(p) = pw.and_then(|x| x.upgrade()) {
                            p.set_duration_text(dur.into());
                            p.set_control_active(ctrl_active);
                        }
                    }
                }
                if rem_t
                    .lock()
                    .ok()
                    .is_some_and(|rs| rs.clipboard_auto_sync && rs.ctrl.active_permissions().allow_clipboard)
                {
                    send_remote_clipboard_if_changed(&ui, &rem_t, &p2p_t, &rt_t, false);
                }
                if let Some((sid, tp, new_reason, prev_reason)) = elev_event {
                    let (active, reason, banner) = match new_reason {
                        Some(r) => (true, r, r.user_message().to_string()),
                        None => (
                            false,
                            prev_reason.unwrap_or(RemoteElevationReason::ElevatedForegroundWindow),
                            String::new(),
                        ),
                    };
                    if active {
                        if let Ok(mut rs) = rem_t.lock() {
                            rs.input_injector.release_all_pressed();
                        }
                        let _ = p2p_t.try_send_command(NetCommand::FlushRemoteInput {
                            target_peer: tp,
                            session_id: sid,
                        });
                    }
                    set_remote_uac_state_both(
                        &ui,
                        &rem_t,
                        active,
                        !is_current_process_elevated(),
                        &banner,
                    );
                    let hc = p2p_t.clone();
                    rt_t.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::SendRemoteControl {
                                target_peer: tp,
                                payload: RemoteControlPayload::ElevationWarning {
                                    session_id: sid,
                                    active,
                                    reason,
                                },
                            })
                            .await;
                    });
                }
                if let Some((label, vw)) = stats_info {
                    ui.set_remote_viewer_stats(label.clone().into());
                    if let Some(w) = vw.and_then(|x| x.upgrade()) {
                        w.set_stats_text(label.into());
                    }
                }
                if let Some((sid, tp, action, vw)) = wd_event {
                    match action {
                        WatchdogAction::RequestKeyframe => {
                            let msg =
                                "Sin imagen tras 3 s; pidiendo keyframe al emisor...".to_string();
                            warn!(session_id = sid, "{msg}");
                            ui.set_remote_viewer_status(msg.clone().into());
                            if let Some(w) = vw.and_then(|x| x.upgrade()) {
                                w.set_status_text(msg.into());
                            }
                            let hc = p2p_t.clone();
                            rt_t.spawn(async move {
                                let _ = hc
                                    .send_command(NetCommand::SendRemoteControl {
                                        target_peer: tp,
                                        payload: RemoteControlPayload::KeyframeRequest {
                                            session_id: sid,
                                        },
                                    })
                                    .await;
                            });
                        }
                        WatchdogAction::RenegotiateH264 => {
                            let notice = "Sin imagen tras 6 s; renegociando a H.264 por software."
                                .to_string();
                            warn!(session_id = sid, "{notice}");
                            let sw_neg = NegotiatedCodec {
                                codec: VideoCodec::H264,
                                encode_hw: false,
                                decode_hw: false,
                                target_width: 1280,
                                target_height: 720,
                                target_fps: 30,
                                bitrate_kbps: 2200,
                                fallback_notice: Some(notice.clone()),
                            };
                            ui.set_remote_viewer_status(notice.clone().into());
                            if let Some(w) = vw.and_then(|x| x.upgrade()) {
                                w.set_status_text(notice.clone().into());
                            }
                            system_chat(&ui, "Asistencia remota", notice.clone());
                            let hc = p2p_t.clone();
                            rt_t.spawn(async move {
                                let _ = hc
                                    .send_command(NetCommand::SendRemoteControl {
                                        target_peer: tp,
                                        payload: RemoteControlPayload::CodecSwitch {
                                            session_id: sid,
                                            negotiated: sw_neg,
                                            notice,
                                        },
                                    })
                                    .await;
                            });
                        }
                        WatchdogAction::None => {}
                    }
                }
            },
        );
        timer
    };

    let decode_queue_worker = remote_state
        .lock()
        .map(|rs| rs.decode_queue.clone())
        .unwrap_or_else(|_| Arc::new(RemoteDecodeQueue::new()));
    let decode_queue_shutdown = decode_queue_worker.clone();
    {
        let dq = decode_queue_worker.clone();
        let rem_dec = remote_events.clone();
        let p2p_dec = p2p_events.clone();
        let rt_dec = rt_events.clone();
        let ui_weak_dec = ui_weak_events.clone();
        let _ = std::thread::Builder::new()
            .name("laneco-remote-dec".to_string())
            .spawn(move || {
                while let Some(job) = dq.pop_blocking() {
                    let RemoteDecodeJob {
                        from_peer,
                        header,
                        payload,
                    } = job;
                    let short = from_peer.short_hex();
                    let dec_arc_opt = rem_dec.lock().ok().and_then(|rs| {
                        let matches_session = matches!(
                            rs.ctrl.state(),
                            RemoteSessionState::ActiveViewing {
                                session_id,
                                peer_short_id,
                                ..
                            } if *session_id == header.session_id && peer_short_id == &short
                        );
                        matches_session.then(|| rs.decoder.clone())
                    });
                    let Some(dec_arc) = dec_arc_opt else {
                        continue;
                    };
                    let outcome = dec_arc.lock().ok().and_then(|mut opt| {
                        opt.as_mut().map(|d| {
                            let t0 = Instant::now();
                            let res = d.decode(
                                header.codec,
                                header.flags,
                                header.width as u32,
                                header.height as u32,
                                &payload,
                            );
                            let dec_ms = t0.elapsed().as_secs_f32() * 1000.0;
                            let hw = d.is_hw();
                            let err_str = d.last_error().to_string();
                            (res, hw, err_str, dec_ms)
                        })
                    });
                    let Some((res, dec_hw, dec_last_err, dec_ms)) = outcome else {
                        continue;
                    };
                    let mut need_kf = false;
                    match res {
                        Ok(Some((w, h, rgba))) => {
                            let raw_fb = (header.flags & REMOTE_FLAG_RAW_FALLBACK) != 0;
                            let enc_hw = (header.flags & REMOTE_FLAG_SW_FALLBACK) == 0;
                            let (
                                was_waiting,
                                rx_f,
                                rx_kf,
                                dec_f,
                                dec_n,
                                dec_e,
                                fb_payload,
                                should_schedule_ui,
                                pending_flag,
                            ) = if let Ok(mut rs) = rem_dec.lock() {
                                let ww = rs
                                    .first_frame_watchdog
                                    .as_ref()
                                    .is_some_and(|wd| !wd.has_first_frame());
                                if let Some(wd) = rs.first_frame_watchdog.as_mut() {
                                    wd.mark_frame_received();
                                }
                                rs.decoded_frames = rs.decoded_frames.saturating_add(1);
                                // Ignora los 3 primeros frames fríos al calcular la media inicial.
                                if rs.decode_warmup_frames < 3 {
                                    rs.decode_warmup_frames += 1;
                                } else {
                                    rs.decode_ms_ema = if rs.decode_ms_ema <= 0.01 {
                                        dec_ms
                                    } else {
                                        rs.decode_ms_ema * 0.8 + dec_ms * 0.2
                                    };
                                }
                                rs.last_codec = header.codec;
                                rs.last_enc_hw = enc_hw;
                                rs.last_dec_hw = dec_hw;
                                rs.last_diag_error.clear();
                                let is_kf = (header.flags & REMOTE_FLAG_KEYFRAME) != 0;
                                let outcome = rs.decoded_slot.push_frame(
                                    header.seq,
                                    is_kf,
                                    (rgba, w, h, header.seq, raw_fb),
                                );
                                let stored = match outcome {
                                    FramePushOutcome::Stored => true,
                                    FramePushOutcome::Replaced => {
                                        rs.drops.ui_coalesced =
                                            rs.drops.ui_coalesced.saturating_add(1);
                                        true
                                    }
                                    FramePushOutcome::DroppedOutOfOrder => {
                                        rs.drops.out_of_order =
                                            rs.drops.out_of_order.saturating_add(1);
                                        false
                                    }
                                };
                                let now_fb = Instant::now();
                                let due = rs
                                    .last_feedback_sent
                                    .is_none_or(|t| now_fb.duration_since(t).as_millis() >= 500);
                                let fb = if due {
                                    let el_fb = rs.fps_window_start.elapsed();
                                    let fb_fps = if el_fb >= Duration::from_secs(1) {
                                        (rs.fps_window_frames as f32 / el_fb.as_secs_f32()).round()
                                            as u32
                                    } else {
                                        rs.last_fps
                                    };
                                    let rtt_now = p2p_dec.peer_rtt_ms(&from_peer);
                                    rs.last_rtt_ms = rtt_now;
                                    rs.last_feedback_sent = Some(now_fb);
                                    Some((
                                        from_peer,
                                        RemoteControlPayload::Feedback {
                                            session_id: header.session_id,
                                            decoded_fps: fb_fps,
                                            decode_ms_avg: (rs.decode_ms_ema.max(0.0) * 10.0)
                                                .round()
                                                as u32,
                                            queue_len: u32::try_from(rs.decode_queue.len())
                                                .unwrap_or(u32::MAX),
                                            dropped_total: rs.drops.total(),
                                            rtt_ms: rtt_now,
                                        },
                                    ))
                                } else {
                                    None
                                };
                                let pf = rs.ui_frame_pending.clone();
                                let sched = stored
                                    && pf
                                        .compare_exchange(
                                            false,
                                            true,
                                            Ordering::AcqRel,
                                            Ordering::Acquire,
                                        )
                                        .is_ok();
                                (
                                    ww,
                                    rs.rx_frames,
                                    rs.rx_keyframes,
                                    rs.decoded_frames,
                                    rs.decode_none,
                                    rs.decode_errors,
                                    fb,
                                    sched,
                                    Some(pf),
                                )
                            } else {
                                (false, 0, 0, 0, 0, 0, None, false, None)
                            };
                            if let Some((tp, payload_fb)) = fb_payload {
                                let hc = p2p_dec.clone();
                                rt_dec.spawn(async move {
                                    let _ = hc
                                        .send_command(NetCommand::SendRemoteControl {
                                            target_peer: tp,
                                            payload: payload_fb,
                                        })
                                        .await;
                                });
                            }
                            if was_waiting {
                                info!(
                                    session_id = header.session_id,
                                    codec = %header.codec.label(),
                                    enc_hw,
                                    dec_hw,
                                    raw_fallback = raw_fb,
                                    width = w,
                                    height = h,
                                    rx_frames = rx_f,
                                    rx_keyframes = rx_kf,
                                    decoded_frames = dec_f,
                                    decode_none = dec_n,
                                    decode_errors = dec_e,
                                    "Primera imagen remota recibida y decodificada"
                                );
                            }
                            if should_schedule_ui && let Some(pending_flag) = pending_flag {
                                let ui_w = ui_weak_dec.clone();
                                let r_ui = rem_dec.clone();
                                let pf_cb = pending_flag.clone();
                                let res_inv = slint::invoke_from_event_loop(move || {
                                    pf_cb.store(false, Ordering::Release);
                                    let Some(ui) = ui_w.upgrade() else {
                                        return;
                                    };
                                    let taken = r_ui
                                        .lock()
                                        .ok()
                                        .and_then(|mut rs| rs.decoded_slot.take().map(|(_, v)| v));
                                    let Some((rgba, w, h, _seq, raw_fb)) = taken else {
                                        return;
                                    };
                                    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                                        &rgba, w, h,
                                    );
                                    let img = Image::from_rgba8(buf);
                                    let (detached, vw) = if let Ok(mut rs) = r_ui.lock() {
                                        rs.fps_window_frames =
                                            rs.fps_window_frames.saturating_add(1);
                                        let el = rs.fps_window_start.elapsed();
                                        if el >= Duration::from_secs(1) {
                                            rs.last_fps = (rs.fps_window_frames as f32
                                                / el.as_secs_f32())
                                            .round()
                                                as u32;
                                            rs.fps_window_frames = 0;
                                            rs.fps_window_start = Instant::now();
                                        }
                                        rs.last_frame_w = w;
                                        rs.last_frame_h = h;
                                        rs.last_res_label = format!("{w}x{h}");
                                        (rs.viewer_detached, rs.viewer_weak.clone())
                                    } else {
                                        (false, None)
                                    };
                                    let status = if raw_fb {
                                        "Modo compatible sin códec de vídeo"
                                    } else {
                                        ""
                                    };
                                    let fw = w as f32;
                                    let fh = h as f32;
                                    if (ui.get_remote_frame_w() - fw).abs() > 0.5
                                        || (ui.get_remote_frame_h() - fh).abs() > 0.5
                                    {
                                        ui.set_remote_frame_w(fw);
                                        ui.set_remote_frame_h(fh);
                                    }
                                    let win_opt = vw.and_then(|x| x.upgrade());
                                    if let Some(win) = &win_opt
                                        && ((win.get_frame_w() - fw).abs() > 0.5
                                            || (win.get_frame_h() - fh).abs() > 0.5)
                                    {
                                        win.set_frame_w(fw);
                                        win.set_frame_h(fh);
                                    }
                                    if detached && let Some(win) = win_opt {
                                        win.set_frame_image(img);
                                        if win.get_status_text().as_str() != status {
                                            win.set_status_text(status.into());
                                        }
                                    } else {
                                        ui.set_remote_viewer_image(img);
                                        if ui.get_remote_viewer_status().as_str() != status {
                                            ui.set_remote_viewer_status(status.into());
                                        }
                                    }
                                });
                                if res_inv.is_err() {
                                    pending_flag.store(false, Ordering::Release);
                                }
                            }
                        }
                        Ok(None) => {
                            let (rx_f, rx_kf, dec_f, dec_n) = if let Ok(mut rs) = rem_dec.lock() {
                                rs.decode_none = rs.decode_none.saturating_add(1);
                                rs.last_dec_hw = dec_hw;
                                if !dec_last_err.is_empty() {
                                    rs.last_diag_error = dec_last_err.clone();
                                }
                                (
                                    rs.rx_frames,
                                    rs.rx_keyframes,
                                    rs.decoded_frames,
                                    rs.decode_none,
                                )
                            } else {
                                (0, 0, 0, 0)
                            };
                            if dec_f == 0 && (dec_n == 1 || dec_n.is_multiple_of(15)) {
                                debug!(
                                    session_id = header.session_id,
                                    codec = %header.codec.label(),
                                    dec_hw,
                                    rx_frames = rx_f,
                                    rx_keyframes = rx_kf,
                                    decode_none = dec_n,
                                    last_error = %dec_last_err,
                                    "Visor aún esperando salida del decodificador"
                                );
                            }
                            if dec_f == 0 && dec_n >= 4 && dec_n.is_multiple_of(15) {
                                need_kf = true;
                            }
                        }
                        Err(err) => {
                            let (rx_f, rx_kf, dec_f, dec_e) = if let Ok(mut rs) = rem_dec.lock() {
                                rs.decode_errors = rs.decode_errors.saturating_add(1);
                                rs.last_dec_hw = dec_hw;
                                rs.last_diag_error = err.to_string();
                                (
                                    rs.rx_frames,
                                    rs.rx_keyframes,
                                    rs.decoded_frames,
                                    rs.decode_errors,
                                )
                            } else {
                                (0, 0, 0, 0)
                            };
                            warn!(
                                session_id = header.session_id,
                                codec = %header.codec.label(),
                                seq = header.seq,
                                rx_frames = rx_f,
                                rx_keyframes = rx_kf,
                                decoded_frames = dec_f,
                                decode_errors = dec_e,
                                error = %err,
                                "Error al decodificar frame remoto; pidiendo keyframe"
                            );
                            need_kf = true;
                        }
                    }
                    if need_kf {
                        let should_send = rem_dec
                            .lock()
                            .ok()
                            .map(|mut rs| {
                                let now = Instant::now();
                                let ok = rs
                                    .last_kf_req
                                    .is_none_or(|t| now.duration_since(t) >= KEYFRAME_REQ_COOLDOWN);
                                if ok {
                                    rs.last_kf_req = Some(now);
                                }
                                ok
                            })
                            .unwrap_or(false);
                        if should_send {
                            let hc = p2p_dec.clone();
                            let tp = from_peer;
                            let sid = header.session_id;
                            rt_dec.spawn(async move {
                                let _ = hc
                                    .send_command(NetCommand::SendRemoteControl {
                                        target_peer: tp,
                                        payload: RemoteControlPayload::KeyframeRequest {
                                            session_id: sid,
                                        },
                                    })
                                    .await;
                            });
                        }
                    }
                }
            });
    }

    rt.spawn(async move {
        while let Some(mut ev) = net_rx.recv().await {
            if let NetEvent::PrivateMessage {
                msg_id,
                ref from_peer,
                ..
            } = ev
            {
                let short = from_peer.short_hex();
                let full = from_peer.to_string();
                if hist_events
                    .has_message_by_wire("private", &short, &full, &short, msg_id)
                    .unwrap_or(false)
                {
                    continue;
                }
            }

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
                    sender_peer_full: from_peer.to_string(),
                    sender_nick: from_nick.clone(),
                    body: neutralize_untrusted_media_tags(text),
                    is_system: false,
                    timestamp_unix_ms,
                    wire_msg_id: msg_id,
                    is_edited: false,
                    is_deleted: false,
                    is_pinned: false,
                    is_starred: false,
                    delivery_status: DELIVERY_SENT,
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
                    sender_peer_full: from_peer.to_string(),
                    sender_nick: from_nick.clone(),
                    body: neutralize_untrusted_media_tags(text),
                    is_system: false,
                    timestamp_unix_ms,
                    wire_msg_id: msg_id,
                    is_edited: false,
                    is_deleted: false,
                    is_pinned: false,
                    is_starred: false,
                    delivery_status: DELIVERY_SENT,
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
                let full = peer_id.to_string();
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
                    sender_peer_full: full,
                    sender_nick: from_nick.clone(),
                    body,
                    is_system: false,
                    timestamp_unix_ms: now_unix_ms(),
                    wire_msg_id: 0,
                    is_edited: false,
                    is_deleted: false,
                    is_pinned: false,
                    is_starred: false,
                    delivery_status: DELIVERY_SENT,
                }) {
                    Ok(id) => id as i32,
                    Err(err) => {
                        error!(error = %err, "Error guardando archivo recibido en historial");
                        0
                    }
                }
            } else if let NetEvent::PollCreated {
                ref from_peer,
                ref from_nick,
                ref scope,
                ref poll_id,
                ref question,
                ref options,
                allow_multiple,
                timestamp_unix_ms,
                wire_msg_id,
            } = ev
            {
                let short = from_peer.short_hex();
                let full = from_peer.to_string();
                let (scope_type, scope_name) = match scope {
                    ChatScope::Channel(ch) | ChatScope::Group(ch) => ("channel", ch.clone()),
                    ChatScope::Private => ("private", short.clone()),
                };
                let _ = hist_events.create_poll(
                    poll_id,
                    scope_type,
                    &scope_name,
                    &short,
                    from_nick,
                    question,
                    options,
                    allow_multiple,
                    timestamp_unix_ms,
                );
                hist_events
                    .insert_message(&StoredMessage {
                        id: 0,
                        scope_type: scope_type.to_string(),
                        scope_name,
                        sender_peer_id: short,
                        sender_peer_full: full,
                        sender_nick: from_nick.clone(),
                        body: encode_poll_body(poll_id),
                        is_system: false,
                        timestamp_unix_ms,
                        wire_msg_id,
                        is_edited: false,
                        is_deleted: false,
                        is_pinned: false,
                        is_starred: false,
                        delivery_status: DELIVERY_SENT,
                    })
                    .unwrap_or(0) as i32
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
                    &from_peer.to_string(),
                    &from_peer.short_hex(),
                    target_msg_id,
                    new_text,
                ) {
                    warn!(error = %err, "Error actualizando edición remota en SQLite");
                }
            } else if let NetEvent::MessageAcked {
                ref from_peer,
                ack_msg_id,
            } = ev
            {
                let peer_short = from_peer.short_hex();
                let _ = hist_events.set_delivery_status_by_wire(
                    &peer_short,
                    &local_full_events,
                    &local_short_events,
                    ack_msg_id,
                    DELIVERY_ACKED,
                );
                let _ = hist_events.remove_outbox_by_wire(&peer_short, ack_msg_id);
            } else if let NetEvent::ReactionToggled {
                ref from_peer,
                ref scope,
                ref target_sender_peer_id,
                target_msg_id,
                ref emoji,
            } = ev
            {
                let short = from_peer.short_hex();
                let target_sender_full = target_sender_peer_id.to_string();
                let (st, sn) = match scope {
                    ChatScope::Channel(ch) | ChatScope::Group(ch) => ("channel", ch.clone()),
                    ChatScope::Private => ("private", short.clone()),
                };
                let _ = hist_events.toggle_reaction(
                    st,
                    &sn,
                    &target_sender_full,
                    target_msg_id,
                    &short,
                    emoji,
                );
            } else if let NetEvent::MessagePinned {
                ref from_peer,
                ref scope,
                ref target_sender_peer_id,
                target_msg_id,
                pinned,
            } = ev
            {
                let short = from_peer.short_hex();
                let (st, sn) = match scope {
                    ChatScope::Channel(ch) | ChatScope::Group(ch) => ("channel", ch.as_str()),
                    ChatScope::Private => ("private", short.as_str()),
                };
                let _ = hist_events.set_message_pinned_by_wire(
                    st,
                    sn,
                    &target_sender_peer_id.to_string(),
                    &target_sender_peer_id.short_hex(),
                    target_msg_id,
                    pinned,
                );
            } else if let NetEvent::PollVoted {
                ref from_peer,
                ref poll_id,
                option_index,
                ..
            } = ev
            {
                let _ = hist_events.cast_poll_vote(poll_id, &from_peer.short_hex(), option_index);
            } else if let NetEvent::VoiceFrameReceived {
                from_peer,
                call_id,
                ref mut pcm_i16_le,
                ..
            } = ev
            {
                let matched = voice_events
                    .lock()
                    .map(|mut vs| {
                        if vs.state == 3
                            && vs.call_id == call_id
                            && vs.target_peer == Some(from_peer)
                        {
                            vs.peer_speaking_until =
                                Some(Instant::now() + Duration::from_millis(450));
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if matched
                    && let Ok(guard) = live_voice_events.lock()
                    && let Some(ref playback) = *guard
                {
                    playback.push_pcm_i16_le(std::mem::take(pcm_i16_le));
                }
            } else if let NetEvent::MessageDeleted {
                ref from_peer,
                target_msg_id,
                ..
            } = ev
            {
                let keep_placeholder = cfg_events
                    .lock()
                    .map(|c| c.privacy.show_deleted_placeholder)
                    .unwrap_or(true);
                if keep_placeholder {
                    if let Err(err) = hist_events.mark_message_deleted_by_wire(
                        &from_peer.to_string(),
                        &from_peer.short_hex(),
                        target_msg_id,
                        "Se eliminó este mensaje",
                    ) {
                        warn!(error = %err, "Error marcando eliminación remota en SQLite");
                    }
                } else if let Err(err) = hist_events.delete_message_by_wire(
                    &from_peer.to_string(),
                    &from_peer.short_hex(),
                    target_msg_id,
                ) {
                    warn!(error = %err, "Error aplicando eliminación remota en SQLite");
                }
            } else if let NetEvent::FileTransferFailed {
                transfer_id,
                ref reason,
            } = ev
            {
                error!(transfer_id, reason = %reason, "Transferencia de archivo fallida");
            } else if let NetEvent::ChannelSecurityWarning {
                ref channel,
                ref message,
            } = ev
            {
                warn!(channel = %channel, warning = %message, "Advertencia de seguridad en canal");
            } else if let NetEvent::FileSecurityWarning {
                transfer_id,
                ref message,
            } = ev
            {
                warn!(transfer_id, warning = %message, "Advertencia de seguridad en archivo descargado");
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
                        warn!(
                            path = %av_dir.display(),
                            error = %err,
                            "No se pudo crear directorio peer_avatars"
                        );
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
                                warn!(
                                    path = %p.display(),
                                    error = %err,
                                    "Error guardando avatar de par"
                                );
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

            let mut flushed_outbox_peer: Option<String> = None;
            if let NetEvent::PeerConnected(ref p) = ev {
                let short = p.peer_id.short_hex();
                if let Ok(mut g) = dir_events.lock() {
                    g.insert(
                        short.clone(),
                        PeerDirEntry {
                            peer_id: p.peer_id,
                            ed25519_pubkey: p.ed25519_pubkey,
                            nickname: p.nickname.clone(),
                            capabilities: p.capabilities,
                            trust: p.trust,
                        },
                    );
                }
                if let Ok(queued) = hist_events.load_outbox_for_peer(&short)
                    && !queued.is_empty()
                {
                    flushed_outbox_peer = Some(short.clone());
                    for entry in queued {
                        let _ = hist_events.remove_outbox_by_wire(&short, entry.wire_msg_id);
                        let _ = hist_events.set_delivery_status_by_wire(
                            &short,
                            &local_full_events,
                            &local_short_events,
                            entry.wire_msg_id,
                            DELIVERY_SENT,
                        );
                        let hc = p2p_events.clone();
                        let tp = p.peer_id;
                        tokio::spawn(async move {
                            let _ = hc
                                .send_command(NetCommand::SendPrivateMessage {
                                    target_peer: tp,
                                    text: entry.body,
                                    reply_to_msg_id: entry.reply_to_msg_id,
                                    client_msg_id: Some(entry.wire_msg_id),
                                })
                                .await;
                        });
                    }
                }
            } else if let NetEvent::PeerUpdated(ref p) = ev
                && let Ok(mut g) = dir_events.lock()
            {
                g.insert(
                    p.peer_id.short_hex(),
                    PeerDirEntry {
                        peer_id: p.peer_id,
                        ed25519_pubkey: p.ed25519_pubkey,
                        nickname: p.nickname.clone(),
                        capabilities: p.capabilities,
                        trust: p.trust,
                    },
                );
            }
            let disconnected_nick: Option<String> =
                if let NetEvent::PeerDisconnected { peer_id, .. } = &ev
                    && let Ok(mut g) = dir_events.lock()
                {
                    g.remove(&peer_id.short_hex()).map(|e| e.nickname)
                } else {
                    None
                };

            let is_dnd = status_events
                .lock()
                .map(|s| *s == PresenceStatus::DoNotDisturb)
                .unwrap_or(false)
                || dnd_auto_events.load(Ordering::SeqCst);
            if let Ok(cfg) = cfg_events.lock() {
                let urgent_from_trusted = cfg.general.dnd_allow_trusted_urgent
                    && match &ev {
                        NetEvent::VoiceSignaled {
                            from_peer,
                            signal: VoiceSignalKind::Offer,
                            ..
                        }
                        | NetEvent::PrivateMessage { from_peer, .. } => dir_events
                            .lock()
                            .ok()
                            .and_then(|g| g.get(&from_peer.short_hex()).cloned())
                            .is_some_and(|e| {
                                e.peer_id == *from_peer
                                    && is_peer_trust_strictly_verified(e.trust)
                            }),
                        NetEvent::MassMessageReceived { .. } => true,
                        _ => false,
                    };
                let muted_by_dnd =
                    (cfg.notifications.respect_windows_dnd && is_dnd) && !urgent_from_trusted;
                if !muted_by_dnd {
                    match &ev {
                        NetEvent::ChannelMessage {
                            from_nick,
                            channel,
                            text,
                            ..
                        } => {
                            let is_mention = text_mentions_nick(text, &cfg.general.nickname);
                            if !cfg.notifications.is_channel_muted(channel) || is_mention {
                                play_sound_for_event(&cfg.notifications, SoundEvent::PublicMessage);
                                if cfg.notifications.enable_toast
                                    && !vis_events.load(Ordering::SeqCst)
                                {
                                    let title = if is_mention {
                                        if cfg.notifications.toast_show_channel {
                                            format!("Mención · {from_nick} en {channel}")
                                        } else {
                                            format!("Mención · {from_nick}")
                                        }
                                    } else if cfg.notifications.toast_show_channel {
                                        format!("{from_nick} en {channel}")
                                    } else {
                                        from_nick.clone()
                                    };
                                    let body = if cfg.notifications.toast_show_preview {
                                        text.as_str()
                                    } else if is_mention {
                                        "Te mencionaron en un mensaje"
                                    } else {
                                        "Nuevo mensaje recibido"
                                    };
                                    show_toast_notification(&title, body);
                                }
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
                        NetEvent::NudgeReceived {
                            from_peer,
                            from_nick,
                            scope,
                        } => {
                            let _ = from_peer;
                            play_sound_for_event(&cfg.notifications, SoundEvent::Nudge);
                            flash_taskbar_by_title(&title_events);
                            shake_window_by_title(&title_events);
                            if cfg.notifications.enable_toast {
                                let where_lbl = match &scope {
                                    ChatScope::Private => "en chat privado".to_string(),
                                    ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                        format!("en {ch}")
                                    }
                                };
                                show_toast_notification(
                                    "Zumbido",
                                    &format!("{from_nick} te envió un zumbido {where_lbl}"),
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
                                show_toast_notification(&format!("Archivo de {from_nick}"), body);
                            }
                        }
                        NetEvent::PeerConnected(_) | NetEvent::PeerDisconnected { .. } => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::PeerPresence);
                        }
                        NetEvent::VoiceSignaled {
                            from_nick,
                            signal: VoiceSignalKind::Offer,
                            ..
                        } => {
                            let is_idle =
                                voice_events.lock().map(|v| v.state == 0).unwrap_or(false);
                            if is_idle {
                                ringtone_events.start(&cfg.notifications);
                                flash_taskbar_by_title(&title_events);
                                if cfg.notifications.enable_toast
                                    && !vis_events.load(Ordering::SeqCst)
                                {
                                    show_toast_notification(
                                        "Llamada entrante",
                                        &format!("{from_nick} te está llamando"),
                                    );
                                }
                            }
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
            let hist_ui = hist_events.clone();
            let cfg_ui = cfg_events.clone();
            let p2p_ui = p2p_events.clone();
            let dz_paths_ui = dz_paths_events.clone();
            let topics_ui = topics_events.clone();
            let notice_ui = notice_events.clone();
            let voice_ui = voice_events.clone();
            let live_voice_ui = live_voice_events.clone();
            let ringtone_ui = ringtone_events.clone();
            if let NetEvent::RemoteFrameReceived {
                from_peer,
                header,
                payload,
            } = ev
            {
                let short = from_peer.short_hex();
                let mut need_kf = false;
                let mut first_rx_log: Option<(u64, String, u16, u16, usize, bool)> = None;
                let dq_opt = if let Ok(mut rs) = remote_events.lock() {
                    let matches_session = matches!(
                        rs.ctrl.state(),
                        RemoteSessionState::ActiveViewing {
                            session_id,
                            peer_short_id,
                            ..
                        } if *session_id == header.session_id && peer_short_id == &short
                    );
                    if matches_session {
                        let is_kf = (header.flags & REMOTE_FLAG_KEYFRAME) != 0;
                        rs.rx_frames = rs.rx_frames.saturating_add(1);
                        if is_kf {
                            rs.rx_keyframes = rs.rx_keyframes.saturating_add(1);
                        }
                        if rs.rx_frames == 1 || (is_kf && rs.rx_keyframes == 1) {
                            first_rx_log = Some((
                                rs.rx_frames,
                                header.codec.label().to_string(),
                                header.width,
                                header.height,
                                payload.len(),
                                is_kf,
                            ));
                        }
                        if rs.expected_seq > 0 && header.seq != rs.expected_seq && !is_kf {
                            need_kf = true;
                        }
                        if is_kf || header.seq >= rs.expected_seq {
                            rs.expected_seq = header.seq.wrapping_add(1);
                        }
                        Some(rs.decode_queue.clone())
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some((rx_n, codec_lbl, fw, fh, bytes, is_kf)) = first_rx_log {
                    info!(
                        session_id = header.session_id,
                        rx_frame = rx_n,
                        is_keyframe = is_kf,
                        codec = %codec_lbl,
                        width = fw,
                        height = fh,
                        bytes,
                        "Frame remoto recibido en visor"
                    );
                }
                if let Some(dq) = dq_opt
                    && dq.push(RemoteDecodeJob {
                        from_peer,
                        header,
                        payload,
                    })
                {
                    if let Ok(mut rs) = remote_events.lock() {
                        rs.drops.queue = rs.drops.queue.saturating_add(1);
                    }
                    need_kf = true;
                }
                if need_kf {
                    let should_send = remote_events
                        .lock()
                        .ok()
                        .map(|mut rs| {
                            rs.drops.wait_kf = rs.drops.wait_kf.saturating_add(1);
                            let now = Instant::now();
                            let ok = rs
                                .last_kf_req
                                .is_none_or(|t| now.duration_since(t) >= KEYFRAME_REQ_COOLDOWN);
                            if ok {
                                rs.last_kf_req = Some(now);
                            }
                            ok
                        })
                        .unwrap_or(false);
                    if should_send {
                        let hc = p2p_events.clone();
                        let sid = header.session_id;
                        rt_events.spawn(async move {
                            let _ = hc
                                .send_command(NetCommand::SendRemoteControl {
                                    target_peer: from_peer,
                                    payload: RemoteControlPayload::KeyframeRequest {
                                        session_id: sid,
                                    },
                                })
                                .await;
                        });
                    }
                }
                continue;
            }

            let local_short_ui = local_short_events.clone();
            let rt_ui = rt_events.clone();
            let remote_ui = remote_events.clone();
            let tray_ui = tray_events.clone();
            let exp_ui = exp_events.clone();
            let tids_ui = transfer_ids_events.clone();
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
                        info!(%bind_addr, "Servicio P2P escuchando en red local");
                        system_chat(&ui, "Sistema", "Conectado en red local".to_string());
                    }
                    NetEvent::PeerConnected(peer) => {
                        let short = peer.peer_id.short_hex();
                        info!(
                            peer = %short,
                            addr = %peer.remote_addr,
                            trust = %peer.trust.label(),
                            "Par conectado"
                        );
                        let visible = should_show_peer_in_online_list(peer.status);
                        if visible {
                            let cached_img = find_cached_peer_avatar(&prof_dir_ui, &short)
                                .and_then(|p| load_slint_image(&p));
                            if let Some(model) =
                                ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
                            {
                                model.push(PeerItem {
                                    peer_id: short.clone().into(),
                                    nickname: peer.nickname.clone().into(),
                                    addr: peer.remote_addr.to_string().into(),
                                    trust: peer.trust.label().into(),
                                    status: status_label(peer.status).into(),
                                    status_message: peer.status_message.clone().into(),
                                    has_avatar: cached_img.is_some(),
                                    avatar: cached_img.unwrap_or_default(),
                                });
                            }
                            let show_notice = notice_ui
                                .lock()
                                .map(|mut t| t.should_emit_at(&short, true, Instant::now()))
                                .unwrap_or(true);
                            if show_notice {
                                system_chat(
                                    &ui,
                                    "Sistema",
                                    format!("{} se conectó", peer.nickname),
                                );
                            }
                        }
                        tray_ui.set_online_peers(collect_online_tray_peers(&ui));
                        if ui.get_explorer_send_visible()
                            && let Ok(mut st) = exp_ui.lock()
                        {
                            sync_explorer_peers_model(&ui, &mut st.selected_ids);
                        }
                        if let Some(ref flushed_short) = flushed_outbox_peer
                            && ui.get_private_target_id().as_str() == flushed_short
                        {
                            if let Some(model) = ui
                                .get_messages()
                                .as_any()
                                .downcast_ref::<VecModel<ChatMessageItem>>()
                            {
                                for i in 0..model.row_count() {
                                    if let Some(mut row) = model.row_data(i)
                                        && row.is_own
                                        && row.delivery_status == i32::from(DELIVERY_QUEUED)
                                    {
                                        row.delivery_status = i32::from(DELIVERY_SENT);
                                        model.set_row_data(i, row);
                                    }
                                }
                            }
                            refresh_offline_queue_count(&ui, &hist_ui, "private", flushed_short);
                        }
                    }
                    NetEvent::PeerUpdated(peer) => {
                        let short = peer.peer_id.short_hex();
                        let visible = should_show_peer_in_online_list(peer.status);
                        if let Some(model) =
                            ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
                        {
                            let mut found_idx = None;
                            for i in 0..model.row_count() {
                                if let Some(row) = model.row_data(i)
                                    && row.peer_id.as_str() == short
                                {
                                    found_idx = Some(i);
                                    break;
                                }
                            }
                            if !visible {
                                if let Some(i) = found_idx {
                                    model.remove(i);
                                }
                            } else if let Some(i) = found_idx {
                                if let Some(row) = model.row_data(i) {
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
                                }
                            } else {
                                let cached_img = find_cached_peer_avatar(&prof_dir_ui, &short)
                                    .and_then(|p| load_slint_image(&p));
                                model.push(PeerItem {
                                    peer_id: short.clone().into(),
                                    nickname: peer.nickname.clone().into(),
                                    addr: peer.remote_addr.to_string().into(),
                                    trust: peer.trust.label().into(),
                                    status: status_label(peer.status).into(),
                                    status_message: peer.status_message.into(),
                                    has_avatar: cached_img.is_some(),
                                    avatar: cached_img.unwrap_or_default(),
                                });
                            }
                        }
                        if ui.get_private_target_id().as_str() == short {
                            ui.set_private_target_nick(peer.nickname.clone().into());
                        }
                        tray_ui.set_online_peers(collect_online_tray_peers(&ui));
                        if ui.get_explorer_send_visible()
                            && let Ok(mut st) = exp_ui.lock()
                        {
                            sync_explorer_peers_model(&ui, &mut st.selected_ids);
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
                    NetEvent::PeerDisconnected {
                        peer_id,
                        reason,
                        channels,
                    } => {
                        let short = peer_id.short_hex();
                        if let Some(model) =
                            ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
                        {
                            for i in 0..model.row_count() {
                                if let Some(row) = model.row_data(i)
                                    && row.peer_id.as_str() == short
                                {
                                    model.remove(i);
                                    break;
                                }
                            }
                        }
                        tray_ui.set_online_peers(collect_online_tray_peers(&ui));
                        if ui.get_explorer_send_visible()
                            && let Ok(mut st) = exp_ui.lock()
                        {
                            sync_explorer_peers_model(&ui, &mut st.selected_ids);
                        }
                        if let Some(dz_model) = ui
                            .get_dropzone_items()
                            .as_any()
                            .downcast_ref::<VecModel<DropzoneItem>>()
                        {
                            let mut i = dz_model.row_count();
                            while i > 0 {
                                i -= 1;
                                if let Some(row) = dz_model.row_data(i)
                                    && row.owner_id.as_str() == short
                                {
                                    dz_model.remove(i);
                                }
                            }
                        }
                        let should_clear_voice = voice_ui
                            .lock()
                            .map(|mut vs| {
                                if vs.state != 0
                                    && (vs.target_peer == Some(peer_id)
                                        || vs.target_short == short)
                                {
                                    vs.mic = None;
                                    *vs = VoiceCallSession {
                                        muted: vs.muted,
                                        ptt_mode: vs.ptt_mode,
                                        ..VoiceCallSession::default()
                                    };
                                    true
                                } else {
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if should_clear_voice {
                            ringtone_ui.stop();
                            if let Ok(mut guard) = live_voice_ui.lock() {
                                *guard = None;
                            }
                            let hc_clear = p2p_ui.clone();
                            tokio::spawn(async move {
                                let _ = hc_clear
                                    .send_command(NetCommand::SetAuthorizedVoiceCall(None))
                                    .await;
                            });
                            ui.set_voice_call_state(0);
                            ui.set_voice_call_peer_nick("".into());
                            ui.set_voice_call_timer("0:00".into());
                            ui.set_voice_peer_speaking(false);
                        }
                        let should_clear_remote = remote_ui
                            .lock()
                            .map(|rs| rs.ctrl.active_peer_short_id() == Some(short.as_str()))
                            .unwrap_or(false);
                        if should_clear_remote {
                            stop_remote_session_clean(
                                &ui,
                                &remote_ui,
                                &p2p_ui,
                                &rt_ui,
                                RemoteStopReason::PeerDisconnected,
                                false,
                            );
                        }
                        info!(peer = %short, reason = %reason, "Contacto desconectado");
                        let label = disconnected_nick.as_deref().unwrap_or("Un contacto");
                        let mut seen = std::collections::HashSet::new();
                        seen.insert("#Main".to_string());
                        for ch in channels {
                            if !ch.is_empty() {
                                seen.insert(ch);
                            }
                        }
                        for ch in seen {
                            post_channel_leave_notice(
                                &ui, &hist_ui, &notice_ui, &short, label, &ch,
                            );
                        }
                    }
                    NetEvent::ChannelMemberLeft {
                        peer_id,
                        nickname,
                        channel,
                    } => {
                        let short = peer_id.short_hex();
                        post_channel_leave_notice(
                            &ui, &hist_ui, &notice_ui, &short, &nickname, &channel,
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
                        ui.set_typing_hint("".into());
                        let ch_kind = if channel == "#Main" {
                            "main"
                        } else {
                            "channel"
                        };
                        ensure_channel_listed(&ui, &channel);
                        ensure_chat_tab(&ui, &channel, &channel, ch_kind);
                        set_tab_typing(&ui, &channel, ch_kind, false);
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
                            let full = from_peer.to_string();
                            let (av_img, has_av) =
                                resolve_sender_avatar(&ui, Some(&prof_dir_ui), &short, false);
                            push_chat_item(
                                &ui,
                                build_chat_item_checked(
                                    msg_id as i32,
                                    persisted_db_id,
                                    &msg_id.to_string(),
                                    &short,
                                    &full,
                                    &from_nick,
                                    ts_str,
                                    &display_text,
                                    false,
                                    false,
                                    false,
                                    av_img,
                                    has_av,
                                    "",
                                    false,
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
                        ui.set_typing_hint("".into());
                        let short = from_peer.short_hex();
                        let full = from_peer.to_string();
                        ensure_chat_tab(&ui, &short, &from_nick, "private");
                        set_tab_typing(&ui, &short, "private", false);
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
                                build_chat_item_checked(
                                    msg_id as i32,
                                    persisted_db_id,
                                    &msg_id.to_string(),
                                    &short,
                                    &full,
                                    &from_nick,
                                    ts_str,
                                    &display_text,
                                    false,
                                    false,
                                    false,
                                    av_img,
                                    has_av,
                                    "",
                                    false,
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
                            let from_full = from_peer.to_string();
                            let from_short = from_peer.short_hex();
                            let url = extract_first_url(&new_text);
                            let md = parse_markdown_message(&new_text);
                            for i in 0..model.row_count() {
                                if let Some(mut row) = model.row_data(i)
                                    && !row.is_own
                                    && row.wire_id.as_str() == target_str
                                    && row_matches_sender(&row, &from_full, &from_short)
                                {
                                    let wrapped_code = soft_wrap_long_tokens(&md.code_body);
                                    row.display_text = soft_wrap_long_tokens(&md.prose_text).into();
                                    row.text = md.prose_text.clone().into();
                                    row.has_code_block = md.has_code_block;
                                    row.code_lang = md.code_lang.clone().into();
                                    row.display_code_body = wrapped_code.into();
                                    row.code_body = md.code_body.clone().into();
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
                        if same_scope {
                            let keep_placeholder = cfg_ui
                                .lock()
                                .map(|c| c.privacy.show_deleted_placeholder)
                                .unwrap_or(true);
                            let msgs_rc = ui.get_messages();
                            if let Some(model) =
                                msgs_rc.as_any().downcast_ref::<VecModel<ChatMessageItem>>()
                            {
                                let target_str = target_msg_id.to_string();
                                let from_full = from_peer.to_string();
                                let from_short = from_peer.short_hex();
                                for i in 0..model.row_count() {
                                    if let Some(mut row) = model.row_data(i)
                                        && !row.is_own
                                        && row.wire_id.as_str() == target_str
                                        && row_matches_sender(&row, &from_full, &from_short)
                                    {
                                        if keep_placeholder {
                                            apply_tombstone_to_item(
                                                &mut row,
                                                "Se eliminó este mensaje",
                                            );
                                            model.set_row_data(i, row);
                                        } else {
                                            model.remove(i);
                                        }
                                        break;
                                    }
                                }
                            }
                            match &scope {
                                ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                    refresh_pinned_banner(&ui, &hist_ui, "channel", ch);
                                }
                                ChatScope::Private => {
                                    let short = from_peer.short_hex();
                                    refresh_pinned_banner(&ui, &hist_ui, "private", &short);
                                }
                            }
                            sync_selection_counter(&ui);
                        }
                    }
                    NetEvent::ChannelTopicChanged {
                        channel,
                        topic,
                        by_nick,
                    } => {
                        if let Ok(mut map) = topics_ui.lock() {
                            if topic.is_empty() {
                                map.remove(&channel);
                            } else {
                                map.insert(channel.clone(), topic.clone());
                            }
                        }
                        if ui.get_active_channel().as_str() == channel {
                            let display = if topic.is_empty() {
                                default_topic_for_channel(&channel).to_string()
                            } else {
                                topic.clone()
                            };
                            ui.set_channel_topic(display.into());
                        }
                        system_chat(
                            &ui,
                            "Tema del grupo",
                            format!("{by_nick} cambió el tema de {channel}: {topic}"),
                        );
                    }
                    NetEvent::NudgeReceived {
                        from_peer,
                        from_nick,
                        scope,
                    } => {
                        let _ = ui.show();
                        ui.window().set_minimized(false);
                        ui.set_is_nudge_shaking(true);
                        let ui_shake_weak = ui.as_weak();
                        slint::Timer::single_shot(Duration::from_millis(560), move || {
                            if let Some(u) = ui_shake_weak.upgrade() {
                                u.set_is_nudge_shaking(false);
                            }
                        });
                        let from_short = from_peer.short_hex();
                        let in_active_scope = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                ui.get_private_target_id().is_empty()
                                    && ui.get_active_channel().as_str().eq_ignore_ascii_case(ch)
                            }
                            ChatScope::Private => ui.get_private_target_id().as_str() == from_short,
                        };
                        if in_active_scope {
                            let label = match &scope {
                                ChatScope::Private => {
                                    format!("¡{from_nick} envió un zumbido en privado!")
                                }
                                ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                    format!("¡{from_nick} envió un zumbido en {ch}!")
                                }
                            };
                            system_chat(&ui, "ZUMBIDO", label);
                        } else {
                            match &scope {
                                ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                    let ch_kind = if ch == "#Main" { "main" } else { "channel" };
                                    ensure_chat_tab(&ui, ch, ch, ch_kind);
                                    increment_tab_unread(&ui, ch, ch_kind);
                                    system_chat(
                                        &ui,
                                        "ZUMBIDO",
                                        format!("¡{from_nick} envió un zumbido en {ch}!"),
                                    );
                                }
                                ChatScope::Private => {
                                    ensure_chat_tab(&ui, &from_short, &from_nick, "private");
                                    increment_tab_unread(&ui, &from_short, "private");
                                    system_chat(
                                        &ui,
                                        "ZUMBIDO",
                                        format!("¡{from_nick} envió un zumbido en privado!"),
                                    );
                                }
                            }
                        }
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
                        from_peer,
                        from_nick,
                        scope,
                        is_typing,
                    } => {
                        let short = from_peer.short_hex();
                        let (tab_id, tab_kind, is_active) = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                let k = if ch == "#Main" { "main" } else { "channel" };
                                let active = ui.get_private_target_id().is_empty()
                                    && ui.get_active_channel().as_str() == ch;
                                (ch.clone(), k, active)
                            }
                            ChatScope::Private => {
                                let active = ui.get_private_target_id().as_str() == short;
                                (short, "private", active)
                            }
                        };
                        set_tab_typing(&ui, &tab_id, tab_kind, is_typing);
                        if is_typing {
                            if is_active {
                                ui.set_typing_hint(
                                    format!("{from_nick} está escribiendo...").into(),
                                );
                            }
                            let ui_typing_weak = ui.as_weak();
                            tokio::spawn(async move {
                                tokio::time::sleep(tokio::time::Duration::from_millis(3500)).await;
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(u) = ui_typing_weak.upgrade() {
                                        set_tab_typing(&u, &tab_id, tab_kind, false);
                                        if is_active {
                                            u.set_typing_hint("".into());
                                        }
                                    }
                                });
                            });
                        } else if is_active {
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
                        let ui_id = tids_ui
                            .lock()
                            .map(|mut r| r.register_or_get(transfer_id))
                            .unwrap_or(0);
                        info!(
                            transfer_id,
                            ui_id,
                            from = %from_nick,
                            file_count,
                            total_bytes,
                            is_folder,
                            auto_accepted,
                            "Oferta de transferencia entrante registrada en UI"
                        );
                        let is_inline_media = auto_accepted
                            && !is_folder
                            && file_count == 1
                            && (is_image_file_ext(&summary_name)
                                || is_audio_file_ext(&summary_name));
                        upsert_transfer(
                            &ui,
                            TransferItem {
                                transfer_id: ui_id,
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
                        let ui_id = tids_ui
                            .lock()
                            .map(|mut r| r.register_or_get(transfer_id))
                            .unwrap_or(0);
                        let pct = bytes_transferred
                            .saturating_mul(100)
                            .checked_div(total_bytes)
                            .unwrap_or(100)
                            .min(100) as i32;
                        update_transfer_progress(&ui, ui_id, file_name, pct, outbound);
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
                        let ui_id = tids_ui
                            .lock()
                            .map(|mut r| r.register_or_get(transfer_id))
                            .unwrap_or(0);
                        info!(
                            transfer_id,
                            ui_id,
                            peer = %peer_id.short_hex(),
                            file_count,
                            is_folder,
                            outbound,
                            "Transferencia mostrada como completada en UI"
                        );
                        let saved_path_str = saved_path
                            .as_ref()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        upsert_transfer(
                            &ui,
                            TransferItem {
                                transfer_id: ui_id,
                                title: summary_name.clone().into(),
                                progress_percent: 100,
                                status_text: if outbound {
                                    "Enviado (verificado)".into()
                                } else {
                                    "Recibido (verificado)".into()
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
                                        &peer_id.to_string(),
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
                        let ui_id = tids_ui
                            .lock()
                            .map(|mut r| {
                                if transfer_id == 0 {
                                    r.alloc_ephemeral_ui_id()
                                } else {
                                    r.register_or_get(transfer_id)
                                }
                            })
                            .unwrap_or(0);
                        warn!(transfer_id, ui_id, reason = %reason, "Transferencia fallida");
                        let preserved_title = ui
                            .get_transfers()
                            .as_any()
                            .downcast_ref::<VecModel<TransferItem>>()
                            .and_then(|model| {
                                (0..model.row_count()).find_map(|i| {
                                    model
                                        .row_data(i)
                                        .filter(|row| row.transfer_id == ui_id)
                                        .map(|row| row.title)
                                })
                            })
                            .unwrap_or_else(|| format!("Transferencia #{ui_id}").into());
                        upsert_transfer(
                            &ui,
                            TransferItem {
                                transfer_id: ui_id,
                                title: preserved_title,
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
                    NetEvent::MessageAcked { ack_msg_id, .. } => {
                        let wire_str = ack_msg_id.to_string();
                        if let Some(model) = ui
                            .get_messages()
                            .as_any()
                            .downcast_ref::<VecModel<ChatMessageItem>>()
                        {
                            for i in 0..model.row_count() {
                                if let Some(mut row) = model.row_data(i)
                                    && row.is_own
                                    && row.wire_id.as_str() == wire_str
                                {
                                    row.delivery_status = i32::from(DELIVERY_ACKED);
                                    model.set_row_data(i, row);
                                    break;
                                }
                            }
                        }
                    }
                    NetEvent::ReactionToggled {
                        from_peer,
                        scope,
                        target_sender_peer_id: _,
                        target_msg_id: _,
                        emoji: _,
                    } => {
                        let short = from_peer.short_hex();
                        let same_scope = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                ui.get_private_target_id().is_empty()
                                    && ui.get_active_channel().as_str() == ch
                            }
                            ChatScope::Private => ui.get_private_target_id().as_str() == short,
                        };
                        if same_scope {
                            let (st, sn) = match &scope {
                                ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                    ("channel", ch.as_str())
                                }
                                ChatScope::Private => ("private", short.as_str()),
                            };
                            refresh_scope_reactions_in_ui(&ui, &hist_ui, st, sn, &local_short_ui);
                        }
                    }
                    NetEvent::MessagePinned {
                        from_peer,
                        scope,
                        target_sender_peer_id,
                        target_msg_id,
                        pinned,
                    } => {
                        let short = from_peer.short_hex();
                        let same_scope = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                ui.get_private_target_id().is_empty()
                                    && ui.get_active_channel().as_str() == ch
                            }
                            ChatScope::Private => ui.get_private_target_id().as_str() == short,
                        };
                        if same_scope {
                            let wire_str = target_msg_id.to_string();
                            let target_full = target_sender_peer_id.to_string();
                            let target_short = target_sender_peer_id.short_hex();
                            if let Some(model) = ui
                                .get_messages()
                                .as_any()
                                .downcast_ref::<VecModel<ChatMessageItem>>()
                            {
                                for i in 0..model.row_count() {
                                    if let Some(mut row) = model.row_data(i)
                                        && row.wire_id.as_str() == wire_str
                                        && row_matches_sender(&row, &target_full, &target_short)
                                    {
                                        row.is_pinned = pinned;
                                        model.set_row_data(i, row);
                                        break;
                                    }
                                }
                            }
                            let (st, sn) = match &scope {
                                ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                    ("channel", ch.as_str())
                                }
                                ChatScope::Private => ("private", short.as_str()),
                            };
                            refresh_pinned_banner(&ui, &hist_ui, st, sn);
                        }
                    }
                    NetEvent::PollCreated {
                        from_peer,
                        from_nick,
                        scope,
                        wire_msg_id,
                        poll_id,
                        timestamp_unix_ms,
                        ..
                    } => {
                        let short = from_peer.short_hex();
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
                        if is_viewing {
                            let settings = ui.get_settings();
                            let ts_str = if settings.show_timestamps {
                                format_ts_from_ms(timestamp_unix_ms, settings.short_timestamps)
                            } else {
                                String::new()
                            };
                            let (av_img, has_av) =
                                resolve_sender_avatar(&ui, Some(&prof_dir_ui), &short, false);
                            let mut item = build_chat_item(
                                0,
                                persisted_db_id,
                                &wire_msg_id.to_string(),
                                &short,
                                &from_peer.to_string(),
                                &from_nick,
                                ts_str,
                                &encode_poll_body(&poll_id),
                                false,
                                false,
                                false,
                                av_img,
                                has_av,
                                "",
                            );
                            if let Ok(Some(poll_rec)) = hist_ui.load_poll(&poll_id, &local_short_ui)
                            {
                                apply_poll_to_item(&mut item, &poll_rec);
                            }
                            push_chat_item(&ui, item);
                        } else {
                            increment_tab_unread(&ui, &tab_id, tab_kind);
                        }
                    }
                    NetEvent::PollVoted { poll_id, .. } => {
                        refresh_poll_in_ui(&ui, &hist_ui, &poll_id, &local_short_ui);
                    }
                    NetEvent::DropzoneOffered {
                        from_peer,
                        from_nick,
                        item_id,
                        name,
                        size_bytes,
                        is_clipboard: _,
                    } => {
                        let short = from_peer.short_hex();
                        if let Some(model) = ui
                            .get_dropzone_items()
                            .as_any()
                            .downcast_ref::<VecModel<DropzoneItem>>()
                        {
                            let mut updated = false;
                            let entry = DropzoneItem {
                                item_id: item_id.clone().into(),
                                owner_id: short.clone().into(),
                                owner_nick: from_nick.into(),
                                file_name: name.into(),
                                size_text: format_bytes_human(size_bytes).into(),
                                is_own: false,
                                is_folder: false,
                            };
                            for i in 0..model.row_count() {
                                if let Some(row) = model.row_data(i)
                                    && row.item_id.as_str() == item_id
                                    && row.owner_id.as_str() == short
                                {
                                    model.set_row_data(i, entry.clone());
                                    updated = true;
                                    break;
                                }
                            }
                            if !updated {
                                model.push(entry);
                            }
                        }
                    }
                    NetEvent::DropzoneRemoved { from_peer, item_id } => {
                        let short = from_peer.short_hex();
                        if let Some(model) = ui
                            .get_dropzone_items()
                            .as_any()
                            .downcast_ref::<VecModel<DropzoneItem>>()
                        {
                            for i in 0..model.row_count() {
                                if let Some(row) = model.row_data(i)
                                    && row.item_id.as_str() == item_id
                                    && row.owner_id.as_str() == short
                                {
                                    model.remove(i);
                                    break;
                                }
                            }
                        }
                    }
                    NetEvent::DropzoneRequested { from_peer, item_id } => {
                        if let Some(path) = dz_paths_ui
                            .lock()
                            .ok()
                            .and_then(|g| g.get(&item_id).cloned())
                        {
                            let hc = p2p_ui.clone();
                            tokio::spawn(async move {
                                let _ = hc
                                    .send_command(NetCommand::OfferFiles {
                                        target_peer: from_peer,
                                        scope: ChatScope::Private,
                                        paths: vec![path],
                                    })
                                    .await;
                            });
                        }
                    }
                    NetEvent::DropzoneClipboardReceived {
                        from_nick,
                        text,
                        is_trusted,
                        ..
                    } => {
                        let clip_enabled = cfg_ui
                            .lock()
                            .map(|c| c.transfers.enable_shared_clipboard)
                            .unwrap_or(false);
                        if is_trusted && clip_enabled {
                            ui.set_shared_clipboard_text(text.into());
                            ui.set_shared_clipboard_sender(from_nick.into());
                        }
                    }
                    NetEvent::VoiceSignaled {
                        from_peer,
                        from_nick,
                        scope,
                        call_id,
                        signal,
                    } => {
                        let short = from_peer.short_hex();
                        match signal {
                            VoiceSignalKind::Offer => {
                                let cur_state = voice_ui.lock().map(|v| v.state).unwrap_or(0);
                                if cur_state == 0 {
                                    if let Ok(mut vs) = voice_ui.lock() {
                                        vs.state = 2;
                                        vs.call_id = call_id;
                                        vs.target_peer = Some(from_peer);
                                        vs.target_short = short;
                                        vs.target_nick = from_nick.clone();
                                        vs.scope = Some(scope);
                                        vs.started_at = None;
                                        vs.seq = 0;
                                    }
                                    ui.set_voice_call_state(2);
                                    ui.set_voice_call_peer_nick(from_nick.into());
                                    ui.set_voice_call_timer("0:00".into());
                                    ui.set_voice_peer_speaking(false);
                                    let _ = ui.show();
                                    ui.window().set_minimized(false);
                                } else {
                                    let hc = p2p_ui.clone();
                                    tokio::spawn(async move {
                                        let _ = hc
                                            .send_command(NetCommand::SendVoiceSignal {
                                                target_peer: Some(from_peer),
                                                scope,
                                                call_id,
                                                signal: VoiceSignalKind::Reject,
                                            })
                                            .await;
                                    });
                                }
                            }
                            VoiceSignalKind::Accept => {
                                let accepted = voice_ui
                                    .lock()
                                    .map(|mut vs| {
                                        if vs.state == 1
                                            && vs.call_id == call_id
                                            && vs.target_peer == Some(from_peer)
                                        {
                                            vs.state = 3;
                                            vs.started_at = Some(Instant::now());
                                            vs.seq = 0;
                                            true
                                        } else {
                                            false
                                        }
                                    })
                                    .unwrap_or(false);
                                if accepted {
                                    ringtone_ui.stop();
                                    let hc_auth = p2p_ui.clone();
                                    tokio::spawn(async move {
                                        let _ = hc_auth
                                            .send_command(NetCommand::SetAuthorizedVoiceCall(Some(
                                                (from_peer, call_id),
                                            )))
                                            .await;
                                    });
                                    if let Ok(mut guard) = live_voice_ui.lock()
                                        && guard.is_none()
                                    {
                                        *guard = Some(LiveVoicePlayback::new());
                                    }
                                    ui.set_voice_call_state(3);
                                    ui.set_voice_call_timer("0:00".into());
                                    let voice_mic = voice_ui.clone();
                                    let h_mic = p2p_ui.clone();
                                    let rt_mic = rt_ui.clone();
                                    let mic_capture = LiveMicCapture::start(move |pcm| {
                                        let seq = if let Ok(mut vs) = voice_mic.lock() {
                                            if vs.state != 3
                                                || vs.call_id != call_id
                                                || vs.muted
                                                || (vs.ptt_mode && !vs.ptt_held)
                                            {
                                                return;
                                            }
                                            vs.seq = vs.seq.wrapping_add(1);
                                            vs.seq
                                        } else {
                                            return;
                                        };
                                        let hc = h_mic.clone();
                                        rt_mic.spawn(async move {
                                            let _ = hc
                                                .send_command(NetCommand::SendVoiceFrame {
                                                    target_peer: Some(from_peer),
                                                    call_id,
                                                    seq,
                                                    pcm_i16_le: pcm,
                                                })
                                                .await;
                                        });
                                    });
                                    if let Ok(cap) = mic_capture
                                        && let Ok(mut vs) = voice_ui.lock()
                                    {
                                        vs.mic = Some(cap);
                                    }
                                }
                            }
                            VoiceSignalKind::Reject | VoiceSignalKind::Hangup => {
                                let (ended, prev_st, t_short, t_nick, c_scope) = voice_ui
                                    .lock()
                                    .map(|mut vs| {
                                        if vs.state != 0
                                            && vs.call_id == call_id
                                            && vs.target_peer == Some(from_peer)
                                        {
                                            let st = vs.state;
                                            let sh = vs.target_short.clone();
                                            let nk = vs.target_nick.clone();
                                            let sc = vs.scope.clone();
                                            vs.mic = None;
                                            *vs = VoiceCallSession {
                                                muted: vs.muted,
                                                ptt_mode: vs.ptt_mode,
                                                ..VoiceCallSession::default()
                                            };
                                            (true, st, sh, nk, sc)
                                        } else {
                                            (false, 0, String::new(), String::new(), None)
                                        }
                                    })
                                    .unwrap_or((false, 0, String::new(), String::new(), None));
                                if ended {
                                    ringtone_ui.stop();
                                    if let Ok(mut guard) = live_voice_ui.lock() {
                                        *guard = None;
                                    }
                                    let hc_clear = p2p_ui.clone();
                                    tokio::spawn(async move {
                                        let _ = hc_clear
                                            .send_command(NetCommand::SetAuthorizedVoiceCall(None))
                                            .await;
                                    });
                                    ui.set_voice_call_state(0);
                                    ui.set_voice_call_peer_nick("".into());
                                    ui.set_voice_call_timer("0:00".into());
                                    ui.set_voice_peer_speaking(false);
                                    ui.set_voice_call_ptt_held(false);

                                    if prev_st == 2 && !t_short.is_empty() {
                                        let miss_txt =
                                            format!("Llamada de voz perdida de {t_nick}");
                                        let (sc_type, sc_name) = match c_scope {
                                            Some(ChatScope::Channel(ref ch)) => {
                                                ("channel", ch.as_str())
                                            }
                                            _ => ("private", t_short.as_str()),
                                        };
                                        let _ = hist_ui.insert_message(&StoredMessage {
                                            id: 0,
                                            scope_type: sc_type.to_string(),
                                            scope_name: sc_name.to_string(),
                                            sender_peer_id: t_short.clone(),
                                            sender_peer_full: String::new(),
                                            sender_nick: t_nick.clone(),
                                            body: miss_txt.clone(),
                                            is_system: true,
                                            timestamp_unix_ms: now_unix_ms(),
                                            wire_msg_id: 0,
                                            is_edited: false,
                                            is_deleted: false,
                                            is_pinned: false,
                                            is_starred: false,
                                            delivery_status: DELIVERY_SENT,
                                        });
                                        if (sc_type == "private"
                                            && ui.get_private_target_id().as_str() == sc_name)
                                            || (sc_type == "channel"
                                                && ui.get_active_channel().as_str() == sc_name)
                                        {
                                            system_chat(&ui, "Sistema", miss_txt);
                                        }
                                    } else if prev_st == 1 && !t_short.is_empty() {
                                        let canc_txt = format!("Llamada rechazada por {t_nick}");
                                        let (sc_type, sc_name) = match c_scope {
                                            Some(ChatScope::Channel(ref ch)) => {
                                                ("channel", ch.as_str())
                                            }
                                            _ => ("private", t_short.as_str()),
                                        };
                                        let _ = hist_ui.insert_message(&StoredMessage {
                                            id: 0,
                                            scope_type: sc_type.to_string(),
                                            scope_name: sc_name.to_string(),
                                            sender_peer_id: "system".to_string(),
                                            sender_peer_full: String::new(),
                                            sender_nick: "Sistema".to_string(),
                                            body: canc_txt.clone(),
                                            is_system: true,
                                            timestamp_unix_ms: now_unix_ms(),
                                            wire_msg_id: 0,
                                            is_edited: false,
                                            is_deleted: false,
                                            is_pinned: false,
                                            is_starred: false,
                                            delivery_status: DELIVERY_SENT,
                                        });
                                        if (sc_type == "private"
                                            && ui.get_private_target_id().as_str() == sc_name)
                                            || (sc_type == "channel"
                                                && ui.get_active_channel().as_str() == sc_name)
                                        {
                                            system_chat(&ui, "Sistema", canc_txt);
                                        }
                                    }
                                }
                            }
                            VoiceSignalKind::Speaking(sp) => {
                                if let Ok(mut vs) = voice_ui.lock()
                                    && vs.state == 3
                                    && vs.call_id == call_id
                                    && vs.target_peer == Some(from_peer)
                                {
                                    vs.peer_speaking_until = if sp {
                                        Some(Instant::now() + Duration::from_millis(600))
                                    } else {
                                        None
                                    };
                                    ui.set_voice_peer_speaking(sp);
                                }
                            }
                        }
                    }
                    NetEvent::VoiceFrameReceived {
                        from_peer,
                        call_id,
                        ..
                    } => {
                        if let Ok(vs) = voice_ui.lock()
                            && vs.state == 3
                            && vs.call_id == call_id
                            && vs.target_peer == Some(from_peer)
                        {
                            ui.set_voice_peer_speaking(true);
                        }
                    }
                    NetEvent::RemoteControlReceived {
                        from_peer,
                        from_nick,
                        payload,
                    } => {
                        let short = from_peer.short_hex();
                        match payload {
                            RemoteControlPayload::Request {
                                session_id,
                                kind,
                                viewer_caps,
                            } => {
                                let (enabled, blocked) = cfg_ui
                                    .lock()
                                    .map(|c| {
                                        (
                                            c.remote.enabled,
                                            c.remote.is_peer_blocked(&from_peer.to_string())
                                                || c.remote.is_peer_blocked(&short),
                                        )
                                    })
                                    .unwrap_or((false, false));
                                let res = remote_ui.lock().ok().map(|mut rs| {
                                    let r = rs.ctrl.receive_incoming(
                                        enabled,
                                        blocked,
                                        session_id,
                                        &short,
                                        &from_nick,
                                        kind,
                                        Instant::now(),
                                    );
                                    if r.is_ok() {
                                        rs.active_peer_id = Some(from_peer);
                                        if kind == RemoteRequestKind::AskToView {
                                            rs.pending_viewer_caps = viewer_caps;
                                        }
                                    }
                                    r
                                });
                                match res {
                                    Some(Ok(())) => {
                                        let prompt = match kind {
                                            RemoteRequestKind::AskToView => {
                                                format!(
                                                    "{from_nick} pide ver tu pantalla en modo \
                                                     Solo ver."
                                                )
                                            }
                                            RemoteRequestKind::OfferToShare => {
                                                format!(
                                                    "{from_nick} ofrece compartir su pantalla \
                                                     contigo."
                                                )
                                            }
                                        };
                                        ui.set_remote_consent_initials(
                                            avatar_initials(&from_nick).into(),
                                        );
                                        ui.set_remote_consent_peer(from_nick.into());
                                        ui.set_remote_consent_text(prompt.into());
                                        ui.set_remote_consent_secs(45);
                                        ui.set_remote_consent_visible(true);
                                        if let Ok(cfg) = cfg_ui.lock() {
                                            let muted_by_dnd =
                                                cfg.notifications.respect_windows_dnd && is_dnd;
                                            if !muted_by_dnd {
                                                play_sound_for_event(
                                                    &cfg.notifications,
                                                    SoundEvent::RemoteRequest,
                                                );
                                            }
                                        }
                                    }
                                    Some(Err(reason)) => {
                                        let hc = p2p_ui.clone();
                                        rt_ui.spawn(async move {
                                            let _ = hc
                                                .send_command(NetCommand::SendRemoteControl {
                                                    target_peer: from_peer,
                                                    payload: RemoteControlPayload::Reject {
                                                        session_id,
                                                        reason,
                                                    },
                                                })
                                                .await;
                                        });
                                    }
                                    None => {}
                                }
                            }
                            RemoteControlPayload::Accept {
                                session_id,
                                viewer_caps,
                            } => {
                                enum AcceptAction {
                                    Ignore,
                                    PickSource,
                                    WaitForStream,
                                }
                                let action = if let Ok(mut rs) = remote_ui.lock() {
                                    if rs.active_peer_id == Some(from_peer)
                                        && let RemoteSessionState::RequestingOutgoing {
                                            session_id: active_sid,
                                            kind,
                                            ..
                                        } = *rs.ctrl.state()
                                        && active_sid == session_id
                                    {
                                        match kind {
                                            RemoteRequestKind::OfferToShare => {
                                                if rs
                                                    .ctrl
                                                    .enter_selecting_source_on_accept(session_id)
                                                    .is_ok()
                                                {
                                                    rs.pending_viewer_caps = Some(viewer_caps);
                                                    AcceptAction::PickSource
                                                } else {
                                                    AcceptAction::Ignore
                                                }
                                            }
                                            RemoteRequestKind::AskToView => {
                                                rs.pending_viewer_caps = Some(viewer_caps);
                                                AcceptAction::WaitForStream
                                            }
                                        }
                                    } else {
                                        AcceptAction::Ignore
                                    }
                                } else {
                                    AcceptAction::Ignore
                                };
                                match action {
                                    AcceptAction::PickSource => {
                                        let sources = build_remote_sources_cache();
                                        if let Ok(mut rs) = remote_ui.lock() {
                                            rs.sources_cache = sources.clone();
                                        }
                                        sync_remote_sources_to_ui(&ui, &sources);
                                        ui.set_remote_picker_peer(from_nick.into());
                                        ui.set_remote_picker_visible(true);
                                    }
                                    AcceptAction::WaitForStream => {
                                        system_chat(
                                            &ui,
                                            "Asistencia remota",
                                            format!(
                                                "{from_nick} aceptó la solicitud. Esperando imagen..."
                                            ),
                                        );
                                    }
                                    AcceptAction::Ignore => {}
                                }
                            }
                            RemoteControlPayload::Reject { session_id, reason } => {
                                let matched = remote_ui
                                    .lock()
                                    .ok()
                                    .map(|mut rs| {
                                        if remote_matches_peer_and_session(
                                            &rs, from_peer, session_id,
                                        ) {
                                            let _ = rs
                                                .ctrl
                                                .stop(RemoteStopReason::Rejected, Instant::now());
                                            true
                                        } else {
                                            false
                                        }
                                    })
                                    .unwrap_or(false);
                                if matched {
                                    clear_remote_ui_and_hide(&ui, &remote_ui);
                                    let hc_auth = p2p_ui.clone();
                                    rt_ui.spawn(async move {
                                        let _ = hc_auth
                                            .send_command(NetCommand::SetAuthorizedRemoteInput(
                                                None,
                                            ))
                                            .await;
                                        let _ = hc_auth
                                            .send_command(NetCommand::SetAuthorizedRemoteSession(
                                                None,
                                            ))
                                            .await;
                                    });
                                    system_chat(
                                        &ui,
                                        "Asistencia remota",
                                        format!("{from_nick} rechazó la solicitud: {reason}"),
                                    );
                                }
                            }
                            RemoteControlPayload::Cancel { session_id }
                            | RemoteControlPayload::Stop { session_id, .. } => {
                                let matched = remote_ui
                                    .lock()
                                    .map(|rs| {
                                        remote_matches_peer_and_session(&rs, from_peer, session_id)
                                    })
                                    .unwrap_or(false);
                                if matched {
                                    stop_remote_session_clean(
                                        &ui,
                                        &remote_ui,
                                        &p2p_ui,
                                        &rt_ui,
                                        RemoteStopReason::PeerStopped(from_nick.clone()),
                                        false,
                                    );
                                }
                            }
                            RemoteControlPayload::Start {
                                session_id,
                                negotiated,
                                source,
                                ..
                            } => {
                                let (show_stats, def_q) = cfg_ui
                                    .lock()
                                    .map(|c| {
                                        (
                                            c.remote.show_stats_by_default,
                                            c.remote.default_quality.to_index(),
                                        )
                                    })
                                    .unwrap_or((false, 0));
                                let summary = negotiated.summary_label();
                                let ok = remote_ui
                                    .lock()
                                    .ok()
                                    .map(|mut rs| {
                                        if rs.active_peer_id != Some(from_peer) {
                                            return false;
                                        }
                                        let r = rs.ctrl.start_viewing(
                                            session_id,
                                            source.name.clone(),
                                            summary.clone(),
                                            Instant::now(),
                                        );
                                        if r.is_ok() {
                                            rs.active_peer_id = Some(from_peer);
                                            rs.last_codec = negotiated.codec;
                                            rs.last_enc_hw = negotiated.encode_hw;
                                            rs.last_dec_hw = negotiated.decode_hw;
                                            rs.last_codec_summary = summary.clone();
                                            rs.fps_window_start = Instant::now();
                                            rs.fps_window_frames = 0;
                                            rs.expected_seq = 0;
                                            rs.rx_frames = 0;
                                            rs.rx_keyframes = 0;
                                            rs.decoded_frames = 0;
                                            rs.decode_none = 0;
                                            rs.decode_errors = 0;
                                            rs.decode_ms_ema = 0.0;
                                            rs.decode_warmup_frames = 0;
                                            rs.decode_queue.clear();
                                            rs.last_diag_error.clear();
                                            rs.first_frame_watchdog =
                                                Some(FirstFrameWatchdog::new(Instant::now()));
                                            rs.decoded_slot = StaleFrameSlot::default();
                                            if let Ok(mut dec) = rs.decoder.lock() {
                                                *dec = Some(RemoteDecoderPipeline::new(
                                                    negotiated.codec,
                                                    negotiated.decode_hw,
                                                    negotiated.target_width,
                                                    negotiated.target_height,
                                                ));
                                            }
                                            rs.last_frame_w = negotiated.target_width;
                                            rs.last_frame_h = negotiated.target_height;
                                            rs.clipboard_tracker.reset();
                                            rs.input_coalescer.clear();
                                            rs.clipboard_auto_sync = false;
                                            rs.control_pending = false;
                                            rs.viewer_quality = RemoteQuality::from_index(def_q);
                                            rs.viewer_monitor_count = 0;
                                            rs.viewer_monitor_idx = 0;
                                            rs.viewer_detached = false;
                                            if let Some(store) = rs.audit_store.clone() {
                                                let entry = RemoteAuditEntry {
                                                    id: 0,
                                                    session_id,
                                                    peer_id_full: from_peer.to_string(),
                                                    peer_short_id: from_peer.short_hex(),
                                                    peer_nick: from_nick.clone(),
                                                    role: "viewer".to_string(),
                                                    access_level:
                                                        RemoteControlPermissions::view_only()
                                                            .access_code()
                                                            .to_string(),
                                                    allow_input: false,
                                                    allow_clipboard: false,
                                                    started_at_ms: now_unix_ms(),
                                                    ended_at_ms: None,
                                                    duration_secs: 0,
                                                    stop_reason: String::new(),
                                                };
                                                match store.record_remote_session_start(&entry) {
                                                    Ok(row_id) if row_id > 0 => {
                                                        rs.active_audit_row_id = Some(row_id);
                                                    }
                                                    Ok(_) => {}
                                                    Err(err) => {
                                                        warn!(
                                                            error = %err,
                                                            "No se pudo registrar inicio de sesión remota"
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                        r.is_ok()
                                    })
                                    .unwrap_or(false);
                                if ok {
                                    if let Some(store) = remote_ui
                                        .lock()
                                        .ok()
                                        .and_then(|rs| rs.audit_store.clone())
                                    {
                                        sync_remote_audit_to_ui(&ui, &store);
                                    }
                                    let hc_auth = p2p_ui.clone();
                                    rt_ui.spawn(async move {
                                        let _ = hc_auth
                                            .send_command(NetCommand::SetAuthorizedRemoteSession(
                                                Some((from_peer, session_id)),
                                            ))
                                            .await;
                                    });
                                    info!(
                                        session_id,
                                        codec = %negotiated.codec.label(),
                                        enc_hw = negotiated.encode_hw,
                                        dec_hw = negotiated.decode_hw,
                                        width = negotiated.target_width,
                                        height = negotiated.target_height,
                                        fps = negotiated.target_fps,
                                        "Visor remoto iniciado (solo ver)"
                                    );
                                    set_remote_stop_hotkey_active(true);
                                    ui.set_remote_active(true);
                                    ui.set_remote_is_viewing(true);
                                    ui.set_remote_viewer_detached(false);
                                    ui.set_remote_viewer_title(
                                        format!("Viendo a {from_nick} · {}", source.name).into(),
                                    );
                                    ui.set_remote_viewer_status(
                                        "Conectado en modo Solo ver. Esperando imagen...".into(),
                                    );
                                    ui.set_remote_viewer_show_stats(show_stats);
                                    ui.set_remote_viewer_quality_index(def_q);
                                    ui.set_remote_control_active(false);
                                    ui.set_remote_control_pending(false);
                                    ui.set_remote_clipboard_allowed(false);
                                    ui.set_remote_clipboard_auto_sync(false);
                                    ui.set_remote_input_captured(false);
                                    ui.set_remote_multi_monitor(false);
                                    ui.set_remote_control_banner("".into());
                                    system_chat(
                                        &ui,
                                        "Asistencia remota",
                                        format!(
                                            "Viendo la pantalla de {from_nick} (Solo ver · \
                                             {summary})."
                                        ),
                                    );
                                }
                            }
                            RemoteControlPayload::QualityUpdate {
                                session_id,
                                quality,
                            } => {
                                if let Ok(rs) = remote_ui.lock()
                                    && rs.active_peer_id == Some(from_peer)
                                    && matches!(
                                        rs.ctrl.state(),
                                        RemoteSessionState::ActiveSharing { session_id: sid, .. }
                                            if *sid == session_id
                                    )
                                {
                                    rs.capture_quality
                                        .store(quality.to_index().max(0) as u8, Ordering::Relaxed);
                                }
                            }
                            RemoteControlPayload::KeyframeRequest { session_id } => {
                                if let Ok(rs) = remote_ui.lock()
                                    && rs.active_peer_id == Some(from_peer)
                                    && matches!(
                                        rs.ctrl.state(),
                                        RemoteSessionState::ActiveSharing { session_id: sid, .. }
                                            if *sid == session_id
                                    )
                                {
                                    rs.force_keyframe.store(true, Ordering::Release);
                                }
                            }
                            RemoteControlPayload::Notice {
                                session_id,
                                message,
                            } => {
                                let vw_opt = remote_ui.lock().ok().and_then(|rs| {
                                    if remote_matches_peer_and_session(&rs, from_peer, session_id) {
                                        Some(rs.viewer_weak.clone())
                                    } else {
                                        None
                                    }
                                });
                                if let Some(vw) = vw_opt {
                                    ui.set_remote_viewer_status(message.clone().into());
                                    if let Some(w) = vw.and_then(|x| x.upgrade()) {
                                        w.set_status_text(message.into());
                                    }
                                }
                            }
                            RemoteControlPayload::CodecSwitch {
                                session_id,
                                negotiated,
                                notice,
                            } => {
                                let (is_sharer, is_viewer, vw) =
                                    if let Ok(mut rs) = remote_ui.lock() {
                                        if rs.active_peer_id != Some(from_peer) {
                                            (false, false, None)
                                        } else {
                                            match rs.ctrl.state() {
                                                RemoteSessionState::ActiveSharing {
                                                    session_id: sid,
                                                    ..
                                                } if *sid == session_id => {
                                                    rs.force_h264_sw.store(true, Ordering::Release);
                                                    rs.last_diag_error = notice.clone();
                                                    (true, false, None)
                                                }
                                                RemoteSessionState::ActiveViewing {
                                                    session_id: sid,
                                                    ..
                                                } if *sid == session_id => {
                                                    rs.last_codec = negotiated.codec;
                                                    rs.last_enc_hw = negotiated.encode_hw;
                                                    rs.last_dec_hw = negotiated.decode_hw;
                                                    rs.last_codec_summary =
                                                        negotiated.summary_label();
                                                    rs.last_diag_error = notice.clone();
                                                    rs.expected_seq = 0;
                                                    rs.rx_frames = 0;
                                                    rs.rx_keyframes = 0;
                                                    rs.decoded_frames = 0;
                                                    rs.decode_none = 0;
                                                    rs.decode_errors = 0;
                                                    rs.drops = RemoteDropStats::default();
                                                    rs.decode_ms_ema = 0.0;
                                                    rs.decode_warmup_frames = 0;
                                                    rs.decoded_slot = StaleFrameSlot::default();
                                                    rs.decode_queue.clear();
                                                    if let Ok(mut dec) = rs.decoder.lock() {
                                                        *dec = Some(RemoteDecoderPipeline::new(
                                                            negotiated.codec,
                                                            negotiated.decode_hw,
                                                            negotiated.target_width,
                                                            negotiated.target_height,
                                                        ));
                                                    }
                                                    (false, true, rs.viewer_weak.clone())
                                                }
                                                _ => (false, false, None),
                                            }
                                        }
                                    } else {
                                        (false, false, None)
                                    };
                                if is_sharer || is_viewer {
                                    warn!(
                                        session_id,
                                        is_sharer,
                                        is_viewer,
                                        codec = %negotiated.codec.label(),
                                        enc_hw = negotiated.encode_hw,
                                        dec_hw = negotiated.decode_hw,
                                        notice = %notice,
                                        "Aplicado cambio de códec remoto"
                                    );
                                    if is_viewer {
                                        ui.set_remote_viewer_status(notice.clone().into());
                                        if let Some(w) = vw.and_then(|x| x.upgrade()) {
                                            w.set_status_text(notice.clone().into());
                                        }
                                    }
                                    system_chat(&ui, "Asistencia remota", notice);
                                }
                            }
                            RemoteControlPayload::SourceChanged { session_id, source } => {
                                let updated = remote_ui.lock().ok().and_then(|mut rs| {
                                    if !remote_matches_peer_and_session(&rs, from_peer, session_id) {
                                        return None;
                                    }
                                    rs.ctrl.switch_active_source(session_id, source.clone()).ok()?;
                                    rs.last_frame_w = source.width;
                                    rs.last_frame_h = source.height;
                                    rs.expected_seq = 0;
                                    rs.decoded_slot = StaleFrameSlot::default();
                                    rs.decode_queue.clear();
                                    if let Some(idx_str) = source.id.strip_prefix("mon:")
                                        && let Ok(idx) = idx_str.parse::<usize>()
                                    {
                                        rs.viewer_monitor_idx = idx;
                                    }
                                    let q_dec = rs.viewer_quality;
                                    let dummy_neg = NegotiatedCodec {
                                        codec: rs.last_codec,
                                        encode_hw: rs.last_enc_hw,
                                        decode_hw: rs.last_dec_hw,
                                        target_width: source.width.max(320),
                                        target_height: source.height.max(240),
                                        target_fps: if rs.last_dec_hw { 60 } else { 30 },
                                        bitrate_kbps: 4_000,
                                        fallback_notice: None,
                                    };
                                    let (dw, dh, _, _) = q_dec.profile_limits_for_source(
                                        &dummy_neg,
                                        source.width,
                                        source.height,
                                    );
                                    if let Ok(mut dec) = rs.decoder.lock() {
                                        *dec = Some(RemoteDecoderPipeline::new(
                                            rs.last_codec,
                                            rs.last_dec_hw,
                                            dw,
                                            dh,
                                        ));
                                    }
                                    Some((source.name, rs.viewer_weak.clone()))
                                });
                                if let Some((sname, vw)) = updated {
                                    let title = format!("Viendo a {from_nick} · {sname}");
                                    let status = format!("Monitor cambiado a {sname}");
                                    ui.set_remote_viewer_title(title.clone().into());
                                    ui.set_remote_viewer_status(status.clone().into());
                                    if let Some(w) = vw.and_then(|x| x.upgrade()) {
                                        w.set_viewer_title(title.into());
                                        w.set_status_text(status.into());
                                    }
                                }
                            }
                            RemoteControlPayload::Feedback {
                                session_id,
                                decoded_fps,
                                decode_ms_avg,
                                queue_len,
                                dropped_total,
                                rtt_ms,
                            } => {
                                if let Ok(mut rs) = remote_ui.lock()
                                    && rs.active_peer_id == Some(from_peer)
                                    && matches!(
                                        rs.ctrl.state(),
                                        RemoteSessionState::ActiveSharing {
                                            session_id: sid,
                                            ..
                                        } if *sid == session_id
                                    )
                                {
                                    let prev_level = rs.adaptive.level();
                                    let is_hw = rs.last_enc_hw && rs.last_dec_hw;
                                    rs.adaptive.apply_feedback(
                                        AdaptiveFeedback {
                                            is_hw_pair: is_hw,
                                            decoded_fps,
                                            decode_ms_avg_tenths: decode_ms_avg,
                                            queue_len,
                                            dropped_total,
                                            rtt_ms,
                                        },
                                        Instant::now(),
                                    );
                                    let next_level = rs.adaptive.level();
                                    if next_level != prev_level {
                                        info!(
                                            session_id,
                                            prev_level,
                                            next_level,
                                            is_hw,
                                            decoded_fps,
                                            decode_ms_avg,
                                            queue_len,
                                            dropped_total,
                                            rtt_ms,
                                            "Ajuste adaptativo de vídeo remoto"
                                        );
                                    }
                                }
                            }
                            RemoteControlPayload::ControlRequest {
                                session_id,
                                want_clipboard,
                            } => {
                                let res = remote_ui.lock().ok().map(|mut rs| {
                                    if !remote_matches_peer_and_session(&rs, from_peer, session_id)
                                    {
                                        return Err(
                                            "La solicitud de control no coincide con la sesión activa."
                                                .to_string(),
                                        );
                                    }
                                    rs.ctrl.receive_control_request(
                                        session_id,
                                        want_clipboard,
                                        Instant::now(),
                                    )
                                });
                                match res {
                                    Some(Ok(pnick)) => {
                                        ui.set_remote_control_consent_initials(
                                            avatar_initials(&pnick).into(),
                                        );
                                        ui.set_remote_control_consent_peer(pnick.into());
                                        ui.set_remote_control_consent_secs(45);
                                        // El portapapeles siempre inicia desmarcado por seguridad.
                                        ui.set_remote_control_allow_clipboard(false);
                                        ui.set_remote_control_consent_visible(true);
                                    }
                                    Some(Err(reason)) => {
                                        let hc = p2p_ui.clone();
                                        rt_ui.spawn(async move {
                                            let _ = hc
                                                .send_command(NetCommand::SendRemoteControl {
                                                    target_peer: from_peer,
                                                    payload: RemoteControlPayload::ControlRevoke {
                                                        session_id,
                                                        reason,
                                                    },
                                                })
                                                .await;
                                        });
                                    }
                                    None => {}
                                }
                            }
                            RemoteControlPayload::ControlGrant {
                                session_id,
                                allow_input,
                                allow_clipboard,
                            } => {
                                let perms = RemoteControlPermissions {
                                    allow_input,
                                    allow_clipboard,
                                };
                                let applied = remote_ui.lock().ok().and_then(|mut rs| {
                                    if !remote_matches_peer_and_session(&rs, from_peer, session_id)
                                    {
                                        return None;
                                    }
                                    match rs.ctrl.apply_control_grant_on_viewer(session_id, perms) {
                                        Ok(gperms) => {
                                            if let (Some(row_id), Some(store)) =
                                                (rs.active_audit_row_id, rs.audit_store.clone())
                                                && let Err(err) = store
                                                    .update_remote_session_permissions(
                                                        row_id,
                                                        gperms.access_code(),
                                                        gperms.allow_input,
                                                        gperms.allow_clipboard,
                                                    )
                                            {
                                                warn!(
                                                    error = %err,
                                                    "No se pudo actualizar auditoría remota en el visor"
                                                );
                                            }
                                            Some(Ok((gperms, rs.audit_store.clone())))
                                        }
                                        Err(e) => Some(Err(e)),
                                    }
                                });
                                match applied {
                                    Some(Ok((gperms, store_opt))) => {
                                        let vw = remote_ui.lock().ok().and_then(|mut rs| {
                                            rs.control_pending = false;
                                            rs.clipboard_tracker.reset();
                                            rs.clipboard_auto_sync = false;
                                            rs.viewer_weak.clone()
                                        });
                                        ui.set_remote_control_active(gperms.allow_input);
                                        ui.set_remote_control_pending(false);
                                        ui.set_remote_clipboard_allowed(gperms.allow_clipboard);
                                        ui.set_remote_clipboard_auto_sync(false);
                                        if let Some(w) = vw.and_then(|x| x.upgrade()) {
                                            w.set_control_active(gperms.allow_input);
                                            w.set_control_pending(false);
                                            w.set_clipboard_allowed(gperms.allow_clipboard);
                                            w.set_clipboard_auto_sync(false);
                                        }
                                        if let Some(store) = store_opt {
                                            sync_remote_audit_to_ui(&ui, &store);
                                        }
                                        system_chat(
                                            &ui,
                                            "Asistencia remota",
                                            format!(
                                                "{from_nick} concedió control remoto ({}).",
                                                gperms.summary_label()
                                            ),
                                        );
                                    }
                                    Some(Err(err)) => {
                                        warn!(
                                            session_id,
                                            error = %err,
                                            "ControlGrant ignorado por estado inválido"
                                        );
                                    }
                                    None => {}
                                }
                            }
                            RemoteControlPayload::ControlRevoke { session_id, reason } => {
                                let (revoked, vw, pw) = remote_ui
                                    .lock()
                                    .ok()
                                    .map(|mut rs| {
                                        if remote_matches_peer_and_session(
                                            &rs, from_peer, session_id,
                                        ) {
                                            rs.input_injector.release_all_pressed();
                                            rs.input_injector.clear_elevation_state();
                                            rs.clipboard_tracker.reset();
                                            rs.input_coalescer.clear();
                                            rs.clipboard_auto_sync = false;
                                            rs.control_pending = false;
                                            let r = rs.ctrl.revoke_control(session_id).is_some();
                                            (r, rs.viewer_weak.clone(), rs.pill_weak.clone())
                                        } else {
                                            (false, None, None)
                                        }
                                    })
                                    .unwrap_or((false, None, None));
                                if revoked {
                                    let hc_in = p2p_ui.clone();
                                    rt_ui.spawn(async move {
                                        let _ = hc_in
                                            .send_command(NetCommand::SetAuthorizedRemoteInput(
                                                None,
                                            ))
                                            .await;
                                    });
                                    set_remote_control_brake_hotkey_active(false);
                                    ui.set_remote_control_consent_visible(false);
                                    ui.set_remote_control_allow_clipboard(false);
                                    ui.set_remote_control_active(false);
                                    ui.set_remote_control_pending(false);
                                    ui.set_remote_clipboard_allowed(false);
                                    ui.set_remote_clipboard_auto_sync(false);
                                    ui.set_remote_input_captured(false);
                                    ui.set_remote_control_banner("".into());
                                    if let Some(w) = vw.and_then(|x| x.upgrade()) {
                                        w.set_control_active(false);
                                        w.set_control_pending(false);
                                        w.set_clipboard_allowed(false);
                                        w.set_clipboard_auto_sync(false);
                                        w.set_input_captured(false);
                                        w.set_control_banner("".into());
                                    }
                                    if let Some(p) = pw.and_then(|x| x.upgrade()) {
                                        p.set_control_active(false);
                                    }
                                    if ui.get_remote_is_sharing() && ui.get_remote_active() {
                                        let pill_peer = ui.get_remote_share_peer().to_string();
                                        let dur = ui.get_remote_share_duration().to_string();
                                        let pill_dark = match ui.get_settings().theme_index {
                                            2 => true,
                                            1 => false,
                                            _ => is_windows_dark_mode(),
                                        };
                                        update_layered_pill(&pill_peer, &dur, pill_dark, false);
                                    }
                                    system_chat(
                                        &ui,
                                        "Asistencia remota",
                                        format!(
                                            "Control remoto desactivado ({reason}). La vista continúa en Solo ver."
                                        ),
                                    );
                                }
                            }
                            RemoteControlPayload::InputEventBatch {
                                session_id,
                                seq,
                                events,
                            } => {
                                let outcome_info = remote_ui.lock().ok().map(|mut rs| {
                                    if !remote_matches_peer_and_session(&rs, from_peer, session_id)
                                        || rs
                                            .ctrl
                                            .authorize_input_batch(&short, session_id, &events)
                                            .is_err()
                                    {
                                        return (
                                            InputInjectOutcome::RejectedNoConsent,
                                            None,
                                            None,
                                        );
                                    }
                                    if rs.input_injector.is_brake_latched() {
                                        return (
                                            InputInjectOutcome::EmergencyBrakeTriggered,
                                            None,
                                            None,
                                        );
                                    }
                                    let Some(src) = rs.active_share_source.clone() else {
                                        return (
                                            InputInjectOutcome::IgnoredOutOfScope,
                                            None,
                                            None,
                                        );
                                    };
                                    let prev_elev = rs.input_injector.last_elevation_reason();
                                    let allow_input = rs.ctrl.active_permissions().allow_input;
                                    let out = rs.input_injector.apply_authorized_batch(
                                        &src,
                                        allow_input,
                                        &events,
                                        Instant::now(),
                                    );
                                    let new_elev = rs.input_injector.last_elevation_reason();
                                    (out, prev_elev, new_elev)
                                });
                                match outcome_info {
                                    Some((
                                        InputInjectOutcome::EmergencyBrakeTriggered,
                                        _,
                                        _,
                                    )) => {
                                        revoke_remote_control_clean(
                                            &ui,
                                            &remote_ui,
                                            &p2p_ui,
                                            &rt_ui,
                                            "Freno de emergencia Ctrl+Alt+Shift+L",
                                        );
                                    }
                                    Some((
                                        InputInjectOutcome::BlockedElevation(reason),
                                        prev_elev,
                                        _,
                                    )) => {
                                        if prev_elev != Some(reason) {
                                            if let Ok(mut rs) = remote_ui.lock() {
                                                rs.input_injector.release_all_pressed();
                                            }
                                            let _ = p2p_ui.try_send_command(
                                                NetCommand::FlushRemoteInput {
                                                    target_peer: from_peer,
                                                    session_id,
                                                },
                                            );
                                            set_remote_uac_state_both(
                                                &ui,
                                                &remote_ui,
                                                true,
                                                !is_current_process_elevated(),
                                                reason.user_message(),
                                            );
                                            let hc = p2p_ui.clone();
                                            rt_ui.spawn(async move {
                                                let _ = hc
                                                    .send_command(NetCommand::SendRemoteControl {
                                                        target_peer: from_peer,
                                                        payload:
                                                            RemoteControlPayload::ElevationWarning {
                                                                session_id,
                                                                active: true,
                                                                reason,
                                                            },
                                                    })
                                                    .await;
                                            });
                                        }
                                    }
                                    Some((
                                        InputInjectOutcome::Injected(count),
                                        Some(prev_reason),
                                        None,
                                    )) => {
                                        debug!(
                                            session_id,
                                            seq,
                                            count,
                                            "Lote de entrada remota inyectado"
                                        );
                                        set_remote_uac_state_both(
                                            &ui, &remote_ui, false, false, "",
                                        );
                                        let hc = p2p_ui.clone();
                                        rt_ui.spawn(async move {
                                            let _ = hc
                                                .send_command(NetCommand::SendRemoteControl {
                                                    target_peer: from_peer,
                                                    payload:
                                                        RemoteControlPayload::ElevationWarning {
                                                            session_id,
                                                            active: false,
                                                            reason: prev_reason,
                                                        },
                                                })
                                                .await;
                                        });
                                    }
                                    Some((InputInjectOutcome::Injected(count), _, _)) => {
                                        debug!(
                                            session_id,
                                            seq,
                                            count,
                                            "Lote de entrada remota inyectado"
                                        );
                                    }
                                    Some((InputInjectOutcome::RateLimited, _, _)) => {
                                        warn!(
                                            session_id,
                                            seq,
                                            peer = %short,
                                            "Lote de entrada remota limitado por tasa"
                                        );
                                    }
                                    Some((InputInjectOutcome::IgnoredOutOfScope, _, _)) => {
                                        debug!(
                                            session_id,
                                            seq,
                                            "Entrada remota fuera de foco o ámbito de ventana"
                                        );
                                    }
                                    Some((InputInjectOutcome::RejectedNoConsent, _, _)) => {
                                        warn!(
                                            session_id,
                                            seq,
                                            peer = %short,
                                            "Lote de entrada remota rechazado sin permiso activo"
                                        );
                                    }
                                    None => {}
                                }
                            }
                            RemoteControlPayload::ClipboardSync { session_id, text } => {
                                let accepted = remote_ui.lock().ok().and_then(|mut rs| {
                                    if !remote_matches_peer_and_session(&rs, from_peer, session_id)
                                        || rs
                                            .ctrl
                                            .authorize_clipboard_sync(&short, session_id, &text)
                                            .is_err()
                                    {
                                        warn!(
                                            session_id,
                                            peer = %short,
                                            bytes = text.len(),
                                            "Sincronización de portapapeles remoto rechazada"
                                        );
                                        return None;
                                    }
                                    match rs.clipboard_tracker.accept_incoming(&text) {
                                        Ok(Some(clean)) => Some(clean),
                                        Ok(None) => None,
                                        Err(msg) => {
                                            warn!(session_id, peer = %short, err = msg, "Portapapeles remoto inválido");
                                            None
                                        }
                                    }
                                });
                                if let Some(clean) = accepted {
                                    if let Err(err) = copy_text_to_clipboard(&clean) {
                                        warn!(error = %err, "No se pudo aplicar portapapeles remoto");
                                    } else {
                                        info!(
                                            session_id,
                                            peer = %short,
                                            bytes = clean.len(),
                                            "Portapapeles remoto de texto aplicado"
                                        );
                                    }
                                }
                            }
                            RemoteControlPayload::ClipboardImageSync {
                                session_id,
                                width,
                                height,
                                rle_rgba,
                            } => {
                                let wire_bytes = rle_rgba.len();
                                let accepted = remote_ui.lock().ok().and_then(|mut rs| {
                                    if !remote_matches_peer_and_session(&rs, from_peer, session_id)
                                        || rs
                                            .ctrl
                                            .authorize_clipboard_image_sync(
                                                &short,
                                                session_id,
                                                width,
                                                height,
                                                &rle_rgba,
                                            )
                                            .is_err()
                                    {
                                        warn!(
                                            session_id,
                                            peer = %short,
                                            width,
                                            height,
                                            wire_bytes,
                                            "Sincronización de imagen en portapapeles remoto rechazada"
                                        );
                                        return None;
                                    }
                                    match rs.clipboard_tracker.accept_incoming_image(
                                        width,
                                        height,
                                        &rle_rgba,
                                    ) {
                                        Ok(Some(res)) => Some(res),
                                        Ok(None) => None,
                                        Err(msg) => {
                                            warn!(
                                                session_id,
                                                peer = %short,
                                                err = %msg,
                                                "Imagen de portapapeles remoto inválida"
                                            );
                                            None
                                        }
                                    }
                                });
                                if let Some((w, h, rgba)) = accepted {
                                    if let Err(err) = copy_image_to_clipboard(w, h, &rgba) {
                                        warn!(error = %err, "No se pudo aplicar imagen remota en portapapeles");
                                    } else {
                                        info!(
                                            session_id,
                                            peer = %short,
                                            width = w,
                                            height = h,
                                            wire_bytes,
                                            "Imagen de portapapeles remoto aplicada con anti-bucle BLAKE3"
                                        );
                                    }
                                }
                            }
                            RemoteControlPayload::SwitchMonitorRequest {
                                session_id,
                                source_id,
                            } => {
                                let req_res = remote_ui.lock().ok().and_then(|mut rs| {
                                    if !remote_matches_peer_and_session(&rs, from_peer, session_id)
                                        || !matches!(
                                            rs.ctrl.state(),
                                            RemoteSessionState::ActiveSharing { .. }
                                        )
                                    {
                                        return None;
                                    }
                                    let cur_src = rs.active_share_source.clone()?;
                                    if cur_src.kind != RemoteSourceKind::Monitor {
                                        return Some(Err(
                                            "No se puede cambiar de monitor cuando se comparte una sola ventana."
                                                .to_string(),
                                        ));
                                    }
                                    let monitors = enumerate_monitors();
                                    let mon_count = monitors.len().min(u8::MAX as usize) as u8;
                                    let Some((next_idx, next_src)) = monitors
                                        .iter()
                                        .enumerate()
                                        .find(|(_, m)| m.id == source_id)
                                    else {
                                        return Some(Err(
                                            "El monitor solicitado no está disponible.".to_string(),
                                        ));
                                    };
                                    let next_src = next_src.clone();
                                    if next_src.id == cur_src.id {
                                        return Some(Ok((None, mon_count, next_idx as u8)));
                                    }
                                    // Nunca cambiar el monitor sin consentimiento explícito del anfitrión.
                                    match rs.ctrl.request_monitor_switch_incoming(
                                        session_id,
                                        &next_src.id,
                                        Instant::now(),
                                    ) {
                                        Ok(_) => {
                                            rs.pending_monitor_switch_src = Some(next_src.clone());
                                            Some(Ok((Some(next_src), mon_count, next_idx as u8)))
                                        }
                                        Err(msg) => Some(Err(msg)),
                                    }
                                });
                                match req_res {
                                    Some(Ok((Some(next_src), _mon_count, _next_idx))) => {
                                        ui.set_remote_monitor_switch_consent_peer(
                                            from_nick.clone().into(),
                                        );
                                        ui.set_remote_monitor_switch_consent_monitor(
                                            next_src.name.clone().into(),
                                        );
                                        ui.set_remote_monitor_switch_consent_visible(true);
                                        system_chat(
                                            &ui,
                                            "Asistencia remota",
                                            format!(
                                                "{from_nick} solicitó cambiar al monitor {}. Pendiente de tu aprobación.",
                                                next_src.name
                                            ),
                                        );
                                    }
                                    Some(Ok((None, monitor_count, active_index))) => {
                                        let hc = p2p_ui.clone();
                                        rt_ui.spawn(async move {
                                            let _ = hc
                                                .send_command(NetCommand::SendRemoteControl {
                                                    target_peer: from_peer,
                                                    payload: RemoteControlPayload::MonitorLayout {
                                                        session_id,
                                                        monitor_count,
                                                        active_index,
                                                    },
                                                })
                                                .await;
                                        });
                                    }
                                    Some(Err(message)) => {
                                        let hc = p2p_ui.clone();
                                        rt_ui.spawn(async move {
                                            let _ = hc
                                                .send_command(NetCommand::SendRemoteControl {
                                                    target_peer: from_peer,
                                                    payload: RemoteControlPayload::Notice {
                                                        session_id,
                                                        message,
                                                    },
                                                })
                                                .await;
                                        });
                                    }
                                    None => {}
                                }
                            }
                            RemoteControlPayload::ElevationWarning {
                                session_id,
                                active,
                                reason,
                            } => {
                                let matched = remote_ui
                                    .lock()
                                    .map(|rs| {
                                        remote_matches_peer_and_session(&rs, from_peer, session_id)
                                    })
                                    .unwrap_or(false);
                                if matched {
                                    set_remote_uac_state_both(
                                        &ui,
                                        &remote_ui,
                                        active,
                                        false,
                                        if active { reason.user_message() } else { "" },
                                    );
                                }
                            }
                            RemoteControlPayload::CursorState {
                                session_id,
                                x_norm,
                                y_norm,
                                visible,
                                shape,
                            } => {
                                let vw_opt = remote_ui.lock().ok().and_then(|rs| {
                                    if remote_matches_peer_and_session(&rs, from_peer, session_id) {
                                        Some(rs.viewer_weak.clone())
                                    } else {
                                        None
                                    }
                                });
                                if let Some(vw) = vw_opt {
                                    let cx = norm_u16_to_f32(x_norm);
                                    let cy = norm_u16_to_f32(y_norm);
                                    let cs = shape.as_u8() as i32;
                                    ui.set_remote_cursor_x(cx);
                                    ui.set_remote_cursor_y(cy);
                                    ui.set_remote_cursor_visible(visible);
                                    ui.set_remote_cursor_shape(cs);
                                    if let Some(w) = vw.and_then(|x| x.upgrade()) {
                                        w.set_cursor_x(cx);
                                        w.set_cursor_y(cy);
                                        w.set_cursor_visible(visible);
                                        w.set_cursor_shape(cs);
                                    }
                                }
                            }
                            RemoteControlPayload::MonitorLayout {
                                session_id,
                                monitor_count,
                                active_index,
                            } => {
                                let vw_opt = remote_ui.lock().ok().and_then(|mut rs| {
                                    if !remote_matches_peer_and_session(&rs, from_peer, session_id) {
                                        return None;
                                    }
                                    rs.viewer_monitor_count = monitor_count as usize;
                                    rs.viewer_monitor_idx = (active_index as usize)
                                        .min(rs.viewer_monitor_count.saturating_sub(1));
                                    Some((monitor_count > 1, rs.viewer_weak.clone()))
                                });
                                if let Some((multi, vw)) = vw_opt {
                                    ui.set_remote_multi_monitor(multi);
                                    if let Some(w) = vw.and_then(|x| x.upgrade()) {
                                        w.set_multi_monitor(multi);
                                    }
                                }
                            }
                        }
                    }
                    NetEvent::RemoteFrameReceived { .. } => {}
                    NetEvent::ChannelSecurityWarning { channel, message } => {
                        system_chat(&ui, &format!("Seguridad {channel}"), message);
                    }
                    NetEvent::FileSecurityWarning { message, .. } => {
                        system_chat(&ui, "Seguridad de archivos", message);
                    }
                    NetEvent::DiscoveryWarning(msg) => {
                        system_chat(&ui, "Aviso", msg);
                    }
                }
            });
        }
    });

    let app_run_res = if args.minimized || config.general.start_minimized {
        let _ = main_window.hide();
        slint::run_event_loop_until_quit()
    } else {
        match main_window.show() {
            Ok(()) => {
                let res = slint::run_event_loop_until_quit();
                let _ = main_window.hide();
                res
            }
            Err(err) => Err(err),
        }
    };
    decode_queue_shutdown.shutdown();
    if let Err(err) = app_run_res {
        error!(error = %err, "El loop de eventos Slint finalizó con error");
        return Err(err.into());
    }

    flush_window_geometry(&window_title, &shared_config, &paths.config_path);
    stop_remote_session_clean(
        &main_window,
        &remote_state,
        &p2p_handle,
        rt.handle(),
        RemoteStopReason::UserButton,
        true,
    );
    if let Ok(mut vs) = voice_state.lock() {
        vs.mic = None;
        *vs = VoiceCallSession::default();
    }
    if let Ok(mut guard) = live_voice_playback.lock() {
        *guard = None;
    }
    destroy_layered_pill();
    ringtone_player.stop();
    let _ = rt.block_on(p2p_handle.send_command(NetCommand::SetAuthorizedVoiceCall(None)));
    let _ = rt.block_on(p2p_handle.send_command(NetCommand::Shutdown));
    tray_ctrl.shutdown();
    Ok(())
}

fn main() {
    core::debug_log::install_panic_hook();
    if let Err(err) = run() {
        let log_path = record_fatal_error(&err);
        let msg = format!("{err:#}");
        eprintln!("Error fatal en LanEco: {msg}");
        if !std::env::args_os().any(|a| a == "--snapshot") {
            show_fatal_error_dialog(&msg, log_path.as_deref());
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod ui_regression_tests {
    use super::{
        EXPLORER_IPC_FILE, PEER_NOTICE_COOLDOWN_SECS, PeerId, PeerNoticeTracker, RemoteInputEvent,
        TofuDecision, TransferIdRegistry, UacRelaunchConfirmState, author_color_rgb,
        compute_accent_variants, enqueue_explorer_paths, format_day_label, format_explorer_summary,
        format_full_datetime_from_ms, format_local_time_from_ms, is_peer_trust_strictly_verified,
        parse_full_ts_day_and_minutes, read_ipc_descriptor, recompute_message_groups,
        verify_full_peer_id_match, write_ipc_descriptor,
    };
    use crate::core::config::TimeFormat;
    use slint::Model;
    use std::path::PathBuf;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    fn extract_quoted_literals(src: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut in_str = false;
        let mut escaped = false;
        for line in src.lines() {
            let trimmed = line.trim_start();
            if !in_str && trimmed.starts_with("//") {
                continue;
            }
            for ch in line.chars() {
                if !in_str {
                    if ch == '"' {
                        in_str = true;
                        cur.clear();
                    }
                } else if escaped {
                    cur.push(ch);
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                    out.push(cur.clone());
                } else {
                    cur.push(ch);
                }
            }
        }
        out
    }

    #[test]
    fn settings_uses_continuous_scroll_list_without_tab_guards() {
        let app_slint = include_str!("../ui/app.slint");
        assert!(
            !app_slint.contains("if root.settings-tab =="),
            "Ajustes debe renderizar las 7 secciones de forma continua sin ocultar pestañas"
        );
        for marker in [
            "sec-0 :=",
            "sec-1 :=",
            "sec-2 :=",
            "sec-3 :=",
            "sec-4 :=",
            "sec-5 :=",
            "sec-6 :=",
            "sec-7 :=",
            "settings-scroll-y",
            "settings-scroll := ScrollView",
            "text: \"Ajustes\"",
        ] {
            assert!(
                app_slint.contains(marker),
                "Falta el marcador de Ajustes continuo: {marker}"
            );
        }
    }

    #[test]
    fn ui_literals_contain_no_internal_technical_jargon() {
        let ui_files = [
            ("ui/app.slint", include_str!("../ui/app.slint")),
            ("ui/ChatView.slint", include_str!("../ui/ChatView.slint")),
            ("ui/Sidebar.slint", include_str!("../ui/Sidebar.slint")),
            (
                "ui/UserListItem.slint",
                include_str!("../ui/UserListItem.slint"),
            ),
            (
                "ui/TransferPanel.slint",
                include_str!("../ui/TransferPanel.slint"),
            ),
            (
                "ui/MessageBubble.slint",
                include_str!("../ui/MessageBubble.slint"),
            ),
        ];
        let forbidden = [
            "SQLite",
            "TOFU",
            "PeerId",
            "Ed25519",
            "mDNS",
            "DNS-SD",
            "Multicast",
            "Broadcast",
            "QUIC",
            "TLS 1.3",
            "ChaCha20",
            "HKCU",
            "Dropzone",
            "DWM",
            "WAV",
            "Cooldown",
            "Auto-Away",
            "Nickname",
            "Push-to-Talk",
            "Hotkey",
            "BLAKE3",
            "WHOIS",
            "Color Hex",
            "Cola offline",
        ];
        for (name, src) in ui_files {
            for lit in extract_quoted_literals(src) {
                for term in forbidden {
                    assert!(
                        !lit.contains(term),
                        "Jerga prohibida '{term}' encontrada en literal visible de {name}: {lit}"
                    );
                }
            }
        }
        let help = crate::core::commands::format_help_summary();
        for term in forbidden {
            assert!(
                !help.contains(term),
                "Jerga prohibida '{term}' encontrada en /help: {help}"
            );
        }
    }

    #[test]
    fn format_day_label_handles_today_yesterday_and_dates() {
        let day_ms = 86_400_000_u64;
        let now = 20_000 * day_ms + 3_600_000;
        assert_eq!(format_day_label(now - 1_000, now), "Hoy");
        assert_eq!(format_day_label(now - day_ms, now), "Ayer");
        let older = 19_000 * day_ms;
        assert_eq!(format_day_label(older, now), "08/01/2022");
    }

    #[test]
    fn peer_notice_tracker_suppresses_repeats_within_60s() {
        let mut tracker = PeerNoticeTracker::new(Duration::from_secs(PEER_NOTICE_COOLDOWN_SECS));
        let t0 = Instant::now();
        assert!(tracker.should_emit_at("abc123", true, t0));
        assert!(!tracker.should_emit_at("abc123", true, t0 + Duration::from_secs(10)));
        assert!(tracker.should_emit_at("abc123", false, t0 + Duration::from_secs(15)));
        assert!(!tracker.should_emit_at("abc123", false, t0 + Duration::from_secs(30)));
        assert!(tracker.should_emit_in_channel_at(
            "abc123",
            "#equipo",
            false,
            t0 + Duration::from_secs(35),
        ));
        assert!(!tracker.should_emit_in_channel_at(
            "abc123",
            "#equipo",
            false,
            t0 + Duration::from_secs(45),
        ));
        assert!(tracker.should_emit_at("abc123", true, t0 + Duration::from_secs(61)));
    }

    #[test]
    fn about_section_and_fixed_breakpoints_are_configured() {
        let app_slint = include_str!("../ui/app.slint");
        assert!(app_slint.contains("AboutSlint"));
        assert!(app_slint.contains("sec-6 := VerticalLayout"));
        assert!(app_slint.contains("https://github.com/willljp93/LanEco"));
        assert!(!app_slint.contains("show-about-dialog"));
        assert!(!app_slint.contains("Acerca de LanEco"));
        assert!(app_slint.contains("property <length> left-overlay-breakpoint: 650px;"));
        assert!(app_slint.contains("min-width: 450px;"));
        assert!(app_slint.contains("min-height: 432px;"));
        assert!(!app_slint.contains("sidebar-overlay-width-index"));
        assert!(!app_slint.contains("set-sidebar-overlay-width"));
        assert!(app_slint.contains("Material Icons de Google"));
        assert!(
            app_slint.contains("LANECO_BUILD_LABEL")
                || include_str!("../build.rs").contains("LANECO_BUILD_LABEL")
        );
    }

    #[test]
    fn header_hides_duplicate_title_when_multiple_tabs_are_open() {
        let chat_view = include_str!("../ui/ChatView.slint");
        assert!(chat_view.contains("if root.chat-tabs.length <= 1: Text {"));
        assert!(chat_view.contains("if root.chat-tabs.length > 1: Rectangle {"));
    }

    #[test]
    fn chat_redesign_controls_and_overflow_cleanup_are_present() {
        let app_slint = include_str!("../ui/app.slint");
        let chat_view = include_str!("../ui/ChatView.slint");
        let bubble = include_str!("../ui/MessageBubble.slint");
        let sidebar = include_str!("../ui/Sidebar.slint");
        let theme = include_str!("../ui/theme.slint");
        assert!(!app_slint.contains("ov-gsearch"));
        assert!(!app_slint.contains("Buscar en todo (Ctrl+K)"));
        assert!(app_slint.contains("\"Mensajería\""));
        assert!(!app_slint.contains("Mensajería (WA/TG)"));
        assert!(!theme.contains("Mensajería (WA/TG)"));
        assert!(!bubble.contains("Mensajería (WA/TG)"));
        assert!(app_slint.contains("Formato de hora"));
        assert!(app_slint.contains("Seguir sistema"));
        assert!(app_slint.contains("Sistema (Windows)"));
        assert!(app_slint.contains("public function set-system-accent"));
        assert!(app_slint.contains("Info. del mensaje"));
        assert!(app_slint.contains("show-msg-info"));
        assert!(app_slint.contains("Quitar destacado"));
        assert!(app_slint.contains("reply-to-color"));
        assert!(app_slint.contains("Theme.accent-ink"));
        assert!(theme.contains("export global DropdownState"));
        assert!(theme.contains("export component AppComboBox"));
        assert!(theme.contains("scroll-event(event) =>"));
        assert!(!app_slint.contains(" ComboBox,"));
        assert!(!app_slint.contains("    ComboBox {"));
        assert!(!sidebar.contains(" ComboBox,"));
        assert!(!sidebar.contains(" ComboBox "));
        assert!(!sidebar.contains(" ComboBox {"));
        assert!(sidebar.contains("AppComboBox {"));
        assert!(!sidebar.contains("ch == \"#Main\" ? Theme.border-strong"));
        assert!(!bubble.contains("layout-style == 5"));
        assert!(!bubble.contains("is-wa"));
        assert!(!bubble.contains("is-tg"));
        assert!(!chat_view.contains("layout-style == 5"));
        assert!(!theme.contains("wa-accent"));
        assert!(!theme.contains("tg-accent"));
        assert!(bubble.contains("is-messenger"));
        assert!(bubble.contains("is-forwarded"));
        assert!(bubble.contains("Reenviado de "));
        assert!(bubble.contains("react-more-count"));
        assert!(bubble.contains("quote-jump-requested"));
        assert!(bubble.contains("has-mention"));
        assert!(chat_view.contains("open-full-react-picker"));
        assert!(chat_view.contains("Portapapeles"));
        assert!(chat_view.contains("emoji-results"));
        assert!(chat_view.contains("emoji-recents"));
        assert!(chat_view.contains("emoji-reaction-mode"));
        assert!(chat_view.contains("mention-suggestions"));
        assert!(chat_view.contains("Mencionar a alguien"));
    }

    #[test]
    fn forwarded_messages_separate_origin_without_polluting_body() {
        let item = super::build_chat_item(
            1,
            10,
            "10",
            "peer1",
            "peer1full",
            "Carlos",
            "10:15".to_string(),
            "[Reenviado de Lucía] Revisa este enlace https://laneco.local/guia",
            false,
            false,
            false,
            slint::Image::default(),
            false,
            "",
        );
        assert!(item.is_forwarded);
        assert_eq!(item.forward_sender.as_str(), "Lucía");
        assert_eq!(
            item.text.as_str(),
            "Revisa este enlace https://laneco.local/guia"
        );
        assert!(!item.text.as_str().contains("[Reenviado"));
        assert_eq!(item.link_url.as_str(), "https://laneco.local/guia");

        let legacy_anon = super::build_chat_item(
            2,
            11,
            "11",
            "peer2",
            "peer2full",
            "Marta",
            "10:16".to_string(),
            "[Reenviado] Texto original sin autor",
            false,
            false,
            false,
            slint::Image::default(),
            false,
            "",
        );
        assert!(legacy_anon.is_forwarded);
        assert_eq!(legacy_anon.forward_sender.as_str(), "");
        assert_eq!(legacy_anon.text.as_str(), "Texto original sin autor");
    }

    #[test]
    fn local_time_formats_24h_12h_and_full_datetime() {
        // 2024-01-02 15:04:05 UTC
        let ms = 1_704_207_845_000_u64;
        assert_eq!(
            format_local_time_from_ms(ms, true, TimeFormat::H24, 0, true),
            "15:04"
        );
        assert_eq!(
            format_local_time_from_ms(ms, false, TimeFormat::H24, 0, true),
            "15:04:05"
        );
        assert_eq!(
            format_local_time_from_ms(ms, true, TimeFormat::H12, 0, true),
            "3:04 p. m."
        );
        assert_eq!(
            format_local_time_from_ms(ms, true, TimeFormat::System, -3_600 * 5, false),
            "10:04 a. m."
        );
        let full = format_full_datetime_from_ms(ms, TimeFormat::H24, 0, true);
        assert_eq!(full, "02/01/2024 15:04");
        assert_eq!(
            parse_full_ts_day_and_minutes(&full),
            Some(((2024, 1, 2), 904))
        );
        let full_12 = format_full_datetime_from_ms(ms, TimeFormat::H12, 0, false);
        assert_eq!(full_12, "02/01/2024 3:04 p. m.");
        assert_eq!(
            parse_full_ts_day_and_minutes(&full_12),
            Some(((2024, 1, 2), 904))
        );
    }

    #[test]
    fn author_color_and_accent_variants_are_deterministic_and_balanced() {
        assert_eq!(author_color_rgb("peer-a"), author_color_rgb("PEER-A"));
        let light_variants = compute_accent_variants((255, 250, 120));
        assert!(light_variants.ink_light.0 < 255 || light_variants.ink_light.1 < 250);
        assert_eq!(light_variants.ink_dark, (255, 250, 120));
        let navy_variants = compute_accent_variants((10, 20, 80));
        assert!(navy_variants.ink_dark.0 > 10 && navy_variants.ink_dark.2 > 80);
    }

    #[test]
    fn recompute_message_groups_merges_streaks_and_links_quotes() {
        let mut m1 = super::empty_chat_message_item();
        m1.db_id = 10;
        m1.sender_id = "peer1".into();
        m1.sender = "Ana".into();
        m1.text = "Hola equipo".into();
        m1.full_timestamp = "02/01/2024 10:00".into();

        let mut m2 = super::empty_chat_message_item();
        m2.db_id = 11;
        m2.sender_id = "peer1".into();
        m2.sender = "Ana".into();
        m2.text = "Segundo mensaje".into();
        m2.full_timestamp = "02/01/2024 10:03".into();

        let mut m3 = super::empty_chat_message_item();
        m3.db_id = 12;
        m3.sender_id = "peer2".into();
        m3.sender = "Luis".into();
        m3.text = "Hola @Yo".into();
        m3.reply_sender = "Ana".into();
        m3.reply_text = "Hola equipo".into();
        m3.full_timestamp = "02/01/2024 10:04".into();

        let model = slint::VecModel::from(vec![m1, m2, m3]);
        recompute_message_groups(&model, true, "Yo");
        let r0 = model.row_data(0).unwrap();
        let r1 = model.row_data(1).unwrap();
        let r2 = model.row_data(2).unwrap();
        assert!(r0.is_group_first && !r0.is_group_last);
        assert!(!r1.is_group_first && r1.is_group_last);
        assert!(r2.is_group_first && r2.is_group_last);
        assert_eq!(r2.reply_target_id, 10);
        assert_eq!(r2.reply_author_color, r0.author_color);
        assert!(r2.has_mention);
    }

    #[test]
    fn poll_apply_maps_first_and_last_options_accurately() {
        let mut item = super::empty_chat_message_item();
        let poll = crate::core::storage::PollRecord {
            poll_id: "p1".to_string(),
            scope_type: "channel".to_string(),
            scope_name: "#Main".to_string(),
            creator_peer_id: "creator1".to_string(),
            creator_nick: "Ana".to_string(),
            question: "¿Seguimos?".to_string(),
            allow_multiple: false,
            closed: false,
            total_votes: 4,
            created_at_ms: 1_704_207_845_000,
            options: vec![
                crate::core::storage::PollOptionRecord {
                    text: "Si".to_string(),
                    votes: 1,
                    voted_by_self: true,
                },
                crate::core::storage::PollOptionRecord {
                    text: "No".to_string(),
                    votes: 0,
                    voted_by_self: false,
                },
                crate::core::storage::PollOptionRecord {
                    text: "Luego".to_string(),
                    votes: 3,
                    voted_by_self: false,
                },
            ],
        };
        super::apply_poll_to_item(&mut item, &poll);
        assert_eq!(item.poll_opt_0_text.as_str(), "Si");
        assert_eq!(item.poll_opt_0_votes, 1);
        assert!(item.poll_opt_0_mine);
        assert_eq!(item.poll_opt_2_text.as_str(), "Luego");
        assert_eq!(item.poll_opt_2_votes, 3);
        assert_eq!(item.poll_opt_3_text.as_str(), "");
    }

    #[test]
    fn forged_remote_attachment_tags_are_not_rendered_as_media() {
        for payload in [
            "[[IMAGE:C:\\Windows\\System32\\fake.png|hola]]",
            "[[FILE:C:\\evil.exe|1 MB|evil.exe]]",
            "[[AUDIO:C:\\note.wav|5]]",
            "[[FOLDER:C:\\Users|3|Users]]",
            "[[POLL:poll_fake]]",
        ] {
            let item = super::build_chat_item_checked(
                99,
                99,
                "99",
                "peerx",
                "peerxfull",
                "Mallory",
                "12:00".to_string(),
                payload,
                false,
                false,
                false,
                slint::Image::default(),
                false,
                "",
                false,
            );
            assert!(!item.has_image, "payload={payload}");
            assert!(!item.has_file, "payload={payload}");
            assert!(!item.has_audio, "payload={payload}");
            assert!(!item.has_folder, "payload={payload}");
            assert!(!item.has_poll, "payload={payload}");
        }
        let neutralized =
            crate::message_codec::neutralize_untrusted_media_tags("[[IMAGE:C:\\a.png]]");
        assert!(crate::message_codec::parse_image_body(&neutralized).is_none());
    }

    #[test]
    fn blocking_peer_removes_trust_and_adds_to_blocked_list() {
        let mut cfg = crate::core::config::AppConfig::default();
        cfg.privacy
            .trusted_peers
            .push(crate::core::config::TrustedPeerEntry {
                peer_id: "abcdef123456".to_string(),
                public_key_hex: "001122".to_string(),
                alias: Some("Bob".to_string()),
                verified_at_unix: 1_704_207_845,
            });
        super::block_peer_in_config(&mut cfg, "abcdef123456");
        assert!(
            cfg.privacy
                .blocked_peer_ids
                .contains(&"abcdef123456".to_string())
        );
        assert!(cfg.privacy.trusted_peers.is_empty());
    }

    #[test]
    fn escape_overlay_and_enter_exact_command_invariants() {
        let app_slint = include_str!("../ui/app.slint");
        assert!(app_slint.contains("root.left-overlay-open || root.right-overlay-open"));
        assert!(app_slint.contains("root.draft-text = root.pre-edit-draft;"));
        assert!(app_slint.contains("if (root.right-is-overlay)"));

        let chat_slint = include_str!("../ui/ChatView.slint");
        assert!(chat_slint.contains("!root.draft-is-exact-command"));
        assert!(chat_slint.contains("height: 50px;"));

        let bubble_slint = include_str!("../ui/MessageBubble.slint");
        assert!(bubble_slint.contains("vote-poll-clicked(root.msg.poll-id, 0)"));
        assert!(bubble_slint.contains("vote-poll-clicked(root.msg.poll-id, 3)"));
        assert!(!bubble_slint.contains("for opt[oidx] in ["));
    }

    #[test]
    fn short_time_format_is_forced_for_all_layout_styles() {
        let mut cfg = crate::core::config::AppConfig::default();
        for layout in [
            crate::core::config::MessageLayout::Compact,
            crate::core::config::MessageLayout::Bubbles,
            crate::core::config::MessageLayout::Cards,
            crate::core::config::MessageLayout::Irc,
            crate::core::config::MessageLayout::Messenger,
        ] {
            cfg.appearance.message_layout = layout;
            super::sync_clock_prefs(&cfg);
            assert!(super::FORCE_SHORT_TS.load(std::sync::atomic::Ordering::Relaxed));
        }
    }

    #[test]
    fn remote_ui_and_phase1_view_only_invariants() {
        let remote_core = include_str!("core/remote.rs");
        let remote_cap = include_str!("platform/remote_capture.rs");
        let cargo_toml = include_str!("../Cargo.toml");
        assert!(!remote_core.contains("SendInput"));
        assert!(!remote_cap.contains("SendInput"));

        assert!(remote_cap.contains("IDXGIOutputDuplication"));
        assert!(remote_cap.contains("AcquireNextFrame"));
        assert!(remote_cap.contains("DuplicateOutput"));
        assert!(remote_cap.contains("MFTEnumEx"));
        assert!(remote_cap.contains("IMFTransform"));
        assert!(remote_cap.contains("CODECAPI_LOW_LATENCY"));
        assert!(remote_cap.contains("CODECAPI_FORCE_KEY_FRAME"));
        assert!(cargo_toml.contains("Win32_Media_MediaFoundation"));
        assert!(cargo_toml.contains("Win32_Graphics_Dxgi"));
        assert!(cargo_toml.contains("Win32_Graphics_Direct3D11"));

        let app_slint = include_str!("../ui/app.slint");
        let chat_view_slint = include_str!("../ui/ChatView.slint");
        assert!(app_slint.contains("export component RemoteViewerWindow"));
        assert!(app_slint.contains("export component RemoteSharePill"));
        assert!(chat_view_slint.contains("Separar a ventana propia"));
        assert!(app_slint.contains("Volver a LanEco"));
        assert!(app_slint.contains("Ctrl+Alt+Fin"));

        let win_rs = include_str!("platform/windows.rs");
        assert!(win_rs.contains("set_remote_stop_hotkey_active"));
        assert!(win_rs.contains("RemoteStopHotkey"));

        let cmds_rs = include_str!("core/commands.rs");
        assert!(cmds_rs.contains("\"/remote\""));
    }

    #[test]
    fn remote_phase2b_input_injector_invariants() {
        let input_rs = include_str!("platform/remote_input.rs");
        assert!(input_rs.contains("SendInput"));
        assert!(input_rs.contains("KEYEVENTF_SCANCODE"));
        assert!(input_rs.contains("MOUSEEVENTF_VIRTUALDESK"));
        assert!(input_rs.contains("SM_XVIRTUALSCREEN"));
        assert!(input_rs.contains("OpenInputDesktop"));
        assert!(input_rs.contains("TokenElevation"));

        let win_rs = include_str!("platform/windows.rs");
        assert!(win_rs.contains("set_remote_control_brake_hotkey_active"));
        assert!(win_rs.contains("RemoteControlBrakeHotkey"));
    }

    #[test]
    fn remote_phase2c_viewer_and_pill_invariants() {
        let app_slint = include_str!("../ui/app.slint");
        let chat_slint = include_str!("../ui/ChatView.slint");
        let remote_rs = include_str!("core/remote.rs");
        let win_rs = include_str!("platform/windows.rs");

        for ui_src in [app_slint, chat_slint] {
            assert!(ui_src.contains("Solicitar control"));
            assert!(ui_src.contains("Detener control"));
            assert!(ui_src.contains("Desconectar"));
            assert!(ui_src.contains("Ctrl+Alt+Fin"));
            assert!(ui_src.contains("scroll-event"));
            assert!(ui_src.contains("key-released"));
        }
        assert!(app_slint.contains("revoke-control-requested"));
        assert!(win_rs.contains("RevokeControlClicked"));
        assert!(win_rs.contains("PILL_CTRL_CORE_W"));
        assert!(remote_rs.contains("ClipboardSyncTracker"));
        assert!(remote_rs.contains("blake3::Hasher"));
        assert!(remote_rs.contains("hash_clipboard_text"));
        assert!(remote_rs.contains("hash_clipboard_image"));
        assert!(!remote_rs.contains("SendInput"));
    }

    #[test]
    fn remote_phase2d_invariants() {
        let remote_rs = include_str!("core/remote.rs");
        let net_rs = include_str!("core/net/mod.rs");
        let capture_rs = include_str!("platform/remote_capture.rs");
        let main_rs = include_str!("main.rs");
        let app_slint = include_str!("../ui/app.slint");
        let chat_slint = include_str!("../ui/ChatView.slint");

        assert!(remote_rs.contains("REMOTE_INPUT_STREAM_TAG"));
        assert!(remote_rs.contains("LNRCI"));
        assert!(remote_rs.contains("REMOTE_INPUT_MAGIC"));
        assert!(remote_rs.contains("ALLOWED_FPS_LADDER"));
        assert!(remote_rs.contains("format_remote_telemetry_suffix"));
        assert!(net_rs.contains("SendRemoteInput"));
        assert!(net_rs.contains("SetAuthorizedRemoteInput"));
        assert!(net_rs.contains("REMOTE_INPUT_MAGIC"));
        assert!(capture_rs.contains("GetFrameDirtyRects"));
        assert!(capture_rs.contains("rects_intersect_crop"));
        assert!(main_rs.contains("SetAuthorizedRemoteInput"));
        assert!(main_rs.contains("SendRemoteInput"));
        assert!(main_rs.contains("approve_monitor_switch_incoming"));
        assert!(main_rs.contains("RemoteControlPayload::MonitorLayout"));
        assert!(main_rs.contains("RemoteControlPayload::SourceChanged"));
        assert!(app_slint.contains("\"Controlando\""));
        assert!(chat_slint.contains("\"Controlando\""));
        assert!(!remote_rs.contains("SendInput"));
        assert!(!capture_rs.contains("SendInput"));
    }

    #[test]
    fn invisible_peer_is_hidden_from_online_list() {
        assert!(!super::should_show_peer_in_online_list(
            crate::core::protocol::PresenceStatus::Invisible
        ));
        assert!(super::should_show_peer_in_online_list(
            crate::core::protocol::PresenceStatus::Available
        ));
        assert!(super::should_show_peer_in_online_list(
            crate::core::protocol::PresenceStatus::Away
        ));
        assert!(super::should_show_peer_in_online_list(
            crate::core::protocol::PresenceStatus::DoNotDisturb
        ));
    }

    #[test]
    fn settings_scroll_position_is_restored_on_reopen() {
        let app_slint = include_str!("../ui/app.slint");
        assert!(app_slint.contains("in-out property <length> settings-scroll-y"));
        assert!(app_slint.contains("self.content-y = root.settings-scroll-y;"));
        assert!(!app_slint.contains("self.settings-tab = 0;"));
    }

    #[test]
    fn poll_created_propagates_wire_msg_id() {
        let main_rs = include_str!("main.rs");
        let net_rs = include_str!("core/net/mod.rs");
        let proto_rs = include_str!("core/protocol.rs");
        assert!(proto_rs.contains("wire_msg_id: u64"));
        assert!(net_rs.contains("wire_msg_id: u64"));
        assert!(main_rs.contains("&wire_msg_id.to_string()"));
    }

    #[test]
    fn detached_viewer_and_watching_pill_ui_invariants() {
        let app_slint = include_str!("../ui/app.slint");
        let chat_slint = include_str!("../ui/ChatView.slint");
        let theme_slint = include_str!("../ui/theme.slint");
        let viewer_idx = app_slint
            .find("export component RemoteViewerWindow")
            .expect("RemoteViewerWindow presente");
        let pill_idx = app_slint
            .find("export component RemoteSharePill")
            .expect("RemoteSharePill presente");
        let viewer_src = &app_slint[viewer_idx..pill_idx];
        let pill_src = &app_slint[pill_idx..];

        assert!(theme_slint.contains("active-theme-mode"));
        assert!(!theme_slint.contains("Theme.motion-fast"));
        assert!(!app_slint.contains("Theme.motion-fast"));
        assert!(!chat_slint.contains("Theme.motion-fast"));

        assert!(viewer_src.contains("icon: @image-url(\"../assets/icon.png\");"));
        assert!(viewer_src.contains("root.backdrop-applied ? Theme.window-bg : Theme.bg-canvas"));
        assert!(viewer_src.contains("Theme.surface-low"));
        assert!(viewer_src.contains("ViewerToolButton"));
        assert!(viewer_src.contains("ViewerQualityChip"));
        assert!(viewer_src.contains("tip-text"));
        assert!(!viewer_src.contains(" Button {"));

        assert!(viewer_src.contains("icon-name: \"stop\""));
        assert!(viewer_src.contains("text: \"Desconectar\""));
        assert!(pill_src.contains("Theme.is-dark ?"));
        assert!(pill_src.contains("root.peer-nick"));
        assert!(pill_src.contains("te está viendo"));
        assert!(pill_src.contains("root.duration-text"));
        assert!(pill_src.contains("icon-name: \"stop\""));
        assert!(pill_src.contains("text: \"Desconectar\""));
        assert!(pill_src.contains("pill-minimized"));
        assert!(pill_src.contains("drag-started"));
        assert!(pill_src.contains("drag-moved"));
        assert!(pill_src.contains("drag-ended"));
        assert!(pill_src.contains("expand-requested"));
        assert!(pill_src.contains("hover-expand-requested"));
        assert!(pill_src.contains("hover-collapse-requested"));
        assert!(pill_src.contains("toggle-minimized-requested"));
        assert!(pill_src.contains("380ms"));
        assert!(!pill_src.contains(" Button {"));

        assert!(app_slint.contains("Bloquear peticiones de este contacto"));
        assert!(app_slint.contains("Desconectar sesión actual"));
        assert!(app_slint.contains("Puedes desconectar en cualquier momento"));
        assert!(app_slint.contains("wrap: word-wrap;"));
        assert!(app_slint.contains("remote-consent-initials"));
        assert!(app_slint.contains("ScrollBarPolicy.as-needed"));
        assert!(app_slint.contains("Al cerrar, minimizar a la bandeja del sistema"));
        assert!(
            app_slint.contains("Integrar «Enviar con LanEco» en el menú contextual de Windows")
        );
        assert!(app_slint.contains("if root.explorer-send-visible: Rectangle"));
        assert!(app_slint.contains("for peer in root.explorer-peers:"));
        assert!(app_slint.contains("root.explorer-toggle-peer(peer.peer-id)"));
        assert!(app_slint.contains("root.explorer-confirm-send()"));
        assert!(app_slint.contains("root.explorer-cancel-send()"));
        assert!(app_slint.contains("root.remote-attach-viewer-clicked()"));
        assert!(!app_slint.contains("text: \"Cortar\""));
        assert!(!chat_slint.contains("text: \"Cortar\""));
        assert!(!viewer_src.contains("text: \"Cortar\""));

        assert!(chat_slint.contains("ViewerToolButton"));
        assert!(chat_slint.contains("ViewerQualityChip"));
        assert!(chat_slint.contains("Te están viendo"));
        assert!(chat_slint.contains("text: \"Desconectar\""));
        assert!(chat_slint.contains("text: \"Volver a integrar\""));
        assert!(chat_slint.contains("root.remote-attach-viewer-clicked()"));
        let rvc_idx = chat_slint
            .find("rv-card-col := VerticalLayout")
            .expect("rv-card-col presente");
        let rvc_end = chat_slint[rvc_idx..]
            .find("if root.show-in-chat-search:")
            .map(|o| rvc_idx + o)
            .expect("show-in-chat-search presente");
        let rvc_src = &chat_slint[rvc_idx..rvc_end];
        assert!(!rvc_src.contains("AppComboBox"));
        assert!(!rvc_src.contains(" Button {"));

        assert!(app_slint.contains("public function focus-chat-composer()"));
        assert!(app_slint.contains("focus-composer-seq: root.focus-composer-seq;"));
        assert!(chat_slint.contains("changed focus-composer-seq =>"));
        assert!(theme_slint.contains("vtb-row := HorizontalLayout {"));
        assert!(theme_slint.contains("width: 100%;"));
        assert!(theme_slint.contains("height: 100%;"));
        assert!(
            viewer_src.contains("VerticalLayout {")
                && viewer_src.contains("alignment: center;")
                && viewer_src.contains("ViewerToolButton {")
        );
        assert!(
            rvc_src.contains("VerticalLayout {")
                && rvc_src.contains("alignment: center;")
                && rvc_src.contains("ViewerToolButton {")
        );
        assert!(viewer_src.contains("notch-open"));
        assert!(viewer_src.contains("notch-edge-hovered"));
        assert!(viewer_src.contains("Volver a integrar"));
        assert!(viewer_src.contains("Salir de pantalla completa"));
        assert!(viewer_src.contains("visible: !root.is-fullscreen;"));
        assert!(app_slint.contains("remote-codec-options"));
        assert!(app_slint.contains("remote-codec-note"));
        assert!(app_slint.contains("remote-show-indicator"));
        assert!(theme_slint.contains("remote-show-indicator: bool,"));
        let main_rs = include_str!("main.rs");
        assert!(main_rs.contains("FramePushOutcome::DroppedOutOfOrder"));
        assert!(main_rs.contains("p2p_dec.peer_rtt_ms(&from_peer)"));
        assert!(main_rs.contains("AdaptiveFeedback {"));
        assert!(main_rs.contains("show_watching_indicator"));
    }

    #[test]
    fn formats_explorer_summary_and_dedups_pending_paths() {
        let mut queue = Vec::new();
        let added = enqueue_explorer_paths(
            &mut queue,
            vec![
                PathBuf::from("C:\\Temp\\doc.pdf"),
                PathBuf::from("C:\\Temp\\doc.pdf"),
                PathBuf::from("C:\\Temp\\foto.png"),
                PathBuf::from(""),
            ],
        );
        assert_eq!(added, 2);
        assert_eq!(queue.len(), 2);
        let summary = format_explorer_summary(&queue);
        assert!(summary.contains("2 elementos listos para enviar"));
        assert!(summary.contains("doc.pdf"));
        let single = format_explorer_summary(&[PathBuf::from("C:\\Temp\\informe.txt")]);
        assert_eq!(single, "Archivo: informe.txt");
    }

    #[test]
    fn ipc_descriptor_roundtrips_and_validates() {
        let dir = std::env::temp_dir().join(format!(
            "laneco_ipc_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join(EXPLORER_IPC_FILE);
        write_ipc_descriptor(&path, 51234, "abc123token").expect("escribir ipc");
        assert_eq!(
            read_ipc_descriptor(&path),
            Some((51234, "abc123token".to_string()))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn close_to_tray_keeps_event_loop_alive_until_explicit_quit() {
        let main_rs = include_str!("main.rs");
        let start = main_rs
            .find("let app_run_res =")
            .expect("bloque app_run_res presente");
        let end = main_rs[start..]
            .find("decode_queue_shutdown.shutdown();")
            .map(|o| start + o)
            .expect("fin de bloque app_run_res presente");
        let block = &main_rs[start..end];
        assert!(block.contains("main_window.show()"));
        assert!(!block.contains("main_window.run()"));
        assert_eq!(
            block.matches("slint::run_event_loop_until_quit()").count(),
            2
        );

        let close_start = main_rs
            .find("WindowCloseDecision::MinimizeToTray")
            .expect("rama MinimizeToTray presente");
        let close_end = main_rs[close_start..]
            .find("WindowCloseDecision::QuitApp")
            .map(|o| close_start + o)
            .expect("rama QuitApp presente");
        let close_branch = &main_rs[close_start..close_end];
        assert!(close_branch.contains("CloseRequestResponse::HideWindow"));
        assert!(!close_branch.contains("CloseRequestResponse::KeepWindowShown"));
        assert!(close_branch.contains("vis_close.store(false, Ordering::SeqCst)"));
    }

    #[test]
    fn audit_hardening_invariants() {
        let app_slint = include_str!("../ui/app.slint");
        let chat_slint = include_str!("../ui/ChatView.slint");

        // Comportamiento real: entrada remota con sesión exacta, TTL y protección ante skew.
        let p1 = PeerId::from_pubkey(&[1u8; 32]);
        let p2 = PeerId::from_pubkey(&[2u8; 32]);
        let mut guard = crate::core::remote::HostInputGuard::default();
        guard.bind_session(Some((p1, 42)));
        let move_ev = [RemoteInputEvent::MouseMove {
            x_norm: 100,
            y_norm: 100,
        }];
        assert_eq!(
            guard.check_batch(p2, 42, 1, 1000, &move_ev, 1010),
            crate::core::remote::HostInputDecision::DropWrongSession
        );
        assert_eq!(
            guard.check_batch(p1, 99, 1, 1000, &move_ev, 1010),
            crate::core::remote::HostInputDecision::DropWrongSession
        );
        assert_eq!(
            guard.check_batch(p1, 42, 5, 1000, &move_ev, 1010),
            crate::core::remote::HostInputDecision::Accept
        );
        assert_eq!(
            guard.check_batch(p1, 42, 4, 1005, &move_ev, 1015),
            crate::core::remote::HostInputDecision::DropOutOfOrder
        );
        assert_eq!(
            guard.check_batch(p1, 42, 6, 1000, &move_ev, 1400),
            crate::core::remote::HostInputDecision::DropStale
        );
        assert_eq!(
            guard.check_batch(p1, 42, 6, 1000, &[RemoteInputEvent::ReleaseAll], 1400),
            crate::core::remote::HostInputDecision::AcceptReleaseAll
        );

        // Comportamiento real: coincidencia exacta de PeerId completo y freno ante spoofing corto.
        assert!(verify_full_peer_id_match(Some(p1), p1));
        assert!(!verify_full_peer_id_match(Some(p1), p2));
        assert!(!verify_full_peer_id_match(None, p1));

        // Comportamiento real: confirmación en la app antes de invocar UAC.
        let mut uac = UacRelaunchConfirmState::default();
        assert!(!uac.confirm_and_take());
        uac.request_confirm();
        uac.cancel();
        assert!(!uac.confirm_and_take());
        uac.request_confirm();
        assert!(uac.confirm_and_take());
        assert!(!uac.confirm_and_take());

        // Comportamiento real: solo VerifiedPinned habilita privilegios estrictos TOFU.
        assert!(is_peer_trust_strictly_verified(
            TofuDecision::VerifiedPinned
        ));
        assert!(!is_peer_trust_strictly_verified(
            TofuDecision::FirstUseUnpinned
        ));
        assert!(!is_peer_trust_strictly_verified(
            TofuDecision::PinnedKeyMismatch
        ));

        // Controles de interfaz Slint que no tienen instancia headless en pruebas unitarias.
        assert!(app_slint.contains("remote-monitor-switch-consent-visible"));
        assert!(app_slint.contains("remote-relaunch-confirm-visible"));
        assert!(chat_slint.contains("remote-relaunch-confirm-visible"));
        assert!(app_slint.contains("Cancelar solicitud"));
        assert!(chat_slint.contains("Cancelar solicitud"));
        assert!(app_slint.contains("label: \"Monitor\""));
        assert!(chat_slint.contains("label: \"Monitor\""));
    }

    #[test]
    fn snapshot_mode_invariants() {
        let cli_rs = include_str!("cli.rs");
        let snap_rs = include_str!("snapshot.rs");
        let main_rs = include_str!("main.rs");
        let ci_yml = include_str!("../.github/workflows/ci.yml");

        assert!(cli_rs.contains("pub snapshot: Option<PathBuf>"));
        assert!(snap_rs.contains("MinimalSoftwareWindow"));
        assert!(snap_rs.contains("set_platform"));
        assert!(snap_rs.contains("chat_{suffix}.png"));
        assert!(snap_rs.contains("asistencia_solo_ver_{suffix}.png"));
        assert!(snap_rs.contains("control_total_pildora_{suffix}.png"));
        assert!(snap_rs.contains("ajustes_{suffix}.png"));
        assert!(snap_rs.contains("modal_consentimiento_control_{suffix}.png"));
        assert!(snap_rs.contains("modal_cambio_monitor_{suffix}.png"));
        assert!(snap_rs.contains("modal_selector_fuente_{suffix}.png"));
        assert!(main_rs.contains("snapshot::run_snapshots(snapshot_dir)"));
        assert!(ci_yml.contains("--snapshot"));
        assert!(ci_yml.contains("laneco-ui-snapshots"));
    }

    #[test]
    fn transfer_id_registry_maps_full_64bit_wire_ids_losslessly() {
        let mut reg = TransferIdRegistry::default();
        let hi_a: u64 = (0x7FFF_1234_u64 << 32) | 10;
        let hi_b: u64 = (0x0001_ABCD_u64 << 32) | 10;
        // Sin este registro, `as i32` colisionaría en 10 y truncaría los bits altos.
        assert_eq!(hi_a as i32, hi_b as i32);

        let ui_a = reg.register_or_get(hi_a);
        let ui_b = reg.register_or_get(hi_b);
        assert_ne!(ui_a, ui_b);
        assert!(ui_a > 0 && ui_b > 0);
        assert_eq!(reg.register_or_get(hi_a), ui_a);
        assert_eq!(reg.resolve(ui_a), Some(hi_a));
        assert_eq!(reg.resolve(ui_b), Some(hi_b));

        assert_eq!(reg.remove_ui(ui_a), Some(hi_a));
        assert_eq!(reg.resolve(ui_a), None);
        assert_eq!(reg.resolve(ui_b), Some(hi_b));
    }

    #[test]
    fn post_024_build225_invariants() {
        let remote_rs = include_str!("core/remote.rs");
        let net_rs = include_str!("core/net/mod.rs");
        let capture_rs = include_str!("platform/remote_capture.rs");
        let win_rs = include_str!("platform/windows.rs");
        let audio_rs = include_str!("platform/audio.rs");
        let config_rs = include_str!("core/config.rs");
        let main_rs = include_str!("main.rs");
        let app_slint = include_str!("../ui/app.slint");
        let chat_slint = include_str!("../ui/ChatView.slint");
        let theme_slint = include_str!("../ui/theme.slint");

        // 1. Live vector cursor telemetry without crosshair fallback.
        assert!(remote_rs.contains("CursorState {"));
        assert!(remote_rs.contains("pub enum RemoteCursorShape"));
        assert!(capture_rs.contains("pub fn sample_remote_cursor("));
        assert!(main_rs.contains("RemoteControlPayload::CursorState"));
        assert!(!app_slint.contains("crosshair"));
        assert!(!chat_slint.contains("crosshair"));
        assert!(app_slint.contains("root.cursor-visible && root.frame-w > 0 && root.frame-h > 0"));
        assert!(chat_slint.contains(
            "root.remote-cursor-visible && root.remote-frame-w > 0 && root.remote-frame-h > 0"
        ));

        // 2. Non-layered privacy pill excluded from capture after ShowWindow.
        assert!(win_rs.contains("SetWindowRgn"));
        assert!(win_rs.contains("exclude_hwnd_from_capture"));

        // 3. Intel UHD 610 Quick Sync COM MTA probe and D3D11 manager retry.
        assert!(capture_rs.contains("laneco-codec-probe"));
        assert!(capture_rs.contains("create_probe_dxgi_manager"));
        assert!(capture_rs.contains("activate_mft_with_retry"));
        assert!(capture_rs.contains("self.last_dec_hw = false;"));

        // 4. Non-destructive minimized pause and 250 ms input TTL / flush.
        assert!(capture_rs.contains("ERR_WINDOW_MINIMIZED"));
        assert!(capture_rs.contains("pub fn is_window_minimized_err("));
        assert!(remote_rs.contains("MAX_INPUT_EVENT_AGE"));
        assert!(remote_rs.contains("prune_stale"));
        assert!(net_rs.contains("FlushRemoteInput"));
        assert!(main_rs.contains("is_window_minimized_err(&err)"));

        // 5. UAC standard-user mode with in-app confirmation before Windows UAC.
        assert!(win_rs.contains("pub fn is_current_process_elevated()"));
        assert!(win_rs.contains("pub fn relaunch_self_as_admin("));
        assert!(chat_slint.contains("Relanzar como administrador"));
        assert!(chat_slint.contains("Confirmar reinicio"));
        assert!(app_slint.contains("remote-uac-blocked"));
        assert!(app_slint.contains("remote-relaunch-confirm-clicked"));
        assert!(main_rs.contains("on_remote_relaunch_admin_clicked"));
        assert!(main_rs.contains("on_remote_relaunch_confirm_clicked"));

        // 6. Attach menu equal-width columns.
        assert!(chat_slint.contains("preferred-width: 0px;"));

        // 7. Fixed Windows toast app name "LanEco".
        assert!(!theme_slint.contains("toast-app-name"));
        assert!(!app_slint.contains("Nombre en Windows"));
        assert!(app_slint.contains("Identidad en Windows: LanEco"));
        assert!(main_rs.contains("register_windows_toast_identity(\"LanEco\");"));

        // 8. Dedicated remote-request chime obeying sound & DND settings.
        assert!(config_rs.contains("pub remote_request: SoundRule"));
        assert!(audio_rs.contains("SoundEvent::RemoteRequest"));
        assert!(theme_slint.contains("snd-remote-request-enabled"));
        assert!(app_slint.contains("Asistencia remota"));
        assert!(main_rs.contains("SoundEvent::RemoteRequest"));
    }
}
