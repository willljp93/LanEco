//! Modo `--snapshot <CARPETA>`: renderiza las vistas principales de LanEco usando
//! el renderizador por software de Slint (`MinimalSoftwareWindow`), sin abrir ventanas
//! reales, sin red, sin SQLite ni perfil de usuario, y exclusivamente con datos ficticios.

use crate::{
    ChatMessageItem, ChatTabItem, DropzoneItem, MainWindow, PeerItem, RemoteAuditItem,
    RemoteSharePill, RemoteSourceItem, SettingsData, Theme, TransferItem,
};
use anyhow::{Context, Result};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter, set_platform};
use slint::{
    Color, ComponentHandle, Image, ModelRc, PhysicalSize, PlatformError, Rgb8Pixel, Rgba8Pixel,
    SharedPixelBuffer, VecModel,
};
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

const SNAP_WIDTH: u32 = 1280;
const SNAP_HEIGHT: u32 = 800;
const PILL_VIEW_WIDTH: u32 = 420;
const PILL_CTRL_WIDTH: u32 = 568;
const PILL_HEIGHT: u32 = 52;
const PILL_MARGIN: usize = 24;

#[derive(Clone, Copy)]
enum SnapshotTheme {
    Dark,
    Light,
}

impl SnapshotTheme {
    fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    fn mode_index(self) -> i32 {
        match self {
            Self::Light => 1,
            Self::Dark => 2,
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::Dark => "oscuro",
            Self::Light => "claro",
        }
    }
}

struct SnapshotPlatform {
    last_window: Rc<RefCell<Option<Rc<MinimalSoftwareWindow>>>>,
}

impl Platform for SnapshotPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        *self.last_window.borrow_mut() = Some(win.clone());
        Ok(win)
    }
}

