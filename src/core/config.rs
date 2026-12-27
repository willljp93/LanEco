use crate::core::protocol::PresenceStatus;
use crate::core::remote::{AccelPreference, CodecPreference, RemoteQuality};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub network: NetworkConfig,
    pub notifications: NotificationsConfig,
    pub privacy: PrivacyConfig,
    pub transfers: TransfersConfig,
    pub appearance: AppearanceConfig,
    pub window: WindowConfig,
    pub remote: RemoteAssistanceConfig,
}

pub const PILL_EXPANDED_W: u32 = 452;
pub const PILL_EXPANDED_H: u32 = 52;
pub const PILL_MINI_SIZE: u32 = 48;

pub fn pill_bounds_for_mode(minimized: bool) -> (u32, u32) {
    if minimized {
        (PILL_MINI_SIZE, PILL_MINI_SIZE)
    } else {
        (PILL_EXPANDED_W, PILL_EXPANDED_H)
    }
}

pub fn clamp_pill_position(
    x: i32,
    y: i32,
    pill_w: u32,
    pill_h: u32,
    work: MonitorRect,
) -> (i32, i32) {
    let margin = 8;
    let pw = i32::try_from(pill_w).unwrap_or(0);
    let ph = i32::try_from(pill_h).unwrap_or(0);
    let min_x = work.left.saturating_add(margin);
    let min_y = work.top.saturating_add(margin);
    let max_x = work.right.saturating_sub(pw + margin).max(min_x);
    let max_y = work.bottom.saturating_sub(ph + margin).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

pub fn default_pill_position(pill_w: u32, pill_h: u32, work: MonitorRect) -> (i32, i32) {
    let pw = i32::try_from(pill_w).unwrap_or(0);
    let centered_x = work.left + (work.right - work.left - pw) / 2;
    let top_y = work.top.saturating_add(16);
    clamp_pill_position(centered_x, top_y, pill_w, pill_h, work)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteAssistanceConfig {
    pub enabled: bool,
    pub preferred_codec: CodecPreference,
    pub accel_preference: AccelPreference,
    pub default_quality: RemoteQuality,
    pub show_stats_by_default: bool,
    pub blocked_peer_ids: Vec<String>,
    pub pill_x: Option<i32>,
    pub pill_y: Option<i32>,
    pub pill_minimized: bool,
    pub show_watching_indicator: bool,
}

impl Default for RemoteAssistanceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            preferred_codec: CodecPreference::Auto,
            accel_preference: AccelPreference::Auto,
            default_quality: RemoteQuality::Auto,
            show_stats_by_default: false,
            blocked_peer_ids: Vec::new(),
            pill_x: None,
            pill_y: None,
            pill_minimized: false,
            show_watching_indicator: true,
        }
    }
}

impl RemoteAssistanceConfig {
    pub fn is_peer_blocked(&self, peer_id_or_short: &str) -> bool {
        let needle = peer_id_or_short.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return false;
        }
        self.blocked_peer_ids.iter().any(|id| {
            let norm = id.trim().to_ascii_lowercase();
            norm == needle || norm.starts_with(&needle) || needle.starts_with(&norm)
        })
    }

    /// Alterna el bloqueo de peticiones remotas para un contacto (sin bloquear el chat).
    /// Devuelve `true` si el contacto quedó bloqueado.
    pub fn toggle_peer_blocked(&mut self, peer_id_hex: &str) -> bool {
        let norm = peer_id_hex.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return false;
        }
        if let Some(pos) = self
            .blocked_peer_ids
            .iter()
            .position(|id| id.trim().to_ascii_lowercase() == norm)
        {
            self.blocked_peer_ids.remove(pos);
            false
        } else {
            self.blocked_peer_ids.push(norm);
            true
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppLanguage {
    #[default]
    Es,
    En,
}

fn default_nickname() -> String {
    std::env::var("USERNAME")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Usuario".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub nickname: String,
    pub language: AppLanguage,
    pub status: PresenceStatus,
    pub status_message: String,
    pub avatar_path: Option<PathBuf>,
    pub launch_on_windows_startup: bool,
    pub explorer_context_menu: bool,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    pub close_to_tray_notice_shown: bool,
    pub check_firewall_on_startup: bool,
    pub global_hotkey: String,
    pub ptt_hotkey: String,
    pub dnd_schedule_enabled: bool,
    pub dnd_start_hour: u8,
    pub dnd_end_hour: u8,
    pub dnd_auto_fullscreen: bool,
    pub dnd_allow_trusted_urgent: bool,
    pub enter_to_send: bool,
    pub drafts: BTreeMap<String, String>,
    pub saved_channels: Vec<String>,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            nickname: default_nickname(),
            language: AppLanguage::Es,
            status: PresenceStatus::Available,
            status_message: String::new(),
            avatar_path: None,
            launch_on_windows_startup: false,
            explorer_context_menu: true,
            start_minimized: false,
            close_to_tray: false,
            close_to_tray_notice_shown: false,
            check_firewall_on_startup: true,
            global_hotkey: "Ctrl+Alt+L".to_string(),
            ptt_hotkey: "F9".to_string(),
            dnd_schedule_enabled: false,
            dnd_start_hour: 22,
            dnd_end_hour: 8,
            dnd_auto_fullscreen: false,
            dnd_allow_trusted_urgent: true,
            enter_to_send: true,
            drafts: BTreeMap::new(),
            saved_channels: vec!["#Main".to_string()],
        }
    }
}

