use crate::core::protocol::PeerId;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Tiempo máximo de espera antes de caducar una solicitud de asistencia remota sin respuesta.
pub const REMOTE_REQUEST_TTL: Duration = Duration::from_secs(45);

/// Tiempo mínimo entre dos solicitudes consecutivas al mismo contacto (anti-spam).
pub const REMOTE_REQUEST_COOLDOWN: Duration = Duration::from_secs(10);

/// Duración máxima de una concesión de control remoto antes de requerir renovación.
pub const REMOTE_CONTROL_GRANT_TTL: Duration = Duration::from_secs(30 * 60);

/// Tiempo máximo para responder a una solicitud remota de cambio de monitor.
pub const REMOTE_MONITOR_SWITCH_TTL: Duration = Duration::from_secs(30);

/// Límite máximo permitido para un frame de vídeo remoto (8 MiB).
pub const MAX_REMOTE_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Firma mágica de 4 bytes que identifica streams unidireccionales QUIC de vídeo remoto.
pub const REMOTE_FRAME_MAGIC: [u8; 4] = *b"LNRV";

/// Etiqueta lógica del stream dedicado de entrada remota prioritaria en LAN.
pub const REMOTE_INPUT_STREAM_TAG: &str = "LNRCI";

/// Firma mágica de 4 bytes en cable para streams unidireccionales QUIC de entrada remota.
pub const REMOTE_INPUT_MAGIC: [u8; 4] = *b"LNRI";

/// Tamaño máximo permitido para un paquete de entrada remota serializado (16 KiB).
pub const MAX_REMOTE_INPUT_PACKET_BYTES: usize = 16 * 1024;

/// Intervalo mínimo entre movimientos de ratón consecutivos (~120-125 Hz, latest-move-wins).
pub const REMOTE_MOUSE_MOVE_MIN_INTERVAL: Duration = Duration::from_millis(8);

/// Escalera oficial de FPS permitida (se baja resolución/bitrate antes de bajar FPS).
pub const ALLOWED_FPS_LADDER: [u32; 4] = [60, 30, 20, 15];

/// Longitud fija de la cabecera binaria de un frame remoto en bytes.
pub const REMOTE_FRAME_HEADER_LEN: usize = 30;

/// Flag de frame completo (keyframe / IDR lógico).
pub const REMOTE_FLAG_KEYFRAME: u8 = 1 << 0;
/// Flag indicando que el emisor está usando ruta de respaldo por software.
pub const REMOTE_FLAG_SW_FALLBACK: u8 = 1 << 1;
/// Flag indicando respaldo extremo RGB565+RLE si fallan todos los MFT de Media Foundation.
pub const REMOTE_FLAG_RAW_FALLBACK: u8 = 1 << 3;

/// Tamaño máximo permitido para sincronizar texto plano UTF-8 del portapapeles (64 KiB).
pub const MAX_CLIPBOARD_SYNC_BYTES: usize = 64 * 1024;
/// Tamaño máximo comprimido en red para sincronizar una imagen del portapapeles (2 MiB).
pub const MAX_CLIPBOARD_IMAGE_WIRE_BYTES: usize = 2 * 1024 * 1024;
/// Dimensión máxima admitida por lado para sincronizar una imagen de portapapeles.
pub const MAX_CLIPBOARD_IMAGE_DIM: u32 = 4096;
/// Tamaño máximo descomprimido (RGBA 32bpp) permitido para portapapeles remoto (16 MiB).
pub const MAX_CLIPBOARD_IMAGE_RGBA_BYTES: usize = 16 * 1024 * 1024;

/// Número máximo de eventos de entrada permitidos en un único lote de red.
pub const MAX_INPUT_BATCH_EVENTS: usize = 64;

/// Convierte una coordenada normalizada `[0.0, 1.0]` a entero de 16 bits `[0, 65535]`.
pub fn norm_f32_to_u16(v: f32) -> u16 {
    if !v.is_finite() {
        return 0;
    }
    (v.clamp(0.0, 1.0) * 65_535.0).round() as u16
}

/// Convierte una coordenada normalizada de 16 bits `[0, 65535]` a `[0.0, 1.0]`.
pub fn norm_u16_to_f32(v: u16) -> f32 {
    (v as f32) / 65_535.0
}

/// Permisos explícitos concedidos para el control remoto de una sesión activa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RemoteControlPermissions {
    pub allow_input: bool,
    pub allow_clipboard: bool,
}

impl RemoteControlPermissions {
    pub const fn view_only() -> Self {
        Self {
            allow_input: false,
            allow_clipboard: false,
        }
    }

    pub const fn has_any(self) -> bool {
        self.allow_input || self.allow_clipboard
    }

    pub const fn access_code(self) -> &'static str {
        match (self.allow_input, self.allow_clipboard) {
            (false, false) => "view_only",
            (true, false) => "control_input",
            (true, true) => "control_input_clipboard",
            (false, true) => "control_clipboard",
        }
    }

    pub fn summary_label(self) -> &'static str {
        match (self.allow_input, self.allow_clipboard) {
            (false, false) => "Solo ver",
            (true, false) => "Ratón y teclado",
            (true, true) => "Ratón, teclado y portapapeles",
            (false, true) => "Solo portapapeles",
        }
    }
}

/// Botones de ratón soportados por el protocolo de entrada remota.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteMouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

/// Evento compacto de entrada remota (coordenadas normalizadas `0..=65535`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteInputEvent {
    MouseMove {
        x_norm: u16,
        y_norm: u16,
    },
    MouseButton {
        button: RemoteMouseButton,
        pressed: bool,
        x_norm: u16,
        y_norm: u16,
    },
    MouseWheel {
        delta_x: i16,
        delta_y: i16,
    },
    Key {
        scancode: u16,
        virtual_key: u16,
        extended: bool,
        pressed: bool,
    },
    ReleaseAll,
}

/// Motivo por el que Windows bloquea temporalmente la entrada en modo usuario estándar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteElevationReason {
    UacSecureDesktop,
    ElevatedForegroundWindow,
    InputBlockedByPolicy,
}

impl RemoteElevationReason {
    pub fn user_message(self) -> &'static str {
        match self {
            Self::UacSecureDesktop => {
                "Hay un aviso de seguridad de Windows (UAC) abierto. El usuario local debe responderlo directamente."
            }
            Self::ElevatedForegroundWindow => {
                "Esta ventana requiere permisos de administrador (UAC). El usuario local debe interactuar directamente."
            }
            Self::InputBlockedByPolicy => {
                "Windows bloqueó temporalmente la entrada remota en la ventana activa."
            }
        }
    }
}

