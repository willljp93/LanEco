#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod core;
mod platform;

use anyhow::{Context, Result};
use clap::Parser;
use cli::CliArgs;
use core::commands::{IrcCommand, ParsedInput, parse_chat_input};
use core::config::{AppConfig, ThemeMode, TransferAcceptPolicy, TrustedPeerEntry};
use core::crypto::NodeIdentity;
use core::net::{NetCommand, NetEvent, P2pEngine, list_network_interfaces};
use core::protocol::{ChatScope, PeerId, PresenceStatus};
use core::storage::{HistoryStore, StoredMessage};
use platform::audio::{SoundEvent, play_sound_for_event};
use platform::tray::{TrayAction, TrayController};
use platform::windows::{
    WinSystemEvent, acquire_profile_mutex, attach_or_alloc_console, flash_taskbar_by_title,
    idle_seconds, is_firewall_rule_present, request_firewall_rule_uac, resolve_profile_paths,
    save_clipboard_image_to_temp, set_windows_startup, show_toast_notification,
    start_system_event_listener,
};
use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, VecModel};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing::{info, warn};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

slint::include_modules!();

fn init_logging(logs_dir: &std::path::Path, with_console: bool) -> WorkerGuard {
    let file_appender = tracing_appender::rolling::daily(logs_dir, "laneco.log");
    let (non_blocking_file, guard) = tracing_appender::non_blocking(file_appender);

    let env_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("laneco=info,info"));

    let file_layer = tracing_subscriber::fmt::layer()
        .with_writer(non_blocking_file)
        .with_ansi(false);

    if with_console {
        let stderr_layer = tracing_subscriber::fmt::layer()
            .with_writer(std::io::stderr)
            .with_ansi(true);
        tracing_subscriber::registry()
            .with(env_filter)
            .with(file_layer)
            .with(stderr_layer)
            .init();
    } else {
        tracing_subscriber::registry()
            .with(env_filter)
            .with(file_layer)
            .init();
    }

    guard
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn format_hms_from_ms(ms: u64) -> String {
    let secs = ms / 1000;
    let day_secs = secs % 86_400;
    let h = day_secs / 3_600;
    let m = (day_secs % 3_600) / 60;
    let s = day_secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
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

fn to_settings_data(cfg: &AppConfig, downloads_fallback: &std::path::Path) -> SettingsData {
    SettingsData {
        nickname: cfg.general.nickname.clone().into(),
        launch_startup: cfg.general.launch_on_windows_startup,
        start_minimized: cfg.general.start_minimized,
        close_to_tray: cfg.general.close_to_tray,
        global_hotkey: cfg.general.global_hotkey.clone().into(),
        quic_port: cfg.network.quic_port.to_string().into(),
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
        enable_toast: cfg.notifications.enable_toast,
        respect_dnd: cfg.notifications.respect_windows_dnd,
        allow_mass_popups: cfg.notifications.allow_mass_message_popups,
        mute_all: cfg.notifications.mute_all,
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
        auto_accept_max_mb: cfg.transfers.auto_accept_max_mb.to_string().into(),
        bw_limit_kbps: cfg
            .transfers
            .bandwidth_limit_kbps
            .map(|v| v.to_string())
            .unwrap_or_default()
            .into(),
        theme_index: match cfg.appearance.theme {
            ThemeMode::System => 0,
            ThemeMode::Light => 1,
            ThemeMode::Dark => 2,
        },
        font_size: cfg.appearance.chat_font_size.to_string().into(),
        show_timestamps: cfg.appearance.show_timestamps,
    }
}

fn push_chat_item(ui: &MainWindow, item: ChatMessageItem) {
    if let Some(model) = ui
        .get_messages()
        .as_any()
        .downcast_ref::<VecModel<ChatMessageItem>>()
    {
        model.push(item);
    }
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

fn run() -> Result<()> {
    let args = CliArgs::parse();
    if args.console {
        attach_or_alloc_console();
    }

    let paths = resolve_profile_paths(args.portable, &args.profile)?;
    let _log_guard = init_logging(&paths.logs_dir, args.console);
    let _instance_guard = acquire_profile_mutex(&paths.profile_name)?;

    let mut config = AppConfig::load_or_create(&paths.config_path, &paths.downloads_dir)?;
    if let Some(port) = args.port {
        config.network.quic_port = port;
    }
    if let Some(ref nick) = args.nick {
        config.general.nickname = nick.clone();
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
            let tag = if n.is_likely_virtual { " [virtual]" } else { "" };
            format!("{} ({}){tag}", n.name, n.ip)
        })
        .collect::<Vec<_>>()
        .join(", ");

    main_window.set_window_title_text(window_title.clone().into());
    main_window.set_local_peer_short(identity.peer_id().short_hex().into());
    main_window.set_local_peer_full(identity.peer_id().to_string().into());
    main_window.set_nickname(config.general.nickname.clone().into());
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
    main_window.set_settings(to_settings_data(&config, &paths.downloads_dir));
    main_window.invoke_apply_theme_mode(match config.appearance.theme {
        ThemeMode::System => 0,
        ThemeMode::Light => 1,
        ThemeMode::Dark => 2,
    });

    if config.general.check_firewall_on_startup && !is_firewall_rule_present() {
        main_window.set_show_firewall_banner(true);
    }

    let peers_model = Rc::new(VecModel::<PeerItem>::default());
    let messages_model = Rc::new(VecModel::<ChatMessageItem>::default());
    let transfers_model = Rc::new(VecModel::<TransferItem>::default());

    if let Ok(saved) = history.load_recent("channel", "#Main", 100) {
        for m in saved {
            messages_model.push(ChatMessageItem {
                sender: m.sender_nick.into(),
                timestamp: format_hms_from_ms(m.timestamp_unix_ms).into(),
                text: m.body.into(),
                is_system: m.is_system,
            });
        }
    }

    main_window.set_peers(ModelRc::from(peers_model));
    main_window.set_messages(ModelRc::from(messages_model));
    main_window.set_transfers(ModelRc::from(transfers_model));

    let shared_config = Arc::new(Mutex::new(config.clone()));
    let peer_directory: Arc<Mutex<HashMap<String, PeerId>>> = Arc::new(Mutex::new(HashMap::new()));
    let current_status = Arc::new(Mutex::new(PresenceStatus::Available));
    let is_window_visible =
        Arc::new(AtomicBool::new(!(args.minimized || config.general.start_minimized)));
    let unread_count = Arc::new(AtomicUsize::new(0));

    let ui_weak_tray = main_window.as_weak();
    let vis_tray = is_window_visible.clone();
    let unread_tray = unread_count.clone();
    let cfg_tray = shared_config.clone();
    let p2p_tray = p2p_handle.clone();
    let rt_tray = rt.handle().clone();
    let status_tray = current_status.clone();

    let tray_ctrl = Arc::new(TrayController::new(
        &paths.profile_name,
        config.notifications.mute_all,
        move |action| {
            let ui_w = ui_weak_tray.clone();
            let vis = vis_tray.clone();
            let unread = unread_tray.clone();
            let cfg_m = cfg_tray.clone();
            let h = p2p_tray.clone();
            let rt_h = rt_tray.clone();
            let st_m = status_tray.clone();

            let _ = slint::invoke_from_event_loop(move || match action {
                TrayAction::ShowWindow => {
                    if let Some(ui) = ui_w.upgrade() {
                        let _ = ui.show();
                        ui.window().set_minimized(false);
                        vis.store(true, Ordering::SeqCst);
                        unread.store(0, Ordering::SeqCst);
                    }
                }
                TrayAction::SetStatus(new_status) => {
                    if let Ok(mut g) = st_m.lock() {
                        *g = new_status;
                    }
                    if let Some(ui) = ui_w.upgrade() {
                        ui.set_status_index(index_from_status(new_status));
                    }
                    let nick = cfg_m
                        .lock()
                        .map(|c| c.general.nickname.clone())
                        .unwrap_or_else(|_| "Usuario".to_string());
                    rt_h.spawn(async move {
                        let _ = h
                            .send_command(NetCommand::UpdatePresence {
                                nickname: nick,
                                status: new_status,
                                status_message: String::new(),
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
    )?);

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
    {
        let ui_weak_hk = main_window.as_weak();
        let vis_hk = is_window_visible.clone();
        let unread_hk = unread_count.clone();
        let tray_hk = tray_ctrl.clone();
        let prof_hk = paths.profile_name.clone();
        let h_hk = p2p_handle.clone();
        let rt_hk = rt.handle().clone();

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
                            let prof = prof_hk.clone();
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
                                    vis.store(true, Ordering::SeqCst);
                                    unread.store(0, Ordering::SeqCst);
                                    tray.update_tooltip(&prof, 0);
                                }
                            });
                        }
                        WinSystemEvent::PowerResumed => {
                            let h = h_hk.clone();
                            rt_hk.spawn(async move {
                                let _ = h.send_command(NetCommand::RediscoverPeers).await;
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
                let (minutes, nick) = cfg_away
                    .lock()
                    .map(|c| (c.privacy.auto_away_minutes, c.general.nickname.clone()))
                    .unwrap_or((10, "Usuario".to_string()));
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
                            status_message: String::new(),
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
        let st_m = current_status.clone();
        main_window.on_status_changed(move |idx| {
            let st = status_from_index(idx);
            if let Ok(mut g) = st_m.lock() {
                *g = st;
            }
            let nick = cfg_m
                .lock()
                .map(|c| c.general.nickname.clone())
                .unwrap_or_else(|_| "Usuario".to_string());
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::UpdatePresence {
                        nickname: nick,
                        status: st,
                        status_message: String::new(),
                    })
                    .await;
            });
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let dir_arc = peer_directory.clone();
        main_window.on_attach_files_clicked(move |short_id| {
            let Some(target) = dir_arc
                .lock()
                .ok()
                .and_then(|g| g.get(short_id.as_str()).copied())
            else {
                return;
            };
            if let Some(files) = rfd::FileDialog::new().pick_files() {
                let hc = h.clone();
                rt_h.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::OfferFiles {
                            target_peer: target,
                            scope: ChatScope::Private,
                            paths: files,
                        })
                        .await;
                });
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let dir_arc = peer_directory.clone();
        main_window.on_attach_folder_clicked(move |short_id| {
            let Some(target) = dir_arc
                .lock()
                .ok()
                .and_then(|g| g.get(short_id.as_str()).copied())
            else {
                return;
            };
            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                let hc = h.clone();
                rt_h.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::OfferFiles {
                            target_peer: target,
                            scope: ChatScope::Private,
                            paths: vec![folder],
                        })
                        .await;
                });
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let dir_arc = peer_directory.clone();
        let prof_dir = paths.profile_dir.clone();
        let ui_weak = main_window.as_weak();
        main_window.on_paste_screenshot_clicked(move |short_id| {
            let Some(target) = dir_arc
                .lock()
                .ok()
                .and_then(|g| g.get(short_id.as_str()).copied())
            else {
                return;
            };
            match save_clipboard_image_to_temp(&prof_dir) {
                Ok(bmp_path) => {
                    let hc = h.clone();
                    rt_h.spawn(async move {
                        let _ = hc
                            .send_command(NetCommand::OfferFiles {
                                target_peer: target,
                                scope: ChatScope::Private,
                                paths: vec![bmp_path],
                            })
                            .await;
                    });
                }
                Err(err) => {
                    if let Some(ui) = ui_weak.upgrade() {
                        push_chat_item(
                            &ui,
                            ChatMessageItem {
                                sender: "Portapapeles".into(),
                                timestamp: format_hms_from_ms(now_unix_ms()).into(),
                                text: err.to_string().into(),
                                is_system: true,
                            },
                        );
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
        let cfg_save = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let prof_name = paths.profile_name.clone();
        let tray_save = tray_ctrl.clone();
        let h_save = p2p_handle.clone();
        let rt_save = rt.handle().clone();
        let ui_weak = main_window.as_weak();

        main_window.on_save_settings(move |s| {
            if let Ok(mut cfg) = cfg_save.lock() {
                cfg.general.nickname = s.nickname.to_string();
                cfg.general.launch_on_windows_startup = s.launch_startup;
                cfg.general.start_minimized = s.start_minimized;
                cfg.general.close_to_tray = s.close_to_tray;
                cfg.general.global_hotkey = s.global_hotkey.to_string();

                if let Ok(port) = s.quic_port.trim().parse::<u16>() {
                    cfg.network.quic_port = port;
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

                cfg.notifications.enable_toast = s.enable_toast;
                cfg.notifications.respect_windows_dnd = s.respect_dnd;
                cfg.notifications.allow_mass_message_popups = s.allow_mass_popups;
                cfg.notifications.mute_all = s.mute_all;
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
                if let Ok(mb) = s.auto_accept_max_mb.trim().parse::<u64>() {
                    cfg.transfers.auto_accept_max_mb = mb;
                    cfg.transfers.accept_policy = if mb > 0 {
                        TransferAcceptPolicy::AutoAcceptBelowLimit
                    } else {
                        TransferAcceptPolicy::AskAlways
                    };
                }
                cfg.transfers.bandwidth_limit_kbps = s.bw_limit_kbps.trim().parse::<u32>().ok();

                cfg.appearance.theme = match s.theme_index {
                    1 => ThemeMode::Light,
                    2 => ThemeMode::Dark,
                    _ => ThemeMode::System,
                };
                if let Ok(fsz) = s.font_size.trim().parse::<u8>() {
                    cfg.appearance.chat_font_size = fsz;
                }
                cfg.appearance.show_timestamps = s.show_timestamps;

                let _ = set_windows_startup(
                    cfg.general.launch_on_windows_startup,
                    &prof_name,
                    cfg.general.start_minimized,
                );
                if let Err(err) = cfg.save(&cfg_path) {
                    warn!(error = %err, "Error guardando config.toml");
                }

                let new_nick = cfg.general.nickname.clone();
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_nickname(new_nick.clone().into());
                }
                let hc = h_save.clone();
                rt_save.spawn(async move {
                    let _ = hc
                        .send_command(NetCommand::UpdatePresence {
                            nickname: new_nick,
                            status: PresenceStatus::Available,
                            status_message: String::new(),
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
        main_window.on_pin_peer_clicked(move |short_id| {
            let Some(peer_id) = dir_arc
                .lock()
                .ok()
                .and_then(|g| g.get(short_id.as_str()).copied())
            else {
                return;
            };
            if let Ok(mut cfg) = cfg_tofu.lock() {
                let hex = peer_id.to_string();
                if !cfg.privacy.trusted_peers.iter().any(|t| t.peer_id == hex) {
                    cfg.privacy.trusted_peers.push(TrustedPeerEntry {
                        peer_id: hex.clone(),
                        public_key_hex: hex,
                        alias: Some(short_id.to_string()),
                        verified_at_unix: now_unix_ms() / 1000,
                    });
                    let _ = cfg.save(&cfg_path);
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                push_chat_item(
                    &ui,
                    ChatMessageItem {
                        sender: "TOFU".into(),
                        timestamp: format_hms_from_ms(now_unix_ms()).into(),
                        text: format!("Huella {short_id} fijada como contacto de confianza.")
                            .into(),
                        is_system: true,
                    },
                );
            }
        });
    }

    {
        let cfg_blk = shared_config.clone();
        let cfg_path = paths.config_path.clone();
        let dir_arc = peer_directory.clone();
        let ui_weak = main_window.as_weak();
        main_window.on_block_peer_clicked(move |short_id| {
            let Some(peer_id) = dir_arc
                .lock()
                .ok()
                .and_then(|g| g.get(short_id.as_str()).copied())
            else {
                return;
            };
            if let Ok(mut cfg) = cfg_blk.lock() {
                let hex = peer_id.to_string();
                if !cfg.privacy.blocked_peer_ids.contains(&hex) {
                    cfg.privacy.blocked_peer_ids.push(hex);
                    let _ = cfg.save(&cfg_path);
                }
            }
            if let Some(ui) = ui_weak.upgrade() {
                push_chat_item(
                    &ui,
                    ChatMessageItem {
                        sender: "Seguridad".into(),
                        timestamp: format_hms_from_ms(now_unix_ms()).into(),
                        text: format!("Par {short_id} agregado a la lista de bloqueados.").into(),
                        is_system: true,
                    },
                );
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

        main_window.on_send_input(move |raw| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let active_channel = ui.get_active_channel().to_string();
            let my_nick = cfg_chat
                .lock()
                .map(|c| c.general.nickname.clone())
                .unwrap_or_else(|_| "Usuario".to_string());
            let now_ms = now_unix_ms();

            match parse_chat_input(&raw) {
                ParsedInput::Message(text) => {
                    if text.is_empty() {
                        return;
                    }
                    push_chat_item(
                        &ui,
                        ChatMessageItem {
                            sender: my_nick.clone().into(),
                            timestamp: format_hms_from_ms(now_ms).into(),
                            text: text.clone().into(),
                            is_system: false,
                        },
                    );
                    let _ = hist.insert_message(&StoredMessage {
                        scope_type: "channel".to_string(),
                        scope_name: active_channel.clone(),
                        sender_peer_id: local_short.clone(),
                        sender_nick: my_nick,
                        body: text.clone(),
                        is_system: false,
                        timestamp_unix_ms: now_ms,
                    });
                    let h = handle.clone();
                    rt_handle.spawn(async move {
                        let _ = h
                            .send_command(NetCommand::SendChannelMessage {
                                channel: active_channel,
                                text,
                            })
                            .await;
                    });
                }
                ParsedInput::Command(cmd) => match cmd {
                    IrcCommand::Action { text } => {
                        let formatted = format!("* {my_nick} {text}");
                        push_chat_item(
                            &ui,
                            ChatMessageItem {
                                sender: "".into(),
                                timestamp: format_hms_from_ms(now_ms).into(),
                                text: formatted.clone().into(),
                                is_system: true,
                            },
                        );
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::SendChannelMessage {
                                    channel: active_channel,
                                    text: formatted,
                                })
                                .await;
                        });
                    }
                    IrcCommand::PrivateMsg { target, text } => {
                        let mut resolved_peer = dir_chat
                            .lock()
                            .ok()
                            .and_then(|g| g.get(&target).copied());
                        if resolved_peer.is_none()
                            && let Some(peers_model) =
                                ui.get_peers().as_any().downcast_ref::<VecModel<PeerItem>>()
                        {
                            for i in 0..peers_model.row_count() {
                                if let Some(row) = peers_model.row_data(i)
                                    && row.nickname.as_str().eq_ignore_ascii_case(&target)
                                {
                                    resolved_peer = dir_chat
                                        .lock()
                                        .ok()
                                        .and_then(|g| g.get(row.peer_id.as_str()).copied());
                                    break;
                                }
                            }
                        }
                        if let Some(target_peer) = resolved_peer {
                            push_chat_item(
                                &ui,
                                ChatMessageItem {
                                    sender: format!("[Privado -> {target}]").into(),
                                    timestamp: format_hms_from_ms(now_ms).into(),
                                    text: text.clone().into(),
                                    is_system: false,
                                },
                            );
                            let h = handle.clone();
                            rt_handle.spawn(async move {
                                let _ = h
                                    .send_command(NetCommand::SendPrivateMessage {
                                        target_peer,
                                        text,
                                    })
                                    .await;
                            });
                        } else {
                            push_chat_item(
                                &ui,
                                ChatMessageItem {
                                    sender: "Error".into(),
                                    timestamp: format_hms_from_ms(now_ms).into(),
                                    text: format!("Par '{target}' no encontrado.").into(),
                                    is_system: true,
                                },
                            );
                        }
                    }
                    IrcCommand::Connect { addr } => {
                        push_chat_item(
                            &ui,
                            ChatMessageItem {
                                sender: "Red".into(),
                                timestamp: format_hms_from_ms(now_ms).into(),
                                text: format!("Conectando a {addr}...").into(),
                                is_system: true,
                            },
                        );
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
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::UpdatePresence {
                                    nickname: new_nick,
                                    status: PresenceStatus::Available,
                                    status_message: String::new(),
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
                        ui.set_active_channel(channel.clone().into());
                        if let Some(model) = ui
                            .get_messages()
                            .as_any()
                            .downcast_ref::<VecModel<ChatMessageItem>>()
                        {
                            model.clear();
                        }
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::JoinChannel { channel, password })
                                .await;
                        });
                    }
                    IrcCommand::Clear => {
                        if let Some(model) = ui
                            .get_messages()
                            .as_any()
                            .downcast_ref::<VecModel<ChatMessageItem>>()
                        {
                            model.clear();
                        }
                        let _ = hist.clear_scope("channel", &active_channel);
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
                            push_chat_item(
                                &ui,
                                ChatMessageItem {
                                    sender: "WHOIS".into(),
                                    timestamp: format_hms_from_ms(now_ms).into(),
                                    text: info_txt.into(),
                                    is_system: true,
                                },
                            );
                        }
                    }
                    IrcCommand::Nudge => {
                        let h = handle.clone();
                        rt_handle.spawn(async move {
                            let _ = h
                                .send_command(NetCommand::SendNudge {
                                    target_peer: None,
                                    scope: ChatScope::Channel(active_channel),
                                })
                                .await;
                        });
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
                        push_chat_item(
                            &ui,
                            ChatMessageItem {
                                sender: "Ayuda".into(),
                                timestamp: format_hms_from_ms(now_ms).into(),
                                text: "Comandos: /me, /msg, /connect, /nick, /topic, /join <#canal> [clave], /mass, /nudge, /whois, /clear".into(),
                                is_system: true,
                            },
                        );
                    }
                },
                ParsedInput::InvalidCommand(err) => {
                    push_chat_item(
                        &ui,
                        ChatMessageItem {
                            sender: "Error".into(),
                            timestamp: format_hms_from_ms(now_ms).into(),
                            text: err.into(),
                            is_system: true,
                        },
                    );
                }
            }
        });
    }

    {
        let h = p2p_handle.clone();
        let rt_h = rt.handle().clone();
        let ui_weak = main_window.as_weak();
        main_window.on_nudge_clicked(move || {
            let ch = ui_weak
                .upgrade()
                .map(|u| u.get_active_channel().to_string())
                .unwrap_or_else(|| "#Main".to_string());
            let hc = h.clone();
            rt_h.spawn(async move {
                let _ = hc
                    .send_command(NetCommand::SendNudge {
                        target_peer: None,
                        scope: ChatScope::Channel(ch),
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
    let dir_events = peer_directory.clone();
    let hist_events = history.clone();
    let cfg_events = shared_config.clone();
    let status_events = current_status.clone();
    let vis_events = is_window_visible.clone();
    let unread_events = unread_count.clone();
    let tray_events = tray_ctrl.clone();
    let prof_events = paths.profile_name.clone();
    let title_events = window_title;

    rt.spawn(async move {
        while let Some(ev) = net_rx.recv().await {
            if let NetEvent::ChannelMessage {
                ref from_peer,
                ref from_nick,
                ref channel,
                ref text,
                timestamp_unix_ms,
            } = ev
            {
                let _ = hist_events.insert_message(&StoredMessage {
                    scope_type: "channel".to_string(),
                    scope_name: channel.clone(),
                    sender_peer_id: from_peer.short_hex(),
                    sender_nick: from_nick.clone(),
                    body: text.clone(),
                    is_system: false,
                    timestamp_unix_ms,
                });
            }

            if let NetEvent::PeerConnected(ref p) = ev
                && let Ok(mut g) = dir_events.lock()
            {
                g.insert(p.peer_id.short_hex(), p.peer_id);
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
                            from_nick, text, ..
                        } => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::PublicMessage);
                            if cfg.notifications.enable_toast && !vis_events.load(Ordering::SeqCst)
                            {
                                show_toast_notification(from_nick, text);
                            }
                        }
                        NetEvent::PrivateMessage {
                            from_nick, text, ..
                        } => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::PrivateMessage);
                            if cfg.notifications.enable_toast && !vis_events.load(Ordering::SeqCst)
                            {
                                show_toast_notification(&format!("Privado · {from_nick}"), text);
                            }
                        }
                        NetEvent::NudgeReceived { from_nick } => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::Nudge);
                            flash_taskbar_by_title(&title_events);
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
                                show_toast_notification(&format!("AVISO · {from_nick}"), text);
                            }
                        }
                        NetEvent::IncomingFileOffer {
                            from_nick,
                            summary_name,
                            ..
                        } => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::FileTransfer);
                            if cfg.notifications.enable_toast {
                                show_toast_notification(
                                    &format!("Archivo de {from_nick}"),
                                    summary_name,
                                );
                            }
                        }
                        NetEvent::PeerConnected(_) => {
                            play_sound_for_event(&cfg.notifications, SoundEvent::PeerPresence);
                        }
                        _ => {}
                    }
                }
            }

            if matches!(
                ev,
                NetEvent::ChannelMessage { .. }
                    | NetEvent::PrivateMessage { .. }
                    | NetEvent::MassMessageReceived { .. }
            ) && !vis_events.load(Ordering::SeqCst)
            {
                let count = unread_events.fetch_add(1, Ordering::SeqCst) + 1;
                tray_events.update_tooltip(&prof_events, count);
            }

            let ui_weak = ui_weak_events.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                match ev {
                    NetEvent::Listening { bind_addr } => {
                        push_chat_item(
                            &ui,
                            ChatMessageItem {
                                sender: "Sistema".into(),
                                timestamp: format_hms_from_ms(now_unix_ms()).into(),
                                text: format!("Escuchando QUIC/TLS 1.3 en {bind_addr}").into(),
                                is_system: true,
                            },
                        );
                    }
                    NetEvent::PeerConnected(peer) => {
                        if let Some(model) = ui
                            .get_peers()
                            .as_any()
                            .downcast_ref::<VecModel<PeerItem>>()
                        {
                            model.push(PeerItem {
                                peer_id: peer.peer_id.short_hex().into(),
                                nickname: peer.nickname.clone().into(),
                                addr: peer.remote_addr.to_string().into(),
                                trust: peer.trust.label().into(),
                                status: status_label(peer.status).into(),
                            });
                        }
                        push_chat_item(
                            &ui,
                            ChatMessageItem {
                                sender: "Sistema".into(),
                                timestamp: format_hms_from_ms(now_unix_ms()).into(),
                                text: format!("{} se conectó ({})", peer.nickname, peer.remote_addr)
                                    .into(),
                                is_system: true,
                            },
                        );
                    }
                    NetEvent::PeerUpdated(peer) => {
                        if let Some(model) = ui
                            .get_peers()
                            .as_any()
                            .downcast_ref::<VecModel<PeerItem>>()
                        {
                            let short = peer.peer_id.short_hex();
                            for i in 0..model.row_count() {
                                if let Some(row) = model.row_data(i)
                                    && row.peer_id.as_str() == short
                                {
                                    model.set_row_data(
                                        i,
                                        PeerItem {
                                            peer_id: short.into(),
                                            nickname: peer.nickname.into(),
                                            addr: peer.remote_addr.to_string().into(),
                                            trust: peer.trust.label().into(),
                                            status: status_label(peer.status).into(),
                                        },
                                    );
                                    break;
                                }
                            }
                        }
                    }
                    NetEvent::PeerDisconnected { peer_id, reason } => {
                        if let Some(model) = ui
                            .get_peers()
                            .as_any()
                            .downcast_ref::<VecModel<PeerItem>>()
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
                        push_chat_item(
                            &ui,
                            ChatMessageItem {
                                sender: "Sistema".into(),
                                timestamp: format_hms_from_ms(now_unix_ms()).into(),
                                text: format!(
                                    "Par {} desconectado: {reason}",
                                    peer_id.short_hex()
                                )
                                .into(),
                                is_system: true,
                            },
                        );
                    }
                    NetEvent::ChannelMessage {
                        from_nick,
                        channel,
                        text,
                        timestamp_unix_ms,
                        ..
                    } => {
                        if ui.get_active_channel().as_str() == channel {
                            let show_ts = ui.get_settings().show_timestamps;
                            push_chat_item(
                                &ui,
                                ChatMessageItem {
                                    sender: from_nick.into(),
                                    timestamp: if show_ts {
                                        format_hms_from_ms(timestamp_unix_ms).into()
                                    } else {
                                        "".into()
                                    },
                                    text: text.into(),
                                    is_system: false,
                                },
                            );
                        }
                    }
                    NetEvent::PrivateMessage {
                        from_nick,
                        text,
                        timestamp_unix_ms,
                    } => {
                        push_chat_item(
                            &ui,
                            ChatMessageItem {
                                sender: format!("[Privado] {from_nick}").into(),
                                timestamp: format_hms_from_ms(timestamp_unix_ms).into(),
                                text: text.into(),
                                is_system: false,
                            },
                        );
                    }
                    NetEvent::ChannelTopicChanged {
                        channel,
                        topic,
                        by_nick,
                    } => {
                        if ui.get_active_channel().as_str() == channel {
                            ui.set_channel_topic(topic.clone().into());
                        }
                        push_chat_item(
                            &ui,
                            ChatMessageItem {
                                sender: "Topic".into(),
                                timestamp: format_hms_from_ms(now_unix_ms()).into(),
                                text: format!("{by_nick} cambió tema de {channel}: {topic}").into(),
                                is_system: true,
                            },
                        );
                    }
                    NetEvent::NudgeReceived { from_nick } => {
                        let _ = ui.show();
                        ui.window().set_minimized(false);
                        push_chat_item(
                            &ui,
                            ChatMessageItem {
                                sender: "ZUMBIDO".into(),
                                timestamp: format_hms_from_ms(now_unix_ms()).into(),
                                text: format!("¡{from_nick} envió un zumbido!").into(),
                                is_system: true,
                            },
                        );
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
                    }
                    NetEvent::FileTransferProgress {
                        transfer_id,
                        file_name,
                        bytes_transferred,
                        total_bytes,
                        outbound,
                    } => {
                        let pct = if total_bytes == 0 {
                            100
                        } else {
                            ((bytes_transferred.saturating_mul(100)) / total_bytes).min(100) as i32
                        };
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
                    NetEvent::FileTransferCompleted {
                        transfer_id,
                        summary_name,
                        outbound,
                    } => {
                        upsert_transfer(
                            &ui,
                            TransferItem {
                                transfer_id: transfer_id as i32,
                                title: summary_name.into(),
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
                        push_chat_item(
                            &ui,
                            ChatMessageItem {
                                sender: "Aviso".into(),
                                timestamp: format_hms_from_ms(now_unix_ms()).into(),
                                text: msg.into(),
                                is_system: true,
                            },
                        );
                    }
                }
            });
        }
    });

    if args.minimized || config.general.start_minimized {
        let _ = main_window.hide();
        if let Err(err) = slint::run_event_loop_until_quit() {
            warn!(error = %err, "Error en event loop Slint");
            return Err(err.into());
        }
    } else if let Err(err) = main_window.run() {
        warn!(error = %err, "El loop de eventos Slint finalizó con error");
        return Err(err.into());
    }

    let _ = rt.block_on(p2p_handle.send_command(NetCommand::Shutdown));
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("Error fatal en LanEco: {err:#}");
        std::process::exit(1);
    }
}