pub fn run_snapshots(output_dir: &Path) -> Result<()> {
    fs::create_dir_all(output_dir)
        .with_context(|| format!("No se pudo crear carpeta '{}'", output_dir.display()))?;

    let last_window = Rc::new(RefCell::new(None));
    set_platform(Box::new(SnapshotPlatform {
        last_window: last_window.clone(),
    }))
    .map_err(|err| anyhow::anyhow!("No se pudo inicializar el renderizador software: {err:?}"))?;

    let ui = MainWindow::new().context("No se pudo instanciar MainWindow para snapshots")?;
    let main_win = last_window
        .borrow()
        .clone()
        .context("No se obtuvo MinimalSoftwareWindow para MainWindow")?;
    let _ = ui.window().show();
    main_win.set_size(PhysicalSize::new(SNAP_WIDTH, SNAP_HEIGHT));

    let pill =
        RemoteSharePill::new().context("No se pudo instanciar RemoteSharePill para snapshots")?;
    let pill_win = last_window
        .borrow()
        .clone()
        .context("No se obtuvo MinimalSoftwareWindow para RemoteSharePill")?;
    let _ = pill.window().show();

    let mut saved_files = Vec::new();
    for theme in [SnapshotTheme::Dark, SnapshotTheme::Light] {
        let suffix = theme.suffix();
        let dark = theme.is_dark();

        // 1. Vista principal de chat
        reset_snapshot_state(&ui, theme);
        let chat_buf = render_rgb_window(&main_win, SNAP_WIDTH, SNAP_HEIGHT);
        save_png_rgb(
            &output_dir.join(format!("chat_{suffix}.png")),
            SNAP_WIDTH,
            SNAP_HEIGHT,
            &chat_buf,
        )?;
        saved_files.push(format!("chat_{suffix}.png"));

        // 2. Asistencia remota en modo Solo ver (+ píldora roja compositada)
        reset_snapshot_state(&ui, theme);
        configure_remote_viewer(&ui, false, dark);
        let mut view_buf = render_rgb_window(&main_win, SNAP_WIDTH, SNAP_HEIGHT);
        let view_pill = render_pill_rgba(&pill, &pill_win, false, dark);
        composite_pill_onto_rgb(
            &mut view_buf,
            SNAP_WIDTH as usize,
            SNAP_HEIGHT as usize,
            &view_pill,
            PILL_VIEW_WIDTH as usize,
            PILL_HEIGHT as usize,
            PILL_MARGIN,
        );
        save_png_rgba(
            &output_dir.join(format!("pildora_solo_ver_{suffix}.png")),
            PILL_VIEW_WIDTH,
            PILL_HEIGHT,
            &view_pill,
        )?;
        save_png_rgb(
            &output_dir.join(format!("asistencia_solo_ver_{suffix}.png")),
            SNAP_WIDTH,
            SNAP_HEIGHT,
            &view_buf,
        )?;
        saved_files.push(format!("pildora_solo_ver_{suffix}.png"));
        saved_files.push(format!("asistencia_solo_ver_{suffix}.png"));

        // 3. Control total activo con píldora ámbar compositada
        reset_snapshot_state(&ui, theme);
        configure_remote_viewer(&ui, true, dark);
        let mut ctrl_buf = render_rgb_window(&main_win, SNAP_WIDTH, SNAP_HEIGHT);
        let ctrl_pill = render_pill_rgba(&pill, &pill_win, true, dark);
        composite_pill_onto_rgb(
            &mut ctrl_buf,
            SNAP_WIDTH as usize,
            SNAP_HEIGHT as usize,
            &ctrl_pill,
            PILL_CTRL_WIDTH as usize,
            PILL_HEIGHT as usize,
            PILL_MARGIN,
        );
        save_png_rgba(
            &output_dir.join(format!("pildora_control_{suffix}.png")),
            PILL_CTRL_WIDTH,
            PILL_HEIGHT,
            &ctrl_pill,
        )?;
        save_png_rgb(
            &output_dir.join(format!("control_total_pildora_{suffix}.png")),
            SNAP_WIDTH,
            SNAP_HEIGHT,
            &ctrl_buf,
        )?;
        saved_files.push(format!("pildora_control_{suffix}.png"));
        saved_files.push(format!("control_total_pildora_{suffix}.png"));

        // 4. Ajustes
        reset_snapshot_state(&ui, theme);
        ui.set_show_settings(true);
        ui.set_settings_tab(0);
        let settings_buf = render_rgb_window(&main_win, SNAP_WIDTH, SNAP_HEIGHT);
        save_png_rgb(
            &output_dir.join(format!("ajustes_{suffix}.png")),
            SNAP_WIDTH,
            SNAP_HEIGHT,
            &settings_buf,
        )?;
        saved_files.push(format!("ajustes_{suffix}.png"));

        // 5. Modal: consentimiento de control remoto
        reset_snapshot_state(&ui, theme);
        ui.set_remote_control_consent_peer("Elena Morales".into());
        ui.set_remote_control_consent_initials("EM".into());
        ui.set_remote_control_consent_secs(28);
        ui.set_remote_control_allow_clipboard(false);
        ui.set_remote_control_consent_visible(true);
        let ctrl_modal_buf = render_rgb_window(&main_win, SNAP_WIDTH, SNAP_HEIGHT);
        save_png_rgb(
            &output_dir.join(format!("modal_consentimiento_control_{suffix}.png")),
            SNAP_WIDTH,
            SNAP_HEIGHT,
            &ctrl_modal_buf,
        )?;
        saved_files.push(format!("modal_consentimiento_control_{suffix}.png"));

        // 6. Modal: consentimiento de cambio de monitor
        reset_snapshot_state(&ui, theme);
        configure_remote_viewer(&ui, true, dark);
        ui.set_remote_monitor_switch_consent_peer("Carlos Vega".into());
        ui.set_remote_monitor_switch_consent_monitor("Monitor 2 · 2560x1440".into());
        ui.set_remote_monitor_switch_consent_visible(true);
        let mon_modal_buf = render_rgb_window(&main_win, SNAP_WIDTH, SNAP_HEIGHT);
        save_png_rgb(
            &output_dir.join(format!("modal_cambio_monitor_{suffix}.png")),
            SNAP_WIDTH,
            SNAP_HEIGHT,
            &mon_modal_buf,
        )?;
        saved_files.push(format!("modal_cambio_monitor_{suffix}.png"));

        // 7. Modal: selector de pantalla / ventana a compartir
        reset_snapshot_state(&ui, theme);
        ui.set_remote_picker_peer("Sofía Reyes".into());
        ui.set_remote_selected_source_idx(0);
        ui.set_remote_picker_visible(true);
        let picker_buf = render_rgb_window(&main_win, SNAP_WIDTH, SNAP_HEIGHT);
        save_png_rgb(
            &output_dir.join(format!("modal_selector_fuente_{suffix}.png")),
            SNAP_WIDTH,
            SNAP_HEIGHT,
            &picker_buf,
        )?;
        saved_files.push(format!("modal_selector_fuente_{suffix}.png"));
    }

    println!(
        "Snapshots generados ({}) en '{}':",
        saved_files.len(),
        output_dir.display()
    );
    for name in &saved_files {
        println!("  - {name}");
    }
    Ok(())
}

fn render_rgb_window(win: &Rc<MinimalSoftwareWindow>, width: u32, height: u32) -> Vec<Rgb8Pixel> {
    let total = (width as usize) * (height as usize);
    let mut buf = vec![Rgb8Pixel::new(0, 0, 0); total];
    win.request_redraw();
    slint::platform::update_timers_and_animations();
    win.draw_if_needed(|renderer| {
        renderer.render(&mut buf, width as usize);
    });
    win.request_redraw();
    slint::platform::update_timers_and_animations();
    win.draw_if_needed(|renderer| {
        renderer.render(&mut buf, width as usize);
    });
    buf
}