/// Estado del permiso de control de segundo nivel dentro de una sesión remota activa.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RemoteControlState {
    #[default]
    None,
    PendingOutgoing {
        want_clipboard: bool,
        expires_at: Instant,
    },
    PendingIncoming {
        want_clipboard: bool,
        expires_at: Instant,
    },
    Active {
        perms: RemoteControlPermissions,
        expires_at: Instant,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoCodec {
    Av1,
    Hevc,
    H264,
}

impl VideoCodec {
    pub fn as_u8(self) -> u8 {
        match self {
            Self::H264 => 1,
            Self::Hevc => 2,
            Self::Av1 => 3,
        }
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::H264),
            2 => Some(Self::Hevc),
            3 => Some(Self::Av1),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Av1 => "AV1",
            Self::Hevc => "HEVC",
            Self::H264 => "H.264",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CodecPreference {
    #[default]
    Auto,
    H264,
    Hevc,
    Av1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AccelPreference {
    #[default]
    Auto,
    PreferHardware,
    SoftwareOnly,
}

impl AccelPreference {
    pub fn to_index(self) -> i32 {
        match self {
            Self::Auto => 0,
            Self::PreferHardware => 1,
            Self::SoftwareOnly => 2,
        }
    }

    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::PreferHardware,
            2 => Self::SoftwareOnly,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RemoteQuality {
    #[default]
    Auto,
    Low,
    Medium,
    High,
}

impl RemoteQuality {
    pub fn to_index(self) -> i32 {
        match self {
            Self::Auto => 0,
            Self::Low => 1,
            Self::Medium => 2,
            Self::High => 3,
        }
    }

    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::Low,
            2 => Self::Medium,
            3 => Self::High,
            _ => Self::Auto,
        }
    }

    pub fn profile_limits_for_source(
        self,
        base: &NegotiatedCodec,
        src_w: u32,
        src_h: u32,
    ) -> (u32, u32, u32, u32) {
        let both_hw = base.encode_hw && base.decode_hw;
        let native_w = src_w.max(640);
        let native_h = src_h.max(360);
        let cap_w = if base.target_width > 0 {
            base.target_width
        } else {
            native_w
        };
        let cap_h = if base.target_height > 0 {
            base.target_height
        } else {
            native_h
        };
        let cap_fps = if base.target_fps > 0 {
            base.target_fps
        } else {
            30
        };
        let cap_kbps = if base.bitrate_kbps > 0 {
            base.bitrate_kbps
        } else {
            3_500
        };
        let (max_w, max_h, fps, kbps) = match self {
            Self::Low => (
                (((native_w as f32) * 0.55).round().max(640.0) as u32).min(cap_w),
                (((native_h as f32) * 0.55).round().max(360.0) as u32).min(cap_h),
                15u32.min(cap_fps),
                1_500u32.min(cap_kbps),
            ),
            Self::Medium => (
                (((native_w as f32) * 0.78).round().max(854.0) as u32).min(cap_w),
                (((native_h as f32) * 0.78).round().max(480.0) as u32).min(cap_h),
                30u32.min(cap_fps),
                3_500u32.min(cap_kbps),
            ),
            Self::High => (
                native_w.clamp(1280, 2560).min(cap_w),
                native_h.clamp(720, 1440).min(cap_h),
                (if base.encode_hw { 60 } else { 30 }).min(cap_fps),
                (if both_hw { 10_000 } else { 3_500 }).min(cap_kbps),
            ),
            Self::Auto => (
                native_w.min(cap_w),
                native_h.min(cap_h),
                (if base.encode_hw { 60 } else { 30 }).min(cap_fps),
                cap_kbps,
            ),
        };
        let scale = ((max_w as f32) / (native_w as f32))
            .min((max_h as f32) / (native_h as f32))
            .min(1.0);
        let out_w = (((native_w as f32) * scale).round() as u32 & !1).max(160);
        let out_h = (((native_h as f32) * scale).round() as u32 & !1).max(120);
        (out_w, out_h, fps.clamp(5, 60), kbps)
    }
}

/// Ajusta resolución, FPS y bitrate para el respaldo por software sin saturar CPU ni red.
pub fn sw_fallback_limits(src_w: u32, src_h: u32) -> (u32, u32, u32, u32) {
    let nw = src_w.max(320);
    let nh = src_h.max(240);
    let scale = (1280.0 / (nw as f32)).min(720.0 / (nh as f32)).min(1.0);
    let out_w = (((nw as f32) * scale).round() as u32 & !1).max(320);
    let out_h = (((nh as f32) * scale).round() as u32 & !1).max(240);
    (out_w, out_h, 30, 1_800)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteRequestKind {
    /// El emisor pide ver la pantalla del contacto.
    AskToView,
    /// El emisor ofrece compartir su propia pantalla con el contacto.
    OfferToShare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteSourceKind {
    Monitor,
    Window,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSourceInfo {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub is_primary: bool,
    pub kind: RemoteSourceKind,
    pub dpi_scale_pct: u32,
    #[serde(default)]
    pub origin_x: i32,
    #[serde(default)]
    pub origin_y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CodecCapEntry {
    pub hw_enc: bool,
    pub hw_dec: bool,
    pub sw_enc: bool,
    pub sw_dec: bool,
    pub max_width: u32,
    pub max_height: u32,
    pub max_fps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CodecCaps {
    pub av1: CodecCapEntry,
    pub hevc: CodecCapEntry,
    pub h264: CodecCapEntry,
    pub adapter_name: String,
    pub hdr_active: bool,
    pub manual_override: CodecPreference,
    pub accel_pref: AccelPreference,
}

impl CodecCaps {
    pub fn entry(&self, codec: VideoCodec) -> CodecCapEntry {
        match codec {
            VideoCodec::Av1 => self.av1,
            VideoCodec::Hevc => self.hevc,
            VideoCodec::H264 => self.h264,
        }
    }
}

/// Resumen compacto de las capacidades reales probadas por inicialización MFT.
pub fn format_codec_probe_summary(caps: &CodecCaps) -> String {
    let tag = |e: CodecCapEntry| -> &'static str {
        match (e.hw_enc, e.hw_dec, e.sw_enc, e.sw_dec) {
            (true, true, _, _) => "HW/HW",
            (true, false, _, true) => "HW/SW",
            (true, false, _, false) => "HW/-",
            (false, true, true, _) => "SW/HW",
            (false, true, false, _) => "-/HW",
            (false, false, true, true) => "SW/SW",
            (false, false, true, false) => "SW/-",
            (false, false, false, true) => "-/SW",
            (false, false, false, false) => "-",
        }
    };
    format!(
        "probe AV1:{} HEVC:{} H264:{}",
        tag(caps.av1),
        tag(caps.hevc),
        tag(caps.h264)
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NegotiatedCodec {
    pub codec: VideoCodec,
    pub encode_hw: bool,
    pub decode_hw: bool,
    pub target_width: u32,
    pub target_height: u32,
    pub target_fps: u32,
    pub bitrate_kbps: u32,
    #[serde(default)]
    pub fallback_notice: Option<String>,
}

impl NegotiatedCodec {
    pub fn codec_mode_label(&self) -> String {
        let enc = if self.encode_hw { "HW" } else { "SW" };
        let dec = if self.decode_hw { "HW" } else { "SW" };
        format!("{} (codif. {enc} / decod. {dec})", self.codec.label())
    }

    pub fn summary_label(&self) -> String {
        self.codec_mode_label()
    }
}

pub fn format_remote_stats(
    codec: VideoCodec,
    enc_hw: bool,
    dec_hw: bool,
    res_label: &str,
    real_fps: u32,
    dropped: u64,
) -> String {
    let enc = if enc_hw { "HW" } else { "SW" };
    let dec = if dec_hw { "HW" } else { "SW" };
    let res = if res_label.is_empty() {
        "—"
    } else {
        res_label
    };
    format!(
        "{} (codif. {enc} / decod. {dec}) · {res} · {real_fps} fps · desc.: {dropped}",
        codec.label()
    )
}

/// Desglose de frames descartados por motivo en la ruta de vídeo remoto.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RemoteDropStats {
    pub net: u64,
    pub queue: u64,
    pub wait_kf: u64,
    pub ui_coalesced: u64,
    pub out_of_order: u64,
    pub encoder_busy: u64,
}

impl RemoteDropStats {
    pub fn total(&self) -> u64 {
        self.net
            .saturating_add(self.queue)
            .saturating_add(self.wait_kf)
            .saturating_add(self.ui_coalesced)
            .saturating_add(self.out_of_order)
            .saturating_add(self.encoder_busy)
    }

    pub fn breakdown_label(&self) -> String {
        format!(
            "cola:{} ui:{} red:{} kf:{} orden:{} enc:{}",
            self.queue,
            self.ui_coalesced,
            self.net,
            self.wait_kf,
            self.out_of_order,
            self.encoder_busy
        )
    }
}

/// Etiqueta de estadísticas del visor con FPS reales, RX/DEC y desglose de descartes.
pub struct RemoteStatsDetailInput<'a> {
    pub codec: VideoCodec,
    pub enc_hw: bool,
    pub dec_hw: bool,
    pub res_label: &'a str,
    pub real_fps: u32,
    pub rx_frames: u64,
    pub decoded_frames: u64,
    pub drops: RemoteDropStats,
}

pub fn format_remote_stats_detailed(input: RemoteStatsDetailInput<'_>) -> String {
    let enc = if input.enc_hw { "HW" } else { "SW" };
    let dec = if input.dec_hw { "HW" } else { "SW" };
    let res = if input.res_label.is_empty() {
        "—"
    } else {
        input.res_label
    };
    let total = input.drops.total();
    format!(
        "{} ({enc}/{dec}) · {res} · {} fps · RX {}/DEC {} · desc.: {total} ({})",
        input.codec.label(),
        input.real_fps,
        input.rx_frames,
        input.decoded_frames,
        input.drops.breakdown_label()
    )
}

/// Sufijo opcional de telemetría en vivo (RTT, tiempo de decodificación y nivel adaptativo).
pub fn format_remote_telemetry_suffix(
    rtt_ms: u32,
    decode_ms_tenths: u32,
    adaptive_level: u8,
) -> String {
    let mut parts = Vec::with_capacity(3);
    if rtt_ms > 0 {
        parts.push(format!("RTT {rtt_ms} ms"));
    }
    if decode_ms_tenths > 0 {
        parts.push(format!(
            "dec {}.{} ms",
            decode_ms_tenths / 10,
            decode_ms_tenths % 10
        ));
    }
    if adaptive_level > 0 {
        parts.push(format!("adapt N{adaptive_level}"));
    }
    parts.join(" · ")
}

const ADAPTIVE_STARTUP_GRACE: Duration = Duration::from_secs(4);
const ADAPTIVE_DEGRADE_COOLDOWN: Duration = Duration::from_secs(6);
const ADAPTIVE_RECOVER_COOLDOWN: Duration = Duration::from_secs(15);
const ADAPTIVE_DEGRADE_SUSTAIN: Duration = Duration::from_secs(4);
const ADAPTIVE_RECOVER_SUSTAIN: Duration = Duration::from_secs(10);
const ADAPTIVE_DEGRADE_STREAK: u8 = 3;
const ADAPTIVE_RECOVER_STREAK: u8 = 5;
const ADAPTIVE_STATIC_FPS_THRESHOLD: u32 = 10;
const ADAPTIVE_HW_ACTIVE_FPS_LOW: u32 = 45;
const ADAPTIVE_DROPPED_DELTA_PRESSURE: u64 = 3;
// `decode_ms_avg` viaja en décimas de milisegundo para mantener compatibilidad en red.
const ADAPTIVE_SW_DECODE_CONGESTED_TENTHS: u32 = 300; // 30.0 ms
const ADAPTIVE_HW_DECODE_CONGESTED_TENTHS: u32 = 240; // 24.0 ms
const ADAPTIVE_DECODE_HEALTHY_TENTHS: u32 = 120; // 12.0 ms

/// Muestra real enviada por el visor para el controlador adaptativo de vídeo.
#[derive(Debug, Clone, Copy, Default)]
pub struct AdaptiveFeedback {
    pub is_hw_pair: bool,
    pub decoded_fps: u32,
    pub decode_ms_avg_tenths: u32,
    pub queue_len: u32,
    pub dropped_total: u64,
    pub rtt_ms: u32,
}

/// Controlador adaptativo con histéresis real: sostiene 60 fps bajando primero bitrate (sin
/// reiniciar codificador/decodificador), luego resolución, y solo baja FPS como último recurso.
#[derive(Debug, Clone)]
pub struct AdaptiveVideoController {
    level: u8,
    started_at: Instant,
    last_adjust: Instant,
    last_dropped_total: Option<u64>,
    bad_since: Option<Instant>,
    good_since: Option<Instant>,
    bad_streak: u8,
    good_streak: u8,
}

impl Default for AdaptiveVideoController {
    fn default() -> Self {
        Self::new(Instant::now())
    }
}

impl AdaptiveVideoController {
    pub fn new(now: Instant) -> Self {
        Self {
            level: 0,
            started_at: now,
            last_adjust: now,
            last_dropped_total: None,
            bad_since: None,
            good_since: None,
            bad_streak: 0,
            good_streak: 0,
        }
    }

    pub fn level(&self) -> u8 {
        self.level
    }

    /// Ajusta el escalón de degradación (0 = óptimo, 6 = mínima carga) según feedback real.
    /// Exige condición sostenida varios segundos + enfriamiento amplio para evitar oscilaciones.
    pub fn apply_feedback(&mut self, fb: AdaptiveFeedback, now: Instant) {
        let dropped_delta = match self.last_dropped_total {
            Some(prev) => fb.dropped_total.saturating_sub(prev),
            None => 0,
        };
        self.last_dropped_total = Some(fb.dropped_total);

        if now.duration_since(self.started_at) < ADAPTIVE_STARTUP_GRACE {
            self.bad_since = None;
            self.good_since = None;
            self.bad_streak = 0;
            self.good_streak = 0;
            return;
        }

        let has_backpressure = fb.queue_len >= 2
            || fb.rtt_ms >= 90
            || dropped_delta >= ADAPTIVE_DROPPED_DELTA_PRESSURE;
        let static_screen = fb.decoded_fps <= ADAPTIVE_STATIC_FPS_THRESHOLD && !has_backpressure;
        if static_screen {
            self.bad_since = None;
            self.bad_streak = 0;
            return;
        }

        let decode_pressure = if fb.is_hw_pair {
            fb.decode_ms_avg_tenths >= ADAPTIVE_HW_DECODE_CONGESTED_TENTHS
                && (fb.queue_len >= 1
                    || dropped_delta >= ADAPTIVE_DROPPED_DELTA_PRESSURE
                    || fb.decoded_fps < ADAPTIVE_HW_ACTIVE_FPS_LOW)
        } else {
            fb.decode_ms_avg_tenths >= ADAPTIVE_SW_DECODE_CONGESTED_TENTHS
        };
        let congested = fb.queue_len >= 3
            || fb.rtt_ms >= 90
            || dropped_delta >= ADAPTIVE_DROPPED_DELTA_PRESSURE
            || decode_pressure;
        let healthy = fb.queue_len <= 1
            && fb.rtt_ms <= 35
            && dropped_delta == 0
            && fb.decode_ms_avg_tenths <= ADAPTIVE_DECODE_HEALTHY_TENTHS;

        let elapsed = now.duration_since(self.last_adjust);
        if congested {
            self.good_since = None;
            self.good_streak = 0;
            let since = *self.bad_since.get_or_insert(now);
            self.bad_streak = self.bad_streak.saturating_add(1);
            if elapsed >= ADAPTIVE_DEGRADE_COOLDOWN
                && now.duration_since(since) >= ADAPTIVE_DEGRADE_SUSTAIN
                && self.bad_streak >= ADAPTIVE_DEGRADE_STREAK
                && self.level < 6
            {
                self.level += 1;
                self.bad_since = None;
                self.bad_streak = 0;
                self.last_adjust = now;
            }
        } else if healthy {
            self.bad_since = None;
            self.bad_streak = 0;
            let since = *self.good_since.get_or_insert(now);
            self.good_streak = self.good_streak.saturating_add(1);
            if elapsed >= ADAPTIVE_RECOVER_COOLDOWN
                && now.duration_since(since) >= ADAPTIVE_RECOVER_SUSTAIN
                && self.good_streak >= ADAPTIVE_RECOVER_STREAK
                && self.level > 0
            {
                self.level -= 1;
                self.good_since = None;
                self.good_streak = 0;
                self.last_adjust = now;
            }
        } else {
            self.bad_since = None;
            self.good_since = None;
            self.bad_streak = 0;
            self.good_streak = 0;
        }
    }

    /// Aplica el escalón actual a `(w, h, fps, kbps)`.
    /// Nivel 1 baja **solo bitrate** (sin reiniciar codificador/decodificador); niveles 2–4
    /// reducen resolución manteniendo 60 fps en HW; niveles 5–6 bajan FPS como último recurso.
    pub fn scale_limits(
        &self,
        base_w: u32,
        base_h: u32,
        base_fps: u32,
        base_kbps: u32,
        is_hw_pair: bool,
    ) -> (u32, u32, u32, u32) {
        let [fps_60, fps_30, fps_20, fps_15] = ALLOWED_FPS_LADDER;
        let (res_mul, fps_cap, br_mul) = match (self.level, is_hw_pair) {
            (0, true) => (1.00f32, base_fps.clamp(fps_15, fps_60), 1.00f32),
            (1, true) => (1.00, base_fps.min(fps_60), 0.72),
            (2, true) => (0.85, base_fps.min(fps_60), 0.55),
            (3, true) => (0.72, base_fps.min(fps_60), 0.42),
            (4, true) => (0.58, base_fps.min(fps_60), 0.32),
            (5, true) => (0.50, base_fps.min(fps_30), 0.24),
            (_, true) => (0.42, base_fps.min(fps_15), 0.18),
            (0, false) => (1.00, base_fps.min(fps_60), 1.00),
            (1, false) => (1.00, base_fps.min(fps_60), 0.72),
            (2, false) => (0.80, base_fps.min(fps_60), 0.55),
            (3, false) => (0.68, base_fps.min(fps_30), 0.42),
            (4, false) => (0.56, base_fps.min(fps_30), 0.32),
            (5, false) => (0.48, base_fps.min(fps_20), 0.24),
            (_, false) => (0.42, base_fps.min(fps_15), 0.18),
        };
        let out_w = (((base_w as f32) * res_mul).round() as u32 & !1).max(480);
        let out_h = (((base_h as f32) * res_mul).round() as u32 & !1).max(270);
        let out_fps = fps_cap.clamp(fps_15, fps_60);
        let out_kbps = ((base_kbps as f32) * br_mul).round().max(450.0) as u32;
        (out_w, out_h, out_fps, out_kbps)
    }
}

/// Etapa activa de la cadena de respaldo del codificador sin cortar la sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderStage {
    Negotiated,
    SoftwareH264,
    RawCompatible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderFallbackAction {
    None,
    SwitchToSoftwareH264,
    SwitchToRawCompatible,
}

/// Detecta fallos o bloqueo silencioso del codificador (p. ej. MFT hardware asíncrono que no
/// emite frames) y escala automáticamente a H.264 por software y luego a modo compatible.
#[derive(Debug, Clone)]
pub struct EncoderStallTracker {
    stage: EncoderStage,
    stage_started_at: Instant,
    frames_submitted: u32,
    frames_emitted: u32,
    error_streak: u32,
    pub last_error: String,
}

impl EncoderStallTracker {
    pub fn new(now: Instant, already_sw_h264: bool) -> Self {
        let stage = if already_sw_h264 {
            EncoderStage::SoftwareH264
        } else {
            EncoderStage::Negotiated
        };
        Self {
            stage,
            stage_started_at: now,
            frames_submitted: 0,
            frames_emitted: 0,
            error_streak: 0,
            last_error: String::new(),
        }
    }

    pub fn stage(&self) -> EncoderStage {
        self.stage
    }

    pub fn record_emitted(&mut self) {
        self.frames_emitted = self.frames_emitted.saturating_add(1);
        self.error_streak = 0;
    }

    pub fn record_error(&mut self, msg: impl Into<String>, now: Instant) -> EncoderFallbackAction {
        self.last_error = msg.into();
        self.error_streak = self.error_streak.saturating_add(1);
        if self.error_streak >= 3 {
            return self.escalate(now);
        }
        EncoderFallbackAction::None
    }

    /// Registra un intento de codificación sin salida (`Ok(None)`) y escala si el encoder no
    /// ha producido ni un solo frame tras 2,5 s y al menos 20 intentos.
    pub fn record_empty_tick(&mut self, now: Instant) -> EncoderFallbackAction {
        self.frames_submitted = self.frames_submitted.saturating_add(1);
        if self.frames_emitted == 0
            && self.frames_submitted >= 20
            && now.duration_since(self.stage_started_at) >= Duration::from_millis(2_500)
        {
            self.last_error = "El codificador no generó la primera imagen a tiempo.".to_string();
            return self.escalate(now);
        }
        EncoderFallbackAction::None
    }

    pub fn force_software_h264(&mut self, reason: impl Into<String>, now: Instant) -> bool {
        if self.stage == EncoderStage::Negotiated {
            self.stage = EncoderStage::SoftwareH264;
            self.stage_started_at = now;
            self.frames_submitted = 0;
            self.frames_emitted = 0;
            self.error_streak = 0;
            self.last_error = reason.into();
            return true;
        }
        false
    }

    pub fn escalate(&mut self, now: Instant) -> EncoderFallbackAction {
        self.stage_started_at = now;
        self.frames_submitted = 0;
        self.error_streak = 0;
        match self.stage {
            EncoderStage::Negotiated => {
                self.stage = EncoderStage::SoftwareH264;
                self.frames_emitted = 0;
                EncoderFallbackAction::SwitchToSoftwareH264
            }
            EncoderStage::SoftwareH264 => {
                self.stage = EncoderStage::RawCompatible;
                EncoderFallbackAction::SwitchToRawCompatible
            }
            EncoderStage::RawCompatible => EncoderFallbackAction::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchdogAction {
    None,
    RequestKeyframe,
    RenegotiateH264,
}

/// Vigila la llegada de la primera imagen en el visor: a los 3 s pide keyframe y a los 6 s
/// solicita renegociación automática a H.264 por software.
#[derive(Debug, Clone)]
pub struct FirstFrameWatchdog {
    started_at: Instant,
    has_first_frame: bool,
    kf_requested: bool,
    renegotiate_requested: bool,
}

impl FirstFrameWatchdog {
    pub fn new(started_at: Instant) -> Self {
        Self {
            started_at,
            has_first_frame: false,
            kf_requested: false,
            renegotiate_requested: false,
        }
    }

    pub fn mark_frame_received(&mut self) {
        self.has_first_frame = true;
    }

    pub fn has_first_frame(&self) -> bool {
        self.has_first_frame
    }

    pub fn poll(&mut self, now: Instant) -> WatchdogAction {
        if self.has_first_frame {
            return WatchdogAction::None;
        }
        let elapsed = now.duration_since(self.started_at);
        if !self.kf_requested && elapsed >= Duration::from_secs(3) {
            self.kf_requested = true;
            return WatchdogAction::RequestKeyframe;
        }
        if self.kf_requested && !self.renegotiate_requested && elapsed >= Duration::from_secs(6) {
            self.renegotiate_requested = true;
            return WatchdogAction::RenegotiateH264;
        }
        WatchdogAction::None
    }
}

/// Resumen diagnóstico en lenguaje llano para logs y estado de la sesión remota.
pub struct RemoteDiagInput<'a> {
    pub capture_backend: &'a str,
    pub codec: VideoCodec,
    pub enc_hw: bool,
    pub dec_hw: bool,
    pub res_label: &'a str,
    pub real_fps: u32,
    pub last_error: &'a str,
}

pub fn format_remote_diagnostics(input: RemoteDiagInput<'_>) -> String {
    let enc = if input.enc_hw { "HW" } else { "SW" };
    let dec = if input.dec_hw { "HW" } else { "SW" };
    let res = if input.res_label.is_empty() {
        "—"
    } else {
        input.res_label
    };
    let cap = if input.capture_backend.is_empty() {
        "DXGI"
    } else {
        input.capture_backend
    };
    let base = format!(
        "Captura {cap} · {} (codif. {enc} / decod. {dec}) · {res} · {} fps",
        input.codec.label(),
        input.real_fps
    );
    if input.last_error.trim().is_empty() {
        base
    } else {
        format!("{base} · Error: {}", input.last_error.trim())
    }
}

/// Mensajes de control de asistencia remota (inicia en Solo ver; control total con consentimiento separado).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteControlPayload {
    Request {
        session_id: u64,
        kind: RemoteRequestKind,
        #[serde(default)]
        viewer_caps: Option<CodecCaps>,
    },
    Accept {
        session_id: u64,
        viewer_caps: CodecCaps,
    },
    Reject {
        session_id: u64,
        reason: String,
    },
    Cancel {
        session_id: u64,
    },
    Start {
        session_id: u64,
        sharer_caps: CodecCaps,
        negotiated: NegotiatedCodec,
        source: RemoteSourceInfo,
    },
    KeyframeRequest {
        session_id: u64,
    },
    QualityUpdate {
        session_id: u64,
        quality: RemoteQuality,
    },
    CodecSwitch {
        session_id: u64,
        negotiated: NegotiatedCodec,
        notice: String,
    },
    SourceChanged {
        session_id: u64,
        source: RemoteSourceInfo,
    },
    Notice {
        session_id: u64,
        message: String,
    },
    Stop {
        session_id: u64,
        reason: String,
    },
    /// Telemetría periódica del visor para adaptar bitrate, resolución y FPS sin saturar el enlace.
    Feedback {
        session_id: u64,
        decoded_fps: u32,
        /// Media de decodificación en décimas de ms (p. ej. `284` = `28.4 ms`).
        decode_ms_avg: u32,
        queue_len: u32,
        dropped_total: u64,
        rtt_ms: u32,
    },
    /// Solicitud explícita de segundo nivel para escalar de Solo ver a control remoto.
    ControlRequest {
        session_id: u64,
        want_clipboard: bool,
    },
    /// Concesión explícita del equipo controlado con permisos granulares.
    ControlGrant {
        session_id: u64,
        allow_input: bool,
        allow_clipboard: bool,
    },
    /// Revocación instantánea del control remoto sin cerrar necesariamente la vista.
    ControlRevoke {
        session_id: u64,
        reason: String,
    },
    /// Lote acotado de eventos de entrada remota (ratón, rueda, teclado).
    InputEventBatch {
        session_id: u64,
        seq: u32,
        events: Vec<RemoteInputEvent>,
    },
    /// Sincronización manual de texto UTF-8 plano del portapapeles (requiere permiso explícito).
    ClipboardSync {
        session_id: u64,
        text: String,
    },
    /// Solicitud para cambiar el monitor compartido durante una sesión activa.
    SwitchMonitorRequest {
        session_id: u64,
        source_id: String,
    },
    /// Aviso claro cuando una ventana elevada o el diálogo UAC bloquea la entrada en modo usuario estándar.
    ElevationWarning {
        session_id: u64,
        active: bool,
        reason: RemoteElevationReason,
    },
    /// Cantidad de monitores del equipo compartido y monitor activo actual.
    MonitorLayout {
        session_id: u64,
        monitor_count: u8,
        active_index: u8,
    },
    /// Sincronización de imagen del portapapeles codificada en RLE RGBA sin pérdida (requiere permiso explícito).
    ClipboardImageSync {
        session_id: u64,
        width: u32,
        height: u32,
        rle_rgba: Vec<u8>,
    },
    /// Telemetría separada del cursor remoto del anfitrión para dibujar una flecha vectorial nítida en el visor.
    CursorState {
        session_id: u64,
        x_norm: u16,
        y_norm: u16,
        visible: bool,
        shape: RemoteCursorShape,
    },
}

/// Forma simplificada del cursor remoto reportada por telemetría fuera de banda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RemoteCursorShape {
    #[default]
    Arrow,
    IBeam,
    Hand,
    Wait,
    SizeAll,
}

impl RemoteCursorShape {
    pub fn as_u8(self) -> u8 {
        match self {
            Self::Arrow => 0,
            Self::IBeam => 1,
            Self::Hand => 2,
            Self::Wait => 3,
            Self::SizeAll => 4,
        }
    }
}

/// Cabecera compacta de un frame remoto enviado por stream unidireccional QUIC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteFrameHeader {
    pub session_id: u64,
    pub seq: u32,
    pub timestamp_ms: u64,
    pub width: u16,
    pub height: u16,
    pub codec: VideoCodec,
    pub flags: u8,
    pub payload_len: u32,
}

impl RemoteFrameHeader {
    /// Serializa cabecera completa con longitud exacta (34 bytes) para el stream QUIC.
    pub fn encode_full(&self) -> [u8; REMOTE_FRAME_HEADER_LEN + 4] {
        let mut out = [0u8; REMOTE_FRAME_HEADER_LEN + 4];
        out[0..4].copy_from_slice(&REMOTE_FRAME_MAGIC);
        out[4..12].copy_from_slice(&self.session_id.to_be_bytes());
        out[12..16].copy_from_slice(&self.seq.to_be_bytes());
        out[16..24].copy_from_slice(&self.timestamp_ms.to_be_bytes());
        out[24..26].copy_from_slice(&self.width.to_be_bytes());
        out[26..28].copy_from_slice(&self.height.to_be_bytes());
        out[28] = self.codec.as_u8();
        out[29] = self.flags;
        out[30..34].copy_from_slice(&self.payload_len.to_be_bytes());
        out
    }

    pub fn decode_full(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < REMOTE_FRAME_HEADER_LEN + 4 {
            return None;
        }
        if bytes[0..4] != REMOTE_FRAME_MAGIC {
            return None;
        }
        let session_id = u64::from_be_bytes(bytes[4..12].try_into().ok()?);
        let seq = u32::from_be_bytes(bytes[12..16].try_into().ok()?);
        let timestamp_ms = u64::from_be_bytes(bytes[16..24].try_into().ok()?);
        let width = u16::from_be_bytes(bytes[24..26].try_into().ok()?);
        let height = u16::from_be_bytes(bytes[26..28].try_into().ok()?);
        let codec = VideoCodec::from_u8(bytes[28])?;
        let flags = bytes[29];
        let payload_len = u32::from_be_bytes(bytes[30..34].try_into().ok()?);
        if width == 0 || height == 0 || (payload_len as usize) > MAX_REMOTE_FRAME_BYTES {
            return None;
        }
        Some(Self {
            session_id,
            seq,
            timestamp_ms,
            width,
            height,
            codec,
            flags,
            payload_len,
        })
    }
}

fn pick_best_mode(
    s: CodecCapEntry,
    v: CodecCapEntry,
    sharer_accel: AccelPreference,
    viewer_accel: AccelPreference,
    allow_sw_enc: bool,
) -> Option<(bool, bool)> {
    let force_sw_enc = sharer_accel == AccelPreference::SoftwareOnly;
    let force_sw_dec = viewer_accel == AccelPreference::SoftwareOnly;
    let allow_hw_enc = !force_sw_enc && s.hw_enc;
    let allow_hw_dec = !force_sw_dec && v.hw_dec;
    let can_sw_enc = allow_sw_enc && s.sw_enc;

    if allow_hw_enc && allow_hw_dec {
        return Some((true, true));
    }
    if allow_hw_enc && v.sw_dec {
        return Some((true, false));
    }
    if can_sw_enc && allow_hw_dec {
        return Some((false, true));
    }
    if can_sw_enc && v.sw_dec {
        return Some((false, false));
    }
    None
}

struct ProfileInputs {
    codec: VideoCodec,
    encode_hw: bool,
    decode_hw: bool,
    sharer: CodecCapEntry,
    viewer: CodecCapEntry,
    quality: RemoteQuality,
    rtt_ms: u32,
    fallback_notice: Option<String>,
}

fn compute_profile(inputs: ProfileInputs) -> NegotiatedCodec {
    let ProfileInputs {
        codec,
        encode_hw,
        decode_hw,
        sharer: s,
        viewer: v,
        quality,
        rtt_ms,
        fallback_notice,
    } = inputs;
    let both_hw = encode_hw && decode_hw;
    let effective_quality = if quality == RemoteQuality::Auto {
        if rtt_ms >= 120 {
            RemoteQuality::Low
        } else if !encode_hw && !decode_hw {
            RemoteQuality::Medium
        } else if matches!(codec, VideoCodec::Av1 | VideoCodec::Hevc) || encode_hw {
            RemoteQuality::High
        } else {
            RemoteQuality::Auto
        }
    } else {
        quality
    };

    let (cap_w, cap_h, cap_fps, bitrate_kbps) = match effective_quality {
        RemoteQuality::High => (
            if both_hw { 1920 } else { 1280 },
            if both_hw { 1080 } else { 720 },
            if encode_hw { 60 } else { 30 },
            if both_hw { 10_000 } else { 2_200 },
        ),
        RemoteQuality::Auto => (
            if both_hw { 1920 } else { 1280 },
            if both_hw { 1080 } else { 720 },
            if encode_hw { 60 } else { 30 },
            if both_hw { 8_000 } else { 1_800 },
        ),
        RemoteQuality::Medium => (1280, 720, 30, if both_hw { 3_500 } else { 1_800 }),
        RemoteQuality::Low => (854, 480, 15, 1_000),
    };

    let max_w = s.max_width.min(v.max_width).max(320);
    let max_h = s.max_height.min(v.max_height).max(240);
    let max_fps = s.max_fps.min(v.max_fps).max(5);

    NegotiatedCodec {
        codec,
        encode_hw,
        decode_hw,
        target_width: (cap_w.min(max_w) & !1).max(160),
        target_height: (cap_h.min(max_h) & !1).max(120),
        target_fps: cap_fps.min(max_fps),
        bitrate_kbps,
        fallback_notice,
    }
}

/// Describe exactamente por qué se descartaron códecs previos antes de elegir `chosen`.
pub fn explain_codec_negotiation(
    sharer: &CodecCaps,
    viewer: &CodecCaps,
    chosen: VideoCodec,
) -> String {
    let mut notes = Vec::new();
    for codec in [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264] {
        if codec == chosen {
            break;
        }
        let s = sharer.entry(codec);
        let v = viewer.entry(codec);
        let mut reasons = Vec::new();
        if !s.hw_enc && !s.sw_enc {
            reasons.push("emisor sin codificador");
        } else if sharer.accel_pref == AccelPreference::SoftwareOnly && !s.sw_enc {
            reasons.push("emisor forzado a SW sin codificador SW");
        }
        if !v.hw_dec && !v.sw_dec {
            reasons.push("visor sin decodificador");
        } else if viewer.accel_pref == AccelPreference::SoftwareOnly && !v.sw_dec {
            reasons.push("visor forzado a SW sin decodificador SW");
        }
        if reasons.is_empty() {
            reasons.push("preferencia manual o combinación HW/SW incompatible");
        }
        notes.push(format!(
            "{} descartado ({}: emisor[hw_enc={},sw_enc={}], visor[hw_dec={},sw_dec={}])",
            codec.label(),
            reasons.join(", "),
            s.hw_enc,
            s.sw_enc,
            v.hw_dec,
            v.sw_dec
        ));
    }
    if notes.is_empty() {
        format!("{} seleccionado en primer intento", chosen.label())
    } else {
        notes.join(" | ")
    }
}

fn pref_to_codec(pref: CodecPreference) -> Option<VideoCodec> {
    match pref {
        CodecPreference::Auto => None,
        CodecPreference::Av1 => Some(VideoCodec::Av1),
        CodecPreference::Hevc => Some(VideoCodec::Hevc),
        CodecPreference::H264 => Some(VideoCodec::H264),
    }
}

/// Negocia de forma determinista el mejor códec compatible (`AV1 > HEVC > H.264`).
/// Respeta la preferencia manual cuando ambos equipos la soportan; si no es posible,
/// cae a un códec compatible con un aviso en español llano.
pub fn negotiate_codec(
    sharer: &CodecCaps,
    viewer: &CodecCaps,
    quality: RemoteQuality,
    rtt_ms: u32,
) -> Result<NegotiatedCodec, String> {
    let manual_pair = (sharer.manual_override, viewer.manual_override);
    let (candidates, forced_notice_template): (Vec<VideoCodec>, Option<String>) = match manual_pair
    {
        (CodecPreference::Auto, CodecPreference::Auto) => (
            vec![VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264],
            None,
        ),
        (CodecPreference::Auto, p) | (p, CodecPreference::Auto) => {
            if let Some(forced) = pref_to_codec(p) {
                (
                    vec![forced],
                    Some(format!(
                        "No se pudo usar {} en ambos equipos; se usa ",
                        forced.label()
                    )),
                )
            } else {
                (
                    vec![VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264],
                    None,
                )
            }
        }
        (s_pref, v_pref) if s_pref == v_pref => {
            if let Some(forced) = pref_to_codec(s_pref) {
                (
                    vec![forced],
                    Some(format!(
                        "No se pudo usar {} en ambos equipos; se usa ",
                        forced.label()
                    )),
                )
            } else {
                (
                    vec![VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264],
                    None,
                )
            }
        }
        (s_pref, v_pref) => {
            let mut order = Vec::new();
            if let Some(sc) = pref_to_codec(s_pref) {
                order.push(sc);
            }
            if let Some(vc) = pref_to_codec(v_pref)
                && !order.contains(&vc)
            {
                order.push(vc);
            }
            let s_label = pref_to_codec(s_pref)
                .map(|c| c.label())
                .unwrap_or("Automático");
            let v_label = pref_to_codec(v_pref)
                .map(|c| c.label())
                .unwrap_or("Automático");
            (
                order,
                Some(format!(
                    "Cada equipo forzó un códec distinto ({s_label} vs {v_label}); se usa "
                )),
            )
        }
    };

    for codec in candidates {
        let s = sharer.entry(codec);
        let v = viewer.entry(codec);
        let allow_sw_enc = codec != VideoCodec::Av1;
        if let Some((enc_hw, dec_hw)) =
            pick_best_mode(s, v, sharer.accel_pref, viewer.accel_pref, allow_sw_enc)
        {
            let notice = if manual_pair.0 != CodecPreference::Auto
                && manual_pair.1 != CodecPreference::Auto
                && manual_pair.0 != manual_pair.1
            {
                forced_notice_template
                    .as_ref()
                    .map(|prefix| format!("{prefix}{}.", codec.label()))
            } else {
                None
            };
            return Ok(compute_profile(ProfileInputs {
                codec,
                encode_hw: enc_hw,
                decode_hw: dec_hw,
                sharer: s,
                viewer: v,
                quality,
                rtt_ms,
                fallback_notice: notice,
            }));
        }
    }

    // Respaldo robusto a cualquier códec compatible si el forzado no está disponible
    for codec in [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264] {
        let s = sharer.entry(codec);
        let v = viewer.entry(codec);
        let allow_sw_enc = codec != VideoCodec::Av1;
        if let Some((enc_hw, dec_hw)) =
            pick_best_mode(s, v, sharer.accel_pref, viewer.accel_pref, allow_sw_enc)
        {
            let notice = forced_notice_template
                .as_ref()
                .map(|prefix| format!("{prefix}{}.", codec.label()));
            return Ok(compute_profile(ProfileInputs {
                codec,
                encode_hw: enc_hw,
                decode_hw: dec_hw,
                sharer: s,
                viewer: v,
                quality,
                rtt_ms,
                fallback_notice: notice,
            }));
        }
    }

    Err(
        "No se encontró un códec de vídeo compatible entre ambos equipos. \
         Comprueba las extensiones de vídeo de Windows."
            .to_string(),
    )
}

/// Indica si un códec puede ofrecerse como opción manual en este equipo.
/// AV1 se habilita únicamente cuando existe codificador por hardware real.
pub fn codec_has_manual_encoder(caps: &CodecCaps, codec: VideoCodec) -> bool {
    let entry = caps.entry(codec);
    match codec {
        VideoCodec::Av1 => entry.hw_enc,
        VideoCodec::Hevc | VideoCodec::H264 => entry.hw_enc || entry.sw_enc,
    }
}

pub fn codec_option_label(pref: CodecPreference) -> &'static str {
    match pref {
        CodecPreference::Auto => "Automático (AV1 > HEVC > H.264)",
        CodecPreference::H264 => "H.264",
        CodecPreference::Hevc => "HEVC / H.265",
        CodecPreference::Av1 => "AV1 (solo hardware)",
    }
}

/// Construye la lista filtrada de preferencias manuales de códec según los codificadores
/// realmente disponibles en este equipo, junto con una nota explicativa breve si alguno se oculta.
pub fn available_manual_codec_options(caps: &CodecCaps) -> (Vec<CodecPreference>, String) {
    let mut prefs = vec![CodecPreference::Auto];
    let mut hidden: Vec<&'static str> = Vec::new();
    for (pref, codec, missing_msg) in [
        (
            CodecPreference::H264,
            VideoCodec::H264,
            "H.264 (sin codificador)",
        ),
        (
            CodecPreference::Hevc,
            VideoCodec::Hevc,
            "HEVC (sin codificador)",
        ),
        (
            CodecPreference::Av1,
            VideoCodec::Av1,
            "AV1 (sin codificador por hardware)",
        ),
    ] {
        if codec_has_manual_encoder(caps, codec) {
            prefs.push(pref);
        } else {
            hidden.push(missing_msg);
        }
    }
    let note = if hidden.is_empty() {
        String::new()
    } else if hidden == ["AV1 (sin codificador por hardware)"] {
        "AV1 no aparece en la lista manual: este equipo no tiene codificador AV1 por hardware. \
         En Automático se negociará el mejor códec compatible."
            .to_string()
    } else {
        format!(
            "Ocultos por falta de codificador: {}. En Automático se negociará el mejor disponible.",
            hidden.join(", ")
        )
    };
    (prefs, note)
}

/// Estado explícito de la sesión de asistencia remota con consentimiento en dos niveles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteSessionState {
    Idle,
    RequestingOutgoing {
        session_id: u64,
        peer_short_id: String,
        peer_nick: String,
        kind: RemoteRequestKind,
        expires_at: Instant,
    },
    PendingIncoming {
        session_id: u64,
        peer_short_id: String,
        peer_nick: String,
        kind: RemoteRequestKind,
        expires_at: Instant,
    },
    AcceptedWaitingStream {
        session_id: u64,
        peer_short_id: String,
        peer_nick: String,
        expires_at: Instant,
    },
    SelectingSource {
        session_id: u64,
        peer_short_id: String,
        peer_nick: String,
    },
    ActiveViewing {
        session_id: u64,
        peer_short_id: String,
        peer_nick: String,
        source_name: String,
        codec_summary: String,
        started_at: Instant,
        control: RemoteControlState,
    },
    ActiveSharing {
        session_id: u64,
        peer_short_id: String,
        peer_nick: String,
        source: RemoteSourceInfo,
        codec_summary: String,
        started_at: Instant,
        control: RemoteControlState,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteStopReason {
    UserButton,
    EmergencyHotkey,
    PeerStopped(String),
    PeerDisconnected,
    Expired,
    Rejected,
    Cancelled,
}

impl RemoteStopReason {
    pub fn chat_label(&self) -> &'static str {
        match self {
            Self::UserButton => "finalizada por el usuario",
            Self::EmergencyHotkey => "detenida con Ctrl+Alt+Fin",
            Self::PeerStopped(_) => "finalizada por tu contacto",
            Self::PeerDisconnected => "cerrada al perder la conexión",
            Self::Expired => "expirada sin respuesta",
            Self::Rejected => "rechazada",
            Self::Cancelled => "cancelada",
        }
    }
}

/// Solicitud entrante pendiente para cambiar el monitor compartido (requiere consentimiento del anfitrión).
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingMonitorSwitch {
    session_id: u64,
    target_source_id: String,
    expires_at: Instant,
}

/// Controlador puro de sesión remota (sin E/S, 100% testeable).
#[derive(Debug)]
pub struct RemoteSessionController {
    state: RemoteSessionState,
    last_request_by_peer: Vec<(String, Instant)>,
    last_incoming_by_peer: Vec<(String, Instant)>,
    pending_monitor_switch: Option<PendingMonitorSwitch>,
    next_session_id: u64,
}

impl Default for RemoteSessionController {
    fn default() -> Self {
        Self::new()
    }
}

impl RemoteSessionController {
    pub fn new() -> Self {
        Self {
            state: RemoteSessionState::Idle,
            last_request_by_peer: Vec::new(),
            last_incoming_by_peer: Vec::new(),
            pending_monitor_switch: None,
            next_session_id: 1,
        }
    }

    pub fn state(&self) -> &RemoteSessionState {
        &self.state
    }

    pub fn is_idle(&self) -> bool {
        matches!(self.state, RemoteSessionState::Idle)
    }

    pub fn active_peer_short_id(&self) -> Option<&str> {
        match &self.state {
            RemoteSessionState::Idle => None,
            RemoteSessionState::RequestingOutgoing { peer_short_id, .. }
            | RemoteSessionState::PendingIncoming { peer_short_id, .. }
            | RemoteSessionState::AcceptedWaitingStream { peer_short_id, .. }
            | RemoteSessionState::SelectingSource { peer_short_id, .. }
            | RemoteSessionState::ActiveViewing { peer_short_id, .. }
            | RemoteSessionState::ActiveSharing { peer_short_id, .. } => {
                Some(peer_short_id.as_str())
            }
        }
    }

    pub fn active_session_id(&self) -> Option<u64> {
        match &self.state {
            RemoteSessionState::Idle => None,
            RemoteSessionState::RequestingOutgoing { session_id, .. }
            | RemoteSessionState::PendingIncoming { session_id, .. }
            | RemoteSessionState::AcceptedWaitingStream { session_id, .. }
            | RemoteSessionState::SelectingSource { session_id, .. }
            | RemoteSessionState::ActiveViewing { session_id, .. }
            | RemoteSessionState::ActiveSharing { session_id, .. } => Some(*session_id),
        }
    }

    pub fn begin_outgoing(
        &mut self,
        enabled: bool,
        is_blocked: bool,
        peer_short_id: &str,
        peer_nick: &str,
        kind: RemoteRequestKind,
        now: Instant,
    ) -> Result<u64, String> {
        if !enabled {
            return Err("La asistencia remota está desactivada en Ajustes.".to_string());
        }
        if is_blocked {
            return Err("Las peticiones remotas con este contacto están bloqueadas.".to_string());
        }
        if !self.is_idle() {
            return Err("Ya tienes una sesión o solicitud de asistencia en curso.".to_string());
        }
        if let Some((_, prev)) = self
            .last_request_by_peer
            .iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(peer_short_id))
            && now.duration_since(*prev) < REMOTE_REQUEST_COOLDOWN
        {
            return Err("Espera unos segundos antes de enviar otra solicitud.".to_string());
        }

        let session_id = self.next_session_id;
        self.next_session_id = self.next_session_id.saturating_add(1);
        if let Some((_, slot)) = self
            .last_request_by_peer
            .iter_mut()
            .find(|(id, _)| id.eq_ignore_ascii_case(peer_short_id))
        {
            *slot = now;
        } else {
            self.last_request_by_peer
                .push((peer_short_id.to_string(), now));
        }

        self.state = RemoteSessionState::RequestingOutgoing {
            session_id,
            peer_short_id: peer_short_id.to_string(),
            peer_nick: peer_nick.to_string(),
            kind,
            expires_at: now + REMOTE_REQUEST_TTL,
        };
        Ok(session_id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn receive_incoming(
        &mut self,
        enabled: bool,
        is_blocked: bool,
        session_id: u64,
        peer_short_id: &str,
        peer_nick: &str,
        kind: RemoteRequestKind,
        now: Instant,
    ) -> Result<(), String> {
        if !enabled {
            return Err("El contacto tiene desactivada la asistencia remota.".to_string());
        }
        if is_blocked {
            return Err("El contacto bloqueó las peticiones de asistencia remota.".to_string());
        }
        if !self.is_idle() {
            return Err("El contacto ya está en otra sesión remota.".to_string());
        }
        if let Some((_, prev)) = self
            .last_incoming_by_peer
            .iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(peer_short_id))
            && now.duration_since(*prev) < REMOTE_REQUEST_COOLDOWN
        {
            return Err(
                "Demasiadas solicitudes consecutivas de este contacto; espera unos segundos."
                    .to_string(),
            );
        }
        if let Some((_, slot)) = self
            .last_incoming_by_peer
            .iter_mut()
            .find(|(id, _)| id.eq_ignore_ascii_case(peer_short_id))
        {
            *slot = now;
        } else {
            self.last_incoming_by_peer
                .push((peer_short_id.to_string(), now));
        }
        self.state = RemoteSessionState::PendingIncoming {
            session_id,
            peer_short_id: peer_short_id.to_string(),
            peer_nick: peer_nick.to_string(),
            kind,
            expires_at: now + REMOTE_REQUEST_TTL,
        };
        Ok(())
    }

    /// Exige consentimiento explícito y sesión pendiente no expirada.
    pub fn accept_incoming(
        &mut self,
        session_id: u64,
        now: Instant,
    ) -> Result<(String, String, RemoteRequestKind), String> {
        let (sid, pid, pnick, kind, exp) = match &self.state {
            RemoteSessionState::PendingIncoming {
                session_id,
                peer_short_id,
                peer_nick,
                kind,
                expires_at,
            } => (
                *session_id,
                peer_short_id.clone(),
                peer_nick.clone(),
                *kind,
                *expires_at,
            ),
            _ => {
                return Err("No hay una solicitud pendiente válida para aceptar.".to_string());
            }
        };
        if sid != session_id {
            return Err("La solicitud ya no coincide con la sesión actual.".to_string());
        }
        if now >= exp {
            self.state = RemoteSessionState::Idle;
            return Err("La solicitud de asistencia remota expiró.".to_string());
        }
        match kind {
            RemoteRequestKind::AskToView => {
                self.state = RemoteSessionState::SelectingSource {
                    session_id: sid,
                    peer_short_id: pid.clone(),
                    peer_nick: pnick.clone(),
                };
            }
            RemoteRequestKind::OfferToShare => {
                self.state = RemoteSessionState::AcceptedWaitingStream {
                    session_id: sid,
                    peer_short_id: pid.clone(),
                    peer_nick: pnick.clone(),
                    expires_at: now + REMOTE_REQUEST_TTL,
                };
            }
        }
        Ok((pid, pnick, kind))
    }

    pub fn enter_selecting_source_on_accept(&mut self, session_id: u64) -> Result<(), String> {
        match &self.state {
            RemoteSessionState::RequestingOutgoing {
                session_id: sid,
                peer_short_id,
                peer_nick,
                kind: RemoteRequestKind::OfferToShare,
                ..
            } if *sid == session_id => {
                self.state = RemoteSessionState::SelectingSource {
                    session_id: *sid,
                    peer_short_id: peer_short_id.clone(),
                    peer_nick: peer_nick.clone(),
                };
                Ok(())
            }
            _ => Err("Sin consentimiento válido para iniciar la compartición.".to_string()),
        }
    }

    pub fn start_sharing(
        &mut self,
        session_id: u64,
        source: RemoteSourceInfo,
        codec_summary: String,
        now: Instant,
    ) -> Result<(), String> {
        match &self.state {
            RemoteSessionState::SelectingSource {
                session_id: sid,
                peer_short_id,
                peer_nick,
            } if *sid == session_id => {
                self.state = RemoteSessionState::ActiveSharing {
                    session_id: *sid,
                    peer_short_id: peer_short_id.clone(),
                    peer_nick: peer_nick.clone(),
                    source,
                    codec_summary,
                    started_at: now,
                    control: RemoteControlState::None,
                };
                Ok(())
            }
            _ => Err("No puedes compartir pantalla sin consentimiento explícito.".to_string()),
        }
    }

    pub fn start_viewing(
        &mut self,
        session_id: u64,
        source_name: String,
        codec_summary: String,
        now: Instant,
    ) -> Result<(), String> {
        let (sid, pid, pnick) = match &self.state {
            RemoteSessionState::RequestingOutgoing {
                session_id: sid,
                peer_short_id,
                peer_nick,
                kind: RemoteRequestKind::AskToView,
                ..
            } if *sid == session_id => (*sid, peer_short_id.clone(), peer_nick.clone()),
            RemoteSessionState::AcceptedWaitingStream {
                session_id: sid,
                peer_short_id,
                peer_nick,
                ..
            } if *sid == session_id => (*sid, peer_short_id.clone(), peer_nick.clone()),
            _ => {
                return Err("No existe una sesión autorizada para visualizar.".to_string());
            }
        };
        self.state = RemoteSessionState::ActiveViewing {
            session_id: sid,
            peer_short_id: pid,
            peer_nick: pnick,
            source_name,
            codec_summary,
            started_at: now,
            control: RemoteControlState::None,
        };
        Ok(())
    }

    /// Cambia en caliente el monitor activo sin cerrar la sesión ni revocar el consentimiento de control.
    /// Solo permite cambiar entre monitores (`RemoteSourceKind::Monitor`) cuando ya se comparte o
    /// visualiza una sesión activa; si la compartición comenzó por ventana, rechaza escalar a monitor.
    pub fn switch_active_source(
        &mut self,
        session_id: u64,
        new_source: RemoteSourceInfo,
    ) -> Result<(), String> {
        if new_source.kind != RemoteSourceKind::Monitor {
            return Err("El cambio en caliente solo admite monitores.".to_string());
        }
        match &mut self.state {
            RemoteSessionState::ActiveSharing {
                session_id: sid,
                source,
                ..
            } if *sid == session_id => {
                if source.kind != RemoteSourceKind::Monitor {
                    return Err(
                        "No se puede cambiar a otro monitor cuando se comparte una sola ventana."
                            .to_string(),
                    );
                }
                *source = new_source;
                self.pending_monitor_switch = None;
                Ok(())
            }
            RemoteSessionState::ActiveViewing {
                session_id: sid,
                source_name,
                ..
            } if *sid == session_id => {
                *source_name = new_source.name;
                self.pending_monitor_switch = None;
                Ok(())
            }
            _ => Err("No hay una sesión activa coincidente para cambiar de monitor.".to_string()),
        }
    }

    /// Registra una petición remota de cambio de monitor pendiente de aprobación explícita del anfitrión.
    /// Nunca cambia el monitor por sí sola ni permite escalar desde ventana a monitor.
    pub fn request_monitor_switch_incoming(
        &mut self,
        session_id: u64,
        target_source_id: &str,
        now: Instant,
    ) -> Result<String, String> {
        let trimmed = target_source_id.trim();
        if !trimmed.starts_with("mon:") {
            return Err("El cambio de monitor solo admite monitores válidos.".to_string());
        }
        match &self.state {
            RemoteSessionState::ActiveSharing {
                session_id: sid,
                peer_nick,
                source,
                ..
            } if *sid == session_id => {
                if source.kind != RemoteSourceKind::Monitor {
                    return Err(
                        "No se puede cambiar a otro monitor cuando se comparte una sola ventana."
                            .to_string(),
                    );
                }
                if let Some(pending) = &self.pending_monitor_switch
                    && pending.session_id == session_id
                    && now < pending.expires_at
                {
                    return Err(
                        "Ya hay una solicitud de cambio de monitor pendiente de respuesta."
                            .to_string(),
                    );
                }
                self.pending_monitor_switch = Some(PendingMonitorSwitch {
                    session_id,
                    target_source_id: trimmed.to_string(),
                    expires_at: now + REMOTE_MONITOR_SWITCH_TTL,
                });
                Ok(peer_nick.clone())
            }
            _ => Err("No hay una sesión activa compartiendo monitor.".to_string()),
        }
    }

    /// Aprueba explícitamente el cambio de monitor pendiente y devuelve el monitor autorizado.
    pub fn approve_monitor_switch_incoming(
        &mut self,
        session_id: u64,
        new_source: RemoteSourceInfo,
        now: Instant,
    ) -> Result<RemoteSourceInfo, String> {
        let pending = self
            .pending_monitor_switch
            .take()
            .ok_or_else(|| "No hay una solicitud de cambio de monitor pendiente.".to_string())?;
        if pending.session_id != session_id {
            return Err("La solicitud de cambio de monitor no coincide con la sesión.".to_string());
        }
        if now >= pending.expires_at {
            return Err("La solicitud de cambio de monitor expiró.".to_string());
        }
        if new_source.kind != RemoteSourceKind::Monitor || new_source.id != pending.target_source_id
        {
            return Err("El monitor aprobado no coincide con el solicitado.".to_string());
        }
        self.switch_active_source(session_id, new_source.clone())?;
        Ok(new_source)
    }

    /// Rechaza o cancela una solicitud de cambio de monitor pendiente.
    pub fn reject_monitor_switch_incoming(&mut self, session_id: u64) -> Option<String> {
        match self.pending_monitor_switch.as_ref() {
            Some(pending) if pending.session_id == session_id => self
                .pending_monitor_switch
                .take()
                .map(|p| p.target_source_id),
            _ => None,
        }
    }

    /// Devuelve `(session_id, target_source_id)` si existe un cambio de monitor pendiente sin expirar.
    pub fn pending_monitor_switch(&self, now: Instant) -> Option<(u64, &str)> {
        self.pending_monitor_switch
            .as_ref()
            .filter(|p| now < p.expires_at)
            .map(|p| (p.session_id, p.target_source_id.as_str()))
    }

    pub fn expire_if_needed(&mut self, now: Instant) -> Option<(u64, String, String)> {
        let expired = match &self.state {
            RemoteSessionState::RequestingOutgoing {
                session_id,
                peer_short_id,
                peer_nick,
                expires_at,
                ..
            }
            | RemoteSessionState::PendingIncoming {
                session_id,
                peer_short_id,
                peer_nick,
                expires_at,
                ..
            }
            | RemoteSessionState::AcceptedWaitingStream {
                session_id,
                peer_short_id,
                peer_nick,
                expires_at,
            } if now >= *expires_at => {
                Some((*session_id, peer_short_id.clone(), peer_nick.clone()))
            }
            _ => None,
        };
        if expired.is_some() {
            self.state = RemoteSessionState::Idle;
            self.pending_monitor_switch = None;
        }
        expired
    }

    pub fn stop(&mut self, reason: RemoteStopReason, now: Instant) -> Option<(u64, String, u64)> {
        let (sid, pid, elapsed) = match &self.state {
            RemoteSessionState::Idle => return None,
            RemoteSessionState::RequestingOutgoing {
                session_id,
                peer_short_id,
                ..
            }
            | RemoteSessionState::PendingIncoming {
                session_id,
                peer_short_id,
                ..
            }
            | RemoteSessionState::AcceptedWaitingStream {
                session_id,
                peer_short_id,
                ..
            }
            | RemoteSessionState::SelectingSource {
                session_id,
                peer_short_id,
                ..
            } => (*session_id, peer_short_id.clone(), 0),
            RemoteSessionState::ActiveViewing {
                session_id,
                peer_short_id,
                started_at,
                ..
            }
            | RemoteSessionState::ActiveSharing {
                session_id,
                peer_short_id,
                started_at,
                ..
            } => (
                *session_id,
                peer_short_id.clone(),
                now.duration_since(*started_at).as_secs(),
            ),
        };
        let _ = reason;
        self.state = RemoteSessionState::Idle;
        self.pending_monitor_switch = None;
        Some((sid, pid, elapsed))
    }

    pub fn remaining_request_secs(&self, now: Instant) -> u32 {
        match &self.state {
            RemoteSessionState::RequestingOutgoing { expires_at, .. }
            | RemoteSessionState::PendingIncoming { expires_at, .. } => {
                expires_at.saturating_duration_since(now).as_secs() as u32
            }
            _ => 0,
        }
    }

    /// Devuelve el estado actual del permiso de control de segundo nivel si hay sesión activa.
    pub fn control_state(&self) -> Option<&RemoteControlState> {
        match &self.state {
            RemoteSessionState::ActiveViewing { control, .. }
            | RemoteSessionState::ActiveSharing { control, .. } => Some(control),
            _ => None,
        }
    }

    /// Permisos de control vigentes en la sesión activa (Solo ver si no hay control o expiró).
    pub fn active_permissions(&self) -> RemoteControlPermissions {
        self.active_permissions_at(Instant::now())
    }

    /// Permisos de control vigentes en un instante dado (usado por producción y tests deterministas).
    pub fn active_permissions_at(&self, now: Instant) -> RemoteControlPermissions {
        match self.control_state() {
            Some(RemoteControlState::Active { perms, expires_at }) if now < *expires_at => *perms,
            _ => RemoteControlPermissions::view_only(),
        }
    }

    /// Inicia una solicitud de segundo nivel para escalar de Solo ver a control remoto.
    pub fn request_control(
        &mut self,
        session_id: u64,
        want_clipboard: bool,
        now: Instant,
    ) -> Result<(), String> {
        match &mut self.state {
            RemoteSessionState::ActiveViewing {
                session_id: sid,
                control,
                ..
            } if *sid == session_id => {
                if !matches!(control, RemoteControlState::None) {
                    return Err("Ya hay una solicitud o permiso de control activo.".to_string());
                }
                *control = RemoteControlState::PendingOutgoing {
                    want_clipboard,
                    expires_at: now + REMOTE_REQUEST_TTL,
                };
                Ok(())
            }
            _ => {
                Err("Solo puedes pedir control durante una sesión de visualización activa.".into())
            }
        }
    }

    /// Registra una solicitud entrante de control remoto mientras se comparte pantalla.
    pub fn receive_control_request(
        &mut self,
        session_id: u64,
        want_clipboard: bool,
        now: Instant,
    ) -> Result<String, String> {
        match &mut self.state {
            RemoteSessionState::ActiveSharing {
                session_id: sid,
                peer_nick,
                control,
                ..
            } if *sid == session_id => {
                if !matches!(control, RemoteControlState::None) {
                    return Err("Ya hay una solicitud o sesión de control en curso.".to_string());
                }
                *control = RemoteControlState::PendingIncoming {
                    want_clipboard,
                    expires_at: now + REMOTE_REQUEST_TTL,
                };
                Ok(peer_nick.clone())
            }
            _ => Err("No hay una sesión de pantalla compartida válida para controlar.".to_string()),
        }
    }

    /// Concede explícitamente el permiso de control remoto desde el equipo compartido.
    pub fn grant_control_incoming(
        &mut self,
        session_id: u64,
        perms: RemoteControlPermissions,
        now: Instant,
    ) -> Result<(String, RemoteControlPermissions), String> {
        if !perms.has_any() {
            return Err("Selecciona al menos un permiso para conceder control.".to_string());
        }
        match &mut self.state {
            RemoteSessionState::ActiveSharing {
                session_id: sid,
                peer_nick,
                control,
                ..
            } if *sid == session_id => {
                let (want_clipboard, expires_at) = match control {
                    RemoteControlState::PendingIncoming {
                        want_clipboard,
                        expires_at,
                    } => (*want_clipboard, *expires_at),
                    _ => {
                        return Err(
                            "No hay una solicitud de control pendiente para aceptar.".to_string()
                        );
                    }
                };
                if now >= expires_at {
                    *control = RemoteControlState::None;
                    return Err("La solicitud de control remoto expiró.".to_string());
                }
                if perms.allow_clipboard && !want_clipboard {
                    return Err(
                        "No se puede habilitar el portapapeles porque el solicitante no lo pidió."
                            .to_string(),
                    );
                }
                *control = RemoteControlState::Active {
                    perms,
                    expires_at: now + REMOTE_CONTROL_GRANT_TTL,
                };
                Ok((peer_nick.clone(), perms))
            }
            _ => Err("La sesión ya no coincide con la solicitud de control.".to_string()),
        }
    }

    /// Aplica en el visor el permiso concedido explícitamente por el equipo compartido.
    pub fn apply_control_grant_on_viewer(
        &mut self,
        session_id: u64,
        perms: RemoteControlPermissions,
    ) -> Result<RemoteControlPermissions, String> {
        self.apply_control_grant_on_viewer_at(session_id, perms, Instant::now())
    }

    /// Variante con reloj explícito para validar caducidad y consentimiento de portapapeles.
    pub fn apply_control_grant_on_viewer_at(
        &mut self,
        session_id: u64,
        perms: RemoteControlPermissions,
        now: Instant,
    ) -> Result<RemoteControlPermissions, String> {
        if !perms.has_any() {
            return Err("El permiso recibido no habilita ninguna acción de control.".to_string());
        }
        match &mut self.state {
            RemoteSessionState::ActiveViewing {
                session_id: sid,
                control,
                ..
            } if *sid == session_id => {
                let (want_clipboard, expires_at) = match control {
                    RemoteControlState::PendingOutgoing {
                        want_clipboard,
                        expires_at,
                    } => (*want_clipboard, *expires_at),
                    _ => {
                        return Err(
                            "Se recibió un permiso de control sin solicitud pendiente.".to_string()
                        );
                    }
                };
                if now >= expires_at {
                    *control = RemoteControlState::None;
                    return Err("La solicitud de control remoto expiró.".to_string());
                }
                if perms.allow_clipboard && !want_clipboard {
                    return Err(
                        "Se rechazó el permiso de portapapeles porque no fue solicitado."
                            .to_string(),
                    );
                }
                *control = RemoteControlState::Active {
                    perms,
                    expires_at: now + REMOTE_CONTROL_GRANT_TTL,
                };
                Ok(perms)
            }
            _ => Err("No hay una sesión de visualización válida para activar el control.".into()),
        }
    }

    /// Revoca el control remoto o cancela su solicitud, manteniendo viva la vista Solo ver.
    pub fn revoke_control(&mut self, session_id: u64) -> Option<RemoteControlPermissions> {
        let control = match &mut self.state {
            RemoteSessionState::ActiveViewing {
                session_id: sid,
                control,
                ..
            }
            | RemoteSessionState::ActiveSharing {
                session_id: sid,
                control,
                ..
            } if *sid == session_id => control,
            _ => return None,
        };
        let prev = std::mem::replace(control, RemoteControlState::None);
        match prev {
            RemoteControlState::Active { perms, .. } => Some(perms),
            RemoteControlState::PendingOutgoing { .. }
            | RemoteControlState::PendingIncoming { .. } => {
                Some(RemoteControlPermissions::view_only())
            }
            RemoteControlState::None => None,
        }
    }

    /// Caduca solicitudes o concesiones de control sin cerrar la sesión de visualización Solo ver.
    pub fn expire_control_if_needed(&mut self, now: Instant) -> Option<u64> {
        if let Some(pending) = self.pending_monitor_switch.as_ref()
            && now >= pending.expires_at
        {
            self.pending_monitor_switch = None;
        }
        match &mut self.state {
            RemoteSessionState::ActiveViewing {
                session_id,
                control,
                ..
            }
            | RemoteSessionState::ActiveSharing {
                session_id,
                control,
                ..
            } => {
                let is_expired = matches!(
                    control,
                    RemoteControlState::PendingOutgoing { expires_at, .. }
                        | RemoteControlState::PendingIncoming { expires_at, .. }
                        | RemoteControlState::Active { expires_at, .. }
                        if now >= *expires_at
                );
                if is_expired {
                    *control = RemoteControlState::None;
                    Some(*session_id)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    pub fn remaining_control_request_secs(&self, now: Instant) -> u32 {
        match self.control_state() {
            Some(
                RemoteControlState::PendingOutgoing { expires_at, .. }
                | RemoteControlState::PendingIncoming { expires_at, .. },
            ) => expires_at.saturating_duration_since(now).as_secs() as u32,
            _ => 0,
        }
    }

    /// Autoriza un lote de eventos de entrada únicamente si el par, sesión y consentimiento coinciden.
    pub fn authorize_input_batch(
        &self,
        expected_peer_short: &str,
        session_id: u64,
        events: &[RemoteInputEvent],
    ) -> Result<(), String> {
        self.authorize_input_batch_at(expected_peer_short, session_id, events, Instant::now())
    }

    /// Variante con reloj explícito para validar caducidad del permiso de control.
    pub fn authorize_input_batch_at(
        &self,
        expected_peer_short: &str,
        session_id: u64,
        events: &[RemoteInputEvent],
        now: Instant,
    ) -> Result<(), String> {
        if events.is_empty() {
            return Err("Lote de entrada vacío.".to_string());
        }
        if events.len() > MAX_INPUT_BATCH_EVENTS {
            return Err("Lote de entrada excede el límite permitido.".to_string());
        }
        match &self.state {
            RemoteSessionState::ActiveSharing {
                session_id: sid,
                peer_short_id,
                control: RemoteControlState::Active { perms, expires_at },
                ..
            } if *sid == session_id
                && now < *expires_at
                && peer_short_id.eq_ignore_ascii_case(expected_peer_short)
                && perms.allow_input =>
            {
                Ok(())
            }
            _ => Err("Entrada remota rechazada: no hay permiso de control activo.".to_string()),
        }
    }

    /// Autoriza sincronización de texto UTF-8 del portapapeles únicamente con opt-in explícito,
    /// grant vigente y tamaño acotado.
    pub fn authorize_clipboard_sync(
        &self,
        expected_peer_short: &str,
        session_id: u64,
        text: &str,
    ) -> Result<(), String> {
        self.authorize_clipboard_sync_at(expected_peer_short, session_id, text, Instant::now())
    }

    /// Variante con reloj explícito para validar caducidad del permiso de portapapeles.
    pub fn authorize_clipboard_sync_at(
        &self,
        expected_peer_short: &str,
        session_id: u64,
        text: &str,
        now: Instant,
    ) -> Result<(), String> {
        if text.len() > MAX_CLIPBOARD_SYNC_BYTES {
            return Err("El texto del portapapeles supera el límite de 64 KiB.".to_string());
        }
        match &self.state {
            RemoteSessionState::ActiveSharing {
                session_id: sid,
                peer_short_id,
                control: RemoteControlState::Active { perms, expires_at },
                ..
            }
            | RemoteSessionState::ActiveViewing {
                session_id: sid,
                peer_short_id,
                control: RemoteControlState::Active { perms, expires_at },
                ..
            } if *sid == session_id
                && now < *expires_at
                && peer_short_id.eq_ignore_ascii_case(expected_peer_short)
                && perms.allow_clipboard =>
            {
                Ok(())
            }
            _ => Err(
                "Portapapeles remoto rechazado: no se concedió permiso para sincronizarlo."
                    .to_string(),
            ),
        }
    }

    /// Autoriza sincronización de imagen del portapapeles validando permiso activo, dimensiones y límite de red.
    pub fn authorize_clipboard_image_sync(
        &self,
        expected_peer_short: &str,
        session_id: u64,
        width: u32,
        height: u32,
        wire_bytes: &[u8],
    ) -> Result<(), String> {
        self.authorize_clipboard_image_sync_at(
            expected_peer_short,
            session_id,
            width,
            height,
            wire_bytes,
            Instant::now(),
        )
    }

    /// Variante con reloj explícito para validar sincronización de imagen del portapapeles remoto.
    pub fn authorize_clipboard_image_sync_at(
        &self,
        expected_peer_short: &str,
        session_id: u64,
        width: u32,
        height: u32,
        wire_bytes: &[u8],
        now: Instant,
    ) -> Result<(), String> {
        let Some(rgba_len) = expected_rgba_len(width, height) else {
            return Err("Dimensiones inválidas para imagen de portapapeles remoto.".to_string());
        };
        if rgba_len > MAX_CLIPBOARD_IMAGE_RGBA_BYTES {
            return Err("La imagen del portapapeles supera el límite de 16 MiB.".to_string());
        }
        if wire_bytes.is_empty() || wire_bytes.len() > MAX_CLIPBOARD_IMAGE_WIRE_BYTES {
            return Err("La imagen del portapapeles supera el límite de 2 MiB en red.".to_string());
        }
        match &self.state {
            RemoteSessionState::ActiveSharing {
                session_id: sid,
                peer_short_id,
                control: RemoteControlState::Active { perms, expires_at },
                ..
            }
            | RemoteSessionState::ActiveViewing {
                session_id: sid,
                peer_short_id,
                control: RemoteControlState::Active { perms, expires_at },
                ..
            } if *sid == session_id
                && now < *expires_at
                && peer_short_id.eq_ignore_ascii_case(expected_peer_short)
                && perms.allow_clipboard =>
            {
                Ok(())
            }
            _ => Err(
                "Imagen de portapapeles remoto rechazada: no se concedió permiso para sincronizarlo."
                    .to_string(),
            ),
        }
    }
}

/// Resultado explícito de insertar un frame en la ranura de último frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FramePushOutcome {
    Stored,
    Replaced,
    DroppedOutOfOrder,
}

/// Ranura de un único frame más reciente (descarte inmediato de frames obsoletos).
#[derive(Debug)]
pub struct StaleFrameSlot<T> {
    latest: Option<(u32, T)>,
    last_seq: Option<u32>,
    pub dropped_count: u64,
}

impl<T> Default for StaleFrameSlot<T> {
    fn default() -> Self {
        Self {
            latest: None,
            last_seq: None,
            dropped_count: 0,
        }
    }
}

impl<T> StaleFrameSlot<T> {
    /// Inserta `frame` sin descartar nunca un keyframe ni el primer frame tras un reinicio.
    pub fn push_frame(&mut self, seq: u32, is_keyframe: bool, frame: T) -> FramePushOutcome {
        if !is_keyframe
            && let Some(prev_seq) = self.last_seq
            && seq < prev_seq
        {
            self.dropped_count = self.dropped_count.saturating_add(1);
            return FramePushOutcome::DroppedOutOfOrder;
        }
        let replaced = self.latest.is_some();
        if replaced {
            self.dropped_count = self.dropped_count.saturating_add(1);
        }
        self.last_seq = Some(seq);
        self.latest = Some((seq, frame));
        if replaced {
            FramePushOutcome::Replaced
        } else {
            FramePushOutcome::Stored
        }
    }

    pub fn take(&mut self) -> Option<(u32, T)> {
        self.latest.take()
    }
}

pub fn format_duration_mmss(total_secs: u64) -> String {
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

/// Calcula el rectángulo efectivo `(x, y, w, h)` que ocupa la imagen de vídeo dentro del visor,
/// descontando exactamente las franjas de letterbox/pillarbox cuando `fit_mode` está activo.
pub fn compute_fit_image_rect(
    view_w: f32,
    view_h: f32,
    frame_w: f32,
    frame_h: f32,
    fit_mode: bool,
) -> Option<(f32, f32, f32, f32)> {
    if !view_w.is_finite() || !view_h.is_finite() || view_w <= 0.0 || view_h <= 0.0 {
        return None;
    }
    if !fit_mode || !frame_w.is_finite() || !frame_h.is_finite() || frame_w <= 0.0 || frame_h <= 0.0
    {
        return Some((0.0, 0.0, view_w, view_h));
    }
    let scale = (view_w / frame_w).min(view_h / frame_h);
    let img_w = frame_w * scale;
    let img_h = frame_h * scale;
    let x = (view_w - img_w) * 0.5;
    let y = (view_h - img_h) * 0.5;
    Some((x, y, img_w, img_h))
}

/// Mapea una posición del puntero dentro del visor a coordenadas normalizadas `0..=65535`.
/// Devuelve `None` si el puntero cae sobre franjas negras de letterbox/pillarbox.
pub fn map_viewer_pointer_to_norm(
    px: f32,
    py: f32,
    view_w: f32,
    view_h: f32,
    frame_w: f32,
    frame_h: f32,
    fit_mode: bool,
) -> Option<(u16, u16)> {
    let (rx, ry, rw, rh) = compute_fit_image_rect(view_w, view_h, frame_w, frame_h, fit_mode)?;
    if rw <= 0.0 || rh <= 0.0 {
        return None;
    }
    if px < rx || px > rx + rw || py < ry || py > ry + rh {
        return None;
    }
    let u = ((px - rx) / rw).clamp(0.0, 1.0);
    let v = ((py - ry) / rh).clamp(0.0, 1.0);
    Some((norm_f32_to_u16(u), norm_f32_to_u16(v)))
}

/// Mapea el botón de ratón emitido por Slint (`"left"`, `"right"`, `"middle"`, `"back"`, `"forward"`).
pub fn parse_viewer_mouse_button(name: &str) -> Option<RemoteMouseButton> {
    match name {
        "left" => Some(RemoteMouseButton::Left),
        "right" => Some(RemoteMouseButton::Right),
        "middle" => Some(RemoteMouseButton::Middle),
        "back" | "x1" => Some(RemoteMouseButton::X1),
        "forward" | "x2" => Some(RemoteMouseButton::X2),
        _ => None,
    }
}

/// Convierte un código de tecla canónico enviado desde Slint a `(scancode, virtual_key, extended)`
/// compatible con el inyector de entrada Win32 (`KEYEVENTF_SCANCODE`).
pub fn map_canonical_key_to_win32(code: &str) -> Option<(u16, u16, bool)> {
    let special = match code {
        "Escape" => Some((0x01, 0x1B, false)),
        "Backspace" => Some((0x0E, 0x08, false)),
        "Tab" => Some((0x0F, 0x09, false)),
        "Enter" | "Return" => Some((0x1C, 0x0D, false)),
        "Space" | " " => Some((0x39, 0x20, false)),
        "Shift" | "ShiftLeft" => Some((0x2A, 0xA0, false)),
        "ShiftRight" => Some((0x36, 0xA1, false)),
        "Control" | "ControlLeft" => Some((0x1D, 0xA2, false)),
        "ControlRight" => Some((0x1D, 0xA3, true)),
        "Alt" | "AltLeft" => Some((0x38, 0xA4, false)),
        "AltRight" | "AltGr" => Some((0x38, 0xA5, true)),
        "Meta" | "MetaLeft" => Some((0x5B, 0x5B, true)),
        "MetaRight" => Some((0x5C, 0x5C, true)),
        "CapsLock" => Some((0x3A, 0x14, false)),
        "ArrowUp" => Some((0x48, 0x26, true)),
        "ArrowDown" => Some((0x50, 0x28, true)),
        "ArrowLeft" => Some((0x4B, 0x25, true)),
        "ArrowRight" => Some((0x4D, 0x27, true)),
        "Home" => Some((0x47, 0x24, true)),
        "End" => Some((0x4F, 0x23, true)),
        "PageUp" => Some((0x49, 0x21, true)),
        "PageDown" => Some((0x51, 0x22, true)),
        "Insert" => Some((0x52, 0x2D, true)),
        "Delete" => Some((0x53, 0x2E, true)),
        "F1" => Some((0x3B, 0x70, false)),
        "F2" => Some((0x3C, 0x71, false)),
        "F3" => Some((0x3D, 0x72, false)),
        "F4" => Some((0x3E, 0x73, false)),
        "F5" => Some((0x3F, 0x74, false)),
        "F6" => Some((0x40, 0x75, false)),
        "F7" => Some((0x41, 0x76, false)),
        "F8" => Some((0x42, 0x77, false)),
        "F9" => Some((0x43, 0x78, false)),
        "F10" => Some((0x44, 0x79, false)),
        "F11" => Some((0x57, 0x7A, false)),
        "F12" => Some((0x58, 0x7B, false)),
        _ => None,
    };
    if special.is_some() {
        return special;
    }
    let mut chars = code.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let lower = ch.to_ascii_lowercase();
    match lower {
        'a' => Some((0x1E, 0x41, false)),
        'b' => Some((0x30, 0x42, false)),
        'c' => Some((0x2E, 0x43, false)),
        'd' => Some((0x20, 0x44, false)),
        'e' => Some((0x12, 0x45, false)),
        'f' => Some((0x21, 0x46, false)),
        'g' => Some((0x22, 0x47, false)),
        'h' => Some((0x23, 0x48, false)),
        'i' => Some((0x17, 0x49, false)),
        'j' => Some((0x24, 0x4A, false)),
        'k' => Some((0x25, 0x4B, false)),
        'l' => Some((0x26, 0x4C, false)),
        'm' => Some((0x32, 0x4D, false)),
        'n' => Some((0x31, 0x4E, false)),
        'o' => Some((0x18, 0x4F, false)),
        'p' => Some((0x19, 0x50, false)),
        'q' => Some((0x10, 0x51, false)),
        'r' => Some((0x13, 0x52, false)),
        's' => Some((0x1F, 0x53, false)),
        't' => Some((0x14, 0x54, false)),
        'u' => Some((0x16, 0x55, false)),
        'v' => Some((0x2F, 0x56, false)),
        'w' => Some((0x11, 0x57, false)),
        'x' => Some((0x2D, 0x58, false)),
        'y' => Some((0x15, 0x59, false)),
        'z' => Some((0x2C, 0x5A, false)),
        '1' | '!' => Some((0x02, 0x31, false)),
        '2' | '@' => Some((0x03, 0x32, false)),
        '3' | '#' => Some((0x04, 0x33, false)),
        '4' | '$' => Some((0x05, 0x34, false)),
        '5' | '%' => Some((0x06, 0x35, false)),
        '6' | '^' => Some((0x07, 0x36, false)),
        '7' | '&' => Some((0x08, 0x37, false)),
        '8' | '*' => Some((0x09, 0x38, false)),
        '9' | '(' => Some((0x0A, 0x39, false)),
        '0' | ')' => Some((0x0B, 0x30, false)),
        '-' | '_' => Some((0x0C, 0xBD, false)),
        '=' | '+' => Some((0x0D, 0xBB, false)),
        '[' | '{' => Some((0x1A, 0xDB, false)),
        ']' | '}' => Some((0x1B, 0xDD, false)),
        ';' | ':' => Some((0x27, 0xBA, false)),
        '\'' | '"' => Some((0x28, 0xDE, false)),
        '`' | '~' => Some((0x29, 0xC0, false)),
        '\\' | '|' => Some((0x2B, 0xDC, false)),
        ',' | '<' => Some((0x33, 0xBC, false)),
        '.' | '>' => Some((0x34, 0xBE, false)),
        '/' | '?' => Some((0x35, 0xBF, false)),
        '\n' | '\r' => Some((0x1C, 0x0D, false)),
        '\t' => Some((0x0F, 0x09, false)),
        '\x08' => Some((0x0E, 0x08, false)),
        '\x1b' => Some((0x01, 0x1B, false)),
        '\x7f' => Some((0x53, 0x2E, true)),
        _ => None,
    }
}

/// Combinaciones seguras de sistema que el visor puede disparar en un clic (excluye Win+L y Ctrl+Alt+Supr).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteSystemCombo {
    AltTab,
    WinR,
    CtrlShiftEsc,
    WinD,
    CtrlC,
    CtrlV,
    CtrlZ,
}

impl RemoteSystemCombo {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "alt-tab" => Some(Self::AltTab),
            "win-r" => Some(Self::WinR),
            "ctrl-shift-esc" => Some(Self::CtrlShiftEsc),
            "win-d" => Some(Self::WinD),
            "ctrl-c" => Some(Self::CtrlC),
            "ctrl-v" => Some(Self::CtrlV),
            "ctrl-z" => Some(Self::CtrlZ),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::AltTab => "Alt+Tab",
            Self::WinR => "Win+R",
            Self::CtrlShiftEsc => "Ctrl+Shift+Esc",
            Self::WinD => "Win+D",
            Self::CtrlC => "Ctrl+C",
            Self::CtrlV => "Ctrl+V",
            Self::CtrlZ => "Ctrl+Z",
        }
    }

    pub fn to_events(self) -> Vec<RemoteInputEvent> {
        let k = |scancode: u16, virtual_key: u16, extended: bool, pressed: bool| {
            RemoteInputEvent::Key {
                scancode,
                virtual_key,
                extended,
                pressed,
            }
        };
        let keys: Vec<(u16, u16, bool)> = match self {
            Self::AltTab => vec![(0x38, 0xA4, false), (0x0F, 0x09, false)],
            Self::WinR => vec![(0x5B, 0x5B, true), (0x13, 0x52, false)],
            Self::CtrlShiftEsc => {
                vec![
                    (0x1D, 0xA2, false),
                    (0x2A, 0xA0, false),
                    (0x01, 0x1B, false),
                ]
            }
            Self::WinD => vec![(0x5B, 0x5B, true), (0x20, 0x44, false)],
            Self::CtrlC => vec![(0x1D, 0xA2, false), (0x2E, 0x43, false)],
            Self::CtrlV => vec![(0x1D, 0xA2, false), (0x2F, 0x56, false)],
            Self::CtrlZ => vec![(0x1D, 0xA2, false), (0x2C, 0x5A, false)],
        };
        let mut out = Vec::with_capacity(keys.len() * 2);
        for &(sc, vk, ext) in &keys {
            out.push(k(sc, vk, ext, true));
        }
        for &(sc, vk, ext) in keys.iter().rev() {
            out.push(k(sc, vk, ext, false));
        }
        out
    }
}

/// Paquete compacto enviado por el stream QUIC dedicado de entrada prioritaria (`LNRCI` / `LNRI`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteInputPacket {
    pub session_id: u64,
    pub seq: u32,
    pub sent_ms: u64,
    pub events: Vec<RemoteInputEvent>,
}

/// Serializa un paquete de entrada remota con prefijo `[b"LNRI"][u32 BE len][postcard]`.
pub fn encode_remote_input_packet(pkt: &RemoteInputPacket) -> Result<Vec<u8>, &'static str> {
    if pkt.events.is_empty() {
        return Err("El paquete de entrada está vacío.");
    }
    if pkt.events.len() > MAX_INPUT_BATCH_EVENTS {
        return Err("El paquete de entrada supera MAX_INPUT_BATCH_EVENTS.");
    }
    let body = postcard::to_allocvec(pkt).map_err(|_| "Error serializando paquete de entrada.")?;
    if body.is_empty() || body.len() > MAX_REMOTE_INPUT_PACKET_BYTES {
        return Err("El paquete de entrada supera el tamaño máximo permitido.");
    }
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&REMOTE_INPUT_MAGIC);
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// Decodifica únicamente el cuerpo `postcard` de un paquete `LNRI` ya validado por longitud.
pub fn decode_remote_input_body(body: &[u8]) -> Result<RemoteInputPacket, &'static str> {
    if body.is_empty() || body.len() > MAX_REMOTE_INPUT_PACKET_BYTES {
        return Err("Longitud de paquete de entrada fuera de rango.");
    }
    let pkt: RemoteInputPacket =
        postcard::from_bytes(body).map_err(|_| "Paquete de entrada corrupto.")?;
    if pkt.events.is_empty() || pkt.events.len() > MAX_INPUT_BATCH_EVENTS {
        return Err("Número de eventos fuera de rango.");
    }
    Ok(pkt)
}

/// Decodifica una trama completa `[b"LNRI"][u32 BE len][postcard]`.
// API simétrica del paquete LNRI validada en pruebas; el receptor QUIC en streaming lee
// primero el prefijo y la longitud y decodifica el cuerpo con `decode_remote_input_body`.
#[allow(dead_code)]
pub fn decode_remote_input_packet(raw: &[u8]) -> Result<RemoteInputPacket, &'static str> {
    if raw.len() < 8 {
        return Err("Trama de entrada demasiado corta.");
    }
    if raw[0..4] != REMOTE_INPUT_MAGIC {
        return Err("Firma mágica LNRI inválida.");
    }
    let len = u32::from_be_bytes([raw[4], raw[5], raw[6], raw[7]]) as usize;
    if len == 0 || len > MAX_REMOTE_INPUT_PACKET_BYTES || raw.len() != 8 + len {
        return Err("Longitud declarada LNRI inválida.");
    }
    decode_remote_input_body(&raw[8..])
}

/// Edad máxima permitida para eventos de entrada remota encolados (excepto `ReleaseAll`).
pub const MAX_INPUT_EVENT_AGE: Duration = Duration::from_millis(250);

/// Decisión del anfitrión sobre un lote de entrada remota entrante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostInputDecision {
    Accept,
    AcceptReleaseAll,
    DropWrongSession,
    DropOutOfOrder,
    DropStale,
}

