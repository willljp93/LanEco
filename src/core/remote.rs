use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Tiempo máximo de espera antes de caducar una solicitud de asistencia remota sin respuesta.
pub const REMOTE_REQUEST_TTL: Duration = Duration::from_secs(45);

/// Tiempo mínimo entre dos solicitudes consecutivas al mismo contacto (anti-spam).
pub const REMOTE_REQUEST_COOLDOWN: Duration = Duration::from_secs(10);

/// Límite máximo permitido para un frame de vídeo remoto (8 MiB).
pub const MAX_REMOTE_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Firma mágica de 4 bytes que identifica streams unidireccionales QUIC de vídeo remoto.
pub const REMOTE_FRAME_MAGIC: [u8; 4] = *b"LNRV";

/// Longitud fija de la cabecera binaria de un frame remoto en bytes.
pub const REMOTE_FRAME_HEADER_LEN: usize = 30;

/// Flag de frame completo (keyframe / IDR lógico).
pub const REMOTE_FLAG_KEYFRAME: u8 = 1 << 0;
/// Flag indicando que el emisor está usando ruta de respaldo por software.
pub const REMOTE_FLAG_SW_FALLBACK: u8 = 1 << 1;
/// Flag indicando respaldo extremo RGB565+RLE si fallan todos los MFT de Media Foundation.
pub const REMOTE_FLAG_RAW_FALLBACK: u8 = 1 << 3;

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
        let (max_w, max_h, fps, kbps) = match self {
            Self::Low => (
                ((native_w as f32) * 0.55).round().max(640.0) as u32,
                ((native_h as f32) * 0.55).round().max(360.0) as u32,
                15,
                1_500,
            ),
            Self::Medium => (
                ((native_w as f32) * 0.78).round().max(854.0) as u32,
                ((native_h as f32) * 0.78).round().max(480.0) as u32,
                30,
                3_500,
            ),
            Self::High => (
                native_w.clamp(1280, 2560),
                native_h.clamp(720, 1440),
                if base.encode_hw { 60 } else { 30 },
                if both_hw { 10_000 } else { 3_500 },
            ),
            Self::Auto => (
                native_w.min(base.target_width.max(native_w)),
                native_h.min(base.target_height.max(native_h)),
                base.target_fps.max(if base.encode_hw { 60 } else { 30 }),
                base.bitrate_kbps,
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

const ADAPTIVE_STARTUP_GRACE: Duration = Duration::from_secs(4);
const ADAPTIVE_DEGRADE_COOLDOWN: Duration = Duration::from_secs(2);
const ADAPTIVE_RECOVER_COOLDOWN: Duration = Duration::from_millis(1500);
const ADAPTIVE_DEGRADE_STREAK: u8 = 3;
const ADAPTIVE_RECOVER_STREAK: u8 = 3;
const ADAPTIVE_STATIC_FPS_THRESHOLD: u32 = 10;
const ADAPTIVE_HW_ACTIVE_FPS_LOW: u32 = 45;
// `decode_ms_avg` viaja en décimas de milisegundo para mantener compatibilidad en red.
const ADAPTIVE_SW_DECODE_CONGESTED_TENTHS: u32 = 280; // 28.0 ms
const ADAPTIVE_HW_DECODE_CONGESTED_TENTHS: u32 = 220; // 22.0 ms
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

/// Controlador adaptativo en lazo cerrado: prioriza fluidez y baja latencia en SW y ≥60 fps en HW.
#[derive(Debug, Clone)]
pub struct AdaptiveVideoController {
    level: u8,
    started_at: Instant,
    last_adjust: Instant,
    last_dropped_total: Option<u64>,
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
            bad_streak: 0,
            good_streak: 0,
        }
    }

    pub fn level(&self) -> u8 {
        self.level
    }

    /// Ajusta el escalón de degradación (0 = óptimo, 3 = mínima carga) según feedback real.
    /// Distingue pantalla quieta (DXGI no emite si no hay cambios) de congestión real.
    pub fn apply_feedback(&mut self, fb: AdaptiveFeedback, now: Instant) {
        let dropped_delta = match self.last_dropped_total {
            Some(prev) => fb.dropped_total.saturating_sub(prev),
            None => 0,
        };
        self.last_dropped_total = Some(fb.dropped_total);

        if now.duration_since(self.started_at) < ADAPTIVE_STARTUP_GRACE {
            self.bad_streak = 0;
            self.good_streak = 0;
            return;
        }

        let has_backpressure = fb.queue_len >= 2 || fb.rtt_ms >= 90 || dropped_delta > 0;
        let static_screen = fb.decoded_fps <= ADAPTIVE_STATIC_FPS_THRESHOLD && !has_backpressure;
        if static_screen {
            self.bad_streak = 0;
            return;
        }

        let decode_pressure = if fb.is_hw_pair {
            fb.decode_ms_avg_tenths >= ADAPTIVE_HW_DECODE_CONGESTED_TENTHS
                && (fb.queue_len >= 1
                    || dropped_delta > 0
                    || fb.decoded_fps < ADAPTIVE_HW_ACTIVE_FPS_LOW)
        } else {
            fb.decode_ms_avg_tenths >= ADAPTIVE_SW_DECODE_CONGESTED_TENTHS
        };
        let congested =
            fb.queue_len >= 3 || fb.rtt_ms >= 90 || dropped_delta > 0 || decode_pressure;
        let healthy = fb.queue_len <= 1
            && fb.rtt_ms <= 35
            && dropped_delta == 0
            && fb.decode_ms_avg_tenths <= ADAPTIVE_DECODE_HEALTHY_TENTHS;

        let elapsed = now.duration_since(self.last_adjust);
        if congested {
            self.good_streak = 0;
            if elapsed < ADAPTIVE_DEGRADE_COOLDOWN {
                return;
            }
            self.bad_streak = self.bad_streak.saturating_add(1);
            if self.bad_streak >= ADAPTIVE_DEGRADE_STREAK && self.level < 3 {
                self.level += 1;
                self.bad_streak = 0;
                self.last_adjust = now;
            }
        } else if healthy {
            self.bad_streak = 0;
            if elapsed < ADAPTIVE_RECOVER_COOLDOWN {
                return;
            }
            self.good_streak = self.good_streak.saturating_add(1);
            if self.good_streak >= ADAPTIVE_RECOVER_STREAK && self.level > 0 {
                self.level -= 1;
                self.good_streak = 0;
                self.last_adjust = now;
            }
        } else {
            self.bad_streak = 0;
            self.good_streak = 0;
        }
    }

    /// Aplica el escalón actual a `(w, h, fps, kbps)` bajando resolución y bitrate antes que FPS.
    pub fn scale_limits(
        &self,
        base_w: u32,
        base_h: u32,
        base_fps: u32,
        base_kbps: u32,
        is_hw_pair: bool,
    ) -> (u32, u32, u32, u32) {
        let (res_mul, fps_cap, br_mul) = match (self.level, is_hw_pair) {
            (0, true) => (1.00f32, base_fps.clamp(15, 60), 1.00f32),
            (1, true) => (0.85, base_fps.min(60), 0.75),
            (2, true) => (0.72, base_fps.min(60), 0.55),
            (_, true) => (0.60, base_fps.min(45), 0.40),
            (0, false) => (1.00, base_fps.min(30), 1.00),
            (1, false) => (0.75, base_fps.min(30), 0.70),
            (2, false) => (0.62, base_fps.min(24), 0.50),
            (_, false) => (0.50, base_fps.min(18), 0.38),
        };
        let out_w = (((base_w as f32) * res_mul).round() as u32 & !1).max(480);
        let out_h = (((base_h as f32) * res_mul).round() as u32 & !1).max(270);
        let out_fps = fps_cap.clamp(10, 60);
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

/// Mensajes de control de asistencia remota (Fase 1: estrictamente solo ver).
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

/// Estado explícito de la sesión de asistencia remota (Fase 1: solo ver).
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
    },
    ActiveSharing {
        session_id: u64,
        peer_short_id: String,
        peer_nick: String,
        source: RemoteSourceInfo,
        codec_summary: String,
        started_at: Instant,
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

/// Controlador puro de sesión remota (sin E/S, 100% testeable).
#[derive(Debug)]
pub struct RemoteSessionController {
    state: RemoteSessionState,
    last_request_by_peer: Vec<(String, Instant)>,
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
        };
        Ok(())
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
}

/// Resultado explícito de insertar un frame en la ranura de último frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FramePushOutcome {
    Stored,
    Replaced,
    DroppedOutOfOrder,
}