fn render_pill_rgba(
    pill: &RemoteSharePill,
    pill_win: &Rc<MinimalSoftwareWindow>,
    control_active: bool,
    dark: bool,
) -> Vec<PremultipliedRgbaColor> {
    let width = if control_active {
        PILL_CTRL_WIDTH
    } else {
        PILL_VIEW_WIDTH
    };
    pill_win.set_size(PhysicalSize::new(width, PILL_HEIGHT));
    pill.set_peer_nick("Elena Morales".into());
    pill.set_duration_text("04:18".into());
    pill.set_control_active(control_active);
    pill.set_pill_minimized(false);
    pill.global::<Theme>()
        .set_active_theme_mode(if dark { 2 } else { 1 });

    let mut buf =
        vec![PremultipliedRgbaColor::default(); (width as usize) * (PILL_HEIGHT as usize)];
    pill_win.request_redraw();
    slint::platform::update_timers_and_animations();
    pill_win.draw_if_needed(|renderer| {
        renderer.render(&mut buf, width as usize);
    });
    buf
}

fn reset_snapshot_state(ui: &MainWindow, theme: SnapshotTheme) {
    let dark = theme.is_dark();
    ui.invoke_set_os_dark_mode(dark);
    ui.invoke_apply_theme_mode(theme.mode_index());
    ui.invoke_apply_appearance(
        1,
        0,
        1,
        true,
        0,
        1,
        0,
        if dark {
            Color::from_rgb_u8(30, 41, 59)
        } else {
            Color::from_rgb_u8(241, 245, 249)
        },
    );
    ui.invoke_apply_material_settings(0, 0, 0.55, 0.94);

    ui.set_window_title_text("LanEco".into());
    ui.set_local_peer_short("demo0001".into());
    ui.set_local_peer_full("demo0001-0000-0000-0000-000000000001".into());
    ui.set_nickname("Mateo".into());
    ui.set_status_message("Disponible en la oficina".into());
    ui.set_status_index(0);
    ui.set_active_profile("demo".into());
    ui.set_quic_port(45555);
    ui.set_storage_info("Modo snapshot ficticio (sin disco ni red)".into());
    ui.set_available_nics_text("Ethernet (192.0.2.10)".into());
    ui.set_trusted_peers_summary("Elena Morales, Carlos Vega".into());
    ui.set_blocked_peers_summary("Ninguno".into());
    ui.set_remote_blocked_summary("Ninguno".into());
    ui.set_remote_codec_note("AV1 HW disponible · respaldo HEVC / H.264".into());
    ui.set_performance_profile_status("Automático".into());
    ui.set_app_build_label("LanEco v0.2.4 · snapshot (demo)".into());
    ui.set_chat_font_px(14.0);
    ui.set_layout_style(1);
    ui.set_show_avatars_in_chat(true);
    ui.set_message_density(0);
    ui.set_bubble_radius(1);

    ui.set_show_settings(false);
    ui.set_show_details_panel(true);
    ui.set_details_tab(0);
    ui.set_overlay_sidebars(false);
    ui.set_show_global_search(false);
    ui.set_show_in_chat_search(false);
    ui.set_show_channel_join(false);
    ui.set_show_mass_compose(false);
    ui.set_show_poll_composer(false);
    ui.set_show_clear_confirm(false);
    ui.set_show_discard_confirm(false);
    ui.set_show_leave_confirm(false);
    ui.set_show_channel_topic_modal(false);
    ui.set_show_header_overflow(false);
    ui.set_show_attach_menu(false);
    ui.set_show_emoji_picker(false);
    ui.set_show_firewall_banner(false);
    ui.set_explorer_send_visible(false);
    ui.set_mass_banner("".into());
    ui.set_typing_hint("".into());
    ui.set_toast_text("".into());

    ui.set_remote_active(false);
    ui.set_remote_is_viewing(false);
    ui.set_remote_viewer_detached(false);
    ui.set_remote_control_active(false);
    ui.set_remote_control_pending(false);
    ui.set_remote_clipboard_allowed(false);
    ui.set_remote_clipboard_auto_sync(false);
    ui.set_remote_input_captured(false);
    ui.set_remote_control_banner("".into());
    ui.set_remote_multi_monitor(true);
    ui.set_remote_consent_visible(false);
    ui.set_remote_control_consent_visible(false);
    ui.set_remote_control_allow_clipboard(false);
    ui.set_remote_monitor_switch_consent_visible(false);
    ui.set_remote_picker_visible(false);

    ui.set_channels(ModelRc::new(VecModel::from(vec![
        "#Main".into(),
        "#Soporte".into(),
        "#Proyectos".into(),
    ])));
    ui.set_active_channel("#Main".into());
    ui.set_channel_topic("Coordinación general del equipo (datos ficticios)".into());
    ui.set_private_target_id("".into());
    ui.set_private_target_nick("".into());
    ui.set_pinned_banner_text("Reunión semanal hoy a las 16:00 · Revisión de versión 0.2.4".into());
    ui.set_pinned_banner_count(1);

    ui.set_settings(build_demo_settings(theme));
    ui.set_peers(build_demo_peers());
    ui.set_chat_tabs(build_demo_tabs());
    ui.set_messages(build_demo_messages());
    ui.set_transfers(build_demo_transfers());
    ui.set_dropzone_items(build_demo_dropzone());
    ui.set_remote_sources(build_demo_sources());
    ui.set_remote_audit_entries(build_demo_audit());
}