/// Guardia de entrada en el anfitrión: valida par + sesión, orden monótono (`seq`) y caducidad
/// relativa compensando diferencias de reloj entre ambos PC (`min_offset` estilo NTP).
/// Un evento `ReleaseAll` siempre se acepta dentro de la sesión válida para evitar teclas pegadas.
#[derive(Debug, Clone)]
pub struct HostInputGuard<P: Eq + Copy> {
    active: Option<(P, u64)>,
    last_seq: Option<u32>,
    min_clock_offset_ms: Option<i128>,
}

impl<P: Eq + Copy> Default for HostInputGuard<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: Eq + Copy> HostInputGuard<P> {
    pub fn new() -> Self {
        Self {
            active: None,
            last_seq: None,
            min_clock_offset_ms: None,
        }
    }

    pub fn bind_session(&mut self, session: Option<(P, u64)>) {
        if self.active != session {
            self.active = session;
            self.last_seq = None;
            self.min_clock_offset_ms = None;
        }
    }

    pub fn check_batch(
        &mut self,
        from_peer: P,
        session_id: u64,
        seq: u32,
        sent_ms: u64,
        events: &[RemoteInputEvent],
        host_now_ms: u64,
    ) -> HostInputDecision {
        let Some((auth_peer, auth_sid)) = self.active else {
            return HostInputDecision::DropWrongSession;
        };
        if auth_peer != from_peer || auth_sid != session_id {
            return HostInputDecision::DropWrongSession;
        }
        let has_release_all = events
            .iter()
            .any(|e| matches!(e, RemoteInputEvent::ReleaseAll));

        if let Some(prev_seq) = self.last_seq {
            let diff = seq.wrapping_sub(prev_seq) as i32;
            if diff <= 0 {
                return if has_release_all {
                    HostInputDecision::AcceptReleaseAll
                } else {
                    HostInputDecision::DropOutOfOrder
                };
            }
        }

        if sent_ms > 0 {
            let delta = (host_now_ms as i128) - (sent_ms as i128);
            let age_ms = match self.min_clock_offset_ms {
                None => {
                    self.min_clock_offset_ms = Some(delta);
                    0
                }
                Some(prev) if delta < prev => {
                    self.min_clock_offset_ms = Some(delta);
                    0
                }
                Some(prev) => delta - prev,
            };
            if age_ms > (MAX_INPUT_EVENT_AGE.as_millis() as i128) {
                return if has_release_all {
                    self.last_seq = Some(seq);
                    HostInputDecision::AcceptReleaseAll
                } else {
                    HostInputDecision::DropStale
                };
            }
        }

        self.last_seq = Some(seq);
        if has_release_all {
            HostInputDecision::AcceptReleaseAll
        } else {
            HostInputDecision::Accept
        }
    }
}