/// Ranura de un único frame más reciente (descarte inmediato de frames obsoletos).
#[derive(Debug, Default)]
pub struct StaleFrameSlot<T> {
    latest: Option<(u32, T)>,
    last_seq: Option<u32>,
    pub dropped_count: u64,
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
        // Durante la gracia inicial (4 s) no degrada aunque llegue un pico frío.
        ctrl.apply_feedback(
            AdaptiveFeedback {
                is_hw_pair: true,
                decoded_fps: 60,
                decode_ms_avg_tenths: 284,
                queue_len: 0,
                dropped_total: 0,
                rtt_ms: 10,
            },
            t0 + Duration::from_secs(2),
        );
        assert_eq!(ctrl.level(), 0);
        // 180 décimas (18.0 ms) en HW NO es congestión (antes se comparaba contra 22 como ms).
        for step in [6u64, 9, 12] {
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
        // Congestión real requiere 3 muestras seguidas tras el periodo de gracia.
        let sw_bad = AdaptiveFeedback {
            is_hw_pair: false,
            decoded_fps: 20,
            decode_ms_avg_tenths: 350,
            queue_len: 3,
            dropped_total: 0,
            rtt_ms: 25,
        };
        ctrl.apply_feedback(sw_bad, t0 + Duration::from_secs(15));
        ctrl.apply_feedback(sw_bad, t0 + Duration::from_secs(17));
        assert_eq!(ctrl.level(), 0);
        ctrl.apply_feedback(sw_bad, t0 + Duration::from_secs(19));
        assert_eq!(ctrl.level(), 1);
        let (w, h, fps, kbps) = ctrl.scale_limits(1280, 720, 30, 1_800, false);
        assert!(w < 1280 && h < 720);
        assert_eq!(fps, 30);
        assert!(kbps < 1_800);
        // En HW/HW se conservan 60 fps en niveles 0, 1 y 2 bajando resolución y bitrate primero.
        let mut hw = AdaptiveVideoController::new(t0);
        let mut t = t0 + Duration::from_secs(5);
        for _ in 0..6 {
            hw.apply_feedback(
                AdaptiveFeedback {
                    is_hw_pair: true,
                    decoded_fps: 35,
                    decode_ms_avg_tenths: 260,
                    queue_len: 2,
                    dropped_total: 0,
                    rtt_ms: 10,
                },
                t,
            );
            t += Duration::from_secs(3);
        }
        assert_eq!(hw.level(), 2);
        let (hw_w, hw_h, hw_fps, hw_kbps) = hw.scale_limits(1366, 768, 60, 6_000, true);
        assert!(hw_w < 1366 && hw_h < 768);
        assert_eq!(hw_fps, 60);
        assert!(hw_kbps < 6_000);
        // Recuperación tras 3 muestras sanas seguidas (con enfriamiento ≥1.5 s).
        for _ in 0..2 {
            hw.apply_feedback(
                AdaptiveFeedback {
                    is_hw_pair: true,
                    decoded_fps: 60,
                    decode_ms_avg_tenths: 80,
                    queue_len: 0,
                    dropped_total: 0,
                    rtt_ms: 10,
                },
                t,
            );
            t += Duration::from_secs(2);
        }
        assert_eq!(hw.level(), 2);
        hw.apply_feedback(
            AdaptiveFeedback {
                is_hw_pair: true,
                decoded_fps: 60,
                decode_ms_avg_tenths: 80,
                queue_len: 0,
                dropped_total: 0,
                rtt_ms: 10,
            },
            t,
        );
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
}