fn configure_remote_viewer(ui: &MainWindow, control_active: bool, dark: bool) {
    ui.set_private_target_id("demo-elena".into());
    ui.set_private_target_nick("Elena Morales".into());
    ui.set_remote_active(true);
    ui.set_remote_is_viewing(true);
    ui.set_remote_viewer_detached(false);
    ui.set_remote_viewer_title("Elena Morales · Monitor 1".into());
    ui.set_remote_viewer_image(make_demo_desktop_image(960, 540, dark));
    ui.set_remote_viewer_fit(true);
    ui.set_remote_viewer_zoom(1.0);
    ui.set_remote_viewer_show_stats(true);
    ui.set_remote_multi_monitor(true);
    ui.set_remote_control_active(control_active);
    ui.set_remote_input_captured(control_active);
    ui.set_remote_clipboard_allowed(control_active);
    if control_active {
        ui.set_remote_viewer_status("Controlando · Sesión cifrada QUIC".into());
        ui.set_remote_viewer_stats("1920x1080 · 60 fps · AV1 HW · RTT 8 ms · dec 3.2 ms".into());
        ui.set_remote_control_banner(
            "Control activo: Ctrl+Alt suelta el foco · Ctrl+Alt+Shift+L frena el control.".into(),
        );
    } else {
        ui.set_remote_viewer_status("Solo ver · Esperando permiso de control".into());
        ui.set_remote_viewer_stats("1920x1080 · 60 fps · HEVC HW · RTT 10 ms · dec 4.1 ms".into());
        ui.set_remote_control_banner("".into());
    }
}

fn build_demo_settings(theme: SnapshotTheme) -> SettingsData {
    SettingsData {
        nickname: "Mateo".into(),
        language_index: 0,
        explorer_context_menu: true,
        close_to_tray: true,
        check_firewall: true,
        global_hotkey: "Ctrl+Shift+L".into(),
        quic_port: "45555".into(),
        discovery_port: "45556".into(),
        enable_mdns: true,
        enable_multicast: true,
        multicast_group: "239.255.77.1".into(),
        enable_broadcast: true,
        peer_timeout_secs: "30".into(),
        enable_toast: true,
        respect_dnd: true,
        toast_app_name: "LanEco".into(),
        toast_show_preview: true,
        toast_show_channel: true,
        save_history: true,
        send_typing: true,
        auto_away_minutes: "10".into(),
        download_dir: "C:\\Users\\Demo\\Downloads\\LanEco".into(),
        auto_accept_max_mb: "50".into(),
        theme_index: theme.mode_index(),
        font_size: "14".into(),
        show_timestamps: true,
        layout_index: 1,
        accent_source_index: 1,
        accent_index: 0,
        show_avatars_in_chat: true,
        message_density: 0,
        bubble_radius: 1,
        window_material: 1,
        surface_tint: 55.0,
        floating_opacity: 94.0,
        ptt_hotkey: "F9".into(),
        dnd_start_hour: "22:00".into(),
        dnd_end_hour: "08:00".into(),
        enable_shared_dropzone: true,
        enable_shared_clipboard: true,
        dropzone_max_mb: "100".into(),
        enter_to_send: true,
        remote_enabled: true,
        remote_codec_index: 0,
        remote_accel_index: 0,
        remote_quality_index: 0,
        remote_show_stats: true,
        remote_show_indicator: true,
        ..Default::default()
    }
}