/// Estado explícito del diálogo de confirmación previo al aviso UAC de Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UacRelaunchConfirmState {
    #[default]
    Idle,
    PendingConfirm,
}

impl UacRelaunchConfirmState {
    pub fn request_confirm(&mut self) {
        *self = Self::PendingConfirm;
    }

    pub fn cancel(&mut self) {
        *self = Self::Idle;
    }

    /// Devuelve `true` una sola vez únicamente si había una confirmación pendiente explícita.
    pub fn confirm_and_take(&mut self) -> bool {
        if *self == Self::PendingConfirm {
            *self = Self::Idle;
            true
        } else {
            false
        }
    }

    pub fn is_pending(self) -> bool {
        self == Self::PendingConfirm
    }
}

/// Limitador deslizante genérico acotado en memoria (evita agotamiento bajo inundación de claves).
#[derive(Debug)]
pub struct SlidingWindowLimiter<K> {
    window: Duration,
    max_events: usize,
    max_keys: usize,
    buckets: std::collections::HashMap<K, std::collections::VecDeque<Instant>>,
}

impl<K: Eq + std::hash::Hash + Copy> SlidingWindowLimiter<K> {
    pub fn new(window: Duration, max_events: usize, max_keys: usize) -> Self {
        Self {
            window: window.max(Duration::from_millis(1)),
            max_events: max_events.max(1),
            max_keys: max_keys.max(1),
            buckets: std::collections::HashMap::new(),
        }
    }

