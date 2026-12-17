use crate::core::protocol::PresenceStatus;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub nickname: String,
    pub status: PresenceStatus,
    pub status_message: String,
    pub avatar_path: Option<PathBuf>,
    pub launch_on_windows_startup: bool,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    pub language: AppLanguage,
    pub check_firewall_on_startup: bool,
    pub global_hotkey: String,
    pub ptt_hotkey: String,
    pub dnd_schedule_enabled: bool,
    pub dnd_start_hour: u8,
    pub dnd_end_hour: u8,
    pub dnd_auto_fullscreen: bool,
    pub dnd_allow_trusted_urgent: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            nickname: crate::platform::windows::default_windows_nickname(),
            status: PresenceStatus::Available,
            status_message: String::new(),
            avatar_path: None,
            launch_on_windows_startup: false,
            start_minimized: false,
            close_to_tray: true,
            language: AppLanguage::Es,
            check_firewall_on_startup: true,
            global_hotkey: "Ctrl+Alt+V".to_string(),
            ptt_hotkey: "Ctrl+Space".to_string(),
            dnd_schedule_enabled: false,
            dnd_start_hour: 22,
            dnd_end_hour: 8,
            dnd_auto_fullscreen: true,
            dnd_allow_trusted_urgent: true,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub quic_port: u16,
    pub enable_mdns: bool,
    pub enable_multicast: bool,
    pub multicast_group: String,
    pub discovery_port: u16,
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
            enable_mdns: true,
            enable_multicast: true,
            multicast_group: "239.255.77.88".to_string(),
            discovery_port: 45554,
            enable_broadcast_fallback: true,
            preferred_interface: None,
            static_peers: Vec::new(),
            heartbeat_interval_secs: 5,
            peer_timeout_secs: 18,
        }
    }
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
    pub sounds: SoundEventsConfig,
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
            sounds: SoundEventsConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundEventsConfig {
    pub public_message: SoundRule,
    pub private_message: SoundRule,
    pub file_transfer: SoundRule,
    pub peer_presence: SoundRule,
    pub nudge: SoundRule,
    pub mass_message: SoundRule,
    pub incoming_call: SoundRule,
    pub ui_interactions: SoundRule,
}

impl Default for SoundEventsConfig {
    fn default() -> Self {
        Self {
            public_message: SoundRule::enabled_default(),
            private_message: SoundRule::enabled_default(),
            file_transfer: SoundRule::enabled_default(),
            peer_presence: SoundRule {
                enabled: false,
                custom_wav_path: None,
            },
            nudge: SoundRule::enabled_default(),
            mass_message: SoundRule::enabled_default(),
            incoming_call: SoundRule::enabled_default(),
            ui_interactions: SoundRule::enabled_default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SoundRule {
    pub enabled: bool,
    pub custom_wav_path: Option<PathBuf>,
}

impl SoundRule {
    fn enabled_default() -> Self {
        Self {
            enabled: true,
            custom_wav_path: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    pub save_history: bool,
    pub max_history_messages: usize,
    pub ephemeral_mode: bool,
    pub send_typing_indicator: bool,
    pub auto_away_minutes: u32,
    pub show_deleted_placeholder: bool,
    pub trusted_peers: Vec<TrustedPeerEntry>,
    pub blocked_peer_ids: Vec<String>,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            save_history: true,
            max_history_messages: 5_000,
            ephemeral_mode: false,
            send_typing_indicator: true,
            auto_away_minutes: 10,
            show_deleted_placeholder: true,
            trusted_peers: Vec::new(),
            blocked_peer_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedPeerEntry {
    pub peer_id: String,
    pub public_key_hex: String,
    pub alias: Option<String>,
    pub verified_at_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TransfersConfig {
    pub download_dir: Option<PathBuf>,
    pub accept_policy: TransferAcceptPolicy,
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
            auto_accept_max_mb: 10,
            bandwidth_limit_kbps: None,
            conflict_policy: FileConflictPolicy::Rename,
            enable_shared_dropzone: true,
            enable_shared_clipboard: false,
            dropzone_max_mb: 50,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme: ThemeMode,
    pub chat_font_size: u8,
    pub show_timestamps: bool,
    pub short_timestamps: bool,
    pub message_layout: MessageLayout,
    pub accent_index: u8,
    pub show_avatars_in_chat: bool,
    pub message_density: u8,
    pub bubble_radius: u8,
    pub glass_effect: bool,
    pub acrylic_opacity: u8,
    pub notification_opacity: u8,
    pub window_opacity: u8,
    pub blur_intensity: u8,
    pub chat_bg_opacity: u8,
    pub backdrop_style: u8,
    pub overlay_sidebars: bool,
    pub chat_bg_preset: u8,
    pub chat_bg_custom: String,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            chat_font_size: 14,
            show_timestamps: true,
            short_timestamps: false,
            message_layout: MessageLayout::Bubbles,
            accent_index: 0,
            show_avatars_in_chat: true,
            message_density: 0,
            bubble_radius: 1,
            glass_effect: true,
            acrylic_opacity: 80,
            notification_opacity: 90,
            window_opacity: 100,
            blur_intensity: 70,
            chat_bg_opacity: 100,
            backdrop_style: 0,
            overlay_sidebars: false,
            chat_bg_preset: 0,
            chat_bg_custom: "#1E293B".to_string(),
        }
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
pub enum MessageLayout {
    Compact,
    #[default]
    Bubbles,
    Cards,
    Irc,
    WhatsApp,
    Telegram,
}

impl AppConfig {
    /// Carga `config.toml` o crea uno nuevo con valores por defecto si no existe.
    pub fn load_or_create(path: &Path, default_downloads_dir: &Path) -> Result<Self> {
        if path.exists() {
            let content = fs::read_to_string(path)
                .with_context(|| format!("No se pudo leer configuración en {:?}", path))?;
            let mut cfg: AppConfig = toml::from_str(&content)
                .with_context(|| format!("Error parseando TOML en {:?}", path))?;
            if cfg.transfers.download_dir.is_none() {
                cfg.transfers.download_dir = Some(default_downloads_dir.to_path_buf());
            }
            Ok(cfg)
        } else {
            let mut cfg = AppConfig::default();
            cfg.transfers.download_dir = Some(default_downloads_dir.to_path_buf());
            cfg.save(path)?;
            Ok(cfg)
        }
    }

    /// Guardado atómico en disco (escribe archivo temporal y reemplaza).
    pub fn save(&self, path: &Path) -> Result<()> {
        let serialized = toml::to_string_pretty(self)
            .context("No se pudo serializar AppConfig a formato TOML")?;
        let tmp_path = path.with_extension("toml.tmp");
        fs::write(&tmp_path, serialized)
            .with_context(|| format!("Error escribiendo archivo temporal {:?}", tmp_path))?;
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        fs::rename(&tmp_path, path)
            .with_context(|| format!("Error renombrando {:?} a {:?}", tmp_path, path))?;
        Ok(())
    }
}