fn build_demo_peers() -> ModelRc<PeerItem> {
    ModelRc::new(VecModel::from(vec![
        PeerItem {
            peer_id: "demo-elena".into(),
            nickname: "Elena Morales".into(),
            addr: "192.0.2.21:45555".into(),
            trust: "Verificado".into(),
            status: "Disponible".into(),
            status_message: "Revisando informes".into(),
            avatar: make_demo_avatar(16, 185, 129),
            has_avatar: true,
        },
        PeerItem {
            peer_id: "demo-carlos".into(),
            nickname: "Carlos Vega".into(),
            addr: "192.0.2.34:45555".into(),
            trust: "Verificado".into(),
            status: "Ausente".into(),
            status_message: "En reunión breve".into(),
            avatar: make_demo_avatar(59, 130, 246),
            has_avatar: true,
        },
        PeerItem {
            peer_id: "demo-sofia".into(),
            nickname: "Sofía Reyes".into(),
            addr: "192.0.2.48:45555".into(),
            trust: "Nuevo".into(),
            status: "Disponible".into(),
            status_message: "Soporte técnico".into(),
            avatar: make_demo_avatar(139, 92, 246),
            has_avatar: true,
        },
    ]))
}

fn build_demo_tabs() -> ModelRc<ChatTabItem> {
    ModelRc::new(VecModel::from(vec![
        ChatTabItem {
            id: "#Main".into(),
            title: "#Main".into(),
            kind: "main".into(),
            unread: 0,
            closable: false,
            is_typing: false,
        },
        ChatTabItem {
            id: "#Soporte".into(),
            title: "#Soporte".into(),
            kind: "channel".into(),
            unread: 2,
            closable: true,
            is_typing: false,
        },
        ChatTabItem {
            id: "demo-elena".into(),
            title: "Elena Morales".into(),
            kind: "private".into(),
            unread: 0,
            closable: true,
            is_typing: true,
        },
    ]))
}

fn build_demo_messages() -> ModelRc<ChatMessageItem> {
    ModelRc::new(VecModel::from(vec![
        ChatMessageItem {
            msg_id: 1,
            db_id: 1,
            wire_id: "w1".into(),
            sender_id: "demo-elena".into(),
            sender_full_id: "demo-elena-full".into(),
            sender: "Elena Morales".into(),
            timestamp: "09:41".into(),
            date_label: "Hoy".into(),
            text: "Buenos días equipo, ya subí el resumen de la reunión al buzón compartido."
                .into(),
            display_text:
                "Buenos días equipo, ya subí el resumen de la reunión al buzón compartido.".into(),
            avatar: make_demo_avatar(16, 185, 129),
            has_avatar: true,
            is_own: false,
            is_group_first: true,
            is_group_last: true,
            is_channel_scope: true,
            author_color: Color::from_rgb_u8(16, 185, 129),
            react_0_emoji: "👍".into(),
            react_0_count: 3,
            react_0_mine: true,
            react_summary_text: "👍 3".into(),
            ..Default::default()
        },
        ChatMessageItem {
            msg_id: 2,
            db_id: 2,
            wire_id: "w2".into(),
            sender_id: "demo0001".into(),
            sender_full_id: "demo0001-full".into(),
            sender: "Mateo".into(),
            timestamp: "09:43".into(),
            text: "Perfecto. Para probar dos nodos en local basta este comando:".into(),
            display_text: "Perfecto. Para probar dos nodos en local basta este comando:".into(),
            reply_sender: "Elena Morales".into(),
            reply_text: "Buenos días equipo, ya subí el resumen...".into(),
            display_reply_text: "Buenos días equipo, ya subí el resumen...".into(),
            reply_author_color: Color::from_rgb_u8(16, 185, 129),
            reply_target_id: 1,
            is_own: true,
            is_group_first: true,
            is_group_last: true,
            is_channel_scope: true,
            delivery_status: 2,
            has_code_block: true,
            code_lang: "cmd".into(),
            code_body: "laneco.exe --portable --profile nodo2 --port 45556".into(),
            display_code_body: "laneco.exe --portable --profile nodo2 --port 45556".into(),
            author_color: Color::from_rgb_u8(0, 120, 212),
            ..Default::default()
        },
        ChatMessageItem {
            msg_id: 3,
            db_id: 3,
            wire_id: "w3".into(),
            sender_id: "demo-carlos".into(),
            sender_full_id: "demo-carlos-full".into(),
            sender: "Carlos Vega".into(),
            timestamp: "09:45".into(),
            text: "".into(),
            display_text: "".into(),
            avatar: make_demo_avatar(59, 130, 246),
            has_avatar: true,
            is_own: false,
            is_group_first: true,
            is_group_last: true,
            is_channel_scope: true,
            author_color: Color::from_rgb_u8(59, 130, 246),
            has_poll: true,
            poll_id: "poll-demo-1".into(),
            poll_question: "¿A qué hora revisamos la asistencia remota?".into(),
            poll_total_votes: 5,
            poll_opt_0_text: "15:00".into(),
            poll_opt_0_votes: 1,
            poll_opt_0_pct: 20,
            poll_opt_1_text: "16:00".into(),
            poll_opt_1_votes: 3,
            poll_opt_1_pct: 60,
            poll_opt_1_mine: true,
            poll_opt_2_text: "17:00".into(),
            poll_opt_2_votes: 1,
            poll_opt_2_pct: 20,
            ..Default::default()
        },
        ChatMessageItem {
            msg_id: 4,
            db_id: 4,
            wire_id: "w4".into(),
            sender_id: "demo-sofia".into(),
            sender_full_id: "demo-sofia-full".into(),
            sender: "Sofía Reyes".into(),
            timestamp: "09:48".into(),
            text: "Confirmado, dejo también el archivo de guía actualizado.".into(),
            display_text: "Confirmado, dejo también el archivo de guía actualizado.".into(),
            avatar: make_demo_avatar(139, 92, 246),
            has_avatar: true,
            has_file: true,
            file_meta: "guia_equipo_demo.pdf · 2.4 MB · BLAKE3 verificado".into(),
            is_own: false,
            is_group_first: true,
            is_group_last: true,
            is_channel_scope: true,
            author_color: Color::from_rgb_u8(139, 92, 246),
            ..Default::default()
        },
    ]))
}