    pub fn allow(&mut self, key: K, now: Instant) -> bool {
        let cutoff = now.checked_sub(self.window);
        if !self.buckets.contains_key(&key) && self.buckets.len() >= self.max_keys {
            self.buckets.retain(|_, q| {
                while let Some(front) = q.front() {
                    if let Some(c) = cutoff
                        && *front < c
                    {
                        q.pop_front();
                    } else {
                        break;
                    }
                }
                !q.is_empty()
            });
            if self.buckets.len() >= self.max_keys
                && let Some(oldest_key) = self
                    .buckets
                    .iter()
                    .min_by_key(|(_, q)| q.back().copied().unwrap_or(now))
                    .map(|(k, _)| *k)
            {
                self.buckets.remove(&oldest_key);
            }
        }
        let queue = self.buckets.entry(key).or_default();
        while let Some(front) = queue.front() {
            if let Some(c) = cutoff
                && *front < c
            {
                queue.pop_front();
            } else {
                break;
            }
        }
        if queue.len() >= self.max_events {
            return false;
        }
        queue.push_back(now);
        true
    }

    pub fn tracked_keys(&self) -> usize {
        self.buckets.len()
    }
}

/// Compara dos identificadores `PeerId` completos (32 bytes / 64 hex) evitando colisiones por prefijo corto.
pub fn verify_full_peer_id_match(expected_full: Option<PeerId>, actual_full: PeerId) -> bool {
    expected_full == Some(actual_full)
}

/// Coalesce movimientos consecutivos de ratón (~120 Hz, latest-move-wins), prioriza eventos
/// fiables (clic, rueda, teclado, ReleaseAll), descarta entradas caducadas (>250 ms) y limita
/// lotes a `MAX_INPUT_BATCH_EVENTS`.
#[derive(Debug, Default)]
pub struct RemoteInputCoalescer {
    pending: Vec<(RemoteInputEvent, Instant)>,
    pending_move: Option<(u16, u16)>,
    pending_move_at: Option<Instant>,
    last_move_sent: Option<Instant>,
    seq: u32,
}

impl RemoteInputCoalescer {
    /// Descarta eventos anteriores a `MAX_INPUT_EVENT_AGE` salvo `RemoteInputEvent::ReleaseAll`.
    pub fn prune_stale(&mut self, now: Instant) -> usize {
        let mut dropped = 0usize;
        let before = self.pending.len();
        self.pending.retain(|(ev, ts)| {
            matches!(ev, RemoteInputEvent::ReleaseAll)
                || now.saturating_duration_since(*ts) <= MAX_INPUT_EVENT_AGE
        });
        dropped += before.saturating_sub(self.pending.len());
        if let Some(ts) = self.pending_move_at
            && now.saturating_duration_since(ts) > MAX_INPUT_EVENT_AGE
        {
            self.pending_move = None;
            self.pending_move_at = None;
            dropped += 1;
        }
        dropped
    }

    /// Inserta un evento respetando la cadencia de ~120 Hz para `MouseMove` y envío inmediato
    /// para eventos fiables (clic, rueda, tecla, `ReleaseAll`).
    pub fn push_timed(&mut self, ev: RemoteInputEvent, now: Instant) {
        self.prune_stale(now);
        if matches!(ev, RemoteInputEvent::ReleaseAll) {
            self.pending.retain(|(e, _)| {
                !matches!(
                    e,
                    RemoteInputEvent::MouseMove { .. }
                        | RemoteInputEvent::MouseButton { pressed: true, .. }
                )
            });
            self.pending_move = None;
            self.pending_move_at = None;
            self.pending.push((ev, now));
            return;
        }
        if let RemoteInputEvent::MouseMove { x_norm, y_norm } = ev {
            self.pending_move = Some((x_norm, y_norm));
            self.pending_move_at = Some(now);
            return;
        }
        if let Some((x_norm, y_norm)) = self.pending_move.take() {
            let move_at = self.pending_move_at.take().unwrap_or(now);
            if now.saturating_duration_since(move_at) <= MAX_INPUT_EVENT_AGE {
                self.pending
                    .push((RemoteInputEvent::MouseMove { x_norm, y_norm }, move_at));
                self.last_move_sent = Some(now);
            }
        }
        self.pending.push((ev, now));
    }

    /// Extrae lotes prioritarios de inmediato o un `MouseMove` coalescido si ya transcurrió
    /// `REMOTE_MOUSE_MOVE_MIN_INTERVAL` (~8 ms / 120 Hz).
    pub fn take_batch_timed(&mut self, now: Instant) -> Option<(u32, Vec<RemoteInputEvent>)> {
        self.prune_stale(now);
        if !self.pending.is_empty() {
            let n = self.pending.len().min(MAX_INPUT_BATCH_EVENTS);
            let mut events: Vec<RemoteInputEvent> =
                self.pending.drain(..n).map(|(ev, _)| ev).collect();
            if events.len() < MAX_INPUT_BATCH_EVENTS
                && let Some((x_norm, y_norm)) = self.pending_move.take()
            {
                self.pending_move_at = None;
                events.push(RemoteInputEvent::MouseMove { x_norm, y_norm });
                self.last_move_sent = Some(now);
            }
            self.seq = self.seq.wrapping_add(1);
            return Some((self.seq, events));
        }
        let ready = self
            .last_move_sent
            .is_none_or(|t| now.duration_since(t) >= REMOTE_MOUSE_MOVE_MIN_INTERVAL);
        if ready && let Some((x_norm, y_norm)) = self.pending_move.take() {
            self.pending_move_at = None;
            self.last_move_sent = Some(now);
            self.seq = self.seq.wrapping_add(1);
            return Some((
                self.seq,
                vec![RemoteInputEvent::MouseMove { x_norm, y_norm }],
            ));
        }
        None
    }

    /// Envía el último movimiento retenido aunque no haya pasado el intervalo mínimo.
    pub fn flush_pending_move(&mut self, now: Instant) -> Option<(u32, Vec<RemoteInputEvent>)> {
        self.prune_stale(now);
        let (x_norm, y_norm) = self.pending_move.take()?;
        self.pending_move_at = None;
        self.last_move_sent = Some(now);
        self.seq = self.seq.wrapping_add(1);
        Some((
            self.seq,
            vec![RemoteInputEvent::MouseMove { x_norm, y_norm }],
        ))
    }

    pub fn has_pending_move(&self) -> bool {
        self.pending_move.is_some()
    }

    pub fn clear(&mut self) {
        self.pending.clear();
        self.pending_move = None;
        self.pending_move_at = None;
        self.last_move_sent = None;
    }
}

/// Calcula el hash BLAKE3 del texto del portapapeles para evitar bucles de eco bidireccionales.
pub fn hash_clipboard_text(text: &str) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"TXT:");
    h.update(text.as_bytes());
    *h.finalize().as_bytes()
}

/// Calcula el hash BLAKE3 de una imagen RGBA del portapapeles para anti-bucle bidireccional.
pub fn hash_clipboard_image(width: u32, height: u32, rgba: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"IMG:");
    h.update(&width.to_le_bytes());
    h.update(&height.to_le_bytes());
    h.update(rgba);
    *h.finalize().as_bytes()
}

fn expected_rgba_len(width: u32, height: u32) -> Option<usize> {
    if width == 0
        || height == 0
        || width > MAX_CLIPBOARD_IMAGE_DIM
        || height > MAX_CLIPBOARD_IMAGE_DIM
    {
        return None;
    }
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)
}

/// Comprime píxeles RGBA 32bpp con PackBits sin pérdida por píxel y valida el tope de red.
pub fn encode_clipboard_rgba_rle(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let expected = expected_rgba_len(width, height)
        .ok_or_else(|| "Dimensiones de imagen de portapapeles fuera de rango.".to_string())?;
    if expected > MAX_CLIPBOARD_IMAGE_RGBA_BYTES || rgba.len() != expected {
        return Err("La imagen del portapapeles supera el límite de 16 MiB.".to_string());
    }
    let pixels = expected / 4;
    let mut out = Vec::with_capacity((expected / 4).min(MAX_CLIPBOARD_IMAGE_WIRE_BYTES));
    let mut i = 0usize;
    while i < pixels {
        let px_off = i * 4;
        let px = &rgba[px_off..px_off + 4];
        let mut run = 1usize;
        while run < 129 && i + run < pixels {
            let next_off = (i + run) * 4;
            if &rgba[next_off..next_off + 4] == px {
                run += 1;
            } else {
                break;
            }
        }
        if run >= 2 {
            out.push((128 + (run - 2)) as u8);
            out.extend_from_slice(px);
            i += run;
        } else {
            let lit_start = i;
            let mut lit = 1usize;
            i += 1;
            while lit < 128 && i < pixels {
                if i + 1 < pixels {
                    let a = &rgba[i * 4..i * 4 + 4];
                    let b = &rgba[(i + 1) * 4..(i + 1) * 4 + 4];
                    if a == b {
                        break;
                    }
                }
                lit += 1;
                i += 1;
            }
            out.push((lit - 1) as u8);
            out.extend_from_slice(&rgba[lit_start * 4..(lit_start + lit) * 4]);
        }
        if out.len() > MAX_CLIPBOARD_IMAGE_WIRE_BYTES {
            return Err("La imagen del portapapeles comprimida supera 2 MiB.".to_string());
        }
    }
    Ok(out)
}

