use crate::core::remote::RemoteControlPayload;
use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;

/// Versión actual del protocolo binario LanEco.
/// v2 introduce mTLS obligatorio con TLS exporter binding, membresía explícita de canales,
/// cifrado de canal con clave cacheada por canal y AAD `(channel, sender_peer_id, msg_id)`,
/// e identidad compuesta `(sender_peer_id, msg_id)` en reacciones y fijados.
pub const PROTOCOL_VERSION: u16 = 2;

/// Máscara de capacidades soportadas por el nodo en `HandshakeHello`.
pub const CAP_BASE: u32 = 1 << 0;
pub const CAP_REACTIONS: u32 = 1 << 1;
pub const CAP_PINS: u32 = 1 << 2;
pub const CAP_POLLS: u32 = 1 << 3;
pub const CAP_VOICE_PTT: u32 = 1 << 4;
pub const CAP_DROPZONE: u32 = 1 << 5;
pub const CAP_REMOTE_DESKTOP: u32 = 1 << 6;
pub const CAP_ALL: u32 = CAP_BASE
    | CAP_REACTIONS
    | CAP_PINS
    | CAP_POLLS
    | CAP_VOICE_PTT
    | CAP_DROPZONE
    | CAP_REMOTE_DESKTOP;

/// Tamaño máximo permitido para un frame de control/mensajería (4 MiB).
pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// Tamaño estándar de chunk para transferencias P2P (256 KiB).
pub const FILE_CHUNK_SIZE: usize = 256 * 1024;

/// Identificador único criptográfico derivado del hash BLAKE3 de la clave pública Ed25519.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PeerId(pub [u8; 32]);

impl PeerId {
    pub fn from_pubkey(ed25519_pubkey: &[u8; 32]) -> Self {
        let hash = blake3::hash(ed25519_pubkey);
        Self(*hash.as_bytes())
    }

    /// Reconstruye un `PeerId` desde su representación hexadecimal completa de 64 caracteres.
    pub fn from_hex(hex: &str) -> Option<Self> {
        if hex.len() != 64 {
            return None;
        }
        let mut bytes = [0u8; 32];
        for (i, slot) in bytes.iter_mut().enumerate() {
            let chunk = hex.get(i * 2..i * 2 + 2)?;
            *slot = u8::from_str_radix(chunk, 16).ok()?;
        }
        Some(Self(bytes))
    }

    /// Huella corta legible (primeros 8 bytes en hex) para UI/logs/tooltips.
    pub fn short_hex(&self) -> String {
        self.0[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    }
}

impl fmt::Display for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PresenceStatus {
    #[default]
    Available,
    Away,
    DoNotDisturb,
    Invisible,
}

/// Anuncio de descubrimiento enviado por UDP Multicast/Broadcast.
/// IMPORTANTE: La detección de paquetes propios debe hacerse únicamente por `peer_id`
/// y nunca por IP de origen, permitiendo múltiples instancias locales en 127.0.0.1 o la misma NIC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryBeacon {
    pub protocol_version: u16,
    pub peer_id: PeerId,
    pub ed25519_pubkey: [u8; 32],
    pub nickname: String,
    pub quic_port: u16,
    pub status: PresenceStatus,
    pub nonce: u64,
    pub timestamp_unix_s: u64,
    pub signature: Vec<u8>,
}

/// Señalización de llamadas de voz P2P y Push-to-Talk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoiceSignalKind {
    Offer,
    Accept,
    Reject,
    Hangup,
    Speaking(bool),
}

/// Sobre principal sobre streams QUIC (framing: `[u32 big-endian len][postcard bytes]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireEnvelope {
    pub protocol_version: u16,
    pub msg_id: u64,
    pub timestamp_unix_ms: u64,
    pub payload: WirePayload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[allow(dead_code)]
pub enum WirePayload {
    HandshakeHello(HandshakeHello),
    HandshakeAck(HandshakeAck),

    Heartbeat {
        sent_at_ms: u64,
    },
    HeartbeatAck {
        echoed_at_ms: u64,
    },

    PresenceUpdate {
        nickname: String,
        status: PresenceStatus,
        status_message: String,
    },

    ChannelMembershipSync {
        channels: Vec<String>,
    },
    ChannelMembershipUpdate {
        channel: String,
        joined: bool,
    },

    ChannelMessage {
        channel: String,
        body: ChannelBody,
        reply_to_msg_id: Option<u64>,
    },

    PrivateMessage {
        group_id: Option<String>,
        text: String,
        reply_to_msg_id: Option<u64>,
    },

    TypingIndicator {
        scope: ChatScope,
        is_typing: bool,
    },

    ChannelTopic {
        channel: String,
        topic: String,
    },