fn build_demo_transfers() -> ModelRc<TransferItem> {
    ModelRc::new(VecModel::from(vec![
        TransferItem {
            transfer_id: 101,
            title: "guia_equipo_demo.pdf".into(),
            progress_percent: 68,
            status_text: "Recibiendo · 1.6 / 2.4 MB".into(),
            is_active: true,
            ..Default::default()
        },
        TransferItem {
            transfer_id: 102,
            title: "notas_version_023.md".into(),
            progress_percent: 100,
            status_text: "Completado · BLAKE3 OK".into(),
            saved_path: "C:\\Users\\Demo\\Downloads\\notas_version_023.md".into(),
            ..Default::default()
        },
    ]))
}

fn build_demo_dropzone() -> ModelRc<DropzoneItem> {
    ModelRc::new(VecModel::from(vec![DropzoneItem {
        item_id: "dz-1".into(),
        owner_id: "demo-elena".into(),
        owner_nick: "Elena Morales".into(),
        file_name: "resumen_semanal_demo.pdf".into(),
        size_text: "1.8 MB".into(),
        is_own: false,
        is_folder: false,
    }]))
}

fn build_demo_sources() -> ModelRc<RemoteSourceItem> {
    ModelRc::new(VecModel::from(vec![
        RemoteSourceItem {
            id: "mon:0".into(),
            name: "Monitor 1 · Principal".into(),
            resolution: "1920 × 1080".into(),
            is_window: false,
            is_primary: true,
        },
        RemoteSourceItem {
            id: "mon:1".into(),
            name: "Monitor 2 · Secundario".into(),
            resolution: "2560 × 1440".into(),
            is_window: false,
            is_primary: false,
        },
        RemoteSourceItem {
            id: "win:1001".into(),
            name: "Ventana · Informe Q4 (demo)".into(),
            resolution: "1280 × 720".into(),
            is_window: true,
            is_primary: false,
        },
    ]))
}

fn build_demo_audit() -> ModelRc<RemoteAuditItem> {
    ModelRc::new(VecModel::from(vec![
        RemoteAuditItem {
            peer_nick: "Elena Morales".into(),
            peer_short_id: "demo-ele".into(),
            role_label: "Asistencia recibida".into(),
            access_label: "Control total".into(),
            time_label: "Hoy 09:20".into(),
            duration_label: "04:18".into(),
            stop_reason: "Detenido por el anfitrión".into(),
            had_control: true,
        },
        RemoteAuditItem {
            peer_nick: "Carlos Vega".into(),
            peer_short_id: "demo-car".into(),
            role_label: "Compartiste pantalla".into(),
            access_label: "Solo ver".into(),
            time_label: "Ayer 17:05".into(),
            duration_label: "02:42".into(),
            stop_reason: "Desconexión normal".into(),
            had_control: false,
        },
    ]))
}

fn make_demo_avatar(r: u8, g: u8, b: u8) -> Image {
    let size = 64u32;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(size, size);
    let data = buf.make_mut_slice();
    let half = (size as f32) * 0.5;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - half;
            let dy = y as f32 + 0.5 - half;
            let dist = (dx * dx + dy * dy).sqrt();
            let alpha = ((half - dist).clamp(0.0, 1.0) * 255.0) as u8;
            let shade = 0.85 + 0.15 * (1.0 - y as f32 / size as f32);
            data[(y * size + x) as usize] = Rgba8Pixel::new(
                (r as f32 * shade).min(255.0) as u8,
                (g as f32 * shade).min(255.0) as u8,
                (b as f32 * shade).min(255.0) as u8,
                alpha,
            );
        }
    }
    Image::from_rgba8(buf)
}