/// Decodifica una imagen PackBits RGBA RLE comprobando cotas exactas sin asignaciones desbordadas.
pub fn decode_clipboard_rgba_rle(
    width: u32,
    height: u32,
    rle_rgba: &[u8],
) -> Result<Vec<u8>, String> {
    let expected = expected_rgba_len(width, height)
        .ok_or_else(|| "Dimensiones de imagen de portapapeles inválidas.".to_string())?;
    if expected > MAX_CLIPBOARD_IMAGE_RGBA_BYTES {
        return Err("La imagen del portapapeles supera el límite de 16 MiB.".to_string());
    }
    if rle_rgba.is_empty() || rle_rgba.len() > MAX_CLIPBOARD_IMAGE_WIRE_BYTES {
        return Err("Carga RLE de portapapeles fuera de rango.".to_string());
    }
    let mut out = Vec::with_capacity(expected);
    let mut idx = 0usize;
    while idx < rle_rgba.len() {
        let tag = rle_rgba[idx];
        idx += 1;
        if tag < 128 {
            let count_px = usize::from(tag) + 1;
            let byte_len = count_px * 4;
            if idx + byte_len > rle_rgba.len() || out.len() + byte_len > expected {
                return Err("Imagen RLE corrupta o truncada (literal).".to_string());
            }
            out.extend_from_slice(&rle_rgba[idx..idx + byte_len]);
            idx += byte_len;
        } else {
            let count_px = usize::from(tag - 128) + 2;
            if idx + 4 > rle_rgba.len() || out.len() + count_px * 4 > expected {
                return Err("Imagen RLE corrupta o truncada (repetición).".to_string());
            }
            let px = &rle_rgba[idx..idx + 4];
            idx += 4;
            for _ in 0..count_px {
                out.extend_from_slice(px);
            }
        }
    }
    if out.len() != expected {
        return Err("Longitud final de imagen RLE no coincide con width*height.".to_string());
    }
    Ok(out)
}

/// Controlador anti-bucle para sincronización bidireccional segura de texto e imagen del portapapeles.
#[derive(Debug, Default)]
pub struct ClipboardSyncTracker {
    last_sent_hash: Option<[u8; 32]>,
    last_applied_hash: Option<[u8; 32]>,
    last_sent_image_hash: Option<[u8; 32]>,
    last_applied_image_hash: Option<[u8; 32]>,
}

