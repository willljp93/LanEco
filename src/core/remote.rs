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
/// Flag indicando que la pantalla no tuvo cambios relevantes desde el último envío.
pub const REMOTE_FLAG_STATIC_HINT: u8 = 1 << 2;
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

impl CodecPreference {
    pub fn to_index(self) -> i32 {
        match self {
            Self::Auto => 0,
            Self::H264 => 1,
            Self::Hevc => 2,
            Self::Av1 => 3,
        }
    }

    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::H264,
            2 => Self::Hevc,
            3 => Self::Av1,
            _ => Self::Auto,
        }
    }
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
    Smooth,
    Sharp,
    SlowWifi,
}

impl RemoteQuality {
    pub fn to_index(self) -> i32 {
        match self {
            Self::Auto => 0,
            Self::Smooth => 1,
            Self::Sharp => 2,
            Self::SlowWifi => 3,
        }
    }

    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::Smooth,
            2 => Self::Sharp,
            3 => Self::SlowWifi,
            _ => Self::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automática",
            Self::Smooth => "Fluida",
            Self::Sharp => "Nítida",
            Self::SlowWifi => "Red lenta",
        }
    }

    pub fn profile_limits(self, base: &NegotiatedCodec) -> (u32, u32, u32, u32) {
        let both_hw = base.encode_hw && base.decode_hw;
        let (w, h, fps, kbps) = match self {
            Self::SlowWifi => (854, 480, 10, 1_200),
            Self::Smooth => (1024, 576, 15, 2_000),
            Self::Sharp => (
                base.target_width.clamp(1280, 1920),
                base.target_height.clamp(720, 1080),
                base.target_fps.clamp(20, 30),
                if both_hw { 8_000 } else { 3_500 },
            ),
            Self::Auto => (
                base.target_width,
                base.target_height,
                base.target_fps,
                base.bitrate_kbps,
            ),
        };
        ((w & !1).max(160), (h & !1).max(120), fps.clamp(5, 60), kbps)
    }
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NegotiatedCodec {
    pub codec: VideoCodec,
    pub encode_hw: bool,
    pub decode_hw: bool,
    pub target_width: u32,
    pub target_height: u32,
    pub target_fps: u32,
    pub bitrate_kbps: u32,
}

impl NegotiatedCodec {
    pub fn summary_label(&self) -> String {
        let enc = if self.encode_hw { "HW" } else { "SW" };
        let dec = if self.decode_hw { "HW" } else { "SW" };
        format!(
            "{} ({enc}/{dec}) · {}x{} · {} fps",
            self.codec.label(),
            self.target_width,
            self.target_height,
            self.target_fps
        )
    }
}

/// Mensajes de control de asistencia remota (Fase 1: estrictamente solo ver).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteControlPayload {
    Request {
        session_id: u64,
        kind: RemoteRequestKind,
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
) -> Option<(bool, bool)> {
    let force_sw_enc = sharer_accel == AccelPreference::SoftwareOnly;
    let force_sw_dec = viewer_accel == AccelPreference::SoftwareOnly;
    let allow_hw_enc = !force_sw_enc && s.hw_enc;
    let allow_hw_dec = !force_sw_dec && v.hw_dec;

    if allow_hw_enc && allow_hw_dec {
        return Some((true, true));
    }
    if allow_hw_enc && v.sw_dec {
        return Some((true, false));
    }
    if s.sw_enc && allow_hw_dec {
        return Some((false, true));
    }
    if s.sw_enc && v.sw_dec {
        return Some((false, false));
    }
    None
}