fn make_demo_desktop_image(width: u32, height: u32, dark: bool) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let data = buf.make_mut_slice();
    for y in 0..height {
        let ty = y as f32 / height as f32;
        for x in 0..width {
            let tx = x as f32 / width as f32;
            let (mut r, mut g, mut b) = if dark {
                (
                    18.0 + 30.0 * tx + 16.0 * ty,
                    28.0 + 48.0 * ty,
                    56.0 + 70.0 * tx,
                )
            } else {
                (
                    190.0 + 35.0 * tx,
                    214.0 + 28.0 * ty,
                    242.0 + 10.0 * (1.0 - ty),
                )
            };
            // Barra de tareas simulada
            if y > height.saturating_sub(42) {
                if dark {
                    r = 22.0;
                    g = 26.0;
                    b = 36.0;
                } else {
                    r = 232.0;
                    g = 238.0;
                    b = 247.0;
                }
            } else if (110..850).contains(&x) && (72..442).contains(&y) {
                // Ventana ficticia en el escritorio remoto
                let is_header = y < 106;
                if is_header {
                    if dark {
                        r = 39.0;
                        g = 48.0;
                        b = 68.0;
                    } else {
                        r = 224.0;
                        g = 233.0;
                        b = 246.0;
                    }
                } else if dark {
                    r = 28.0;
                    g = 33.0;
                    b = 46.0;
                } else {
                    r = 250.0;
                    g = 252.0;
                    b = 255.0;
                }
                // Líneas simuladas de contenido dentro de la ventana
                let in_line_x = (150..760).contains(&x);
                let in_sidebar = (130..290).contains(&x) && (116..432).contains(&y);
                if in_sidebar {
                    if dark {
                        r = 34.0;
                        g = 40.0;
                        b = 54.0;
                    } else {
                        r = 239.0;
                        g = 243.0;
                        b = 249.0;
                    }
                } else if in_line_x && (140..158).contains(&y) {
                    r = 0.0;
                    g = 120.0;
                    b = 212.0;
                } else if in_line_x
                    && ((184..196).contains(&y)
                        || (214..226).contains(&y)
                        || (244..256).contains(&y))
                {
                    if dark {
                        r = 88.0;
                        g = 104.0;
                        b = 132.0;
                    } else {
                        r = 198.0;
                        g = 208.0;
                        b = 224.0;
                    }
                }
            }
            data[(y * width + x) as usize] = Rgba8Pixel::new(
                r.clamp(0.0, 255.0) as u8,
                g.clamp(0.0, 255.0) as u8,
                b.clamp(0.0, 255.0) as u8,
                255,
            );
        }
    }
    Image::from_rgba8(buf)
}

fn composite_pill_onto_rgb(
    dst: &mut [Rgb8Pixel],
    dst_w: usize,
    dst_h: usize,
    src: &[PremultipliedRgbaColor],
    src_w: usize,
    src_h: usize,
    margin: usize,
) {
    if dst_w < src_w || dst_h < src_h {
        return;
    }
    let ox = dst_w.saturating_sub(src_w + margin);
    let oy = dst_h.saturating_sub(src_h + margin);
    for sy in 0..src_h {
        let dy = oy + sy;
        if dy >= dst_h {
            continue;
        }
        for sx in 0..src_w {
            let dx = ox + sx;
            if dx >= dst_w {
                continue;
            }
            let p = src[sy * src_w + sx];
            if p.alpha == 0 {
                continue;
            }
            let d = &mut dst[dy * dst_w + dx];
            let inv = 255u16.saturating_sub(u16::from(p.alpha));
            d.r = (u16::from(p.red) + (u16::from(d.r) * inv) / 255).min(255) as u8;
            d.g = (u16::from(p.green) + (u16::from(d.g) * inv) / 255).min(255) as u8;
            d.b = (u16::from(p.blue) + (u16::from(d.b) * inv) / 255).min(255) as u8;
        }
    }
}

fn save_png_rgb(path: &Path, width: u32, height: u32, pixels: &[Rgb8Pixel]) -> Result<()> {
    let bytes = encode_png_rgb(width, height, pixels);
    fs::write(path, bytes).with_context(|| format!("No se pudo escribir PNG '{}'", path.display()))
}

fn save_png_rgba(
    path: &Path,
    width: u32,
    height: u32,
    pixels: &[PremultipliedRgbaColor],
) -> Result<()> {
    let bytes = encode_png_rgba(width, height, pixels);
    fs::write(path, bytes).with_context(|| format!("No se pudo escribir PNG '{}'", path.display()))
}

fn encode_png_rgb(width: u32, height: u32, pixels: &[Rgb8Pixel]) -> Vec<u8> {
    let row_bytes = (width as usize) * 3;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw.push(0); // filtro PNG None
        let row = &pixels[y * (width as usize)..(y + 1) * (width as usize)];
        for p in row {
            raw.push(p.r);
            raw.push(p.g);
            raw.push(p.b);
        }
    }
    encode_png_raw(width, height, 2, &raw)
}