    MassMessage {
        text: String,
        urgent_popup: bool,
    },

    Nudge {
        scope: ChatScope,
    },

    FileOffer(FileOfferHeader),
    FileAccept(FileAcceptPayload),
    FileReject {
        transfer_id: u64,
        reason: String,
    },
    FileChunk(FileChunkPacket),
    FileCancel {
        transfer_id: u64,
    },
    FileComplete {
        transfer_id: u64,
        bundle_blake3: [u8; 32],
    },

    Ack {
        ack_msg_id: u64,
    },
    ProtocolError {
        code: u16,
        detail: String,
    },

    AvatarUpdate {
        image_bytes: Vec<u8>,
    },

    EditMessage {
        scope: ChatScope,
        target_msg_id: u64,
        new_text: String,
    },

    DeleteMessage {
        scope: ChatScope,
        target_msg_id: u64,
    },

    ReactionToggle {
        scope: ChatScope,
        target_sender_peer_id: PeerId,
        target_msg_id: u64,
        emoji: String,
    },

    PinMessage {
        scope: ChatScope,
        target_sender_peer_id: PeerId,
        target_msg_id: u64,
        pinned: bool,
    },

    PollCreate {
        scope: ChatScope,
        poll_id: String,
        question: String,
        options: Vec<String>,
        allow_multiple: bool,
        wire_msg_id: u64,
    },

    PollVote {
        scope: ChatScope,
        poll_id: String,
        option_index: u32,
    },

    DropzoneOffer {
        item_id: String,
        name: String,
        size_bytes: u64,
        blake3_hash: [u8; 32],
        is_clipboard: bool,
    },

    DropzoneRemove {
        item_id: String,
    },

    DropzoneRequest {
        item_id: String,
    },

    DropzoneClipboard {
        text: String,
    },

    VoiceSignal {
        scope: ChatScope,
        call_id: u64,
        signal: VoiceSignalKind,
    },

    VoiceFrame {
        call_id: u64,
        seq: u32,
        pcm_i16_le: Vec<u8>,
    },