fn compute_profile(
    codec: VideoCodec,
    encode_hw: bool,
    decode_hw: bool,
    s: CodecCapEntry,
    v: CodecCapEntry,
    quality: RemoteQuality,
    rtt_ms: u32,
) -> NegotiatedCodec {
    let both_hw = encode_hw && decode_hw;
    let effective_quality = if quality == RemoteQuality::Auto {
        if rtt_ms >= 120 {
            RemoteQuality::SlowWifi
        } else if !both_hw {
            RemoteQuality::Smooth
        } else if matches!(codec, VideoCodec::Av1 | VideoCodec::Hevc) {
            RemoteQuality::Sharp
        } else {
            RemoteQuality::Auto
        }
    } else {
        quality
    };

    let (cap_w, cap_h, cap_fps, bitrate_kbps) = match effective_quality {
        RemoteQuality::Sharp => (
            if both_hw { 1920 } else { 1280 },
            if both_hw { 1080 } else { 720 },
            if both_hw { 30 } else { 20 },
            if both_hw { 8_000 } else { 3_500 },
        ),
        RemoteQuality::Auto => (1280, 720, 24, if both_hw { 5_000 } else { 2_500 }),
        RemoteQuality::Smooth => (1024, 576, 15, 2_000),
        RemoteQuality::SlowWifi => (854, 480, 10, 1_200),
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
    }
}