impl ClipboardSyncTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.last_sent_hash = None;
        self.last_applied_hash = None;
        self.last_sent_image_hash = None;
        self.last_applied_image_hash = None;
    }

    /// Valida un texto local antes de enviarlo al par. Devuelve `Ok(None)` si está vacío o ya
    /// coincide con el último texto enviado o aplicado desde el otro equipo (anti-bucle).
    pub fn prepare_outgoing(&mut self, text: &str) -> Result<Option<String>, &'static str> {
        if text.is_empty() {
            return Ok(None);
        }
        if text.len() > MAX_CLIPBOARD_SYNC_BYTES {
            return Err("El texto del portapapeles supera el límite de 64 KiB.");
        }
        let hash = hash_clipboard_text(text);
        if self.last_applied_hash == Some(hash) || self.last_sent_hash == Some(hash) {
            return Ok(None);
        }
        self.last_sent_hash = Some(hash);
        Ok(Some(text.to_string()))
    }

    /// Valida un texto entrante del par antes de escribirlo en el portapapeles local.
    /// Devuelve `Ok(None)` si es un duplicado o eco del último texto enviado/aplicado.
    pub fn accept_incoming(&mut self, text: &str) -> Result<Option<String>, &'static str> {
        if text.is_empty() {
            return Ok(None);
        }
        if text.len() > MAX_CLIPBOARD_SYNC_BYTES {
            return Err("El texto recibido del portapapeles supera el límite de 64 KiB.");
        }
        let hash = hash_clipboard_text(text);
        if self.last_applied_hash == Some(hash) || self.last_sent_hash == Some(hash) {
            return Ok(None);
        }
        self.last_applied_hash = Some(hash);
        Ok(Some(text.to_string()))
    }

    /// Comprime y filtra por anti-bucle BLAKE3 una imagen RGBA local antes de enviarla al par.
    pub fn prepare_outgoing_image(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
        let Some(expected) = expected_rgba_len(width, height) else {
            return Err("Dimensiones de imagen inválidas para portapapeles.".to_string());
        };
        if rgba.len() != expected || expected > MAX_CLIPBOARD_IMAGE_RGBA_BYTES {
            return Err("La imagen del portapapeles supera el límite de 16 MiB.".to_string());
        }
        let hash = hash_clipboard_image(width, height, rgba);
        if self.last_applied_image_hash == Some(hash) || self.last_sent_image_hash == Some(hash) {
            return Ok(None);
        }
        let rle = encode_clipboard_rgba_rle(width, height, rgba)?;
        self.last_sent_image_hash = Some(hash);
        Ok(Some((width, height, rle)))
    }

    /// Decodifica y filtra por anti-bucle BLAKE3 una imagen remota antes de copiarla al portapapeles.
    pub fn accept_incoming_image(
        &mut self,
        width: u32,
        height: u32,
        rle_rgba: &[u8],
    ) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
        let rgba = decode_clipboard_rgba_rle(width, height, rle_rgba)?;
        let hash = hash_clipboard_image(width, height, &rgba);
        if self.last_applied_image_hash == Some(hash) || self.last_sent_image_hash == Some(hash) {
            return Ok(None);
        }
        self.last_applied_image_hash = Some(hash);
        Ok(Some((width, height, rgba)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(
        av1_hw: bool,
        hevc_hw: bool,
        h264_hw: bool,
        h264_sw: bool,
        manual: CodecPreference,
    ) -> CodecCaps {
        CodecCaps {
            av1: CodecCapEntry {
                hw_enc: av1_hw,
                hw_dec: av1_hw,
                sw_enc: false,
                sw_dec: false,
                max_width: 3840,
                max_height: 2160,
                max_fps: 60,
            },
            hevc: CodecCapEntry {
                hw_enc: hevc_hw,
                hw_dec: hevc_hw,
                sw_enc: false,
                sw_dec: false,
                max_width: 3840,
                max_height: 2160,
                max_fps: 60,
            },
            h264: CodecCapEntry {
                hw_enc: h264_hw,
                hw_dec: h264_hw,
                sw_enc: h264_sw,
                sw_dec: h264_sw,
                max_width: 1920,
                max_height: 1080,
                max_fps: 30,
            },
            adapter_name: "GPU Test".to_string(),
            hdr_active: false,
            manual_override: manual,
            accel_pref: AccelPreference::Auto,
        }
    }

    #[test]
    fn negotiates_av1_over_hevc_over_h264_hw() {
        let both_all = caps(true, true, true, true, CodecPreference::Auto);
        let res = negotiate_codec(&both_all, &both_all, RemoteQuality::Auto, 10).unwrap();
        assert_eq!(res.codec, VideoCodec::Av1);
        assert!(res.encode_hw && res.decode_hw);

        let no_av1 = caps(false, true, true, true, CodecPreference::Auto);
        let res2 = negotiate_codec(&both_all, &no_av1, RemoteQuality::Auto, 10).unwrap();
        assert_eq!(res2.codec, VideoCodec::Hevc);

        let only_h264 = caps(false, false, true, true, CodecPreference::Auto);
        let res3 = negotiate_codec(&no_av1, &only_h264, RemoteQuality::Auto, 10).unwrap();
        assert_eq!(res3.codec, VideoCodec::H264);
    }

    #[test]
    fn falls_back_hw_to_sw_and_handles_incompatible_manual_override() {
        let hw_sharer = caps(false, false, true, true, CodecPreference::Auto);
        let sw_viewer = caps(false, false, false, true, CodecPreference::Auto);
        let res = negotiate_codec(&hw_sharer, &sw_viewer, RemoteQuality::Auto, 20).unwrap();
        assert_eq!(res.codec, VideoCodec::H264);
        assert!(res.encode_hw);
        assert!(!res.decode_hw);
        assert!(res.fallback_notice.is_none());

        let forced_av1 = caps(true, true, true, true, CodecPreference::Av1);
        let fallback = negotiate_codec(&forced_av1, &sw_viewer, RemoteQuality::Auto, 20).unwrap();
        assert_eq!(fallback.codec, VideoCodec::H264);
        assert!(fallback.fallback_notice.is_some());

        let forced_hevc = caps(false, true, true, true, CodecPreference::Hevc);
        let mismatch = negotiate_codec(&forced_av1, &forced_hevc, RemoteQuality::Auto, 20).unwrap();
        assert_eq!(mismatch.codec, VideoCodec::Hevc);
        assert!(
            mismatch
                .fallback_notice
                .as_deref()
                .is_some_and(|n| n.contains("distinto") && n.contains("AV1") && n.contains("HEVC"))
        );
    }

    #[test]
    fn adapts_profile_for_slow_wifi_and_high_rtt() {
        let both = caps(true, true, true, true, CodecPreference::Auto);
        let slow = negotiate_codec(&both, &both, RemoteQuality::Auto, 180).unwrap();
        assert!(slow.target_width <= 854);
        assert!(slow.target_fps <= 15);

        let high = negotiate_codec(&both, &both, RemoteQuality::High, 5).unwrap();
        assert_eq!(high.target_width, 1920);
        assert_eq!(high.target_fps, 60);

        let auto = negotiate_codec(&both, &both, RemoteQuality::Auto, 5).unwrap();
        assert_eq!(auto.target_fps, 60);
    }

    #[test]
    fn request_expires_after_ttl() {
        let mut ctrl = RemoteSessionController::new();
        let t0 = Instant::now();
        let sid = ctrl
            .begin_outgoing(
                true,
                false,
                "peer1",
                "Ana",
                RemoteRequestKind::AskToView,
                t0,
            )
            .unwrap();
        assert_eq!(
            ctrl.remaining_request_secs(t0 + Duration::from_secs(10)),
            35
        );
        assert!(
            ctrl.expire_if_needed(t0 + Duration::from_secs(44))
                .is_none()
        );
        let exp = ctrl.expire_if_needed(t0 + REMOTE_REQUEST_TTL).unwrap();
        assert_eq!(exp.0, sid);
        assert!(ctrl.is_idle());
    }

    #[test]
    fn no_session_without_explicit_consent_or_when_blocked_or_disabled() {
        let mut ctrl = RemoteSessionController::new();
        let t0 = Instant::now();
        let src = RemoteSourceInfo {
            id: "mon:0".to_string(),
            name: "Monitor 1".to_string(),
            width: 1920,
            height: 1080,
            is_primary: true,
            kind: RemoteSourceKind::Monitor,
            dpi_scale_pct: 100,
            origin_x: 0,
            origin_y: 0,
        };

        assert!(
            ctrl.start_sharing(1, src.clone(), "H.264".into(), t0)
                .is_err()
        );
        assert!(
            ctrl.start_viewing(1, "Monitor 1".into(), "H.264".into(), t0)
                .is_err()
        );
        assert!(
            ctrl.begin_outgoing(false, false, "p", "Ana", RemoteRequestKind::AskToView, t0)
                .is_err()
        );
        assert!(
            ctrl.begin_outgoing(true, true, "p", "Ana", RemoteRequestKind::AskToView, t0)
                .is_err()
        );

        ctrl.receive_incoming(true, false, 7, "p", "Ana", RemoteRequestKind::AskToView, t0)
            .unwrap();
        assert!(ctrl.accept_incoming(99, t0).is_err());
        assert!(
            ctrl.start_sharing(7, src.clone(), "H.264".into(), t0)
                .is_err()
        );
        ctrl.accept_incoming(7, t0).unwrap();
        ctrl.start_sharing(7, src, "H.264".into(), t0).unwrap();
        assert!(matches!(
            ctrl.state(),
            RemoteSessionState::ActiveSharing { .. }
        ));
    }

    #[test]
    fn stop_by_hotkey_button_or_disconnect_clears_session() {
        let t0 = Instant::now();
        for reason in [
            RemoteStopReason::EmergencyHotkey,
            RemoteStopReason::UserButton,
            RemoteStopReason::PeerDisconnected,
        ] {
            let mut ctrl = RemoteSessionController::new();
            ctrl.receive_incoming(
                true,
                false,
                4,
                "p",
                "Ana",
                RemoteRequestKind::OfferToShare,
                t0,
            )
            .unwrap();
            assert!(
                ctrl.start_viewing(4, "Monitor 1".into(), "HEVC".into(), t0)
                    .is_err(),
                "No se debe visualizar antes de aceptar la oferta entrante"
            );
            ctrl.accept_incoming(4, t0).unwrap();
            assert!(matches!(
                ctrl.state(),
                RemoteSessionState::AcceptedWaitingStream { session_id: 4, .. }
            ));
            ctrl.start_viewing(4, "Monitor 1".into(), "HEVC".into(), t0)
                .unwrap();
            assert!(matches!(
                ctrl.state(),
                RemoteSessionState::ActiveViewing { .. }
            ));
            let stopped = ctrl.stop(reason, t0 + Duration::from_secs(75)).unwrap();
            assert_eq!(stopped.0, 4);
            assert_eq!(stopped.2, 75);
            assert!(ctrl.is_idle());
        }
        assert_eq!(format_duration_mmss(125), "02:05");
    }

    #[test]
    fn start_viewing_requires_accepted_waiting_stream_or_ask_to_view() {
        let t0 = Instant::now();
        let mut ctrl = RemoteSessionController::new();
        ctrl.receive_incoming(
            true,
            false,
            11,
            "p2",
            "Beto",
            RemoteRequestKind::OfferToShare,
            t0,
        )
        .unwrap();
        assert!(
            ctrl.start_viewing(11, "Monitor".into(), "AV1".into(), t0)
                .is_err()
        );
        assert!(matches!(
            ctrl.state(),
            RemoteSessionState::PendingIncoming { .. }
        ));
        let (_, _, kind) = ctrl.accept_incoming(11, t0).unwrap();
        assert_eq!(kind, RemoteRequestKind::OfferToShare);
        assert!(
            ctrl.start_viewing(999, "Monitor".into(), "AV1".into(), t0)
                .is_err()
        );
        ctrl.start_viewing(11, "Monitor".into(), "AV1".into(), t0)
            .unwrap();
        assert_eq!(ctrl.active_session_id(), Some(11));
        assert_eq!(ctrl.active_peer_short_id(), Some("p2"));
    }

    #[test]
    fn stale_frame_coalescing_drops_old_frames_and_roundtrips_header() {
        let mut slot = StaleFrameSlot::default();
        assert_eq!(
            slot.push_frame(1, true, vec![1u8]),
            FramePushOutcome::Stored
        );
        assert_eq!(
            slot.push_frame(2, false, vec![2u8]),
            FramePushOutcome::Replaced
        );
        assert_eq!(
            slot.push_frame(1, false, vec![9u8]),
            FramePushOutcome::DroppedOutOfOrder
        );
        assert_eq!(slot.dropped_count, 2);
        assert_eq!(slot.take(), Some((2, vec![2u8])));
        // Un P-frame antiguo tras renderizar el seq=2 sigue descartándose.
        assert_eq!(
            slot.push_frame(1, false, vec![8u8]),
            FramePushOutcome::DroppedOutOfOrder
        );
        // Un keyframe tras reinicio de secuencia nunca se descarta por orden.
        assert_eq!(
            slot.push_frame(0, true, vec![7u8]),
            FramePushOutcome::Stored
        );
        assert_eq!(slot.take(), Some((0, vec![7u8])));
        assert_eq!(slot.take(), None);

        let hdr = RemoteFrameHeader {
            session_id: 42,
            seq: 19,
            timestamp_ms: 1_700_000_000_123,
            width: 1280,
            height: 720,
            codec: VideoCodec::Hevc,
            flags: REMOTE_FLAG_KEYFRAME | REMOTE_FLAG_SW_FALLBACK | REMOTE_FLAG_RAW_FALLBACK,
            payload_len: 12_345,
        };
        let raw = hdr.encode_full();
        assert_eq!(RemoteFrameHeader::decode_full(&raw), Some(hdr));
        assert!(RemoteFrameHeader::decode_full(&[0u8; 10]).is_none());

        let mut bad_magic = raw;
        bad_magic[0] = b'X';
        assert!(RemoteFrameHeader::decode_full(&bad_magic).is_none());

        let mut bad_codec = raw;
        bad_codec[28] = 99;
        assert!(RemoteFrameHeader::decode_full(&bad_codec).is_none());
    }

    #[test]
    fn honors_software_only_accel_and_even_dimensions() {
        let mut s = caps(true, true, true, true, CodecPreference::Auto);
        let mut v = caps(true, true, true, true, CodecPreference::Auto);
        s.accel_pref = AccelPreference::SoftwareOnly;
        v.accel_pref = AccelPreference::SoftwareOnly;
        let res = negotiate_codec(&s, &v, RemoteQuality::High, 10).unwrap();
        assert_eq!(res.codec, VideoCodec::H264);
        assert!(!res.encode_hw);
        assert!(!res.decode_hw);
        assert_eq!(res.target_width % 2, 0);
        assert_eq!(res.target_height % 2, 0);

        let (qw, qh, qfps, qbps) =
            RemoteQuality::Low.profile_limits_for_source(&res, res.target_width, res.target_height);
        assert_eq!((qw % 2, qh % 2), (0, 0));
        assert_eq!(qfps, 15);
        assert_eq!(qbps, 1_500);
    }

    #[test]
    fn test_quality_indices_and_mapping() {
        assert_eq!(RemoteQuality::Auto.to_index(), 0);
        assert_eq!(RemoteQuality::Low.to_index(), 1);
        assert_eq!(RemoteQuality::Medium.to_index(), 2);
        assert_eq!(RemoteQuality::High.to_index(), 3);

        assert_eq!(RemoteQuality::from_index(1), RemoteQuality::Low);
        assert_eq!(RemoteQuality::from_index(2), RemoteQuality::Medium);
        assert_eq!(RemoteQuality::from_index(3), RemoteQuality::High);
        assert_eq!(RemoteQuality::from_index(0), RemoteQuality::Auto);
    }

    #[test]
    fn manual_codec_preference_is_respected_and_falls_back_with_notice() {
        let sharer_auto = caps(true, true, true, true, CodecPreference::Auto);
        let viewer_h264 = caps(true, true, true, true, CodecPreference::H264);
        let res = negotiate_codec(&sharer_auto, &viewer_h264, RemoteQuality::Auto, 5).unwrap();
        assert_eq!(res.codec, VideoCodec::H264);
        assert!(res.fallback_notice.is_none());

        let viewer_hevc_only = caps(false, true, true, true, CodecPreference::Av1);
        let res2 =
            negotiate_codec(&sharer_auto, &viewer_hevc_only, RemoteQuality::Auto, 5).unwrap();
        assert_eq!(res2.codec, VideoCodec::Hevc);
        assert!(
            res2.fallback_notice
                .as_deref()
                .is_some_and(|n| n.contains("AV1") && n.contains("HEVC"))
        );
    }

    #[test]
    fn quality_profiles_scale_proportionally_for_1366x768() {
        let both = caps(true, true, true, true, CodecPreference::Auto);
        let base = negotiate_codec(&both, &both, RemoteQuality::Auto, 10).unwrap();
        let (lw, lh, lfps, lkbps) = RemoteQuality::Low.profile_limits_for_source(&base, 1366, 768);
        let (mw, mh, mfps, mkbps) =
            RemoteQuality::Medium.profile_limits_for_source(&base, 1366, 768);
        let (hw, hh, hfps, hkbps) = RemoteQuality::High.profile_limits_for_source(&base, 1366, 768);
        assert!((lw, lh) == (750, 422) || lw <= 760);
        assert!(mw > lw && mw < hw && mh > lh && mh < hh);
        assert!(lfps < mfps && mfps < hfps);
        assert!(lkbps < mkbps && mkbps < hkbps);
        assert_eq!((hw, hh), (1366, 768));
    }

    #[test]
    fn stats_label_does_not_duplicate_resolution_or_fps() {
        let text = format_remote_stats(VideoCodec::H264, true, false, "1366x768", 24, 3);
        assert_eq!(text.matches("1366x768").count(), 1);
        assert_eq!(text.matches("fps").count(), 1);
        assert!(text.contains("codif. HW"));
        assert!(text.contains("decod. SW"));
        assert!(text.contains("desc.: 3"));
    }

    #[test]
    fn encoder_stall_tracker_escalates_hw_to_sw_h264_then_raw() {
        let t0 = Instant::now();
        let mut tracker = EncoderStallTracker::new(t0, false);
        assert_eq!(tracker.stage(), EncoderStage::Negotiated);

        // No escala antes de 2,5 s aunque haya intentos vacíos.
        for _ in 0..25 {
            assert_eq!(
                tracker.record_empty_tick(t0 + Duration::from_secs(1)),
                EncoderFallbackAction::None
            );
        }
        // Al cumplir 2,5 s sin frames emitidos, escala a H.264 SW sin cortar la sesión.
        assert_eq!(
            tracker.record_empty_tick(t0 + Duration::from_millis(2_600)),
            EncoderFallbackAction::SwitchToSoftwareH264
        );
        assert_eq!(tracker.stage(), EncoderStage::SoftwareH264);

        // Tras 3 errores consecutivos en SW H.264, escala a respaldo compatible.
        assert_eq!(
            tracker.record_error("err1", t0 + Duration::from_secs(3)),
            EncoderFallbackAction::None
        );
        assert_eq!(
            tracker.record_error("err2", t0 + Duration::from_secs(3)),
            EncoderFallbackAction::None
        );
        assert_eq!(
            tracker.record_error("err3", t0 + Duration::from_secs(3)),
            EncoderFallbackAction::SwitchToRawCompatible
        );
        assert_eq!(tracker.stage(), EncoderStage::RawCompatible);
        assert_eq!(tracker.last_error, "err3");
    }

    #[test]
    fn first_frame_watchdog_requests_keyframe_then_renegotiates_h264() {
        let t0 = Instant::now();
        let mut wd = FirstFrameWatchdog::new(t0);
        assert_eq!(wd.poll(t0 + Duration::from_secs(2)), WatchdogAction::None);
        assert_eq!(
            wd.poll(t0 + Duration::from_secs(3)),
            WatchdogAction::RequestKeyframe
        );
        assert_eq!(wd.poll(t0 + Duration::from_secs(4)), WatchdogAction::None);
        assert_eq!(
            wd.poll(t0 + Duration::from_secs(6)),
            WatchdogAction::RenegotiateH264
        );
        assert_eq!(wd.poll(t0 + Duration::from_secs(10)), WatchdogAction::None);

        let mut wd_ok = FirstFrameWatchdog::new(t0);
        wd_ok.mark_frame_received();
        assert_eq!(
            wd_ok.poll(t0 + Duration::from_secs(10)),
            WatchdogAction::None
        );
    }

    #[test]
    fn diagnostics_label_includes_capture_codec_fps_and_error() {
        let ok = format_remote_diagnostics(RemoteDiagInput {
            capture_backend: "DXGI",
            codec: VideoCodec::H264,
            enc_hw: true,
            dec_hw: false,
            res_label: "1920x1080",
            real_fps: 30,
            last_error: "",
        });
        assert!(ok.contains("DXGI"));
        assert!(ok.contains("H.264"));
        assert!(ok.contains("codif. HW"));
        assert!(ok.contains("decod. SW"));
        assert!(ok.contains("1920x1080"));
        assert!(ok.contains("30 fps"));
        assert!(!ok.contains("Error:"));

        let with_err = format_remote_diagnostics(RemoteDiagInput {
            capture_backend: "GDI",
            codec: VideoCodec::H264,
            enc_hw: false,
            dec_hw: false,
            res_label: "1366x768",
            real_fps: 0,
            last_error: "HDR no soportado por copia directa",
        });
        assert!(with_err.contains("GDI"));
        assert!(with_err.contains("Error: HDR no soportado por copia directa"));
    }

    #[test]
    fn codec_explanation_and_sw_fallback_limits_are_clear() {
        let no_av1 = caps(false, true, true, true, CodecPreference::Auto);
        let with_av1 = caps(true, true, true, true, CodecPreference::Auto);
        let reason = explain_codec_negotiation(&no_av1, &with_av1, VideoCodec::Hevc);
        assert!(reason.contains("AV1 descartado"));
        assert!(reason.contains("emisor sin codificador"));

        let (sw_w, sw_h, sw_fps, sw_kbps) = sw_fallback_limits(1920, 1080);
        assert_eq!((sw_w, sw_h), (1280, 720));
        assert_eq!(sw_fps, 30);
        assert!(sw_kbps <= 2_500);

        let (sw_1366_w, sw_1366_h, _, _) = sw_fallback_limits(1366, 768);
        assert!(sw_1366_w <= 1280 && sw_1366_h <= 720);
        assert_eq!((sw_1366_w % 2, sw_1366_h % 2), (0, 0));
    }

    #[test]
    fn drop_stats_and_adaptive_controller_prioritize_smoothness() {
        let drops = RemoteDropStats {
            net: 1,
            queue: 2,
            wait_kf: 3,
            ui_coalesced: 4,
            out_of_order: 5,
            encoder_busy: 6,
        };
        assert_eq!(drops.total(), 21);
        let detail = format_remote_stats_detailed(RemoteStatsDetailInput {
            codec: VideoCodec::Hevc,
            enc_hw: true,
            dec_hw: true,
            res_label: "1920x1080",
            real_fps: 58,
            rx_frames: 60,
            decoded_frames: 58,
            drops,
        });
        assert!(detail.contains("HEVC (HW/HW)"));
        assert!(detail.contains("58 fps"));
        assert!(detail.contains("RX 60/DEC 58"));
        assert!(detail.contains("cola:2 ui:4 red:1 kf:3 orden:5 enc:6"));

        let probe_caps = CodecCaps {
            av1: CodecCapEntry::default(),
            hevc: CodecCapEntry {
                hw_enc: true,
                hw_dec: true,
                ..Default::default()
            },
            h264: CodecCapEntry {
                hw_enc: true,
                hw_dec: false,
                sw_dec: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            format_codec_probe_summary(&probe_caps),
            "probe AV1:- HEVC:HW/HW H264:HW/SW"
        );

        let t0 = Instant::now();
        let mut ctrl = AdaptiveVideoController::new(t0);
        // Durante la gracia inicial (1.5 s) no degrada aunque llegue un pico frío.
        ctrl.apply_feedback(
            AdaptiveFeedback {
                is_hw_pair: true,
                decoded_fps: 60,
                decode_ms_avg_tenths: 284,
                queue_len: 0,
                dropped_total: 0,
                rtt_ms: 10,
            },
            t0 + Duration::from_secs(1),
        );
        assert_eq!(ctrl.level(), 0);
        // 180 décimas (18.0 ms) en HW NO es congestión.
        for step in [3u64, 5, 7] {
            ctrl.apply_feedback(
                AdaptiveFeedback {
                    is_hw_pair: true,
                    decoded_fps: 60,
                    decode_ms_avg_tenths: 180,
                    queue_len: 0,
                    dropped_total: 0,
                    rtt_ms: 10,
                },
                t0 + Duration::from_secs(step),
            );
        }
        assert_eq!(ctrl.level(), 0);
        // Congestión real requiere condición sostenida (>= 4 s) y >= 3 muestras tras la gracia (4 s).
        let sw_bad = AdaptiveFeedback {
            is_hw_pair: false,
            decoded_fps: 20,
            decode_ms_avg_tenths: 350,
            queue_len: 3,
            dropped_total: 0,
            rtt_ms: 25,
        };
        ctrl.apply_feedback(sw_bad, t0 + Duration::from_secs(9));
        assert_eq!(ctrl.level(), 0);
        ctrl.apply_feedback(sw_bad, t0 + Duration::from_secs(11));
        assert_eq!(ctrl.level(), 0);
        ctrl.apply_feedback(sw_bad, t0 + Duration::from_secs(13));
        assert_eq!(ctrl.level(), 1);
        // Nivel 1 baja SOLO bitrate (misma resolución, sin reiniciar codificador/decodificador).
        let (w1, h1, fps1, kbps1) = ctrl.scale_limits(1280, 720, 30, 1_800, false);
        assert_eq!((w1, h1, fps1), (1280, 720, 30));
        assert!(kbps1 < 1_800);
        // En HW/HW se conservan 60 fps en niveles 0..=4 bajando primero bitrate y luego resolución.
        let mut hw = AdaptiveVideoController::new(t0);
        let mut t = t0 + Duration::from_secs(6);
        let hw_bad = AdaptiveFeedback {
            is_hw_pair: true,
            decoded_fps: 35,
            decode_ms_avg_tenths: 260,
            queue_len: 2,
            dropped_total: 0,
            rtt_ms: 10,
        };
        for _ in 0..2 {
            for _ in 0..3 {
                hw.apply_feedback(hw_bad, t);
                t += Duration::from_secs(2);
            }
            t += Duration::from_secs(6);
        }
        assert_eq!(hw.level(), 2);
        let (hw_w, hw_h, hw_fps, hw_kbps) = hw.scale_limits(1366, 768, 60, 6_000, true);
        assert!(hw_w < 1366 && hw_h < 768);
        assert_eq!(hw_fps, 60);
        assert!(hw_kbps < 6_000);
        // Recuperación exige sostener >= 10 s y enfriamiento >= 15 s desde el último ajuste.
        let hw_good = AdaptiveFeedback {
            is_hw_pair: true,
            decoded_fps: 60,
            decode_ms_avg_tenths: 80,
            queue_len: 0,
            dropped_total: 0,
            rtt_ms: 10,
        };
        for _ in 0..4 {
            hw.apply_feedback(hw_good, t);
            t += Duration::from_secs(2);
        }
        assert_eq!(hw.level(), 2);
        t += Duration::from_secs(6);
        hw.apply_feedback(hw_good, t);
        assert_eq!(hw.level(), 1);
    }

    #[test]
    fn static_screen_never_degrades_adaptive_controller() {
        let t0 = Instant::now();
        let mut ctrl = AdaptiveVideoController::new(t0);
        let mut t = t0 + Duration::from_secs(5);
        // Simula pantalla quieta (3 fps) con pico de decodificación en frío y sin cola ni red.
        for _ in 0..10 {
            ctrl.apply_feedback(
                AdaptiveFeedback {
                    is_hw_pair: true,
                    decoded_fps: 3,
                    decode_ms_avg_tenths: 320,
                    queue_len: 0,
                    dropped_total: 2,
                    rtt_ms: 8,
                },
                t,
            );
            t += Duration::from_secs(2);
        }
        assert_eq!(ctrl.level(), 0);
        let (_, _, fps, _) = ctrl.scale_limits(1366, 768, 60, 10_000, true);
        assert_eq!(fps, 60);
    }

    #[test]
    fn av1_manual_option_and_negotiation_require_hardware_encoder() {
        let gtx1050 = CodecCaps {
            av1: CodecCapEntry {
                hw_enc: false,
                hw_dec: true,
                sw_enc: true, // Incluso si llegara reportado SW, jamás se negocia ni se lista.
                sw_dec: true,
                max_width: 3840,
                max_height: 2160,
                max_fps: 60,
            },
            hevc: CodecCapEntry {
                hw_enc: true,
                hw_dec: true,
                sw_enc: false,
                sw_dec: true,
                max_width: 3840,
                max_height: 2160,
                max_fps: 60,
            },
            h264: CodecCapEntry {
                hw_enc: true,
                hw_dec: true,
                sw_enc: true,
                sw_dec: true,
                max_width: 1920,
                max_height: 1080,
                max_fps: 60,
            },
            ..Default::default()
        };
        let (prefs, note) = available_manual_codec_options(&gtx1050);
        assert_eq!(
            prefs,
            vec![
                CodecPreference::Auto,
                CodecPreference::H264,
                CodecPreference::Hevc,
            ]
        );
        assert!(note.contains("AV1"));
        assert!(!codec_has_manual_encoder(&gtx1050, VideoCodec::Av1));

        let neg = negotiate_codec(&gtx1050, &gtx1050, RemoteQuality::Auto, 10).expect("neg");
        assert_eq!(neg.codec, VideoCodec::Hevc);
        assert!(neg.encode_hw && neg.decode_hw);
    }

    #[test]
    fn two_tier_control_consent_and_input_clipboard_guards() {
        let t0 = Instant::now();
        let src = RemoteSourceInfo {
            id: "mon:0".to_string(),
            name: "Monitor 1".to_string(),
            width: 1920,
            height: 1080,
            is_primary: true,
            kind: RemoteSourceKind::Monitor,
            dpi_scale_pct: 100,
            origin_x: 0,
            origin_y: 0,
        };
        let move_ev = vec![RemoteInputEvent::MouseMove {
            x_norm: norm_f32_to_u16(0.5),
            y_norm: norm_f32_to_u16(0.25),
        }];

        // Sin sesión no se admite entrada ni portapapeles.
        let mut sharer = RemoteSessionController::new();
        assert!(
            sharer
                .authorize_input_batch("viewer1", 10, &move_ev)
                .is_err()
        );
        assert!(
            sharer
                .authorize_clipboard_sync("viewer1", 10, "hola")
                .is_err()
        );

        // Inicia siempre en Solo ver: la entrada y portapapeles siguen bloqueados.
        sharer
            .receive_incoming(
                true,
                false,
                10,
                "viewer1",
                "Carlos",
                RemoteRequestKind::AskToView,
                t0,
            )
            .unwrap();
        sharer.accept_incoming(10, t0).unwrap();
        sharer
            .start_sharing(10, src, "H.264 (codif. HW / decod. HW)".into(), t0)
            .unwrap();
        assert_eq!(
            sharer.active_permissions(),
            RemoteControlPermissions::view_only()
        );
        assert!(
            sharer
                .authorize_input_batch("viewer1", 10, &move_ev)
                .is_err()
        );
        assert!(
            sharer
                .authorize_clipboard_sync("viewer1", 10, "hola")
                .is_err()
        );

        // No se puede conceder control sin solicitud previa ni con permisos vacíos.
        assert!(
            sharer
                .grant_control_incoming(
                    10,
                    RemoteControlPermissions {
                        allow_input: true,
                        allow_clipboard: false,
                    },
                    t0,
                )
                .is_err()
        );
        assert_eq!(
            sharer.receive_control_request(10, false, t0).unwrap(),
            "Carlos"
        );
        assert!(
            sharer
                .grant_control_incoming(10, RemoteControlPermissions::view_only(), t0)
                .is_err()
        );

        // Concede solo entrada (sin portapapeles).
        let input_only = RemoteControlPermissions {
            allow_input: true,
            allow_clipboard: false,
        };
        sharer.grant_control_incoming(10, input_only, t0).unwrap();
        assert!(
            sharer
                .authorize_input_batch("viewer1", 10, &move_ev)
                .is_ok()
        );
        assert!(
            sharer
                .authorize_input_batch("otro_peer", 10, &move_ev)
                .is_err()
        );
        assert!(
            sharer
                .authorize_input_batch("viewer1", 99, &move_ev)
                .is_err()
        );
        assert!(sharer.authorize_input_batch("viewer1", 10, &[]).is_err());
        let oversized = vec![move_ev[0]; MAX_INPUT_BATCH_EVENTS + 1];
        assert!(
            sharer
                .authorize_input_batch("viewer1", 10, &oversized)
                .is_err()
        );
        assert!(
            sharer
                .authorize_clipboard_sync("viewer1", 10, "secreto")
                .is_err()
        );

        // Revocar control devuelve a Solo ver sin cortar la pantalla compartida.
        assert_eq!(sharer.revoke_control(10), Some(input_only));
        assert!(matches!(
            sharer.state(),
            RemoteSessionState::ActiveSharing {
                session_id: 10,
                control: RemoteControlState::None,
                ..
            }
        ));
        assert!(
            sharer
                .authorize_input_batch("viewer1", 10, &move_ev)
                .is_err()
        );

        // Caducidad de solicitud de control no cierra la sesión Solo ver.
        sharer.receive_control_request(10, true, t0).unwrap();
        assert_eq!(
            sharer.remaining_control_request_secs(t0 + Duration::from_secs(10)),
            35
        );
        assert!(
            sharer
                .expire_control_if_needed(t0 + Duration::from_secs(44))
                .is_none()
        );
        assert_eq!(
            sharer.expire_control_if_needed(t0 + REMOTE_REQUEST_TTL),
            Some(10)
        );
        assert!(matches!(
            sharer.state(),
            RemoteSessionState::ActiveSharing {
                session_id: 10,
                control: RemoteControlState::None,
                ..
            }
        ));

        // Concede entrada + portapapeles y valida límite de 64 KiB.
        let both_perms = RemoteControlPermissions {
            allow_input: true,
            allow_clipboard: true,
        };
        sharer.receive_control_request(10, true, t0).unwrap();
        sharer.grant_control_incoming(10, both_perms, t0).unwrap();
        assert!(
            sharer
                .authorize_clipboard_sync("viewer1", 10, "texto seguro")
                .is_ok()
        );
        let too_big = "a".repeat(MAX_CLIPBOARD_SYNC_BYTES + 1);
        assert!(
            sharer
                .authorize_clipboard_sync("viewer1", 10, &too_big)
                .is_err()
        );
    }

    #[test]
    fn viewer_control_grant_roundtrip_and_payload_serde() {
        let t0 = Instant::now();
        let mut viewer = RemoteSessionController::new();
        viewer
            .begin_outgoing(
                true,
                false,
                "host1",
                "Lenovo",
                RemoteRequestKind::AskToView,
                t0,
            )
            .unwrap();
        let sid = viewer.active_session_id().unwrap();
        viewer
            .start_viewing(
                sid,
                "Monitor 1".into(),
                "HEVC (codif. HW / decod. HW)".into(),
                t0,
            )
            .unwrap();
        // No se acepta ControlGrant sin solicitud previa.
        let perms = RemoteControlPermissions {
            allow_input: true,
            allow_clipboard: true,
        };
        assert!(viewer.apply_control_grant_on_viewer(sid, perms).is_err());
        viewer.request_control(sid, true, t0).unwrap();
        assert!(
            viewer
                .apply_control_grant_on_viewer(sid + 1, perms)
                .is_err()
        );
        assert_eq!(
            viewer.apply_control_grant_on_viewer(sid, perms).unwrap(),
            perms
        );
        assert_eq!(viewer.active_permissions(), perms);
        assert!(
            viewer
                .authorize_clipboard_sync("host1", sid, "copiado")
                .is_ok()
        );
        assert_eq!(viewer.revoke_control(sid), Some(perms));
        assert!(matches!(
            viewer.state(),
            RemoteSessionState::ActiveViewing {
                control: RemoteControlState::None,
                ..
            }
        ));

        let payloads = [
            RemoteControlPayload::ControlRequest {
                session_id: sid,
                want_clipboard: true,
            },
            RemoteControlPayload::ControlGrant {
                session_id: sid,
                allow_input: true,
                allow_clipboard: false,
            },
            RemoteControlPayload::ControlRevoke {
                session_id: sid,
                reason: "Revocado".to_string(),
            },
            RemoteControlPayload::InputEventBatch {
                session_id: sid,
                seq: 7,
                events: vec![
                    RemoteInputEvent::MouseMove {
                        x_norm: norm_f32_to_u16(1.5),
                        y_norm: norm_f32_to_u16(-0.2),
                    },
                    RemoteInputEvent::MouseButton {
                        button: RemoteMouseButton::Left,
                        pressed: true,
                        x_norm: 32768,
                        y_norm: 32768,
                    },
                    RemoteInputEvent::MouseWheel {
                        delta_x: 0,
                        delta_y: -120,
                    },
                    RemoteInputEvent::Key {
                        scancode: 0x1E,
                        virtual_key: 0x41,
                        extended: false,
                        pressed: true,
                    },
                    RemoteInputEvent::ReleaseAll,
                ],
            },
            RemoteControlPayload::ClipboardSync {
                session_id: sid,
                text: "hola".to_string(),
            },
            RemoteControlPayload::SwitchMonitorRequest {
                session_id: sid,
                source_id: "mon:1".to_string(),
            },
            RemoteControlPayload::ElevationWarning {
                session_id: sid,
                active: true,
                reason: RemoteElevationReason::ElevatedForegroundWindow,
            },
            RemoteControlPayload::MonitorLayout {
                session_id: sid,
                monitor_count: 2,
                active_index: 1,
            },
            RemoteControlPayload::CursorState {
                session_id: sid,
                x_norm: 12345,
                y_norm: 54321,
                visible: true,
                shape: RemoteCursorShape::Hand,
            },
        ];
        for p in payloads {
            let encoded = postcard::to_allocvec(&p).expect("encode");
            let decoded: RemoteControlPayload = postcard::from_bytes(&encoded).expect("decode");
            assert_eq!(decoded, p);
        }
        assert_eq!(norm_f32_to_u16(f32::NAN), 0);
        assert_eq!(norm_f32_to_u16(1.0), 65_535);
        assert!((norm_u16_to_f32(65_535) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn phase2c_viewer_fit_letterbox_keys_combos_and_clipboard_dedupe() {
        // Visor 1000x800 con frame 16:9 (1600x900) => imagen ocupa 1000x562.5 centrada en y=118.75.
        let (rx, ry, rw, rh) =
            compute_fit_image_rect(1000.0, 800.0, 1600.0, 900.0, true).expect("rect");
        assert!((rx - 0.0).abs() < 0.01);
        assert!((ry - 118.75).abs() < 0.01);
        assert!((rw - 1000.0).abs() < 0.01);
        assert!((rh - 562.5).abs() < 0.01);
        // Puntero sobre franja negra superior se ignora.
        assert_eq!(
            map_viewer_pointer_to_norm(500.0, 50.0, 1000.0, 800.0, 1600.0, 900.0, true),
            None
        );
        // Centro exacto del frame mapea al centro normalizado.
        let (cx, cy) = map_viewer_pointer_to_norm(500.0, 400.0, 1000.0, 800.0, 1600.0, 900.0, true)
            .expect("center");
        assert!((cx as i32 - 32_768).abs() <= 2);
        assert!((cy as i32 - 32_768).abs() <= 2);
        // Botones laterales y combos seguros.
        assert_eq!(
            parse_viewer_mouse_button("back"),
            Some(RemoteMouseButton::X1)
        );
        assert_eq!(
            parse_viewer_mouse_button("forward"),
            Some(RemoteMouseButton::X2)
        );
        assert_eq!(
            map_canonical_key_to_win32("ArrowUp"),
            Some((0x48, 0x26, true))
        );
        assert_eq!(map_canonical_key_to_win32("a"), Some((0x1E, 0x41, false)));
        assert_eq!(RemoteSystemCombo::from_id("win-l"), None);
        assert_eq!(RemoteSystemCombo::from_id("ctrl-alt-del"), None);
        let alt_tab = RemoteSystemCombo::from_id("alt-tab").unwrap().to_events();
        assert_eq!(alt_tab.len(), 4);

        // Coalescencia de movimiento de ratón.
        let t0 = Instant::now();
        let mut coal = RemoteInputCoalescer::default();
        coal.push_timed(
            RemoteInputEvent::MouseMove {
                x_norm: 100,
                y_norm: 200,
            },
            t0,
        );
        coal.push_timed(
            RemoteInputEvent::MouseMove {
                x_norm: 300,
                y_norm: 400,
            },
            t0,
        );
        let (seq, batch) = coal.take_batch_timed(t0).expect("batch");
        assert_eq!(seq, 1);
        assert_eq!(batch.len(), 1);
        assert_eq!(
            batch[0],
            RemoteInputEvent::MouseMove {
                x_norm: 300,
                y_norm: 400
            }
        );

        // Portapapeles anti-bucle por hash BLAKE3.
        let mut clip_a = ClipboardSyncTracker::new();
        let mut clip_b = ClipboardSyncTracker::new();
        let outgoing = clip_a.prepare_outgoing("hola laneco").unwrap().unwrap();
        assert_eq!(clip_a.prepare_outgoing("hola laneco").unwrap(), None);
        let applied_b = clip_b.accept_incoming(&outgoing).unwrap().unwrap();
        // Si B intenta reenviar el mismo texto recibido, se bloquea el bucle.
        assert_eq!(clip_b.prepare_outgoing(&applied_b).unwrap(), None);
        // Un texto nuevo sí fluye de vuelta de B -> A.
        let back = clip_b.prepare_outgoing("respuesta").unwrap().unwrap();
        assert_eq!(
            clip_a.accept_incoming(&back).unwrap().as_deref(),
            Some("respuesta")
        );
        let too_big = "x".repeat(MAX_CLIPBOARD_SYNC_BYTES + 1);
        assert!(clip_a.prepare_outgoing(&too_big).is_err());
        clip_a.reset();
        assert_eq!(
            clip_a.prepare_outgoing("hola laneco").unwrap().as_deref(),
            Some("hola laneco")
        );

        // Imagen RGBA en portapapeles remoto: compresión RLE + anti-bucle + límite de tamaño.
        let mut rgba = vec![0u8; 32 * 32 * 4];
        for (idx, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *px = if idx < 512 {
                [12, 34, 56, 255]
            } else {
                [(idx % 251) as u8, 200, 10, 255]
            };
        }
        let (iw, ih, rle) = clip_a
            .prepare_outgoing_image(32, 32, &rgba)
            .unwrap()
            .expect("primera imagen");
        assert!(rle.len() < rgba.len());
        assert!(
            clip_a
                .prepare_outgoing_image(32, 32, &rgba)
                .unwrap()
                .is_none()
        );
        let (dw, dh, decoded) = clip_b
            .accept_incoming_image(iw, ih, &rle)
            .unwrap()
            .expect("decodificada en par");
        assert_eq!((dw, dh), (32, 32));
        assert_eq!(decoded, rgba);
        // Reenviar la imagen recibida desde B hacia A debe ser bloqueado por anti-bucle.
        assert!(
            clip_b
                .prepare_outgoing_image(32, 32, &decoded)
                .unwrap()
                .is_none()
        );
        // Serde del payload ClipboardImageSync.
        let img_payload = RemoteControlPayload::ClipboardImageSync {
            session_id: 99,
            width: 32,
            height: 32,
            rle_rgba: rle,
        };
        let enc = postcard::to_allocvec(&img_payload).expect("encode img payload");
        let dec: RemoteControlPayload = postcard::from_bytes(&enc).expect("decode img payload");
        assert_eq!(dec, img_payload);
    }

    #[test]
    fn input_stream_packet_roundtrip_and_limits() {
        let pkt = RemoteInputPacket {
            session_id: 42,
            seq: 7,
            sent_ms: 1_000,
            events: vec![
                RemoteInputEvent::MouseMove {
                    x_norm: 1200,
                    y_norm: 3400,
                },
                RemoteInputEvent::MouseButton {
                    button: RemoteMouseButton::Left,
                    pressed: true,
                    x_norm: 1200,
                    y_norm: 3400,
                },
            ],
        };
        let encoded = encode_remote_input_packet(&pkt).expect("encode ok");
        assert_eq!(&encoded[0..4], &REMOTE_INPUT_MAGIC);
        assert_eq!(REMOTE_INPUT_STREAM_TAG, "LNRCI");
        let decoded = decode_remote_input_packet(&encoded).expect("decode ok");
        assert_eq!(decoded, pkt);

        let empty = RemoteInputPacket {
            session_id: 1,
            seq: 0,
            sent_ms: 0,
            events: Vec::new(),
        };
        assert!(encode_remote_input_packet(&empty).is_err());

        let too_many = RemoteInputPacket {
            session_id: 1,
            seq: 0,
            sent_ms: 0,
            events: vec![RemoteInputEvent::ReleaseAll; MAX_INPUT_BATCH_EVENTS + 1],
        };
        assert!(encode_remote_input_packet(&too_many).is_err());

        let mut bad_magic = encoded.clone();
        bad_magic[0] = b'X';
        assert!(decode_remote_input_packet(&bad_magic).is_err());
        assert!(decode_remote_input_packet(&encoded[..6]).is_err());
        let oversized = vec![0u8; MAX_REMOTE_INPUT_PACKET_BYTES + 1];
        assert!(decode_remote_input_body(&oversized).is_err());
    }

    #[test]
    fn input_coalescer_120hz_and_reliable_priority() {
        let t0 = Instant::now();
        let mut coal = RemoteInputCoalescer::default();
        // Primer movimiento sale inmediatamente.
        coal.push_timed(
            RemoteInputEvent::MouseMove {
                x_norm: 100,
                y_norm: 100,
            },
            t0,
        );
        let (_, b1) = coal.take_batch_timed(t0).expect("first move");
        assert_eq!(
            b1,
            vec![RemoteInputEvent::MouseMove {
                x_norm: 100,
                y_norm: 100
            }]
        );

        // Movimientos en < 8 ms se retienen y coalescen al último valor.
        coal.push_timed(
            RemoteInputEvent::MouseMove {
                x_norm: 200,
                y_norm: 200,
            },
            t0 + Duration::from_millis(2),
        );
        coal.push_timed(
            RemoteInputEvent::MouseMove {
                x_norm: 500,
                y_norm: 600,
            },
            t0 + Duration::from_millis(4),
        );
        assert!(
            coal.take_batch_timed(t0 + Duration::from_millis(4))
                .is_none()
        );
        assert!(coal.has_pending_move());

        // Un clic fiable sale de inmediato y arrastra el último movimiento antes del clic.
        coal.push_timed(
            RemoteInputEvent::MouseButton {
                button: RemoteMouseButton::Left,
                pressed: true,
                x_norm: 500,
                y_norm: 600,
            },
            t0 + Duration::from_millis(5),
        );
        let (_, b2) = coal
            .take_batch_timed(t0 + Duration::from_millis(5))
            .expect("reliable click");
        assert_eq!(b2.len(), 2);
        assert_eq!(
            b2[0],
            RemoteInputEvent::MouseMove {
                x_norm: 500,
                y_norm: 600
            }
        );
        assert!(matches!(b2[1], RemoteInputEvent::MouseButton { .. }));

        // Transcurridos 8 ms desde el último movimiento, vuelve a fluir.
        coal.push_timed(
            RemoteInputEvent::MouseMove {
                x_norm: 900,
                y_norm: 900,
            },
            t0 + Duration::from_millis(14),
        );
        let (_, b3) = coal
            .take_batch_timed(t0 + Duration::from_millis(14))
            .expect("next 120Hz move");
        assert_eq!(
            b3,
            vec![RemoteInputEvent::MouseMove {
                x_norm: 900,
                y_norm: 900
            }]
        );

        // El flush final entrega el movimiento retenido dentro del intervalo.
        coal.push_timed(
            RemoteInputEvent::MouseMove {
                x_norm: 999,
                y_norm: 999,
            },
            t0 + Duration::from_millis(16),
        );
        assert!(
            coal.take_batch_timed(t0 + Duration::from_millis(16))
                .is_none()
        );
        let (_, bf) = coal
            .flush_pending_move(t0 + Duration::from_millis(17))
            .expect("flush final");
        assert_eq!(
            bf,
            vec![RemoteInputEvent::MouseMove {
                x_norm: 999,
                y_norm: 999
            }]
        );
    }

    #[test]
    fn adaptive_ladder_preserves_60fps_then_30_15() {
        let t0 = Instant::now();
        let mut hw = AdaptiveVideoController::new(t0);
        let bad = AdaptiveFeedback {
            is_hw_pair: true,
            decoded_fps: 30,
            decode_ms_avg_tenths: 280,
            queue_len: 3,
            dropped_total: 0,
            rtt_ms: 100,
        };
        let mut observed_hw = Vec::new();
        observed_hw.push(hw.scale_limits(1920, 1080, 60, 8_000, true));
        let mut t = t0 + Duration::from_secs(6);
        for _ in 0..6 {
            for _ in 0..ADAPTIVE_DEGRADE_STREAK {
                hw.apply_feedback(bad, t);
                t += Duration::from_secs(2);
            }
            t += Duration::from_secs(6);
            observed_hw.push(hw.scale_limits(1920, 1080, 60, 8_000, true));
        }
        assert_eq!(hw.level(), 6);
        let fps_seq: Vec<u32> = observed_hw.iter().map(|x| x.2).collect();
        assert_eq!(fps_seq, vec![60, 60, 60, 60, 60, 30, 15]);
        // Nivel 1 baja solo bitrate sin tocar resolución (sin reinicio).
        assert_eq!(observed_hw[1].0, observed_hw[0].0);
        assert_eq!(observed_hw[1].1, observed_hw[0].1);
        assert!(observed_hw[1].3 < observed_hw[0].3);
        assert!(observed_hw[4].0 < observed_hw[0].0);
        assert!(observed_hw[4].3 < observed_hw[0].3);
        for fps in fps_seq {
            assert!(ALLOWED_FPS_LADDER.contains(&fps));
        }
        assert_eq!(format_remote_telemetry_suffix(0, 0, 0), "");
        assert_eq!(
            format_remote_telemetry_suffix(12, 45, 2),
            "RTT 12 ms · dec 4.5 ms · adapt N2"
        );
    }

    #[test]
    fn adaptive_hysteresis_prevents_rapid_oscillation() {
        let t0 = Instant::now();
        let mut ctrl = AdaptiveVideoController::new(t0);
        let bad = AdaptiveFeedback {
            is_hw_pair: true,
            decoded_fps: 38,
            decode_ms_avg_tenths: 260,
            queue_len: 3,
            dropped_total: 0,
            rtt_ms: 110,
        };
        let good = AdaptiveFeedback {
            is_hw_pair: true,
            decoded_fps: 60,
            decode_ms_avg_tenths: 70,
            queue_len: 0,
            dropped_total: 0,
            rtt_ms: 10,
        };
        // Alternar muestras malas/buenas cada segundo nunca debe cambiar de escalón.
        let mut t = t0 + Duration::from_secs(6);
        for i in 0..30 {
            ctrl.apply_feedback(if i % 2 == 0 { bad } else { good }, t);
            t += Duration::from_secs(1);
            assert_eq!(ctrl.level(), 0);
        }
    }

    #[test]
    fn switch_active_source_preserves_control_consent_and_blocks_windows() {
        let t0 = Instant::now();
        let mon0 = RemoteSourceInfo {
            id: "mon:0".to_string(),
            name: "Monitor 1 · 1920x1080".to_string(),
            width: 1920,
            height: 1080,
            is_primary: true,
            kind: RemoteSourceKind::Monitor,
            dpi_scale_pct: 100,
            origin_x: 0,
            origin_y: 0,
        };
        let mon1 = RemoteSourceInfo {
            id: "mon:1".to_string(),
            name: "Monitor 2 · 1366x768".to_string(),
            width: 1366,
            height: 768,
            is_primary: false,
            kind: RemoteSourceKind::Monitor,
            dpi_scale_pct: 125,
            origin_x: -1366,
            origin_y: 0,
        };
        let win = RemoteSourceInfo {
            id: "win:1".to_string(),
            name: "Ventana".to_string(),
            width: 800,
            height: 600,
            is_primary: false,
            kind: RemoteSourceKind::Window,
            dpi_scale_pct: 100,
            origin_x: 100,
            origin_y: 100,
        };

        let mut host = RemoteSessionController::new();
        let sid = host
            .begin_outgoing(
                true,
                false,
                "peer1",
                "Peer1",
                RemoteRequestKind::OfferToShare,
                t0,
            )
            .unwrap();
        host.enter_selecting_source_on_accept(sid).unwrap();
        host.start_sharing(sid, mon0.clone(), "H.264".into(), t0)
            .unwrap();
        host.receive_control_request(sid, true, t0).unwrap();
        host.grant_control_incoming(
            sid,
            RemoteControlPermissions {
                allow_input: true,
                allow_clipboard: true,
            },
            t0,
        )
        .unwrap();

        // No puede escalar de ventana a monitor ni hacia una ventana.
        assert!(host.switch_active_source(sid, win.clone()).is_err());

        // Cambiar monitor -> mon1 preserva exactamente el consentimiento y permisos.
        host.switch_active_source(sid, mon1.clone()).unwrap();
        assert!(host.active_permissions_at(t0).allow_input);
        assert!(host.active_permissions_at(t0).allow_clipboard);
        assert!(matches!(
            host.state(),
            RemoteSessionState::ActiveSharing { source, .. } if source.id == "mon:1"
        ));

        // Solicitud remota de cambio de monitor exige aprobación explícita del anfitrión.
        assert!(
            host.request_monitor_switch_incoming(sid, "mon:0", t0)
                .is_ok()
        );
        assert_eq!(host.pending_monitor_switch(t0), Some((sid, "mon:0")));
        assert!(
            host.approve_monitor_switch_incoming(sid, mon1.clone(), t0)
                .is_err()
        );
        // Al rechazar la anterior o tras limpiarla, no se cambia el monitor.
        host.request_monitor_switch_incoming(sid, "mon:0", t0)
            .unwrap();
        assert_eq!(
            host.reject_monitor_switch_incoming(sid),
            Some("mon:0".to_string())
        );
        assert!(matches!(
            host.state(),
            RemoteSessionState::ActiveSharing { source, .. } if source.id == "mon:1"
        ));
        host.request_monitor_switch_incoming(sid, "mon:0", t0)
            .unwrap();
        host.approve_monitor_switch_incoming(sid, mon0, t0).unwrap();
        assert!(matches!(
            host.state(),
            RemoteSessionState::ActiveSharing { source, .. } if source.id == "mon:0"
        ));

        // Si empezó compartiendo una ventana, SwitchMonitorRequest queda rechazado.
        let mut host_win = RemoteSessionController::new();
        let sid_w = host_win
            .begin_outgoing(
                true,
                false,
                "peer2",
                "Peer2",
                RemoteRequestKind::OfferToShare,
                t0,
            )
            .unwrap();
        host_win.enter_selecting_source_on_accept(sid_w).unwrap();
        host_win
            .start_sharing(sid_w, win, "H.264".into(), t0)
            .unwrap();
        assert!(host_win.switch_active_source(sid_w, mon1).is_err());
        assert!(
            host_win
                .request_monitor_switch_incoming(sid_w, "mon:1", t0)
                .is_err()
        );
    }

    #[test]
    fn quality_profiles_respect_negotiated_caps_in_auto_and_high() {
        let mut base = NegotiatedCodec {
            codec: VideoCodec::H264,
            encode_hw: true,
            decode_hw: true,
            target_width: 1280,
            target_height: 720,
            target_fps: 24,
            bitrate_kbps: 2_000,
            fallback_notice: None,
        };
        let (aw, ah, afps, akbps) =
            RemoteQuality::Auto.profile_limits_for_source(&base, 2560, 1440);
        assert!(aw <= 1280 && ah <= 720);
        assert!(afps <= 24);
        assert!(akbps <= 2_000);

        let (hw, hh, hfps, hkbps) =
            RemoteQuality::High.profile_limits_for_source(&base, 2560, 1440);
        assert!(hw <= 1280 && hh <= 720);
        assert!(hfps <= 24);
        assert!(hkbps <= 2_000);

        base.target_fps = 15;
        let (_, _, lfps, _) = RemoteQuality::Medium.profile_limits_for_source(&base, 1920, 1080);
        assert_eq!(lfps, 15);
    }

    #[test]
    fn clipboard_grant_requires_request_and_expires_with_grant_ttl() {
        let t0 = Instant::now();
        let src = RemoteSourceInfo {
            id: "mon:0".to_string(),
            name: "Monitor 1".to_string(),
            width: 1920,
            height: 1080,
            is_primary: true,
            kind: RemoteSourceKind::Monitor,
            dpi_scale_pct: 100,
            origin_x: 0,
            origin_y: 0,
        };
        let mut host = RemoteSessionController::new();
        host.receive_incoming(
            true,
            false,
            55,
            "v1",
            "Ana",
            RemoteRequestKind::AskToView,
            t0,
        )
        .unwrap();
        // Cooldown entrante también bloquea spam del mismo par.
        assert!(
            host.receive_incoming(
                true,
                false,
                56,
                "v1",
                "Ana",
                RemoteRequestKind::AskToView,
                t0 + Duration::from_secs(2),
            )
            .is_err()
        );
        host.accept_incoming(55, t0).unwrap();
        host.start_sharing(55, src, "H.264".into(), t0).unwrap();
        host.receive_control_request(55, false, t0).unwrap();
        // No se puede conceder portapapeles si no fue solicitado.
        assert!(
            host.grant_control_incoming(
                55,
                RemoteControlPermissions {
                    allow_input: true,
                    allow_clipboard: true,
                },
                t0,
            )
            .is_err()
        );
        // Al pedirlo explícitamente, el grant expira tras REMOTE_CONTROL_GRANT_TTL.
        host.revoke_control(55);
        host.receive_control_request(55, true, t0).unwrap();
        host.grant_control_incoming(
            55,
            RemoteControlPermissions {
                allow_input: true,
                allow_clipboard: true,
            },
            t0,
        )
        .unwrap();
        let move_ev = vec![RemoteInputEvent::MouseMove {
            x_norm: 100,
            y_norm: 100,
        }];
        assert!(host.authorize_clipboard_sync_at("v1", 55, "ok", t0).is_ok());
        assert!(
            host.authorize_input_batch_at("v1", 55, &move_ev, t0)
                .is_ok()
        );
        let expired = t0 + REMOTE_CONTROL_GRANT_TTL + Duration::from_secs(1);
        assert!(
            host.authorize_clipboard_sync_at("v1", 55, "nope", expired)
                .is_err()
        );
        assert!(
            host.authorize_input_batch_at("v1", 55, &move_ev, expired)
                .is_err()
        );
        assert_eq!(
            host.active_permissions_at(expired),
            RemoteControlPermissions::view_only()
        );
        assert_eq!(host.expire_control_if_needed(expired), Some(55));
    }

    #[test]
    fn host_input_guard_drops_wrong_session_out_of_order_and_stale_with_clock_skew() {
        let mut guard = HostInputGuard::new();
        let mv = [RemoteInputEvent::MouseMove {
            x_norm: 100,
            y_norm: 200,
        }];
        let rel = [RemoteInputEvent::ReleaseAll];

        // Sin sesión autorizada rechaza todo.
        assert_eq!(
            guard.check_batch(1u8, 10, 1, 1_000, &mv, 5_000),
            HostInputDecision::DropWrongSession
        );

        guard.bind_session(Some((1u8, 10)));
        // Par o sesión distinta rechazados.
        assert_eq!(
            guard.check_batch(2u8, 10, 1, 1_000, &mv, 5_000),
            HostInputDecision::DropWrongSession
        );
        assert_eq!(
            guard.check_batch(1u8, 99, 1, 1_000, &mv, 5_000),
            HostInputDecision::DropWrongSession
        );

        // Reloj del host +4000 ms respecto al emisor: el primer lote calibra la línea base.
        assert_eq!(
            guard.check_batch(1u8, 10, 5, 1_000, &mv, 5_000),
            HostInputDecision::Accept
        );
        // Lote con retraso real de 50 ms sobre la línea base pasa.
        assert_eq!(
            guard.check_batch(1u8, 10, 6, 1_050, &mv, 5_100),
            HostInputDecision::Accept
        );
        // Duplicado y fuera de orden se descartan.
        assert_eq!(
            guard.check_batch(1u8, 10, 6, 1_060, &mv, 5_110),
            HostInputDecision::DropOutOfOrder
        );
        assert_eq!(
            guard.check_batch(1u8, 10, 4, 1_070, &mv, 5_120),
            HostInputDecision::DropOutOfOrder
        );
        // Lote retrasado >250 ms respecto a la línea base se descarta.
        assert_eq!(
            guard.check_batch(1u8, 10, 7, 1_100, &mv, 5_400),
            HostInputDecision::DropStale
        );
        // ReleaseAll siempre se acepta incluso con seq viejo o atraso de red.
        assert_eq!(
            guard.check_batch(1u8, 10, 1, 1_000, &rel, 5_900),
            HostInputDecision::AcceptReleaseAll
        );
    }

    #[test]
    fn uac_confirm_state_and_full_peer_id_match_behave_safely() {
        let mut st = UacRelaunchConfirmState::default();
        assert!(!st.confirm_and_take());
        st.request_confirm();
        assert!(st.is_pending());
        st.cancel();
        assert!(!st.is_pending());
        assert!(!st.confirm_and_take());
        st.request_confirm();
        assert!(st.confirm_and_take());
        assert!(!st.confirm_and_take());

        let id_a_hex = "a".repeat(64);
        let mut id_b_hex = "a".repeat(8);
        id_b_hex.push_str(&"b".repeat(56));
        let id_a = PeerId::from_hex(&id_a_hex).expect("hex de PeerId válido");
        assert!(verify_full_peer_id_match(PeerId::from_hex(&id_a_hex), id_a));
        assert!(!verify_full_peer_id_match(
            PeerId::from_hex(&id_b_hex),
            id_a
        ));
        assert!(!verify_full_peer_id_match(
            PeerId::from_hex(&id_a_hex[..8]),
            id_a
        ));
        assert!(!verify_full_peer_id_match(None, id_a));
    }

    #[test]
    fn sliding_window_limiter_caps_bursts_and_memory() {
        let t0 = Instant::now();
        let mut lim = SlidingWindowLimiter::new(Duration::from_secs(1), 2, 4);
        assert!(lim.allow(10u32, t0));
        assert!(lim.allow(10u32, t0 + Duration::from_millis(100)));
        assert!(!lim.allow(10u32, t0 + Duration::from_millis(200)));
        assert!(lim.allow(10u32, t0 + Duration::from_millis(1100)));

        for key in 100..150u32 {
            let _ = lim.allow(key, t0 + Duration::from_millis(1200));
        }
        assert!(lim.tracked_keys() <= 4);
    }
}