/// Decisión determinista al cerrar la ventana principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowCloseDecision {
    QuitApp,
    MinimizeToTray { show_first_time_notice: bool },
}

pub fn decide_window_close_action(
    close_to_tray: bool,
    notice_already_shown: bool,
) -> WindowCloseDecision {
    if close_to_tray {
        WindowCloseDecision::MinimizeToTray {
            show_first_time_notice: !notice_already_shown,
        }
    } else {
        WindowCloseDecision::QuitApp
    }
}

/// Normaliza un nombre de canal (`#canal`) para deduplicar de forma insensible a mayúsculas.
pub fn normalize_channel_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('#').trim();
    if trimmed.is_empty() {
        return None;
    }
    let clean: String = trimmed
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .take(40)
        .collect();
    if clean.is_empty() {
        return None;
    }
    if clean.eq_ignore_ascii_case("main") {
        Some("#Main".to_string())
    } else {
        Some(format!("#{}", clean.to_lowercase()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub quic_port: u16,
    pub discovery_port: u16,
    pub enable_mdns: bool,
    pub enable_multicast: bool,
    pub multicast_group: String,
    pub enable_broadcast_fallback: bool,
    pub preferred_interface: Option<String>,
    pub static_peers: Vec<String>,
    pub heartbeat_interval_secs: u64,
    pub peer_timeout_secs: u64,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            quic_port: 45555,
            discovery_port: 45554,
            enable_mdns: true,
            enable_multicast: true,
            multicast_group: "239.255.77.88".to_string(),
            enable_broadcast_fallback: true,
            preferred_interface: None,
            static_peers: Vec::new(),
            heartbeat_interval_secs: 10,
            peer_timeout_secs: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundRule {
    pub enabled: bool,
    pub custom_wav_path: Option<PathBuf>,
}

impl Default for SoundRule {
    fn default() -> Self {
        Self {
            enabled: true,
            custom_wav_path: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SoundsConfig {
    pub public_message: SoundRule,
    pub private_message: SoundRule,
    pub file_transfer: SoundRule,
    pub peer_presence: SoundRule,
    pub nudge: SoundRule,
    pub mass_message: SoundRule,
    pub incoming_call: SoundRule,
    pub ui_interactions: SoundRule,
    pub remote_request: SoundRule,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationsConfig {
    pub enable_toast: bool,
    pub respect_windows_dnd: bool,
    pub allow_mass_message_popups: bool,
    pub mute_all: bool,
    pub nudge_cooldown_secs: u64,
    pub toast_app_name: String,
    pub toast_show_preview: bool,
    pub toast_show_channel: bool,
    pub muted_channels: Vec<String>,
    pub show_channel_leave_notices: bool,
    pub sounds: SoundsConfig,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self {
            enable_toast: true,
            respect_windows_dnd: true,
            allow_mass_message_popups: true,
            mute_all: false,
            nudge_cooldown_secs: 15,
            toast_app_name: "LanEco".to_string(),
            toast_show_preview: true,
            toast_show_channel: true,
            muted_channels: Vec::new(),
            show_channel_leave_notices: true,
            sounds: SoundsConfig::default(),
        }
    }
}

impl NotificationsConfig {
    pub fn is_channel_muted(&self, ch: &str) -> bool {
        self.muted_channels
            .iter()
            .any(|c| c.eq_ignore_ascii_case(ch))
    }

    // Alterna el estado silenciado de un canal para persistir la lista de canales silenciados.
    pub fn toggle_channel_mute(&mut self, ch: &str) -> bool {
        if let Some(pos) = self
            .muted_channels
            .iter()
            .position(|c| c.eq_ignore_ascii_case(ch))
        {
            self.muted_channels.remove(pos);
            false
        } else {
            self.muted_channels.push(ch.to_string());
            true
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct TrustedPeerEntry {
    pub peer_id: String,
    pub public_key_hex: String,
    pub alias: Option<String>,
    pub verified_at_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    pub save_history: bool,
    pub ephemeral_mode: bool,
    pub send_typing_indicator: bool,
    pub show_deleted_placeholder: bool,
    pub auto_away_minutes: u32,
    pub max_history_messages: usize,
    pub trusted_peers: Vec<TrustedPeerEntry>,
    pub blocked_peer_ids: Vec<String>,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            save_history: true,
            ephemeral_mode: false,
            send_typing_indicator: true,
            show_deleted_placeholder: true,
            auto_away_minutes: 5,
            max_history_messages: 5000,
            trusted_peers: Vec::new(),
            blocked_peer_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TransferAcceptPolicy {
    #[default]
    AskAlways,
    AutoAcceptTrusted,
    AutoAcceptBelowLimit,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum FileConflictPolicy {
    #[default]
    Rename,
    Overwrite,
    Skip,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MediaAutoDownload {
    Never,
    #[default]
    TrustedOnly,
    Always,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TransfersConfig {
    pub download_dir: Option<PathBuf>,
    pub accept_policy: TransferAcceptPolicy,
    pub media_auto_download: MediaAutoDownload,
    pub auto_accept_max_mb: u64,
    pub bandwidth_limit_kbps: Option<u32>,
    pub conflict_policy: FileConflictPolicy,
    pub enable_shared_dropzone: bool,
    pub enable_shared_clipboard: bool,
    pub dropzone_max_mb: u64,
}

impl Default for TransfersConfig {
    fn default() -> Self {
        Self {
            download_dir: None,
            accept_policy: TransferAcceptPolicy::AskAlways,
            media_auto_download: MediaAutoDownload::TrustedOnly,
            auto_accept_max_mb: 25,
            bandwidth_limit_kbps: None,
            conflict_policy: FileConflictPolicy::Rename,
            enable_shared_dropzone: true,
            enable_shared_clipboard: true,
            dropzone_max_mb: 100,
        }
    }
}

pub const MIN_WINDOW_WIDTH: u32 = 450;
pub const MIN_WINDOW_HEIGHT: u32 = 432;
pub const DEFAULT_WINDOW_WIDTH: u32 = 1180;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 760;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WindowConfig {
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            width: DEFAULT_WINDOW_WIDTH,
            height: DEFAULT_WINDOW_HEIGHT,
            x: None,
            y: None,
            maximized: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl MonitorRect {
    pub fn width(self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestoredWindowGeometry {
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
}

/// Valida la geometría guardada contra las áreas de trabajo visibles de los monitores.
/// Si la posición previa queda fuera de pantalla o en un monitor desconectado, centra con
/// el tamaño por defecto.
pub fn validate_window_geometry(
    saved: &WindowConfig,
    monitors: &[MonitorRect],
) -> RestoredWindowGeometry {
    let base_w = if saved.width == 0 {
        DEFAULT_WINDOW_WIDTH
    } else {
        saved.width.max(MIN_WINDOW_WIDTH)
    };
    let base_h = if saved.height == 0 {
        DEFAULT_WINDOW_HEIGHT
    } else {
        saved.height.max(MIN_WINDOW_HEIGHT)
    };

    let Some(primary) = monitors.first().copied() else {
        return RestoredWindowGeometry {
            width: base_w,
            height: base_h,
            x: None,
            y: None,
            maximized: saved.maximized,
        };
    };

    if let (Some(sx), Some(sy)) = (saved.x, saved.y) {
        let sw = i32::try_from(base_w).unwrap_or(DEFAULT_WINDOW_WIDTH as i32);
        let sh = i32::try_from(base_h).unwrap_or(DEFAULT_WINDOW_HEIGHT as i32);
        let matched = monitors.iter().copied().find(|m| {
            let inter_w = (sx + sw).min(m.right) - sx.max(m.left);
            let inter_h = (sy + sh).min(m.bottom) - sy.max(m.top);
            inter_w >= 120 && inter_h >= 80 && sy >= m.top - 16 && sy <= m.bottom - 48
        });

        if let Some(mon) = matched {
            let mon_w = u32::try_from(mon.width().max(1)).unwrap_or(DEFAULT_WINDOW_WIDTH);
            let mon_h = u32::try_from(mon.height().max(1)).unwrap_or(DEFAULT_WINDOW_HEIGHT);
            let w = base_w.min(mon_w).max(MIN_WINDOW_WIDTH.min(mon_w));
            let h = base_h.min(mon_h).max(MIN_WINDOW_HEIGHT.min(mon_h));
            let max_x = (mon.right - i32::try_from(w).unwrap_or(0)).max(mon.left);
            let max_y = (mon.bottom - i32::try_from(h).unwrap_or(0)).max(mon.top);
            return RestoredWindowGeometry {
                width: w,
                height: h,
                x: Some(sx.clamp(mon.left, max_x)),
                y: Some(sy.clamp(mon.top, max_y)),
                maximized: saved.maximized,
            };
        }

        // Posición previa fuera de los monitores visibles: centrar con tamaño por defecto.
        let mon_w = u32::try_from(primary.width().max(1)).unwrap_or(DEFAULT_WINDOW_WIDTH);
        let mon_h = u32::try_from(primary.height().max(1)).unwrap_or(DEFAULT_WINDOW_HEIGHT);
        let w = DEFAULT_WINDOW_WIDTH
            .min(mon_w)
            .max(MIN_WINDOW_WIDTH.min(mon_w));
        let h = DEFAULT_WINDOW_HEIGHT
            .min(mon_h)
            .max(MIN_WINDOW_HEIGHT.min(mon_h));
        let cx = primary.left + (primary.width() - i32::try_from(w).unwrap_or(0)) / 2;
        let cy = primary.top + (primary.height() - i32::try_from(h).unwrap_or(0)) / 2;
        return RestoredWindowGeometry {
            width: w,
            height: h,
            x: Some(cx.max(primary.left)),
            y: Some(cy.max(primary.top)),
            maximized: saved.maximized,
        };
    }

    let mon_w = u32::try_from(primary.width().max(1)).unwrap_or(DEFAULT_WINDOW_WIDTH);
    let mon_h = u32::try_from(primary.height().max(1)).unwrap_or(DEFAULT_WINDOW_HEIGHT);
    let w = base_w.min(mon_w).max(MIN_WINDOW_WIDTH.min(mon_w));
    let h = base_h.min(mon_h).max(MIN_WINDOW_HEIGHT.min(mon_h));
    let cx = primary.left + (primary.width() - i32::try_from(w).unwrap_or(0)) / 2;
    let cy = primary.top + (primary.height() - i32::try_from(h).unwrap_or(0)) / 2;
    RestoredWindowGeometry {
        width: w,
        height: h,
        x: Some(cx.max(primary.left)),
        y: Some(cy.max(primary.top)),
        maximized: saved.maximized,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AppearanceConfig {
    pub theme: ThemeMode,
    pub chat_font_size: u8,
    pub show_timestamps: bool,
    pub short_timestamps: bool,
    pub time_format: TimeFormat,
    pub message_layout: MessageLayout,
    pub accent_source: AccentSource,
    pub accent_index: u8,
    pub show_avatars_in_chat: bool,
    pub message_density: u8,
    pub bubble_radius: u8,
    /// Material de ventana DWM: 0 = Sólido, 1 = Mica, 2 = Acrylic, 3 = Mica Alt (Tabbed)
    pub window_material: u8,
    /// Intensidad de tinte de superficies Fluent (10..=90)
    pub surface_tint: u8,
    /// Opacidad de capas flotantes: pop-ups, notificaciones y barras overlay (50..=100)
    pub floating_opacity: u8,
    /// Si true, fuerza barras laterales en modo overlay siempre (por defecto automático responsivo)
    pub overlay_sidebars: bool,
    pub chat_bg_preset: u8,
    pub chat_bg_custom: String,
    pub recent_emojis: Vec<String>,
    pub reduce_transparency: bool,
    pub reduce_animations: bool,
    pub performance_profile: PerformanceProfile,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PerformanceProfile {
    #[default]
    Auto,
    Full,
    Balanced,
    Lite,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            chat_font_size: 14,
            show_timestamps: true,
            short_timestamps: true,
            time_format: TimeFormat::System,
            message_layout: MessageLayout::Bubbles,
            accent_source: AccentSource::System,
            accent_index: 0,
            show_avatars_in_chat: true,
            message_density: 0,
            bubble_radius: 1,
            window_material: 1,
            surface_tint: 55,
            floating_opacity: 90,
            overlay_sidebars: false,
            chat_bg_preset: 0,
            chat_bg_custom: "#1E293B".to_string(),
            recent_emojis: Vec::new(),
            reduce_transparency: false,
            reduce_animations: false,
            performance_profile: PerformanceProfile::Auto,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct AppearanceConfigRaw {
    theme: Option<ThemeMode>,
    chat_font_size: Option<u8>,
    show_timestamps: Option<bool>,
    short_timestamps: Option<bool>,
    time_format: Option<TimeFormat>,
    message_layout: Option<MessageLayout>,
    accent_source: Option<AccentSource>,
    accent_index: Option<u8>,
    show_avatars_in_chat: Option<bool>,
    message_density: Option<u8>,
    bubble_radius: Option<u8>,
    window_material: Option<u8>,
    surface_tint: Option<u8>,
    floating_opacity: Option<u8>,
    overlay_sidebars: Option<bool>,
    chat_bg_preset: Option<u8>,
    chat_bg_custom: Option<String>,
    recent_emojis: Option<Vec<String>>,
    reduce_transparency: Option<bool>,
    reduce_animations: Option<bool>,
    performance_profile: Option<PerformanceProfile>,
    // Campos heredados para migración transparente sin perder configuración previa
    glass_effect: Option<bool>,
    acrylic_opacity: Option<u8>,
    notification_opacity: Option<u8>,
    window_opacity: Option<u8>,
    blur_intensity: Option<u8>,
    backdrop_style: Option<u8>,
}

impl From<AppearanceConfigRaw> for AppearanceConfig {
    fn from(raw: AppearanceConfigRaw) -> Self {
        let def = AppearanceConfig::default();
        let window_material = if let Some(m) = raw.window_material {
            m.min(3)
        } else if raw.glass_effect == Some(false) || raw.blur_intensity == Some(0) {
            0
        } else {
            match raw.backdrop_style {
                Some(1) => 1,
                Some(2) => 2,
                Some(0) => {
                    if raw.window_opacity.is_some_and(|w| w < 100) {
                        2
                    } else {
                        1
                    }
                }
                _ => def.window_material,
            }
        };

        let surface_tint = if let Some(t) = raw.surface_tint {
            t.clamp(10, 90)
        } else if let Some(w) = raw.window_opacity {
            if w < 100 {
                w.clamp(10, 90)
            } else {
                def.surface_tint
            }
        } else {
            def.surface_tint
        };

        let floating_opacity = if let Some(f) = raw.floating_opacity {
            if f < 50 { 90 } else { f.clamp(50, 100) }
        } else if let Some(a) = raw.acrylic_opacity {
            if a < 50 { 90 } else { a.clamp(50, 100) }
        } else if let Some(n) = raw.notification_opacity {
            if n < 50 { 90 } else { n.clamp(50, 100) }
        } else {
            def.floating_opacity
        };

        let accent_source = if let Some(src) = raw.accent_source {
            src
        } else if raw.accent_index.is_some_and(|i| i > 0) {
            AccentSource::Preset
        } else {
            AccentSource::System
        };

        let mut recent_emojis = Vec::new();
        if let Some(raw_list) = raw.recent_emojis {
            for em in raw_list {
                let clean = em.trim();
                if !clean.is_empty() && !recent_emojis.iter().any(|x| x == clean) {
                    recent_emojis.push(clean.to_string());
                    if recent_emojis.len() >= 24 {
                        break;
                    }
                }
            }
        }

        Self {
            theme: raw.theme.unwrap_or(def.theme),
            chat_font_size: raw
                .chat_font_size
                .unwrap_or(def.chat_font_size)
                .clamp(10, 26),
            show_timestamps: raw.show_timestamps.unwrap_or(def.show_timestamps),
            short_timestamps: raw.short_timestamps.unwrap_or(def.short_timestamps),
            time_format: raw.time_format.unwrap_or(def.time_format),
            message_layout: raw.message_layout.unwrap_or(def.message_layout),
            accent_source,
            accent_index: raw.accent_index.unwrap_or(def.accent_index).min(4),
            show_avatars_in_chat: raw.show_avatars_in_chat.unwrap_or(def.show_avatars_in_chat),
            message_density: raw.message_density.unwrap_or(def.message_density).min(2),
            bubble_radius: raw.bubble_radius.unwrap_or(def.bubble_radius).min(2),
            window_material,
            surface_tint,
            floating_opacity,
            overlay_sidebars: raw.overlay_sidebars.unwrap_or(def.overlay_sidebars),
            chat_bg_preset: raw.chat_bg_preset.unwrap_or(def.chat_bg_preset).min(10),
            chat_bg_custom: raw.chat_bg_custom.unwrap_or(def.chat_bg_custom),
            recent_emojis,
            reduce_transparency: raw.reduce_transparency.unwrap_or(def.reduce_transparency),
            reduce_animations: raw.reduce_animations.unwrap_or(def.reduce_animations),
            performance_profile: raw.performance_profile.unwrap_or(def.performance_profile),
        }
    }
}

impl<'de> Deserialize<'de> for AppearanceConfig {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = AppearanceConfigRaw::deserialize(deserializer)?;
        Ok(Self::from(raw))
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum TimeFormat {
    #[default]
    System,
    H24,
    H12,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum AccentSource {
    #[default]
    System,
    Preset,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum MessageLayout {
    Compact,
    #[default]
    Bubbles,
    Cards,
    Irc,
    #[serde(alias = "whatsapp", alias = "telegram")]
    Messenger,
}

impl AppConfig {
    /// Carga `config.toml` respaldando a `.bak` si está corrupto y volviendo a valores por defecto.
    pub fn load_or_create_with_warning(
        path: &Path,
        default_downloads_dir: &Path,
    ) -> Result<(Self, Option<String>)> {
        if path.exists() {
            let content = match fs::read_to_string(path) {
                Ok(c) => c,
                Err(err) => {
                    let bak_path = path.with_extension("toml.bak");
                    let _ = fs::copy(path, &bak_path);
                    let mut cfg = AppConfig::default();
                    cfg.transfers.download_dir = Some(default_downloads_dir.to_path_buf());
                    let _ = cfg.save(path);
                    let msg = format!(
                        "No se pudo leer la configuración ({err}). Se respaldó en {} \
                         y se restauraron los valores por defecto.",
                        bak_path.display()
                    );
                    return Ok((cfg, Some(msg)));
                }
            };
            match toml::from_str::<AppConfig>(&content) {
                Ok(mut cfg) => {
                    if cfg.transfers.download_dir.is_none() {
                        cfg.transfers.download_dir = Some(default_downloads_dir.to_path_buf());
                    }
                    Ok((cfg, None))
                }
                Err(err) => {
                    let bak_path = path.with_extension("toml.bak");
                    let _ = fs::copy(path, &bak_path);
                    let mut cfg = AppConfig::default();
                    cfg.transfers.download_dir = Some(default_downloads_dir.to_path_buf());
                    let _ = cfg.save(path);
                    let msg = format!(
                        "La configuración estaba dañada ({err}). Se guardó una copia en {} \
                         y se usaron los valores por defecto.",
                        bak_path.display()
                    );
                    Ok((cfg, Some(msg)))
                }
            }
        } else {
            let mut cfg = AppConfig::default();
            cfg.transfers.download_dir = Some(default_downloads_dir.to_path_buf());
            cfg.save(path)?;
            Ok((cfg, None))
        }
    }

    /// Carga `config.toml` o crea uno nuevo con valores por defecto si no existe.
    #[allow(dead_code)]
    pub fn load_or_create(path: &Path, default_downloads_dir: &Path) -> Result<Self> {
        Ok(Self::load_or_create_with_warning(path, default_downloads_dir)?.0)
    }

    /// Guardado atómico en disco con copia `.bak` sin borrar el archivo destino antes de renombrar.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Error creando directorio de config {:?}", parent))?;
        }
        let serialized = toml::to_string_pretty(self)
            .context("No se pudo serializar AppConfig a formato TOML")?;
        let tmp_path = path.with_extension("toml.tmp");
        let bak_path = path.with_extension("toml.bak");
        {
            let mut file = fs::File::create(&tmp_path)
                .with_context(|| format!("Error creando archivo temporal {:?}", tmp_path))?;
            file.write_all(serialized.as_bytes())
                .with_context(|| format!("Error escribiendo archivo temporal {:?}", tmp_path))?;
            file.sync_all()
                .with_context(|| format!("Error sincronizando archivo temporal {:?}", tmp_path))?;
        }
        if path.exists() {
            let _ = fs::copy(path, &bak_path);
        }
        #[cfg(windows)]
        {
            // En Windows, rename no siempre reemplaza un destino existente; movemos el destino
            // a un respaldo temporal (sin borrarlo) y si rename falla restauramos inmediatamente.
            let old_swap = path.with_extension("toml.old");
            if path.exists() {
                if old_swap.exists() {
                    let _ = fs::remove_file(&old_swap);
                }
                fs::rename(path, &old_swap)
                    .with_context(|| format!("Error preparando reemplazo de {:?}", path))?;
                if let Err(err) = fs::rename(&tmp_path, path) {
                    let _ = fs::rename(&old_swap, path);
                    let _ = fs::remove_file(&tmp_path);
                    return Err(err)
                        .with_context(|| format!("Error reemplazando config en {:?}", path));
                }
                let _ = fs::remove_file(&old_swap);
            } else {
                fs::rename(&tmp_path, path)
                    .with_context(|| format!("Error renombrando {:?} a {:?}", tmp_path, path))?;
            }
        }
        #[cfg(not(windows))]
        {
            fs::rename(&tmp_path, path)
                .with_context(|| format!("Error renombrando {:?} a {:?}", tmp_path, path))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_legacy_appearance_toml_safely() {
        let legacy = r##"
[appearance]
theme = "dark"
accent_index = 2
glass_effect = true
backdrop_style = 0
window_opacity = 70
acrylic_opacity = 65
notification_opacity = 90
blur_intensity = 80
chat_bg_opacity = 50
chat_bg_preset = 3
chat_bg_custom = "#123456"
"##;
        let cfg: AppConfig = toml::from_str(legacy).expect("Debe migrar config heredada");
        assert_eq!(cfg.appearance.theme, ThemeMode::Dark);
        assert_eq!(cfg.appearance.accent_source, AccentSource::Preset);
        assert_eq!(cfg.appearance.accent_index, 2);
        assert_eq!(cfg.appearance.window_material, 2); // Acrylic por window_opacity < 100
        assert_eq!(cfg.appearance.surface_tint, 70);
        assert_eq!(cfg.appearance.floating_opacity, 65);
        assert_eq!(cfg.appearance.chat_bg_preset, 3);
        assert_eq!(cfg.appearance.chat_bg_custom, "#123456");

        let legacy_solid = r#"
[appearance]
theme = "light"
glass_effect = false
blur_intensity = 0
"#;
        let cfg_solid: AppConfig = toml::from_str(legacy_solid).expect("Debe migrar modo sólido");
        assert_eq!(cfg_solid.appearance.theme, ThemeMode::Light);
        assert_eq!(cfg_solid.appearance.window_material, 0);
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct SidebarBreakpoints {
        left_overlay: bool,
        right_overlay: bool,
    }

    const SIDEBAR_LEFT_OVERLAY_PX: f32 = 650.0;
    const SIDEBAR_RIGHT_OFFSET_PX: f32 = 180.0;
    const SIDEBAR_HYSTERESIS_PX: f32 = 24.0;

    fn compute_responsive_sidebars(
        width_px: f32,
        prev_left_overlay: bool,
        prev_right_overlay: bool,
        always_overlay: bool,
    ) -> SidebarBreakpoints {
        if always_overlay {
            return SidebarBreakpoints {
                left_overlay: true,
                right_overlay: true,
            };
        }
        let left_threshold_px = SIDEBAR_LEFT_OVERLAY_PX;
        let right_threshold_px = left_threshold_px + SIDEBAR_RIGHT_OFFSET_PX;
        let left_overlay = if prev_left_overlay {
            width_px < left_threshold_px + SIDEBAR_HYSTERESIS_PX
        } else {
            width_px <= left_threshold_px
        };
        let right_overlay = if prev_right_overlay {
            width_px < right_threshold_px + SIDEBAR_HYSTERESIS_PX
        } else {
            width_px <= right_threshold_px
        };
        SidebarBreakpoints {
            left_overlay,
            right_overlay,
        }
    }

    #[test]
    fn sidebar_breakpoints_apply_hysteresis_without_oscillation() {
        assert!(NotificationsConfig::default().show_channel_leave_notices);

        // Umbral fijo: izquierda 650 px, derecha 830 px, histéresis +24 px
        let wide = compute_responsive_sidebars(900.0, false, false, false);
        assert!(!wide.left_overlay);
        assert!(!wide.right_overlay);

        let med = compute_responsive_sidebars(800.0, wide.left_overlay, wide.right_overlay, false);
        assert!(!med.left_overlay);
        assert!(med.right_overlay);

        let hold_right =
            compute_responsive_sidebars(845.0, med.left_overlay, med.right_overlay, false);
        assert!(!hold_right.left_overlay);
        assert!(hold_right.right_overlay);

        let narrow = compute_responsive_sidebars(640.0, false, true, false);
        assert!(narrow.left_overlay);
        assert!(narrow.right_overlay);

        let hold_left =
            compute_responsive_sidebars(665.0, narrow.left_overlay, narrow.right_overlay, false);
        assert!(hold_left.left_overlay);
        assert!(hold_left.right_overlay);

        let release_left = compute_responsive_sidebars(674.0, true, true, false);
        assert!(!release_left.left_overlay);
        assert!(release_left.right_overlay);

        // La casilla «siempre superpuestas» prevalece sobre los umbrales fijos
        let forced = compute_responsive_sidebars(1600.0, false, false, true);
        assert!(forced.left_overlay && forced.right_overlay);

        // Configuraciones antiguas con sidebar_overlay_width siguen cargando sin error
        let legacy: AppearanceConfig = toml::from_str(
            r#"
            overlay_sidebars = false
            sidebar_overlay_width = 850
            "#,
        )
        .expect("Debe ignorar el campo heredado sidebar_overlay_width");
        assert!(!legacy.overlay_sidebars);
    }

    #[test]
    fn toggle_channel_mute_adds_and_removes_case_insensitively() {
        let mut notif = NotificationsConfig::default();
        assert!(!notif.is_channel_muted("#General"));
        assert!(notif.toggle_channel_mute("#General"));
        assert!(notif.is_channel_muted("#general"));
        assert!(!notif.toggle_channel_mute("#general"));
        assert!(!notif.is_channel_muted("#General"));
    }

    #[test]
    fn window_geometry_validation_clamps_and_recovers_offscreen() {
        let monitors = vec![
            MonitorRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            },
            MonitorRect {
                left: 1920,
                top: 0,
                right: 3840,
                bottom: 1040,
            },
        ];

        // Caso válido en monitor secundario
        let valid = WindowConfig {
            width: 1000,
            height: 700,
            x: Some(2100),
            y: Some(120),
            maximized: false,
        };
        let restored = validate_window_geometry(&valid, &monitors);
        assert_eq!(restored.width, 1000);
        assert_eq!(restored.height, 700);
        assert_eq!(restored.x, Some(2100));
        assert_eq!(restored.y, Some(120));

        // Caso monitor desconectado / fuera de pantalla: centra con tamaño por defecto
        let offscreen = WindowConfig {
            width: 950,
            height: 620,
            x: Some(4500),
            y: Some(200),
            maximized: false,
        };
        let recovered = validate_window_geometry(&offscreen, &monitors);
        assert_eq!(recovered.width, DEFAULT_WINDOW_WIDTH);
        assert_eq!(recovered.height, DEFAULT_WINDOW_HEIGHT);
        assert_eq!(recovered.x, Some((1920 - DEFAULT_WINDOW_WIDTH as i32) / 2));
        assert_eq!(recovered.y, Some((1040 - DEFAULT_WINDOW_HEIGHT as i32) / 2));

        // Caso tamaño por debajo del mínimo: aplica mínimo utilizable
        let tiny = WindowConfig {
            width: 200,
            height: 150,
            x: Some(50),
            y: Some(50),
            maximized: false,
        };
        let clamped = validate_window_geometry(&tiny, &monitors);
        assert_eq!(clamped.width, 450);
        assert_eq!(clamped.height, 432);
        assert_eq!(clamped.width, MIN_WINDOW_WIDTH);
        assert_eq!(clamped.height, MIN_WINDOW_HEIGHT);
    }

    #[test]
    fn migrates_whatsapp_telegram_layout_and_accent_source_and_time_format() {
        let wa: AppearanceConfig =
            toml::from_str("message_layout = \"whatsapp\"\naccent_index = 0\n")
                .expect("Debe migrar whatsapp -> messenger");
        assert_eq!(wa.message_layout, MessageLayout::Messenger);
        assert_eq!(wa.accent_source, AccentSource::System);
        assert_eq!(wa.time_format, TimeFormat::System);

        let tg: AppearanceConfig = toml::from_str(
            "message_layout = \"telegram\"\naccent_index = 3\ntime_format = \"h12\"",
        )
        .expect("Debe migrar telegram -> messenger");
        assert_eq!(tg.message_layout, MessageLayout::Messenger);
        assert_eq!(tg.accent_source, AccentSource::Preset);
        assert_eq!(tg.accent_index, 3);
        assert_eq!(tg.time_format, TimeFormat::H12);

        let explicit_sys: AppearanceConfig = toml::from_str(
            "accent_source = \"system\"\naccent_index = 4\nrecent_emojis = [\"👍\", \"\", \"👍\"]",
        )
        .expect("Debe respetar accent_source explicito");
        assert_eq!(explicit_sys.accent_source, AccentSource::System);
        assert_eq!(explicit_sys.recent_emojis, vec!["👍".to_string()]);
    }

    #[test]
    fn corrupt_config_backs_up_to_bak_and_atomic_save_preserves_bak() {
        let dir = std::env::temp_dir().join(format!("laneco_cfg_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("crear tmp dir");
        let cfg_path = dir.join("config.toml");
        let dl_dir = dir.join("downloads");
        fs::write(&cfg_path, "esto = [no es toml valido").expect("escribir corrupto");

        let (cfg, warning) =
            AppConfig::load_or_create_with_warning(&cfg_path, &dl_dir).expect("recuperar");
        assert!(warning.is_some());
        assert!(cfg_path.with_extension("toml.bak").exists());
        assert_eq!(cfg.transfers.download_dir, Some(dl_dir));

        let mut updated = cfg.clone();
        updated.general.nickname = "Segundo".to_string();
        updated.save(&cfg_path).expect("guardado atómico");
        let bak_text = fs::read_to_string(cfg_path.with_extension("toml.bak")).expect("leer bak");
        assert!(!bak_text.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalizes_channel_names_consistently() {
        assert_eq!(normalize_channel_name("main"), Some("#Main".to_string()));
        assert_eq!(
            normalize_channel_name("  #MAIN "),
            Some("#Main".to_string())
        );
        assert_eq!(
            normalize_channel_name("Soporte Técnico"),
            Some("#soportetécnico".to_string())
        );
        assert_eq!(normalize_channel_name("###   "), None);
    }

    #[test]
    fn close_to_tray_defaults_false_and_persists_with_notice_flag() {
        let def = GeneralConfig::default();
        assert!(!def.close_to_tray);
        assert!(!def.close_to_tray_notice_shown);

        assert_eq!(
            decide_window_close_action(false, false),
            WindowCloseDecision::QuitApp
        );
        assert_eq!(
            decide_window_close_action(false, true),
            WindowCloseDecision::QuitApp
        );
        assert_eq!(
            decide_window_close_action(true, false),
            WindowCloseDecision::MinimizeToTray {
                show_first_time_notice: true
            }
        );
        assert_eq!(
            decide_window_close_action(true, true),
            WindowCloseDecision::MinimizeToTray {
                show_first_time_notice: false
            }
        );

        let mut cfg = AppConfig::default();
        cfg.general.close_to_tray = true;
        cfg.general.close_to_tray_notice_shown = true;
        let raw = toml::to_string(&cfg).expect("serializar config");
        let parsed: AppConfig = toml::from_str(&raw).expect("deserializar config");
        assert!(parsed.general.close_to_tray);
        assert!(parsed.general.close_to_tray_notice_shown);
    }

    #[test]
    fn pill_position_clamps_to_screen_and_persists_state() {
        let laptop = MonitorRect {
            left: 0,
            top: 0,
            right: 1366,
            bottom: 728,
        };
        let (ew, eh) = pill_bounds_for_mode(false);
        assert_eq!((ew, eh), (PILL_EXPANDED_W, PILL_EXPANDED_H));
        let (mw, mh) = pill_bounds_for_mode(true);
        assert_eq!((mw, mh), (PILL_MINI_SIZE, PILL_MINI_SIZE));

        // Expandir un círculo guardado cerca del borde derecho reubica la píldora completa dentro.
        let (cx, cy) = clamp_pill_position(1340, 700, ew, eh, laptop);
        assert_eq!(cx, 1366 - ew as i32 - 8);
        assert_eq!(cy, 728 - eh as i32 - 8);

        // Valores negativos (monitor desconectado) regresan al margen visible.
        let (nx, ny) = clamp_pill_position(-500, -200, ew, eh, laptop);
        assert_eq!((nx, ny), (8, 8));

        // Posición por defecto centrada arriba dentro del área útil.
        let (dx, dy) = default_pill_position(ew, eh, laptop);
        assert!(dx >= 8 && dx + ew as i32 <= 1366 - 8);
        assert_eq!(dy, 16);

        // Persistencia TOML de posición y estado minimizado.
        let mut cfg = AppConfig::default();
        assert!(!cfg.remote.pill_minimized);
        assert_eq!(cfg.remote.pill_x, None);
        assert_eq!(cfg.remote.pill_y, None);
        cfg.remote.pill_x = Some(912);
        cfg.remote.pill_y = Some(640);
        cfg.remote.pill_minimized = true;
        let raw = toml::to_string(&cfg).expect("serializar config pill");
        let parsed: AppConfig = toml::from_str(&raw).expect("deserializar config pill");
        assert_eq!(parsed.remote.pill_x, Some(912));
        assert_eq!(parsed.remote.pill_y, Some(640));
        assert!(parsed.remote.pill_minimized);
    }

    #[test]
    fn watching_indicator_defaults_true_and_persists_false() {
        let def = RemoteAssistanceConfig::default();
        assert!(def.show_watching_indicator);

        let legacy: AppConfig = toml::from_str("[remote]\nenabled = true\n").expect("legacy");
        assert!(legacy.remote.show_watching_indicator);

        let mut cfg = AppConfig::default();
        cfg.remote.show_watching_indicator = false;
        let raw = toml::to_string(&cfg).expect("serializar config indicator");
        let parsed: AppConfig = toml::from_str(&raw).expect("deserializar config indicator");
        assert!(!parsed.remote.show_watching_indicator);
    }
}