/// Negocia de forma determinista el mejor códec compatible (`AV1 > HEVC > H.264`).
/// Devuelve error en español llano si se forzó un códec incompatible.
pub fn negotiate_codec(
    sharer: &CodecCaps,
    viewer: &CodecCaps,
    quality: RemoteQuality,
    rtt_ms: u32,
) -> Result<NegotiatedCodec, String> {
    let manual_pair = (sharer.manual_override, viewer.manual_override);
    let candidates: Vec<VideoCodec> = match manual_pair {
        (CodecPreference::Auto, CodecPreference::Auto) => {
            vec![VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264]
        }
        (CodecPreference::Auto, p) | (p, CodecPreference::Auto) => {
            let forced = match p {
                CodecPreference::Av1 => VideoCodec::Av1,
                CodecPreference::Hevc => VideoCodec::Hevc,
                CodecPreference::H264 => VideoCodec::H264,
                CodecPreference::Auto => VideoCodec::H264,
            };
            vec![forced]
        }
        (s_pref, v_pref) if s_pref == v_pref => {
            let forced = match s_pref {
                CodecPreference::Av1 => VideoCodec::Av1,
                CodecPreference::Hevc => VideoCodec::Hevc,
                CodecPreference::H264 => VideoCodec::H264,
                CodecPreference::Auto => VideoCodec::H264,
            };
            vec![forced]
        }
        _ => {
            return Err(
                "Los códecs elegidos manualmente no coinciden entre ambos equipos. \
                 Cambia a Automático en Ajustes para continuar."
                    .to_string(),
            );
        }
    };

    for codec in candidates {
        let s = sharer.entry(codec);
        let v = viewer.entry(codec);
        if let Some((enc_hw, dec_hw)) = pick_best_mode(s, v, sharer.accel_pref, viewer.accel_pref) {
            return Ok(compute_profile(
                codec, enc_hw, dec_hw, s, v, quality, rtt_ms,
            ));
        }
    }

    if manual_pair != (CodecPreference::Auto, CodecPreference::Auto) {
        return Err("No fue posible usar el códec forzado con tu contacto. \
             Cambia a Automático en Ajustes para usar un modo compatible."
            .to_string());
    }

    Err(
        "No se encontró un códec de vídeo compatible entre ambos equipos. \
         Comprueba las extensiones de vídeo de Windows."
            .to_string(),
    )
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

    pub fn is_active(&self) -> bool {
        matches!(
            self.state,
            RemoteSessionState::ActiveViewing { .. } | RemoteSessionState::ActiveSharing { .. }
        )
    }

    pub fn active_peer_short_id(&self) -> Option<&str> {
        match &self.state {
            RemoteSessionState::Idle => None,
            RemoteSessionState::RequestingOutgoing { peer_short_id, .. }
            | RemoteSessionState::PendingIncoming { peer_short_id, .. }
            | RemoteSessionState::SelectingSource { peer_short_id, .. }
            | RemoteSessionState::ActiveViewing { peer_short_id, .. }
            | RemoteSessionState::ActiveSharing { peer_short_id, .. } => {
                Some(peer_short_id.as_str())
            }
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
        if kind == RemoteRequestKind::AskToView {
            self.state = RemoteSessionState::SelectingSource {
                session_id: sid,
                peer_short_id: pid.clone(),
                peer_nick: pnick.clone(),
            };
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
            RemoteSessionState::PendingIncoming {
                session_id: sid,
                peer_short_id,
                peer_nick,
                kind: RemoteRequestKind::OfferToShare,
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

/// Ranura de un único frame más reciente (descarte inmediato de frames obsoletos).
#[derive(Debug, Default)]
pub struct StaleFrameSlot<T> {
    latest: Option<(u32, T)>,
    pub dropped_count: u64,
}

impl<T> StaleFrameSlot<T> {
    pub fn push(&mut self, seq: u32, frame: T) {
        if let Some((prev_seq, _)) = &self.latest {
            if seq < *prev_seq {
                self.dropped_count = self.dropped_count.saturating_add(1);
                return;
            }
            self.dropped_count = self.dropped_count.saturating_add(1);
        }
        self.latest = Some((seq, frame));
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

        let forced_av1 = caps(true, true, true, true, CodecPreference::Av1);
        let err = negotiate_codec(&forced_av1, &sw_viewer, RemoteQuality::Auto, 20).unwrap_err();
        assert!(err.contains("Automático"));

        let forced_hevc = caps(false, true, true, true, CodecPreference::Hevc);
        let mismatch =
            negotiate_codec(&forced_av1, &forced_hevc, RemoteQuality::Auto, 20).unwrap_err();
        assert!(mismatch.contains("no coinciden"));
    }

    #[test]
    fn adapts_profile_for_slow_wifi_and_high_rtt() {
        let both = caps(true, true, true, true, CodecPreference::Auto);
        let slow = negotiate_codec(&both, &both, RemoteQuality::Auto, 180).unwrap();
        assert!(slow.target_width <= 854);
        assert!(slow.target_fps <= 10);

        let sharp = negotiate_codec(&both, &both, RemoteQuality::Sharp, 5).unwrap();
        assert_eq!(sharp.target_width, 1920);
        assert_eq!(sharp.target_fps, 30);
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
        assert!(ctrl.is_active());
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
            ctrl.start_viewing(4, "Monitor 1".into(), "HEVC".into(), t0)
                .unwrap();
            assert!(ctrl.is_active());
            let stopped = ctrl.stop(reason, t0 + Duration::from_secs(75)).unwrap();
            assert_eq!(stopped.0, 4);
            assert_eq!(stopped.2, 75);
            assert!(ctrl.is_idle());
        }
        assert_eq!(format_duration_mmss(125), "02:05");
    }

    #[test]
    fn stale_frame_coalescing_drops_old_frames_and_roundtrips_header() {
        let mut slot = StaleFrameSlot::default();
        slot.push(1, vec![1u8]);
        slot.push(2, vec![2u8]);
        slot.push(1, vec![9u8]);
        assert_eq!(slot.dropped_count, 2);
        assert_eq!(slot.take(), Some((2, vec![2u8])));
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
        let res = negotiate_codec(&s, &v, RemoteQuality::Sharp, 10).unwrap();
        assert_eq!(res.codec, VideoCodec::H264);
        assert!(!res.encode_hw);
        assert!(!res.decode_hw);
        assert_eq!(res.target_width % 2, 0);
        assert_eq!(res.target_height % 2, 0);

        let (qw, qh, qfps, qbps) = RemoteQuality::SlowWifi.profile_limits(&res);
        assert_eq!((qw % 2, qh % 2), (0, 0));
        assert_eq!(qfps, 10);
        assert_eq!(qbps, 1_200);
    }
}