    RemoteControl {
        payload: RemoteControlPayload,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandshakeHello {
    pub peer_id: PeerId,
    pub ed25519_pubkey: [u8; 32],
    pub tls_cert_blake3: [u8; 32],
    pub ed25519_signature: Vec<u8>,
    pub nickname: String,
    pub status: PresenceStatus,
    pub status_message: String,
    pub listening_quic_port: u16,
    pub capabilities: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandshakeAck {
    pub accepted: bool,
    pub peer_id: PeerId,
    pub ed25519_pubkey: [u8; 32],
    pub tls_cert_blake3: [u8; 32],
    pub ed25519_signature: Vec<u8>,
    pub nickname: String,
    pub status: PresenceStatus,
    pub status_message: String,
    pub reject_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[allow(dead_code)]
pub enum ChatScope {
    Channel(String),
    Private,
    Group(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChannelBody {
    PlainText(String),
    Encrypted {
        nonce: [u8; 12],
        ciphertext: Vec<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileOfferEntry {
    pub relative_path: String,
    pub size_bytes: u64,
    pub blake3_hash: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileOfferHeader {
    pub transfer_id: u64,
    pub scope: ChatScope,
    pub total_bytes: u64,
    pub entries: Vec<FileOfferEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAcceptPayload {
    pub transfer_id: u64,
    pub resume_from_entry: u32,
    pub resume_offset_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChunkPacket {
    pub transfer_id: u64,
    pub entry_index: u32,
    pub offset_bytes: u64,
    pub chunk_blake3: [u8; 32],
    pub data: Vec<u8>,
}

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("Frame excede el tamaño máximo permitido ({size} bytes > {MAX_FRAME_BYTES})")]
    FrameTooLarge { size: usize },
    #[error("Versión de protocolo incompatible: recibida {found}, esperada {PROTOCOL_VERSION}")]
    UnsupportedVersion { found: u16 },
    #[error("Error de serialización binaria postcard: {0}")]
    Codec(#[from] postcard::Error),
}

pub fn encode_envelope(envelope: &WireEnvelope) -> Result<Vec<u8>, ProtocolError> {
    let payload = postcard::to_allocvec(envelope)?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge {
            size: payload.len(),
        });
    }
    let len = payload.len() as u32;
    let mut framed = Vec::with_capacity(4 + payload.len());
    framed.extend_from_slice(&len.to_be_bytes());
    framed.extend_from_slice(&payload);
    Ok(framed)
}

pub fn decode_envelope_body_allow_version_mismatch(
    bytes: &[u8],
) -> Result<WireEnvelope, ProtocolError> {
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge { size: bytes.len() });
    }
    let envelope: WireEnvelope = postcard::from_bytes(bytes)?;
    Ok(envelope)
}

pub fn decode_envelope_body(bytes: &[u8]) -> Result<WireEnvelope, ProtocolError> {
    let envelope = decode_envelope_body_allow_version_mismatch(bytes)?;
    if envelope.protocol_version != PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion {
            found: envelope.protocol_version,
        });
    }
    Ok(envelope)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_envelope_and_beacon() {
        let pubkey = [7u8; 32];
        let peer_id = PeerId::from_pubkey(&pubkey);

        let beacon = DiscoveryBeacon {
            protocol_version: PROTOCOL_VERSION,
            peer_id,
            ed25519_pubkey: pubkey,
            nickname: "Nodo1".to_string(),
            quic_port: 45555,
            status: PresenceStatus::Available,
            nonce: 42,
            timestamp_unix_s: 1_700_000_000,
            signature: vec![0xAA; 64],
        };
        let raw_beacon = postcard::to_allocvec(&beacon).expect("serialización de beacon válida");
        let parsed_beacon: DiscoveryBeacon =
            postcard::from_bytes(&raw_beacon).expect("deserialización de beacon válida");
        assert_eq!(beacon, parsed_beacon);

        let samples = vec![
            WirePayload::ChannelMessage {
                channel: "#Main".to_string(),
                body: ChannelBody::PlainText("Hola LAN P2P".to_string()),
                reply_to_msg_id: None,
            },
            WirePayload::ChannelMessage {
                channel: "#Privado".to_string(),
                body: ChannelBody::Encrypted {
                    nonce: [3u8; 12],
                    ciphertext: vec![1, 2, 3, 4],
                },
                reply_to_msg_id: Some(77),
            },
            WirePayload::ChannelMembershipSync {
                channels: vec!["#Main".to_string(), "#Ops".to_string()],
            },
            WirePayload::ChannelMembershipUpdate {
                channel: "#Ops".to_string(),
                joined: true,
            },
            WirePayload::ReactionToggle {
                scope: ChatScope::Channel("#Main".to_string()),
                target_sender_peer_id: peer_id,
                target_msg_id: 999,
                emoji: "👍".to_string(),
            },
            WirePayload::PinMessage {
                scope: ChatScope::Private,
                target_sender_peer_id: peer_id,
                target_msg_id: 555,
                pinned: true,
            },
        ];

        for (idx, payload) in samples.into_iter().enumerate() {
            let env = WireEnvelope {
                protocol_version: PROTOCOL_VERSION,
                msg_id: 1001 + idx as u64,
                timestamp_unix_ms: 1_730_000_000_000,
                payload,
            };
            let framed = encode_envelope(&env).expect("codificación de frame válida");
            assert!(framed.len() > 4);
            let decoded = decode_envelope_body(&framed[4..]).expect("decodificación válida");
            assert_eq!(env, decoded);
        }
    }

    #[test]
    fn rejects_incompatible_protocol_version() {
        let env = WireEnvelope {
            protocol_version: PROTOCOL_VERSION + 1,
            msg_id: 1,
            timestamp_unix_ms: 0,
            payload: WirePayload::Heartbeat { sent_at_ms: 99 },
        };
        let raw = postcard::to_allocvec(&env).expect("serialización válida");
        let err = decode_envelope_body(&raw).expect_err("debe rechazar versión distinta");
        assert!(matches!(err, ProtocolError::UnsupportedVersion { .. }));
    }

    #[test]
    fn rejects_oversized_and_malformed_frames() {
        let oversized_payload = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: 1,
            timestamp_unix_ms: 10,
            payload: WirePayload::AvatarUpdate {
                image_bytes: vec![0xAA; MAX_FRAME_BYTES + 16],
            },
        };
        let enc_err = encode_envelope(&oversized_payload).expect_err("debe rechazar > MAX_FRAME");
        assert!(matches!(enc_err, ProtocolError::FrameTooLarge { .. }));

        let oversized_raw = vec![0u8; MAX_FRAME_BYTES + 1];
        let dec_err = decode_envelope_body(&oversized_raw).expect_err("debe rechazar buffer > MAX");
        assert!(matches!(dec_err, ProtocolError::FrameTooLarge { .. }));

        let empty_err = decode_envelope_body(&[]).expect_err("buffer vacío inválido");
        assert!(matches!(empty_err, ProtocolError::Codec(_)));

        let garbage = vec![0xFFu8; 17];
        let garbage_err = decode_envelope_body(&garbage).expect_err("bytes corruptos inválidos");
        assert!(matches!(garbage_err, ProtocolError::Codec(_)));
    }
}