fn encode_png_rgba(width: u32, height: u32, pixels: &[PremultipliedRgbaColor]) -> Vec<u8> {
    let row_bytes = (width as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw.push(0); // filtro PNG None
        let row = &pixels[y * (width as usize)..(y + 1) * (width as usize)];
        for p in row {
            if p.alpha == 0 {
                raw.extend_from_slice(&[0, 0, 0, 0]);
            } else if p.alpha == 255 {
                raw.extend_from_slice(&[p.red, p.green, p.blue, 255]);
            } else {
                let a = u16::from(p.alpha);
                let r = ((u16::from(p.red) * 255 + a / 2) / a).min(255) as u8;
                let g = ((u16::from(p.green) * 255 + a / 2) / a).min(255) as u8;
                let b = ((u16::from(p.blue) * 255 + a / 2) / a).min(255) as u8;
                raw.extend_from_slice(&[r, g, b, p.alpha]);
            }
        }
    }
    encode_png_raw(width, height, 6, &raw)
}

fn encode_png_raw(width: u32, height: u32, color_type: u8, raw_scanlines: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw_scanlines.len() + 128);
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // 8 bits por canal
    ihdr[9] = color_type; // 2=RGB, 6=RGBA
    ihdr[10] = 0; // deflate
    ihdr[11] = 0; // filter adaptive
    ihdr[12] = 0; // non-interlaced
    write_png_chunk(&mut out, b"IHDR", &ihdr);

    let zlib = zlib_stored(raw_scanlines);
    write_png_chunk(&mut out, b"IDAT", &zlib);
    write_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    let len = data.len() as u32;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut crc = 0xFFFF_FFFFu32;
    for &b in chunk_type.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn zlib_stored(data: &[u8]) -> Vec<u8> {
    const MAX_BLOCK: usize = 65_535;
    let block_count = data.len().div_ceil(MAX_BLOCK).max(1);
    let mut out = Vec::with_capacity(data.len() + block_count * 5 + 6);
    // Cabecera zlib estándar (CMF=0x78, FLG=0x01: deflate, sin diccionario, check válido)
    out.extend_from_slice(&[0x78, 0x01]);
    if data.is_empty() {
        out.push(0x01); // bloque final vacío
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    } else {
        let mut offset = 0;
        while offset < data.len() {
            let end = (offset + MAX_BLOCK).min(data.len());
            let chunk = &data[offset..end];
            let is_final = end == data.len();
            let len = chunk.len() as u16;
            out.push(if is_final { 0x01 } else { 0x00 });
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(chunk);
            offset = end;
        }
    }
    let adler = adler32(data);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_png_rgb_and_rgba_headers() {
        let rgb = vec![
            Rgb8Pixel::new(10, 20, 30),
            Rgb8Pixel::new(200, 150, 100),
            Rgb8Pixel::new(0, 120, 212),
            Rgb8Pixel::new(255, 255, 255),
        ];
        let png_rgb = encode_png_rgb(2, 2, &rgb);
        assert_eq!(&png_rgb[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png_rgb[12..16], b"IHDR");
        assert_eq!(&png_rgb[16..20], &2u32.to_be_bytes());
        assert_eq!(&png_rgb[20..24], &2u32.to_be_bytes());
        assert_eq!(png_rgb[25], 2); // RGB
        assert_eq!(&png_rgb[png_rgb.len() - 8..png_rgb.len() - 4], b"IEND");

        let rgba = vec![
            PremultipliedRgbaColor {
                red: 128,
                green: 64,
                blue: 0,
                alpha: 128,
            },
            PremultipliedRgbaColor::default(),
        ];
        let png_rgba = encode_png_rgba(2, 1, &rgba);
        assert_eq!(&png_rgba[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(png_rgba[25], 6); // RGBA
        assert!(png_rgba.len() > 40);
    }

    #[test]
    fn composites_premultiplied_pill_alpha_correctly() {
        let mut dst = vec![Rgb8Pixel::new(100, 100, 100); 16];
        let src = vec![
            PremultipliedRgbaColor {
                red: 128,
                green: 0,
                blue: 0,
                alpha: 128,
            },
            PremultipliedRgbaColor::default(),
        ];
        composite_pill_onto_rgb(&mut dst, 4, 4, &src, 2, 1, 0);
        // Esquina inferior derecha: fila 3, cols 2..4
        assert_eq!(dst[3 * 4 + 2].r, 177);
        assert_eq!(dst[3 * 4 + 2].g, 49);
        assert_eq!(dst[3 * 4 + 3], Rgb8Pixel::new(100, 100, 100));
    }

    #[test]
    fn adler32_matches_known_vector() {
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }
}
