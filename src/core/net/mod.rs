mod discovery;
mod transfers;

pub use discovery::list_network_interfaces;
pub use transfers::{is_audio_file_ext, is_image_file_ext};

use self::discovery::{DiscoveryRateLimiter, run_udp_discovery, start_mdns_discovery};
use self::transfers::{
    MAX_PENDING_OFFERS_GLOBAL, MAX_PENDING_OFFERS_PER_PEER, PendingInboundTransfer,
    PendingOutboundTransfer, folder_name_from_rel, handle_file_offer_response,
    handle_inbound_file_stream_with_prefix, initiate_file_offer, offer_is_folder,
    prune_expired_inbound_offers, run_outbound_file_stream,
};
use crate::core::config::{NetworkConfig, PrivacyConfig, TransfersConfig};
use crate::core::crypto::{
    HandshakeRole, NodeIdentity, TLS_EXPORTER_LABEL, TofuDecision, build_quic_configs,
    decrypt_channel_message_with_key, derive_channel_key_for_channel,
    encrypt_channel_message_with_key, evaluate_peer_trust, verify_tls_binding,
};
use crate::core::files::{
    TransferControl, offer_contains_dangerous_executable, should_auto_accept,
    validate_file_offer_header,
};
use crate::core::protocol::{
    CAP_ALL, CAP_BASE, ChannelBody, ChatScope, MAX_FRAME_BYTES, PROTOCOL_VERSION, PeerId,
    PresenceStatus, VoiceSignalKind, WireEnvelope, WirePayload, decode_envelope_body,
    decode_envelope_body_allow_version_mismatch, encode_envelope,
};
use crate::core::remote::{
    HostInputDecision, HostInputGuard, MAX_CLIPBOARD_SYNC_BYTES, MAX_REMOTE_FRAME_BYTES,
    MAX_REMOTE_INPUT_PACKET_BYTES, REMOTE_FRAME_HEADER_LEN, REMOTE_FRAME_MAGIC, REMOTE_INPUT_MAGIC,
    REMOTE_INPUT_STREAM_TAG, RemoteControlPayload, RemoteFrameHeader, RemoteInputEvent,
    RemoteInputPacket, SlidingWindowLimiter, decode_remote_input_body, encode_remote_input_packet,
};
use anyhow::{Context, Result, anyhow};
use quinn::{Connection, Endpoint, RecvStream, SendStream};
use rand::Rng;
use rand::rand_core::UnwrapErr;
use rand::rngs::SysRng;
use rustls_pki_types::CertificateDer;
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{Notify, RwLock, Semaphore, mpsc};
use tokio::time::{Instant, interval};
use tracing::{debug, info, warn};

const NUDGE_COOLDOWN_SECS: u64 = 10;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const HANDSHAKE_REJECT_FLUSH_TIMEOUT: Duration = Duration::from_millis(500);
const CONTROL_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CONCURRENT_INBOUND_HANDSHAKES: usize = 64;
const MAX_CONCURRENT_UNI_STREAMS_GLOBAL: usize = 64;
const MAX_CONCURRENT_UNI_STREAMS_PER_PEER: usize = 12;
const MAX_REPLAY_WINDOW_IDS: usize = 4096;
const DECRYPT_RATE_WINDOW: Duration = Duration::from_secs(1);
const MAX_DECRYPTS_PER_WINDOW: usize = 40;

#[derive(Debug, Clone)]
pub struct ConnectedPeerInfo {
    pub peer_id: PeerId,
    pub ed25519_pubkey: [u8; 32],
    pub nickname: String,
    pub remote_addr: SocketAddr,
    pub status: PresenceStatus,
    pub status_message: String,
    pub trust: TofuDecision,
    pub capabilities: u32,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum NetEvent {
    Listening {
        bind_addr: SocketAddr,
    },
    PeerConnected(ConnectedPeerInfo),
    PeerUpdated(ConnectedPeerInfo),
    PeerDisconnected {
        peer_id: PeerId,
        reason: String,
        channels: Vec<String>,
    },
    ChannelMemberLeft {
        peer_id: PeerId,
        nickname: String,
        channel: String,
    },
    ChannelMessage {
        msg_id: u64,
        from_peer: PeerId,
        from_nick: String,
        channel: String,
        text: String,
        reply_to_msg_id: Option<u64>,
        timestamp_unix_ms: u64,
    },
    PrivateMessage {
        msg_id: u64,
        from_peer: PeerId,
        from_nick: String,
        text: String,
        reply_to_msg_id: Option<u64>,
        timestamp_unix_ms: u64,
    },
    ChannelTopicChanged {
        channel: String,
        topic: String,
        by_nick: String,
    },
    NudgeReceived {
        from_peer: PeerId,
        from_nick: String,
        scope: ChatScope,
    },
    MassMessageReceived {
        from_nick: String,
        text: String,
        urgent_popup: bool,
    },
    TypingReceived {
        from_peer: PeerId,
        from_nick: String,
        scope: ChatScope,
        is_typing: bool,
    },
    IncomingFileOffer {
        transfer_id: u64,
        from_nick: String,
        summary_name: String,
        file_count: usize,
        total_bytes: u64,
        is_folder: bool,
        auto_accepted: bool,
    },
    FileTransferProgress {
        transfer_id: u64,
        file_name: String,
        bytes_transferred: u64,
        total_bytes: u64,
        outbound: bool,
    },
    PeerAvatarUpdated {
        peer_id: PeerId,
        image_bytes: Vec<u8>,
    },
    FileTransferCompleted {
        transfer_id: u64,
        peer_id: PeerId,
        from_nick: String,
        scope: ChatScope,
        summary_name: String,
        file_count: usize,
        is_folder: bool,
        saved_path: Option<PathBuf>,
        outbound: bool,
    },
    FileTransferFailed {
        transfer_id: u64,
        reason: String,
    },
    MessageEdited {
        from_peer: PeerId,
        scope: ChatScope,
        target_msg_id: u64,
        new_text: String,
    },
    MessageDeleted {
        from_peer: PeerId,
        scope: ChatScope,
        target_msg_id: u64,
    },
    MessageAcked {
        from_peer: PeerId,
        ack_msg_id: u64,
    },
    ReactionToggled {
        from_peer: PeerId,
        scope: ChatScope,
        target_sender_peer_id: PeerId,
        target_msg_id: u64,
        emoji: String,
    },
    MessagePinned {
        from_peer: PeerId,
        scope: ChatScope,
        target_sender_peer_id: PeerId,
        target_msg_id: u64,
        pinned: bool,
    },
    PollCreated {
        from_peer: PeerId,
        from_nick: String,
        scope: ChatScope,
        poll_id: String,
        question: String,
        options: Vec<String>,
        allow_multiple: bool,
        timestamp_unix_ms: u64,
        wire_msg_id: u64,
    },
    PollVoted {
        from_peer: PeerId,
        scope: ChatScope,
        poll_id: String,
        option_index: u32,
    },
    DropzoneOffered {
        from_peer: PeerId,
        from_nick: String,
        item_id: String,
        name: String,
        size_bytes: u64,
        is_clipboard: bool,
    },
    DropzoneRemoved {
        from_peer: PeerId,
        item_id: String,
    },
    DropzoneRequested {
        from_peer: PeerId,
        item_id: String,
    },
    DropzoneClipboardReceived {
        from_peer: PeerId,
        from_nick: String,
        text: String,
        is_trusted: bool,
    },
    VoiceSignaled {
        from_peer: PeerId,
        from_nick: String,
        scope: ChatScope,
        call_id: u64,
        signal: VoiceSignalKind,
    },
    VoiceFrameReceived {
        from_peer: PeerId,
        call_id: u64,
        seq: u32,
        pcm_i16_le: Vec<u8>,
    },
    RemoteControlReceived {
        from_peer: PeerId,
        from_nick: String,
        payload: RemoteControlPayload,
    },
    RemoteFrameReceived {
        from_peer: PeerId,
        header: RemoteFrameHeader,
        payload: Vec<u8>,
    },
    ChannelSecurityWarning {
        channel: String,
        message: String,
    },
    FileSecurityWarning {
        transfer_id: u64,
        message: String,
    },
    DiscoveryWarning(String),
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum NetCommand {
    JoinChannel {
        channel: String,
        password: Option<String>,
    },
    LeaveChannel(String),
    SendChannelMessage {
        channel: String,
        text: String,
        reply_to_msg_id: Option<u64>,
        client_msg_id: Option<u64>,
    },
    SendPrivateMessage {
        target_peer: PeerId,
        text: String,
        reply_to_msg_id: Option<u64>,
        client_msg_id: Option<u64>,
    },
    EditMessage {
        scope: ChatScope,
        target_peer: Option<PeerId>,
        target_msg_id: u64,
        new_text: String,
    },
    DeleteMessage {
        scope: ChatScope,
        target_peer: Option<PeerId>,
        target_msg_id: u64,
    },
    SetChannelTopic {
        channel: String,
        topic: String,
    },
    SendNudge {
        target_peer: Option<PeerId>,
        scope: ChatScope,
    },
    SendMassMessage {
        text: String,
        urgent_popup: bool,
    },
    SendTyping {
        target_peer: Option<PeerId>,
        scope: ChatScope,
        is_typing: bool,
    },
    OfferFiles {
        target_peer: PeerId,
        scope: ChatScope,
        paths: Vec<PathBuf>,
    },
    RespondFileOffer {
        transfer_id: u64,
        accept: bool,
        reject_reason: Option<String>,
    },
    PauseTransfer {
        transfer_id: u64,
        paused: bool,
    },
    CancelTransfer {
        transfer_id: u64,
    },
    UpdatePresence {
        nickname: String,
        status: PresenceStatus,
        status_message: String,
    },
    UpdateAvatar(Option<Vec<u8>>),
    UpdateRuntimeConfig {
        privacy: PrivacyConfig,
        transfers: TransfersConfig,
        static_peers: Vec<SocketAddr>,
    },
    ToggleReaction {
        scope: ChatScope,
        target_peer: Option<PeerId>,
        target_sender_peer_id: PeerId,
        target_msg_id: u64,
        emoji: String,
    },
    PinMessage {
        scope: ChatScope,
        target_peer: Option<PeerId>,
        target_sender_peer_id: PeerId,
        target_msg_id: u64,
        pinned: bool,
    },
    CreatePoll {
        scope: ChatScope,
        target_peer: Option<PeerId>,
        poll_id: String,
        question: String,
        options: Vec<String>,
        allow_multiple: bool,
        wire_msg_id: u64,
    },
    VotePoll {
        scope: ChatScope,
        target_peer: Option<PeerId>,
        poll_id: String,
        option_index: u32,
    },
    BroadcastDropzoneOffer {
        item_id: String,
        name: String,
        size_bytes: u64,
        blake3_hash: [u8; 32],
        is_clipboard: bool,
    },
    BroadcastDropzoneRemove {
        item_id: String,
    },
    RequestDropzoneItem {
        target_peer: PeerId,
        item_id: String,
    },
    SendDropzoneClipboard {
        text: String,
    },
    SendVoiceSignal {
        target_peer: Option<PeerId>,
        scope: ChatScope,
        call_id: u64,
        signal: VoiceSignalKind,
    },
    SendVoiceFrame {
        target_peer: Option<PeerId>,
        call_id: u64,
        seq: u32,
        pcm_i16_le: Vec<u8>,
    },
    SendRemoteControl {
        target_peer: PeerId,
        payload: RemoteControlPayload,
    },
    SendRemoteFrame {
        target_peer: PeerId,
        header: RemoteFrameHeader,
        payload: Vec<u8>,
    },
    SendRemoteInput {
        target_peer: PeerId,
        session_id: u64,
        seq: u32,
        events: Vec<RemoteInputEvent>,
    },
    FlushRemoteInput {
        target_peer: PeerId,
        session_id: u64,
    },
    SetAuthorizedRemoteSession(Option<(PeerId, u64)>),
    SetAuthorizedRemoteInput(Option<(PeerId, u64)>),
    SetAuthorizedVoiceCall(Option<(PeerId, u64)>),
    RediscoverPeers,
    ConnectStatic(SocketAddr),
    Shutdown,
}

#[derive(Clone)]
pub struct P2pHandle {
    cmd_tx: mpsc::Sender<NetCommand>,
    remote_in_flight: Arc<AtomicUsize>,
    peers: Arc<RwLock<HashMap<PeerId, ActivePeerSession>>>,
}

impl P2pHandle {
    pub async fn send_command(&self, cmd: NetCommand) -> Result<()> {
        self.cmd_tx
            .send(cmd)
            .await
            .map_err(|_| anyhow!("El motor P2P ya se ha detenido"))
    }

    pub fn try_send_command(
        &self,
        cmd: NetCommand,
    ) -> std::result::Result<(), Box<mpsc::error::TrySendError<NetCommand>>> {
        self.cmd_tx.try_send(cmd).map_err(Box::new)
    }

    pub fn remote_in_flight(&self) -> usize {
        self.remote_in_flight.load(Ordering::Relaxed)
    }

    /// RTT estimado de QUIC en milisegundos (no bloqueante; `0` si no hay lectura inmediata).
    pub fn peer_rtt_ms(&self, peer_id: &PeerId) -> u32 {
        self.peers
            .try_read()
            .ok()
            .and_then(|g| g.get(peer_id).map(|s| s.connection.rtt().as_millis()))
            .map(|ms| u32::try_from(ms).unwrap_or(u32::MAX))
            .unwrap_or(0)
    }
}

struct ActivePeerSession {
    info: ConnectedPeerInfo,
    outbound_tx: mpsc::Sender<WireEnvelope>,
    connection: Connection,
    established_at: Instant,
}

fn should_replace_existing_session(
    existing_alive: bool,
    existing_is_loopback: bool,
    existing_age: Duration,
    incoming_is_loopback: bool,
    local_id: PeerId,
    remote_id: PeerId,
    incoming_is_outbound: bool,
) -> bool {
    if !existing_alive {
        return true;
    }
    if existing_age >= Duration::from_secs(2) {
        return false;
    }
    if incoming_is_loopback && !existing_is_loopback {
        return true;
    }
    if existing_is_loopback && !incoming_is_loopback {
        return false;
    }
    if local_id < remote_id {
        incoming_is_outbound
    } else {
        !incoming_is_outbound
    }
}

#[derive(Default)]
struct PeerReplayWindow {
    seen_order: VecDeque<u64>,
    seen_set: HashSet<u64>,
}

impl PeerReplayWindow {
    fn check_and_insert(&mut self, msg_id: u64) -> bool {
        if msg_id == 0 {
            return false;
        }
        if self.seen_set.contains(&msg_id) {
            return false;
        }
        if self.seen_order.len() >= MAX_REPLAY_WINDOW_IDS
            && let Some(evicted) = self.seen_order.pop_front()
        {
            self.seen_set.remove(&evicted);
        }
        self.seen_order.push_back(msg_id);
        self.seen_set.insert(msg_id);
        true
    }
}

#[derive(Debug)]
struct DecryptRateLimiter {
    window_start: Instant,
    count: usize,
}

impl DecryptRateLimiter {
    fn new() -> Self {
        Self {
            window_start: Instant::now(),
            count: 0,
        }
    }

    fn allow_now(&mut self, now: Instant) -> bool {
        if now.duration_since(self.window_start) >= DECRYPT_RATE_WINDOW {
            self.window_start = now;
            self.count = 0;
        }
        if self.count >= MAX_DECRYPTS_PER_WINDOW {
            return false;
        }
        self.count += 1;
        true
    }
}

struct RemoteVideoSlotState {
    pending: std::collections::VecDeque<(RemoteFrameHeader, Vec<u8>)>,
    closed: bool,
}

#[derive(Clone)]
struct RemoteVideoSlot {
    inner: Arc<std::sync::Mutex<RemoteVideoSlotState>>,
    notify: Arc<tokio::sync::Notify>,
}

impl RemoteVideoSlot {
    fn new() -> Self {
        Self {
            inner: Arc::new(std::sync::Mutex::new(RemoteVideoSlotState {
                pending: std::collections::VecDeque::with_capacity(2),
                closed: false,
            })),
            notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    fn is_closed(&self) -> bool {
        self.inner.lock().map(|g| g.closed).unwrap_or(true)
    }

    fn same_slot(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    /// Inserta el frame más reciente descartando P-frames viejos sin enviar.
    /// Devuelve `(enqueued, dropped_count)` para mantener `remote_in_flight` exacto.
    fn push_latest(
        &self,
        header: RemoteFrameHeader,
        payload: Vec<u8>,
        is_kf: bool,
    ) -> (bool, usize) {
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return (false, 0),
        };
        if guard.closed {
            return (false, 0);
        }
        let mut dropped = 0usize;
        if is_kf {
            let before = guard.pending.len();
            guard
                .pending
                .retain(|(h, _)| (h.flags & crate::core::remote::REMOTE_FLAG_KEYFRAME) != 0);
            dropped = dropped.saturating_add(before.saturating_sub(guard.pending.len()));
            if guard.pending.len() >= 2 {
                guard.pending.pop_front();
                dropped = dropped.saturating_add(1);
            }
        } else {
            // Latest-frame-wins: reemplaza el último P-frame pendiente si aún no salió.
            if let Some(pos) = guard
                .pending
                .iter()
                .rposition(|(h, _)| (h.flags & crate::core::remote::REMOTE_FLAG_KEYFRAME) == 0)
            {
                guard.pending.remove(pos);
                dropped = dropped.saturating_add(1);
            }
            if guard.pending.len() >= 2 {
                guard.pending.pop_front();
                dropped = dropped.saturating_add(1);
            }
        }
        guard.pending.push_back((header, payload));
        drop(guard);
        self.notify.notify_one();
        (true, dropped)
    }

    async fn pop_wait(&self, timeout: Duration) -> Option<(RemoteFrameHeader, Vec<u8>)> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.notify.notified();
            {
                let mut guard = self.inner.lock().ok()?;
                if let Some(item) = guard.pending.pop_front() {
                    return Some(item);
                }
                if guard.closed {
                    return None;
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return None;
            }
        }
    }

    fn close_and_drain(&self) -> usize {
        if let Ok(mut guard) = self.inner.lock() {
            guard.closed = true;
            let n = guard.pending.len();
            guard.pending.clear();
            self.notify.notify_waiters();
            n
        } else {
            0
        }
    }
}

type RemoteVideoTx = RemoteVideoSlot;

const MAX_PENDING_INPUT_BATCHES: usize = 64;
const REMOTE_INPUT_MAX_QUEUE_AGE: Duration = Duration::from_millis(250);

struct RemoteInputQueued {
    raw: Vec<u8>,
    is_pure_move: bool,
    is_release_all: bool,
    enqueued_at: Instant,
}

struct RemoteInputSlotState {
    pending: std::collections::VecDeque<RemoteInputQueued>,
    closed: bool,
}

/// Canal prioritario por sesión para paquetes `LNRI` (`LNRCI`).
/// Coalesce `MouseMove` puros (latest-move-wins), descarta eventos caducados (>250 ms)
/// y nunca descarta `ReleaseAll`.
#[derive(Clone)]
struct RemoteInputSlot {
    inner: Arc<std::sync::Mutex<RemoteInputSlotState>>,
    notify: Arc<tokio::sync::Notify>,
}

impl RemoteInputSlot {
    fn new() -> Self {
        Self {
            inner: Arc::new(std::sync::Mutex::new(RemoteInputSlotState {
                pending: std::collections::VecDeque::with_capacity(8),
                closed: false,
            })),
            notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    fn is_closed(&self) -> bool {
        self.inner.lock().map(|g| g.closed).unwrap_or(true)
    }

    fn same_slot(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    fn push_packet(&self, raw: Vec<u8>, is_pure_move: bool, is_release_all: bool) -> bool {
        let now = Instant::now();
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        if guard.closed {
            return false;
        }
        guard.pending.retain(|item| {
            item.is_release_all
                || now.saturating_duration_since(item.enqueued_at) <= REMOTE_INPUT_MAX_QUEUE_AGE
        });
        if is_release_all {
            guard.pending.retain(|item| item.is_release_all);
        } else if is_pure_move
            && let Some(pos) = guard.pending.iter().rposition(|item| item.is_pure_move)
        {
            guard.pending[pos].raw = raw;
            guard.pending[pos].enqueued_at = now;
            self.notify.notify_one();
            return true;
        }
        if guard.pending.len() >= MAX_PENDING_INPUT_BATCHES {
            if is_pure_move {
                return false;
            }
            if let Some(pos) = guard.pending.iter().position(|item| item.is_pure_move) {
                guard.pending.remove(pos);
            }
        }
        guard.pending.push_back(RemoteInputQueued {
            raw,
            is_pure_move,
            is_release_all,
            enqueued_at: now,
        });
        drop(guard);
        self.notify.notify_one();
        true
    }

    async fn pop_wait(&self, timeout: Duration) -> Option<Vec<u8>> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.notify.notified();
            {
                let now = Instant::now();
                let mut guard = self.inner.lock().ok()?;
                while let Some(item) = guard.pending.pop_front() {
                    if item.is_release_all
                        || now.saturating_duration_since(item.enqueued_at)
                            <= REMOTE_INPUT_MAX_QUEUE_AGE
                    {
                        return Some(item.raw);
                    }
                }
                if guard.closed {
                    return None;
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return None;
            }
        }
    }

    fn flush_non_release(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.pending.retain(|item| item.is_release_all);
        }
    }

    fn close_and_drain(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.closed = true;
            guard.pending.clear();
            self.notify.notify_waiters();
        }
    }
}

pub(super) struct SharedState {
    identity: NodeIdentity,
    network_cfg: NetworkConfig,
    privacy_cfg: RwLock<PrivacyConfig>,
    transfers_cfg: RwLock<TransfersConfig>,
    downloads_dir: PathBuf,
    cert_blake3: [u8; 32],
    nickname: RwLock<String>,
    status: RwLock<PresenceStatus>,
    status_message: RwLock<String>,
    avatar_bytes: RwLock<Option<Vec<u8>>>,
    channel_keys: RwLock<HashMap<String, Option<[u8; 32]>>>,
    peer_channels: RwLock<HashMap<PeerId, HashSet<String>>>,
    peers: Arc<RwLock<HashMap<PeerId, ActivePeerSession>>>,
    known_peer_addrs: RwLock<HashMap<SocketAddr, PeerId>>,
    connecting_addrs: RwLock<HashSet<SocketAddr>>,
    outbound_transfers: RwLock<HashMap<u64, PendingOutboundTransfer>>,
    inbound_transfers: RwLock<HashMap<u64, PendingInboundTransfer>>,
    transfer_controls: RwLock<HashMap<u64, TransferControl>>,
    last_nudge_from: RwLock<HashMap<PeerId, Instant>>,
    replay_windows: RwLock<HashMap<PeerId, PeerReplayWindow>>,
    discovery_limiter: RwLock<DiscoveryRateLimiter>,
    uni_stream_sem: Arc<Semaphore>,
    authorized_remote_view: RwLock<Option<(PeerId, u64)>>,
    authorized_remote_input: RwLock<Option<(PeerId, u64)>>,
    authorized_voice_call: RwLock<Option<(PeerId, u64)>>,
    host_input_guard: RwLock<HostInputGuard<PeerId>>,
    voice_frame_limiter: RwLock<SlidingWindowLimiter<PeerId>>,
    voice_signal_limiter: RwLock<SlidingWindowLimiter<PeerId>>,
    remote_ctrl_limiter: RwLock<SlidingWindowLimiter<PeerId>>,
    clipboard_limiter: RwLock<SlidingWindowLimiter<PeerId>>,
    remote_in_flight: Arc<AtomicUsize>,
    remote_video_streams: RwLock<HashMap<(PeerId, u64), RemoteVideoTx>>,
    remote_input_streams: RwLock<HashMap<(PeerId, u64), RemoteInputSlot>>,
    event_tx: mpsc::Sender<NetEvent>,
}

impl SharedState {
    fn next_id(&self) -> u64 {
        loop {
            // 63 bits positivos no-cero para evitar desbordamientos de signo al
            // persistir en SQLite i64.
            let candidate = UnwrapErr(SysRng).next_u64() & ((1u64 << 63) - 1);
            if candidate != 0 {
                return candidate;
            }
        }
    }

    async fn emit(&self, ev: NetEvent) {
        let _ = self.event_tx.send(ev).await;
    }

    async fn build_hello(&self, tls_exporter: &[u8; 32]) -> crate::core::protocol::HandshakeHello {
        crate::core::protocol::HandshakeHello {
            peer_id: self.identity.peer_id(),
            ed25519_pubkey: self.identity.public_key_bytes(),
            tls_cert_blake3: self.cert_blake3,
            ed25519_signature: self.identity.sign_tls_binding(
                HandshakeRole::Client,
                &self.cert_blake3,
                tls_exporter,
            ),
            nickname: self.nickname.read().await.clone(),
            status: *self.status.read().await,
            status_message: self.status_message.read().await.clone(),
            listening_quic_port: self.network_cfg.quic_port,
            capabilities: CAP_ALL,
        }
    }

    async fn build_ack(
        &self,
        accepted: bool,
        reject_reason: Option<String>,
        tls_exporter: &[u8; 32],
    ) -> crate::core::protocol::HandshakeAck {
        crate::core::protocol::HandshakeAck {
            accepted,
            peer_id: self.identity.peer_id(),
            ed25519_pubkey: self.identity.public_key_bytes(),
            tls_cert_blake3: self.cert_blake3,
            ed25519_signature: self.identity.sign_tls_binding(
                HandshakeRole::Server,
                &self.cert_blake3,
                tls_exporter,
            ),
            nickname: self.nickname.read().await.clone(),
            status: *self.status.read().await,
            status_message: self.status_message.read().await.clone(),
            reject_reason,
        }
    }
}

pub struct P2pEngine;

impl P2pEngine {
    pub fn start(
        identity: NodeIdentity,
        initial_nickname: String,
        network_cfg: NetworkConfig,
        privacy_cfg: PrivacyConfig,
        transfers_cfg: TransfersConfig,
        downloads_dir: PathBuf,
        cli_connect_targets: Vec<SocketAddr>,
    ) -> Result<(P2pHandle, mpsc::Receiver<NetEvent>)> {
        let (server_cfg, client_cfg, cert_blake3) = build_quic_configs(
            &identity,
            network_cfg.heartbeat_interval_secs,
            network_cfg.peer_timeout_secs,
        )?;

        let bind_addr = SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::UNSPECIFIED,
            network_cfg.quic_port,
        ));
        let mut endpoint = Endpoint::server(server_cfg, bind_addr)
            .with_context(|| format!("No se pudo enlazar el endpoint QUIC en {bind_addr}"))?;
        endpoint.set_default_client_config(client_cfg);
        let actual_addr = endpoint.local_addr().unwrap_or(bind_addr);

        let (event_tx, event_rx) = mpsc::channel(512);
        let (cmd_tx, mut cmd_rx) = mpsc::channel(256);

        let mut initial_channels = HashMap::new();
        initial_channels.insert("#Main".to_string(), None);

        let state = Arc::new(SharedState {
            identity,
            network_cfg: network_cfg.clone(),
            privacy_cfg: RwLock::new(privacy_cfg),
            transfers_cfg: RwLock::new(transfers_cfg),
            downloads_dir,
            cert_blake3,
            nickname: RwLock::new(initial_nickname),
            status: RwLock::new(PresenceStatus::Available),
            status_message: RwLock::new(String::new()),
            avatar_bytes: RwLock::new(None),
            channel_keys: RwLock::new(initial_channels),
            peer_channels: RwLock::new(HashMap::new()),
            peers: Arc::new(RwLock::new(HashMap::new())),
            known_peer_addrs: RwLock::new(HashMap::new()),
            connecting_addrs: RwLock::new(HashSet::new()),
            outbound_transfers: RwLock::new(HashMap::new()),
            inbound_transfers: RwLock::new(HashMap::new()),
            transfer_controls: RwLock::new(HashMap::new()),
            last_nudge_from: RwLock::new(HashMap::new()),
            replay_windows: RwLock::new(HashMap::new()),
            discovery_limiter: RwLock::new(DiscoveryRateLimiter::new()),
            uni_stream_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_UNI_STREAMS_GLOBAL)),
            authorized_remote_view: RwLock::new(None),
            authorized_remote_input: RwLock::new(None),
            authorized_voice_call: RwLock::new(None),
            host_input_guard: RwLock::new(HostInputGuard::new()),
            voice_frame_limiter: RwLock::new(SlidingWindowLimiter::new(
                Duration::from_secs(1),
                100,
                128,
            )),
            voice_signal_limiter: RwLock::new(SlidingWindowLimiter::new(
                Duration::from_secs(1),
                12,
                128,
            )),
            remote_ctrl_limiter: RwLock::new(SlidingWindowLimiter::new(
                Duration::from_secs(1),
                30,
                128,
            )),
            clipboard_limiter: RwLock::new(SlidingWindowLimiter::new(
                Duration::from_secs(1),
                8,
                128,
            )),
            remote_in_flight: Arc::new(AtomicUsize::new(0)),
            remote_video_streams: RwLock::new(HashMap::new()),
            remote_input_streams: RwLock::new(HashMap::new()),
            event_tx,
        });

        let handle = P2pHandle {
            cmd_tx: cmd_tx.clone(),
            remote_in_flight: state.remote_in_flight.clone(),
            peers: state.peers.clone(),
        };

        tokio::spawn(async move {
            state
                .emit(NetEvent::Listening {
                    bind_addr: actual_addr,
                })
                .await;

            let accept_endpoint = endpoint.clone();
            let accept_state = state.clone();
            let inbound_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_INBOUND_HANDSHAKES));
            tokio::spawn(async move {
                while let Some(incoming) = accept_endpoint.accept().await {
                    let Ok(permit) = inbound_sem.clone().try_acquire_owned() else {
                        debug!("Límite de handshakes concurrentes alcanzado; rechazando conexión");
                        incoming.refuse();
                        continue;
                    };
                    let st = accept_state.clone();
                    tokio::spawn(async move {
                        let res = tokio::time::timeout(HANDSHAKE_TIMEOUT, async move {
                            let conn = incoming.await.context("Error aceptando conexión QUIC")?;
                            Ok::<Connection, anyhow::Error>(conn)
                        })
                        .await;
                        match res {
                            Ok(Ok(conn)) => {
                                let hs_res = handle_inbound_connection_with_timeout(
                                    st.clone(),
                                    conn.clone(),
                                    HANDSHAKE_TIMEOUT,
                                )
                                .await;
                                drop(permit);
                                match hs_res {
                                    Ok((send, recv, info)) => {
                                        if let Err(err) =
                                            run_peer_session(st, conn, send, recv, info, false)
                                                .await
                                        {
                                            debug!(error = %err, "Sesión entrante cerrada");
                                        }
                                    }
                                    Err(err) => {
                                        debug!(
                                            error = %err,
                                            "Handshake entrante rechazado/cerrado"
                                        );
                                    }
                                }
                            }
                            Ok(Err(err)) => {
                                drop(permit);
                                debug!(error = %err, "Error aceptando conexión QUIC");
                            }
                            Err(_) => {
                                drop(permit);
                                debug!("Timeout aceptando conexión TLS/QUIC entrante");
                            }
                        }
                    });
                }
            });

            let (beacon_tx, beacon_rx) = mpsc::channel::<()>(8);
            let udp_state = state.clone();
            let udp_endpoint = endpoint.clone();
            tokio::spawn(async move {
                if let Err(err) =
                    run_udp_discovery(udp_state.clone(), udp_endpoint, beacon_rx).await
                {
                    warn!(error = %err, "Descubrimiento UDP detenido");
                    udp_state
                        .emit(NetEvent::DiscoveryWarning(format!(
                            "Descubrimiento UDP desactivado: {err}"
                        )))
                        .await;
                }
            });

            let mdns_daemon = start_mdns_discovery(state.clone(), endpoint.clone());

            let mut static_targets = cli_connect_targets;
            for raw in &network_cfg.static_peers {
                if let Ok(addr) = raw.parse::<SocketAddr>() {
                    static_targets.push(addr);
                }
            }
            for addr in &static_targets {
                let st = state.clone();
                let ep = endpoint.clone();
                let target = *addr;
                tokio::spawn(async move {
                    try_connect_peer(st, ep, target, None).await;
                });
            }

            let mut static_tick = interval(Duration::from_secs(10));
            static_tick.tick().await;

            loop {
                tokio::select! {
                    _ = static_tick.tick() => {
                        for addr in &static_targets {
                            let st = state.clone();
                            let ep = endpoint.clone();
                            let target = *addr;
                            tokio::spawn(async move {
                                try_connect_peer(st, ep, target, None).await;
                            });
                        }
                    }
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            NetCommand::JoinChannel { channel, password } => {
                                let derived_key = match password {
                                    Some(pw) => {
                                        let ch_clone = channel.clone();
                                        match tokio::task::spawn_blocking(move || {
                                            derive_channel_key_for_channel(&ch_clone, &pw)
                                        })
                                        .await
                                        {
                                            Ok(Ok(key)) => Some(key),
                                            Ok(Err(err)) => {
                                                warn!(
                                                    error = %err,
                                                    channel = %channel,
                                                    "Error derivando clave Argon2 del canal"
                                                );
                                                continue;
                                            }
                                            Err(err) => {
                                                warn!(
                                                    error = %err,
                                                    channel = %channel,
                                                    "Error ejecutando tarea KDF del canal"
                                                );
                                                continue;
                                            }
                                        }
                                    }
                                    None => None,
                                };
                                state
                                    .channel_keys
                                    .write()
                                    .await
                                    .insert(channel.clone(), derived_key);
                                let upd = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::ChannelMembershipUpdate {
                                        channel,
                                        joined: true,
                                    },
                                };
                                broadcast_envelope(&state, upd).await;
                            }
                            NetCommand::LeaveChannel(channel) => {
                                if channel != "#Main" {
                                    state.channel_keys.write().await.remove(&channel);
                                    let upd = WireEnvelope {
                                        protocol_version: PROTOCOL_VERSION,
                                        msg_id: state.next_id(),
                                        timestamp_unix_ms: now_unix_ms(),
                                        payload: WirePayload::ChannelMembershipUpdate {
                                            channel,
                                            joined: false,
                                        },
                                    };
                                    broadcast_envelope(&state, upd).await;
                                }
                            }
                            NetCommand::SendChannelMessage {
                                channel,
                                text,
                                reply_to_msg_id,
                                client_msg_id,
                            } => {
                                let key_opt = state
                                    .channel_keys
                                    .read()
                                    .await
                                    .get(&channel)
                                    .cloned()
                                    .flatten();

                                let msg_id = client_msg_id.unwrap_or_else(|| state.next_id());
                                let local_peer = state.identity.peer_id();
                                let body = match key_opt {
                                    Some(key) => match encrypt_channel_message_with_key(
                                        &key,
                                        &channel,
                                        &local_peer,
                                        msg_id,
                                        &text,
                                    ) {
                                        Ok(enc) => enc,
                                        Err(err) => {
                                            warn!(error = %err, "Error cifrando canal");
                                            continue;
                                        }
                                    },
                                    None => ChannelBody::PlainText(text),
                                };

                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id,
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::ChannelMessage {
                                        channel: channel.clone(),
                                        body,
                                        reply_to_msg_id,
                                    },
                                };
                                broadcast_to_channel_members(&state, &channel, env).await;
                            }
                            NetCommand::SendPrivateMessage {
                                target_peer,
                                text,
                                reply_to_msg_id,
                                client_msg_id,
                            } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: client_msg_id.unwrap_or_else(|| state.next_id()),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::PrivateMessage {
                                        group_id: None,
                                        text,
                                        reply_to_msg_id,
                                    },
                                };
                                send_to_peer(&state, target_peer, env).await;
                            }
                            NetCommand::EditMessage {
                                scope,
                                target_peer,
                                target_msg_id,
                                new_text,
                            } => {
                                if let Some(ch) = protected_channel_name(&state, &scope).await {
                                    emit_protected_plaintext_blocked(&state, &ch, "editar mensajes")
                                        .await;
                                    continue;
                                }
                                let scope_clone = scope.clone();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::EditMessage {
                                        scope,
                                        target_msg_id,
                                        new_text,
                                    },
                                };
                                dispatch_scoped(&state, target_peer, &scope_clone, env).await;
                            }
                            NetCommand::DeleteMessage {
                                scope,
                                target_peer,
                                target_msg_id,
                            } => {
                                if let Some(ch) = protected_channel_name(&state, &scope).await {
                                    emit_protected_plaintext_blocked(
                                        &state,
                                        &ch,
                                        "borrar mensajes",
                                    )
                                    .await;
                                    continue;
                                }
                                let scope_clone = scope.clone();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::DeleteMessage {
                                        scope,
                                        target_msg_id,
                                    },
                                };
                                dispatch_scoped(&state, target_peer, &scope_clone, env).await;
                            }
                            NetCommand::SetChannelTopic { channel, topic } => {
                                let scope = ChatScope::Channel(channel.clone());
                                if let Some(ch) = protected_channel_name(&state, &scope).await {
                                    emit_protected_plaintext_blocked(
                                        &state,
                                        &ch,
                                        "cambiar el tema",
                                    )
                                    .await;
                                    continue;
                                }
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::ChannelTopic {
                                        channel: channel.clone(),
                                        topic,
                                    },
                                };
                                broadcast_to_channel_members(&state, &channel, env).await;
                            }
                            NetCommand::SendNudge { target_peer, scope } => {
                                if let Some(ch) = protected_channel_name(&state, &scope).await {
                                    emit_protected_plaintext_blocked(
                                        &state,
                                        &ch,
                                        "enviar zumbidos",
                                    )
                                    .await;
                                    continue;
                                }
                                let scope_clone = scope.clone();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::Nudge { scope },
                                };
                                dispatch_scoped(&state, target_peer, &scope_clone, env).await;
                            }
                            NetCommand::SendMassMessage { text, urgent_popup } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::MassMessage { text, urgent_popup },
                                };
                                broadcast_envelope(&state, env).await;
                            }
                            NetCommand::SendTyping { target_peer, scope, is_typing } => {
                                if protected_channel_name(&state, &scope).await.is_some() {
                                    continue;
                                }
                                let scope_clone = scope.clone();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::TypingIndicator { scope, is_typing },
                                };
                                dispatch_scoped(&state, target_peer, &scope_clone, env).await;
                            }
                            NetCommand::OfferFiles { target_peer, scope, paths } => {
                                let st = state.clone();
                                tokio::spawn(async move {
                                    if let Err(err) = initiate_file_offer(
                                        st.clone(),
                                        target_peer,
                                        scope,
                                        paths,
                                    )
                                    .await
                                    {
                                        warn!(error = %err, "Error ofreciendo archivos");
                                        st.emit(NetEvent::FileTransferFailed {
                                            transfer_id: 0,
                                            reason: err.to_string(),
                                        }).await;
                                    }
                                });
                            }
                            NetCommand::RespondFileOffer { transfer_id, accept, reject_reason } => {
                                let handled = handle_file_offer_response(
                                    &state,
                                    transfer_id,
                                    accept,
                                    reject_reason,
                                )
                                .await;
                                info!(
                                    transfer_id,
                                    accept,
                                    handled,
                                    "Comando RespondFileOffer procesado"
                                );
                            }
                            NetCommand::PauseTransfer { transfer_id, paused } => {
                                if let Some(ctrl) =
                                    state.transfer_controls.read().await.get(&transfer_id)
                                {
                                    ctrl.set_paused(paused);
                                    info!(transfer_id, paused, "Estado de pausa de transferencia actualizado");
                                } else {
                                    warn!(transfer_id, paused, "PauseTransfer sobre transferencia inexistente o finalizada");
                                }
                            }
                            NetCommand::CancelTransfer { transfer_id } => {
                                if let Some(ctrl) =
                                    state.transfer_controls.read().await.get(&transfer_id)
                                {
                                    ctrl.cancel();
                                    info!(transfer_id, "Transferencia cancelada por comando");
                                } else {
                                    warn!(transfer_id, "CancelTransfer sobre transferencia inexistente o finalizada");
                                }
                            }
                            NetCommand::UpdatePresence { nickname, status, status_message } => {
                                *state.nickname.write().await = nickname.clone();
                                *state.status.write().await = status;
                                *state.status_message.write().await = status_message.clone();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::PresenceUpdate {
                                        nickname,
                                        status,
                                        status_message,
                                    },
                                };
                                broadcast_envelope(&state, env).await;
                            }
                            NetCommand::UpdateAvatar(bytes_opt) => {
                                let clamped = bytes_opt.filter(|b| b.len() <= 2 * 1024 * 1024);
                                *state.avatar_bytes.write().await = clamped.clone();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::AvatarUpdate {
                                        image_bytes: clamped.unwrap_or_default(),
                                    },
                                };
                                broadcast_envelope(&state, env).await;
                            }
                            NetCommand::UpdateRuntimeConfig {
                                privacy,
                                transfers,
                                static_peers,
                            } => {
                                let blocked_set: HashSet<String> = privacy
                                    .blocked_peer_ids
                                    .iter()
                                    .map(|s| s.to_ascii_lowercase())
                                    .collect();
                                let trusted_set: HashSet<String> = privacy
                                    .trusted_peers
                                    .iter()
                                    .map(|t| t.peer_id.to_ascii_lowercase())
                                    .collect();
                                let mut to_disconnect: Vec<(PeerId, Connection, Vec<String>)> =
                                    Vec::new();
                                {
                                    let mut peers = state.peers.write().await;
                                    let blocked_ids: Vec<PeerId> = peers
                                        .keys()
                                        .filter(|pid| {
                                            blocked_set
                                                .contains(&pid.to_string().to_ascii_lowercase())
                                        })
                                        .copied()
                                        .collect();
                                    for pid in blocked_ids {
                                        if let Some(sess) = peers.remove(&pid) {
                                            to_disconnect.push((
                                                pid,
                                                sess.connection,
                                                Vec::new(),
                                            ));
                                        }
                                    }
                                    for (pid, sess) in peers.iter_mut() {
                                        if sess.info.trust == TofuDecision::VerifiedPinned
                                            && !trusted_set
                                                .contains(&pid.to_string().to_ascii_lowercase())
                                        {
                                            sess.info.trust = TofuDecision::FirstUseUnpinned;
                                        }
                                    }
                                }
                                *state.privacy_cfg.write().await = privacy;
                                *state.transfers_cfg.write().await = transfers;
                                for (pid, conn, channels) in to_disconnect {
                                    conn.close(0u32.into(), b"blocked");
                                    state
                                        .emit(NetEvent::PeerDisconnected {
                                            peer_id: pid,
                                            reason: "Contacto bloqueado".to_string(),
                                            channels,
                                        })
                                        .await;
                                }
                                static_targets = static_peers;
                                for addr in &static_targets {
                                    let st = state.clone();
                                    let ep = endpoint.clone();
                                    let target = *addr;
                                    tokio::spawn(async move {
                                        try_connect_peer(st, ep, target, None).await;
                                    });
                                }
                            }
                            NetCommand::RediscoverPeers => {
                                let _ = beacon_tx.try_send(());
                                for addr in &static_targets {
                                    let st = state.clone();
                                    let ep = endpoint.clone();
                                    let target = *addr;
                                    tokio::spawn(async move {
                                        try_connect_peer(st, ep, target, None).await;
                                    });
                                }
                            }
                            NetCommand::ToggleReaction {
                                scope,
                                target_peer,
                                target_sender_peer_id,
                                target_msg_id,
                                emoji,
                            } => {
                                if let Some(ch) = protected_channel_name(&state, &scope).await {
                                    emit_protected_plaintext_blocked(
                                        &state,
                                        &ch,
                                        "enviar reacciones",
                                    )
                                    .await;
                                    continue;
                                }
                                let scope_clone = scope.clone();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::ReactionToggle {
                                        scope,
                                        target_sender_peer_id,
                                        target_msg_id,
                                        emoji,
                                    },
                                };
                                dispatch_scoped(&state, target_peer, &scope_clone, env).await;
                            }
                            NetCommand::PinMessage {
                                scope,
                                target_peer,
                                target_sender_peer_id,
                                target_msg_id,
                                pinned,
                            } => {
                                if let Some(ch) = protected_channel_name(&state, &scope).await {
                                    emit_protected_plaintext_blocked(
                                        &state,
                                        &ch,
                                        "fijar mensajes",
                                    )
                                    .await;
                                    continue;
                                }
                                let scope_clone = scope.clone();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::PinMessage {
                                        scope,
                                        target_sender_peer_id,
                                        target_msg_id,
                                        pinned,
                                    },
                                };
                                dispatch_scoped(&state, target_peer, &scope_clone, env).await;
                            }
                            NetCommand::CreatePoll {
                                scope,
                                target_peer,
                                poll_id,
                                question,
                                options,
                                allow_multiple,
                                wire_msg_id,
                            } => {
                                if let Some(ch) = protected_channel_name(&state, &scope).await {
                                    emit_protected_plaintext_blocked(
                                        &state,
                                        &ch,
                                        "crear encuestas",
                                    )
                                    .await;
                                    continue;
                                }
                                let scope_clone = scope.clone();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::PollCreate {
                                        scope,
                                        poll_id,
                                        question,
                                        options,
                                        allow_multiple,
                                        wire_msg_id,
                                    },
                                };
                                dispatch_scoped(&state, target_peer, &scope_clone, env).await;
                            }
                            NetCommand::VotePoll {
                                scope,
                                target_peer,
                                poll_id,
                                option_index,
                            } => {
                                if let Some(ch) = protected_channel_name(&state, &scope).await {
                                    emit_protected_plaintext_blocked(
                                        &state,
                                        &ch,
                                        "votar en encuestas",
                                    )
                                    .await;
                                    continue;
                                }
                                let scope_clone = scope.clone();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::PollVote {
                                        scope,
                                        poll_id,
                                        option_index,
                                    },
                                };
                                dispatch_scoped(&state, target_peer, &scope_clone, env).await;
                            }
                            NetCommand::BroadcastDropzoneOffer {
                                item_id,
                                name,
                                size_bytes,
                                blake3_hash,
                                is_clipboard,
                            } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::DropzoneOffer {
                                        item_id,
                                        name,
                                        size_bytes,
                                        blake3_hash,
                                        is_clipboard,
                                    },
                                };
                                broadcast_envelope(&state, env).await;
                            }
                            NetCommand::BroadcastDropzoneRemove { item_id } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::DropzoneRemove { item_id },
                                };
                                broadcast_envelope(&state, env).await;
                            }
                            NetCommand::RequestDropzoneItem { target_peer, item_id } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::DropzoneRequest { item_id },
                                };
                                send_to_peer(&state, target_peer, env).await;
                            }
                            NetCommand::SendDropzoneClipboard { text } => {
                                if text.len() > MAX_CLIPBOARD_SYNC_BYTES {
                                    warn!(
                                        text_bytes = text.len(),
                                        max = MAX_CLIPBOARD_SYNC_BYTES,
                                        "Portapapeles compartido descartado por superar el límite"
                                    );
                                    continue;
                                }
                                let text_bytes = text.len();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::DropzoneClipboard { text },
                                };
                                let trusted_senders: Vec<mpsc::Sender<WireEnvelope>> = {
                                    let guard = state.peers.read().await;
                                    guard
                                        .values()
                                        .filter(|p| {
                                            matches!(p.info.trust, TofuDecision::VerifiedPinned)
                                        })
                                        .map(|p| p.outbound_tx.clone())
                                        .collect()
                                };
                                info!(
                                    text_bytes,
                                    trusted_count = trusted_senders.len(),
                                    "Enviando portapapeles de texto compartido a contactos de confianza"
                                );
                                for tx in trusted_senders {
                                    try_send_envelope(&tx, env.clone(), "DropzoneClipboard");
                                }
                            }
                            NetCommand::SendVoiceSignal {
                                target_peer,
                                scope,
                                call_id,
                                signal,
                            } => {
                                let scope_clone = scope.clone();
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::VoiceSignal {
                                        scope,
                                        call_id,
                                        signal,
                                    },
                                };
                                dispatch_scoped(&state, target_peer, &scope_clone, env).await;
                            }
                            NetCommand::SendRemoteControl {
                                target_peer,
                                payload,
                            } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::RemoteControl { payload },
                                };
                                dispatch_scoped(&state, Some(target_peer), &ChatScope::Private, env)
                                    .await;
                            }
                            NetCommand::SendRemoteFrame {
                                target_peer,
                                header,
                                payload,
                            } => {
                                if payload.len() > MAX_REMOTE_FRAME_BYTES {
                                    warn!(
                                        peer = %target_peer.short_hex(),
                                        bytes = payload.len(),
                                        max = MAX_REMOTE_FRAME_BYTES,
                                        seq = header.seq,
                                        "Frame remoto descartado por superar límite máximo"
                                    );
                                } else {
                                    let is_kf = (header.flags
                                        & crate::core::remote::REMOTE_FLAG_KEYFRAME)
                                        != 0;
                                    let key = (target_peer, header.session_id);
                                    let existing_tx = state
                                        .remote_video_streams
                                        .read()
                                        .await
                                        .get(&key)
                                        .cloned();
                                    let tx_opt = match existing_tx {
                                        Some(tx) if !tx.is_closed() => Some(tx),
                                        _ => {
                                            let conn_opt = state
                                                .peers
                                                .read()
                                                .await
                                                .get(&target_peer)
                                                .map(|s| s.connection.clone());
                                            if let Some(conn) = conn_opt {
                                                let slot = RemoteVideoSlot::new();
                                                let slot_reg = slot.clone();
                                                let slot_w = slot.clone();
                                                let st_w = state.clone();
                                                let inflight = state.remote_in_flight.clone();
                                                state
                                                    .remote_video_streams
                                                    .write()
                                                    .await
                                                    .insert(key, slot.clone());
                                                tokio::spawn(async move {
                                                    let open_res = tokio::time::timeout(
                                                        Duration::from_millis(400),
                                                        conn.open_uni(),
                                                    )
                                                    .await;
                                                    if let Ok(Ok(mut send)) = open_res {
                                                        while let Some((hdr, body)) = slot_w
                                                            .pop_wait(Duration::from_secs(5))
                                                            .await
                                                        {
                                                            let raw_hdr = hdr.encode_full();
                                                            let wr = tokio::time::timeout(
                                                                Duration::from_millis(250),
                                                                async {
                                                                    send.write_all(&raw_hdr)
                                                                        .await?;
                                                                    send.write_all(&body).await?;
                                                                    Ok::<(), anyhow::Error>(())
                                                                },
                                                            )
                                                            .await;
                                                            inflight.fetch_sub(
                                                                1,
                                                                Ordering::Relaxed,
                                                            );
                                                            match wr {
                                                                Ok(Ok(())) => {}
                                                                Ok(Err(e)) => {
                                                                    let _ = send.reset(0u32.into());
                                                                    warn!(
                                                                        peer = %target_peer
                                                                            .short_hex(),
                                                                        seq = hdr.seq,
                                                                        error = %e,
                                                                        "Fallo stream vídeo QUIC"
                                                                    );
                                                                    break;
                                                                }
                                                                Err(_) => {
                                                                    let _ = send.reset(0u32.into());
                                                                    warn!(
                                                                        peer = %target_peer
                                                                            .short_hex(),
                                                                        seq = hdr.seq,
                                                                        "Timeout stream vídeo QUIC"
                                                                    );
                                                                    break;
                                                                }
                                                            }
                                                        }
                                                        let _ = send.finish();
                                                    } else {
                                                        warn!(
                                                            peer = %target_peer.short_hex(),
                                                            "No se pudo abrir stream vídeo QUIC"
                                                        );
                                                    }
                                                    let drained = slot_w.close_and_drain();
                                                    if drained > 0 {
                                                        inflight.fetch_sub(
                                                            drained,
                                                            Ordering::Relaxed,
                                                        );
                                                    }
                                                    let mut map =
                                                        st_w.remote_video_streams.write().await;
                                                    if map
                                                        .get(&key)
                                                        .is_some_and(|c| c.same_slot(&slot_reg))
                                                    {
                                                        map.remove(&key);
                                                    }
                                                });
                                                Some(slot)
                                            } else {
                                                None
                                            }
                                        }
                                    };
                                    if let Some(slot) = tx_opt {
                                        let (enqueued, dropped) =
                                            slot.push_latest(header, payload, is_kf);
                                        if enqueued {
                                            state.remote_in_flight.fetch_add(1, Ordering::Relaxed);
                                        }
                                        if dropped > 0 {
                                            state
                                                .remote_in_flight
                                                .fetch_sub(dropped, Ordering::Relaxed);
                                        }
                                    }
                                }
                            }
                            NetCommand::SendVoiceFrame {
                                target_peer,
                                call_id,
                                seq,
                                pcm_i16_le,
                            } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::VoiceFrame {
                                        call_id,
                                        seq,
                                        pcm_i16_le,
                                    },
                                };
                                match target_peer {
                                    Some(p) => {
                                        let tx_opt = {
                                            let guard = state.peers.read().await;
                                            guard.get(&p).map(|s| s.outbound_tx.clone())
                                        };
                                        if let Some(tx) = tx_opt {
                                            let _ = tx.try_send(env);
                                        }
                                    }
                                    None => {
                                        let senders: Vec<mpsc::Sender<WireEnvelope>> = {
                                            let guard = state.peers.read().await;
                                            guard
                                                .values()
                                                .map(|s| s.outbound_tx.clone())
                                                .collect()
                                        };
                                        for tx in senders {
                                            let _ = tx.try_send(env.clone());
                                        }
                                    }
                                }
                            }
                            NetCommand::SendRemoteInput {
                                target_peer,
                                session_id,
                                seq,
                                events,
                            } => {
                                let is_pure_move = events
                                    .iter()
                                    .all(|e| matches!(e, RemoteInputEvent::MouseMove { .. }));
                                let is_release_all = events
                                    .iter()
                                    .any(|e| matches!(e, RemoteInputEvent::ReleaseAll));
                                let pkt = RemoteInputPacket {
                                    session_id,
                                    seq,
                                    sent_ms: now_unix_ms(),
                                    events,
                                };
                                match encode_remote_input_packet(&pkt) {
                                    Ok(raw) => {
                                        let key = (target_peer, session_id);
                                        let existing = state
                                            .remote_input_streams
                                            .read()
                                            .await
                                            .get(&key)
                                            .cloned();
                                        let slot_opt = match existing {
                                            Some(tx) if !tx.is_closed() => Some(tx),
                                            _ => {
                                                let conn_opt = state
                                                    .peers
                                                    .read()
                                                    .await
                                                    .get(&target_peer)
                                                    .map(|s| s.connection.clone());
                                                if let Some(conn) = conn_opt {
                                                    let slot = RemoteInputSlot::new();
                                                    let slot_reg = slot.clone();
                                                    let slot_w = slot.clone();
                                                    let st_w = state.clone();
                                                    state
                                                        .remote_input_streams
                                                        .write()
                                                        .await
                                                        .insert(key, slot.clone());
                                                    tokio::spawn(async move {
                                                        let open_res = tokio::time::timeout(
                                                            Duration::from_millis(400),
                                                            conn.open_uni(),
                                                        )
                                                        .await;
                                                        if let Ok(Ok(mut send)) = open_res {
                                                            debug!(
                                                                peer = %target_peer.short_hex(),
                                                                session_id,
                                                                tag = REMOTE_INPUT_STREAM_TAG,
                                                                "Stream QUIC dedicado de entrada remota abierto"
                                                            );
                                                            while let Some(body) = slot_w
                                                                .pop_wait(Duration::from_secs(10))
                                                                .await
                                                            {
                                                                let wr = tokio::time::timeout(
                                                                    Duration::from_millis(250),
                                                                    send.write_all(&body),
                                                                )
                                                                .await;
                                                                match wr {
                                                                    Ok(Ok(())) => {}
                                                                    Ok(Err(e)) => {
                                                                        let _ = send
                                                                            .reset(0u32.into());
                                                                        warn!(
                                                                            peer = %target_peer.short_hex(),
                                                                            tag = REMOTE_INPUT_STREAM_TAG,
                                                                            error = %e,
                                                                            "Fallo stream entrada remota QUIC"
                                                                        );
                                                                        break;
                                                                    }
                                                                    Err(_) => {
                                                                        let _ = send
                                                                            .reset(0u32.into());
                                                                        warn!(
                                                                            peer = %target_peer.short_hex(),
                                                                            tag = REMOTE_INPUT_STREAM_TAG,
                                                                            "Timeout stream entrada remota QUIC"
                                                                        );
                                                                        break;
                                                                    }
                                                                }
                                                            }
                                                            let _ = send.finish();
                                                        } else {
                                                            warn!(
                                                                peer = %target_peer.short_hex(),
                                                                tag = REMOTE_INPUT_STREAM_TAG,
                                                                "No se pudo abrir stream entrada remota QUIC"
                                                            );
                                                        }
                                                        slot_w.close_and_drain();
                                                        let mut map = st_w
                                                            .remote_input_streams
                                                            .write()
                                                            .await;
                                                        if map
                                                            .get(&key)
                                                            .is_some_and(|c| c.same_slot(&slot_reg))
                                                        {
                                                            map.remove(&key);
                                                        }
                                                    });
                                                    Some(slot)
                                                } else {
                                                    None
                                                }
                                            }
                                        };
                                        if let Some(slot) = slot_opt {
                                            let _ =
                                                slot.push_packet(raw, is_pure_move, is_release_all);
                                        }
                                    }
                                    Err(err) => {
                                        warn!(
                                            peer = %target_peer.short_hex(),
                                            seq,
                                            error = err,
                                            "Paquete de entrada remota inválido descartado"
                                        );
                                    }
                                }
                            }
                            NetCommand::FlushRemoteInput {
                                target_peer,
                                session_id,
                            } => {
                                let key = (target_peer, session_id);
                                if let Some(slot) =
                                    state.remote_input_streams.read().await.get(&key).cloned()
                                {
                                    slot.flush_non_release();
                                }
                            }
                            NetCommand::SetAuthorizedRemoteSession(session) => {
                                *state.authorized_remote_view.write().await = session;
                            }
                            NetCommand::SetAuthorizedRemoteInput(session) => {
                                *state.authorized_remote_input.write().await = session;
                                state.host_input_guard.write().await.bind_session(session);
                                if session.is_none() {
                                    let mut map = state.remote_input_streams.write().await;
                                    for slot in map.values() {
                                        slot.close_and_drain();
                                    }
                                    map.clear();
                                }
                            }
                            NetCommand::SetAuthorizedVoiceCall(session) => {
                                *state.authorized_voice_call.write().await = session;
                            }
                            NetCommand::ConnectStatic(addr) => {
                                if !static_targets.contains(&addr) {
                                    static_targets.push(addr);
                                }
                                let st = state.clone();
                                let ep = endpoint.clone();
                                tokio::spawn(async move {
                                    try_connect_peer(st, ep, addr, None).await;
                                });
                            }
                            NetCommand::Shutdown => {
                                info!("Deteniendo motor P2P LanEco");
                                break;
                            }
                        }
                    }
                    else => break,
                }
            }

            if let Some(daemon) = mdns_daemon {
                let _ = daemon.shutdown();
            }
            endpoint.close(0u32.into(), b"shutdown");
        });

        Ok((handle, event_rx))
    }
}

fn is_main_channel(ch: &str) -> bool {
    ch.eq_ignore_ascii_case("#Main")
}

async fn protected_channel_name(state: &SharedState, scope: &ChatScope) -> Option<String> {
    match scope {
        ChatScope::Channel(ch) | ChatScope::Group(ch) if !is_main_channel(ch) => {
            if matches!(state.channel_keys.read().await.get(ch), Some(Some(_))) {
                Some(ch.clone())
            } else {
                None
            }
        }
        _ => None,
    }
}

async fn emit_protected_plaintext_blocked(state: &SharedState, channel: &str, action_label: &str) {
    state
        .emit(NetEvent::ChannelSecurityWarning {
            channel: channel.to_string(),
            message: format!(
                "Bloqueado '{action_label}' en {channel}: este canal tiene contraseña y \
                 esa acción no está cifrada hasta el protocolo v3."
            ),
        })
        .await;
}

fn try_send_envelope(tx: &mpsc::Sender<WireEnvelope>, env: WireEnvelope, ctx: &str) {
    if let Err(mpsc::error::TrySendError::Full(_)) = tx.try_send(env) {
        warn!(
            context = ctx,
            "Cola saliente del par saturada; frame descartado sin bloquear el motor P2P"
        );
    }
}

async fn dispatch_scoped(
    state: &SharedState,
    target_peer: Option<PeerId>,
    scope: &ChatScope,
    env: WireEnvelope,
) {
    match (target_peer, scope) {
        (Some(p), _) => send_to_peer(state, p, env).await,
        (None, ChatScope::Channel(ch)) | (None, ChatScope::Group(ch)) => {
            broadcast_to_channel_members(state, ch, env).await;
        }
        (None, ChatScope::Private) => broadcast_envelope(state, env).await,
    }
}

async fn broadcast_envelope(state: &SharedState, env: WireEnvelope) {
    let senders: Vec<mpsc::Sender<WireEnvelope>> = {
        let guard = state.peers.read().await;
        guard.values().map(|p| p.outbound_tx.clone()).collect()
    };
    for tx in senders {
        try_send_envelope(&tx, env.clone(), "broadcast_envelope");
    }
}

async fn broadcast_to_channel_members(state: &SharedState, channel: &str, env: WireEnvelope) {
    if channel == "#Main" {
        broadcast_envelope(state, env).await;
        return;
    }
    let senders: Vec<mpsc::Sender<WireEnvelope>> = {
        let peers = state.peers.read().await;
        let peer_ch = state.peer_channels.read().await;
        peers
            .iter()
            .filter(|(pid, _)| peer_ch.get(pid).is_some_and(|set| set.contains(channel)))
            .map(|(_, s)| s.outbound_tx.clone())
            .collect()
    };
    for tx in senders {
        try_send_envelope(&tx, env.clone(), "broadcast_channel");
    }
}

pub(super) async fn send_to_peer(state: &SharedState, target: PeerId, env: WireEnvelope) {
    let tx_opt = {
        let guard = state.peers.read().await;
        guard.get(&target).map(|p| p.outbound_tx.clone())
    };
    if let Some(tx) = tx_opt {
        try_send_envelope(&tx, env, "send_to_peer");
    }
}

pub(super) async fn try_connect_peer(
    state: Arc<SharedState>,
    endpoint: Endpoint,
    target: SocketAddr,
    claimed_peer_id: Option<PeerId>,
) {
    {
        let peers = state.peers.read().await;
        if peers
            .values()
            .any(|p| p.info.remote_addr == target && p.connection.close_reason().is_none())
        {
            return;
        }
        if let Some(pid) = claimed_peer_id
            && let Some(existing) = peers.get(&pid)
            && existing.connection.close_reason().is_none()
        {
            return;
        }
        if let Some(&known_pid) = state.known_peer_addrs.read().await.get(&target) {
            if known_pid == state.identity.peer_id() {
                return;
            }
            if let Some(existing) = peers.get(&known_pid)
                && existing.connection.close_reason().is_none()
            {
                return;
            }
        }
    }
    {
        let mut connecting = state.connecting_addrs.write().await;
        if !connecting.insert(target) {
            return;
        }
    }

    let res = connect_and_handshake(state.clone(), endpoint, target).await;

    {
        let mut connecting = state.connecting_addrs.write().await;
        connecting.remove(&target);
    }

    match res {
        Ok(()) => {
            state
                .discovery_limiter
                .write()
                .await
                .clear_backoff(target.ip(), claimed_peer_id);
        }
        Err(err) => {
            let msg = err.to_string();
            if msg.contains("Sesión ya existente") || msg.contains("Sesión duplicada") {
                state.discovery_limiter.write().await.record_cooldown(
                    target.ip(),
                    claimed_peer_id,
                    Duration::from_secs(30),
                    Instant::now(),
                );
            } else if msg.contains("propio PeerId") {
                state.discovery_limiter.write().await.record_cooldown(
                    target.ip(),
                    claimed_peer_id,
                    Duration::from_secs(60),
                    Instant::now(),
                );
            } else {
                state.discovery_limiter.write().await.record_failure(
                    target.ip(),
                    claimed_peer_id,
                    Instant::now(),
                );
            }
            debug!(target = %target, error = %err, "Intento de conexión P2P no completado");
        }
    }
}

fn extract_peer_leaf_cert_blake3(conn: &Connection) -> Result<[u8; 32]> {
    let any_id = conn
        .peer_identity()
        .ok_or_else(|| anyhow!("El par remoto no presentó certificado mTLS"))?;
    let certs = any_id
        .downcast_ref::<Vec<CertificateDer<'static>>>()
        .ok_or_else(|| anyhow!("Tipo de certificado TLS inesperado"))?;
    let leaf = certs
        .first()
        .ok_or_else(|| anyhow!("Cadena de certificados mTLS vacía"))?;
    if leaf.is_empty() {
        return Err(anyhow!("Certificado TLS hoja vacío"));
    }
    Ok(*blake3::hash(leaf.as_ref()).as_bytes())
}

fn export_handshake_binding(conn: &Connection) -> Result<[u8; 32]> {
    let mut exporter = [0u8; 32];
    conn.export_keying_material(&mut exporter, TLS_EXPORTER_LABEL, &[])
        .map_err(|e| anyhow!("Error exportando keying material TLS 1.3: {e:?}"))?;
    Ok(exporter)
}

async fn connect_and_handshake(
    state: Arc<SharedState>,
    endpoint: Endpoint,
    target: SocketAddr,
) -> Result<()> {
    let connecting = endpoint
        .connect(target, "localhost")
        .with_context(|| format!("Error iniciando conexión QUIC a {target}"))?;
    let conn = tokio::time::timeout(HANDSHAKE_TIMEOUT, connecting)
        .await
        .map_err(|_| anyhow!("Timeout conectando a {target}"))?
        .with_context(|| format!("Fallo handshake TLS/QUIC con {target}"))?;

    let hs_result = tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
        let peer_cert_hash = extract_peer_leaf_cert_blake3(&conn)?;
        let tls_exporter = export_handshake_binding(&conn)?;

        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .context("No se pudo abrir stream de control QUIC")?;

        let hello = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: state.next_id(),
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::HandshakeHello(state.build_hello(&tls_exporter).await),
        };
        write_frame(&mut send, &hello).await?;

        let ack_env = read_frame(&mut recv).await?;
        if ack_env.protocol_version != PROTOCOL_VERSION {
            return Err(anyhow!(
                "Versión de protocolo incompatible en HandshakeAck: v{} (se esperaba v{PROTOCOL_VERSION})",
                ack_env.protocol_version
            ));
        }
        let WirePayload::HandshakeAck(ack) = ack_env.payload else {
            return Err(anyhow!("Respuesta inesperada durante handshake"));
        };

        if !ack.accepted {
            return Err(anyhow!(
                "Conexión rechazada: {}",
                ack.reject_reason.unwrap_or_default()
            ));
        }

        if ack.peer_id == state.identity.peer_id() {
            state
                .known_peer_addrs
                .write()
                .await
                .insert(target, ack.peer_id);
            return Err(anyhow!("Ignorando conexión hacia nuestro propio PeerId"));
        }

        if state.peers.read().await.contains_key(&ack.peer_id) {
            state
                .known_peer_addrs
                .write()
                .await
                .insert(target, ack.peer_id);
            return Err(anyhow!("Sesión ya existente"));
        }

        if ack.tls_cert_blake3 != peer_cert_hash {
            return Err(anyhow!(
                "Certificado TLS real del servidor no coincide con el declarado en HandshakeAck"
            ));
        }

        verify_tls_binding(
            ack.peer_id,
            &ack.ed25519_pubkey,
            HandshakeRole::Server,
            &peer_cert_hash,
            &tls_exporter,
            &ack.ed25519_signature,
        )?;

        let trust = {
            let priv_cfg = state.privacy_cfg.read().await;
            evaluate_peer_trust(&priv_cfg, ack.peer_id, &ack.ed25519_pubkey)
        };
        if trust == TofuDecision::Blocked {
            return Err(anyhow!("Par bloqueado localmente"));
        }
        if trust == TofuDecision::PinnedKeyMismatch {
            let msg = format!(
                "La identidad de seguridad del contacto {} cambió. Reconfírmalo manualmente antes de reconectar.",
                ack.peer_id.short_hex()
            );
            state.emit(NetEvent::DiscoveryWarning(msg.clone())).await;
            return Err(anyhow!(msg));
        }

        let info = ConnectedPeerInfo {
            peer_id: ack.peer_id,
            ed25519_pubkey: ack.ed25519_pubkey,
            nickname: ack.nickname,
            remote_addr: conn.remote_address(),
            status: ack.status,
            status_message: ack.status_message,
            trust,
            // HandshakeAck v2 no transporta bitmask de capacidades; confirmar
            // PROTOCOL_VERSION == 2 garantiza soporte completo v2 (incluido remoto).
            capabilities: CAP_ALL,
        };
        Ok((send, recv, info))
    })
    .await;

    let (send, recv, info) = match hs_result {
        Ok(Ok(tuple)) => tuple,
        Ok(Err(err)) => {
            conn.close(1u32.into(), b"handshake-failed");
            return Err(err);
        }
        Err(_) => {
            conn.close(1u32.into(), b"handshake-timeout");
            return Err(anyhow!(
                "Timeout completando handshake saliente con {target}"
            ));
        }
    };

    run_peer_session(state, conn, send, recv, info, true).await
}

async fn handle_inbound_connection_with_timeout(
    state: Arc<SharedState>,
    conn: Connection,
    timeout: Duration,
) -> Result<(SendStream, RecvStream, ConnectedPeerInfo)> {
    match tokio::time::timeout(timeout, handle_inbound_connection_inner(&state, &conn)).await {
        Ok(Ok(res)) => Ok(res),
        Ok(Err(err)) => {
            conn.close(1u32.into(), b"handshake-rejected");
            Err(err)
        }
        Err(_) => {
            conn.close(1u32.into(), b"handshake-timeout");
            Err(anyhow!("Timeout durante handshake entrante"))
        }
    }
}

async fn send_reject_ack_and_flush(
    state: &SharedState,
    send: &mut SendStream,
    tls_exporter: &[u8; 32],
    reason: &str,
) {
    let ack = state
        .build_ack(false, Some(reason.to_string()), tls_exporter)
        .await;
    let env = WireEnvelope {
        protocol_version: PROTOCOL_VERSION,
        msg_id: state.next_id(),
        timestamp_unix_ms: now_unix_ms(),
        payload: WirePayload::HandshakeAck(ack),
    };
    if write_frame(send, &env).await.is_ok() {
        let _ = send.finish();
        // Esperar el ACK de transporte de QUIC para HandshakeAck + FIN antes de
        // emitir CONNECTION_CLOSE, evitando descartar el rechazo aún en vuelo.
        let _ = tokio::time::timeout(HANDSHAKE_REJECT_FLUSH_TIMEOUT, send.stopped()).await;
    }
}

async fn handle_inbound_connection_inner(
    state: &Arc<SharedState>,
    conn: &Connection,
) -> Result<(SendStream, RecvStream, ConnectedPeerInfo)> {
    let peer_cert_hash = extract_peer_leaf_cert_blake3(conn)?;
    let tls_exporter = export_handshake_binding(conn)?;

    let (mut send, mut recv) = conn
        .accept_bi()
        .await
        .context("No se pudo aceptar stream de control entrante")?;

    let hello_env = read_handshake_frame(&mut recv).await?;
    let WirePayload::HandshakeHello(hello) = hello_env.payload else {
        return Err(anyhow!("Primer frame entrante no es HandshakeHello"));
    };

    if hello_env.protocol_version != PROTOCOL_VERSION {
        let err_msg = format!(
            "Versión de protocolo incompatible: v{} (se requiere v{PROTOCOL_VERSION})",
            hello_env.protocol_version
        );
        send_reject_ack_and_flush(state, &mut send, &tls_exporter, &err_msg).await;
        return Err(anyhow!(err_msg));
    }

    if (hello.capabilities & CAP_BASE) == 0 {
        let err_msg = "Capacidades base de protocolo v2 no soportadas";
        send_reject_ack_and_flush(state, &mut send, &tls_exporter, err_msg).await;
        return Err(anyhow!(err_msg));
    }

    if hello.peer_id == state.identity.peer_id() {
        send_reject_ack_and_flush(state, &mut send, &tls_exporter, "Mismo PeerId local").await;
        return Err(anyhow!("Ignorando auto-conexión por PeerId"));
    }

    if hello.tls_cert_blake3 != peer_cert_hash {
        let err_msg = "Certificado TLS real del cliente no coincide con HandshakeHello";
        send_reject_ack_and_flush(state, &mut send, &tls_exporter, err_msg).await;
        return Err(anyhow!(err_msg));
    }

    if let Err(err) = verify_tls_binding(
        hello.peer_id,
        &hello.ed25519_pubkey,
        HandshakeRole::Client,
        &peer_cert_hash,
        &tls_exporter,
        &hello.ed25519_signature,
    ) {
        send_reject_ack_and_flush(state, &mut send, &tls_exporter, &err.to_string()).await;
        return Err(err);
    }

    let trust = {
        let priv_cfg = state.privacy_cfg.read().await;
        evaluate_peer_trust(&priv_cfg, hello.peer_id, &hello.ed25519_pubkey)
    };
    if trust == TofuDecision::Blocked {
        send_reject_ack_and_flush(state, &mut send, &tls_exporter, "Peer bloqueado").await;
        return Err(anyhow!("Peer bloqueado"));
    }
    if trust == TofuDecision::PinnedKeyMismatch {
        let msg = format!(
            "La identidad de seguridad del contacto {} cambió. Reconfírmalo manualmente antes de reconectar.",
            hello.peer_id.short_hex()
        );
        state.emit(NetEvent::DiscoveryWarning(msg.clone())).await;
        send_reject_ack_and_flush(state, &mut send, &tls_exporter, &msg).await;
        return Err(anyhow!(msg));
    }

    {
        let peers = state.peers.read().await;
        if let Some(existing) = peers.get(&hello.peer_id) {
            let alive = existing.connection.close_reason().is_none();
            let should_accept = should_replace_existing_session(
                alive,
                existing.info.remote_addr.ip().is_loopback(),
                existing.established_at.elapsed(),
                conn.remote_address().ip().is_loopback(),
                state.identity.peer_id(),
                hello.peer_id,
                false,
            );
            if !should_accept {
                send_reject_ack_and_flush(state, &mut send, &tls_exporter, "Sesión ya existente")
                    .await;
                return Err(anyhow!("Sesión ya existente"));
            }
        }
    }

    let ack = state.build_ack(true, None, &tls_exporter).await;
    write_frame(
        &mut send,
        &WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: state.next_id(),
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::HandshakeAck(ack),
        },
    )
    .await?;

    let mut advertised_addr = conn.remote_address();
    advertised_addr.set_port(hello.listening_quic_port);

    let info = ConnectedPeerInfo {
        peer_id: hello.peer_id,
        ed25519_pubkey: hello.ed25519_pubkey,
        nickname: hello.nickname,
        remote_addr: advertised_addr,
        status: hello.status,
        status_message: hello.status_message,
        trust,
        capabilities: hello.capabilities,
    };

    Ok((send, recv, info))
}

async fn run_peer_session(
    state: Arc<SharedState>,
    conn: Connection,
    mut send: SendStream,
    mut recv: RecvStream,
    info: ConnectedPeerInfo,
    is_outbound: bool,
) -> Result<()> {
    let peer_id = info.peer_id;
    let peer_trust = info.trust;
    let (out_tx, mut out_rx) = mpsc::channel::<WireEnvelope>(256);

    let replaced_existing = {
        let mut peers = state.peers.write().await;
        if let Some(existing) = peers.get(&peer_id) {
            let alive = existing.connection.close_reason().is_none();
            let replace = should_replace_existing_session(
                alive,
                existing.info.remote_addr.ip().is_loopback(),
                existing.established_at.elapsed(),
                info.remote_addr.ip().is_loopback(),
                state.identity.peer_id(),
                peer_id,
                is_outbound,
            );
            if !replace {
                conn.close(0u32.into(), b"duplicate");
                debug!(
                    peer = %peer_id.short_hex(),
                    nick = %info.nickname,
                    addr = %info.remote_addr,
                    "Conexión redundante descartada; se mantiene la sesión activa"
                );
                return Ok(());
            }
        }
        if let Some(prev) = peers.insert(
            peer_id,
            ActivePeerSession {
                info: info.clone(),
                outbound_tx: out_tx.clone(),
                connection: conn.clone(),
                established_at: Instant::now(),
            },
        ) {
            prev.connection.close(0u32.into(), b"replaced");
            true
        } else {
            false
        }
    };

    {
        let mut pch = state.peer_channels.write().await;
        pch.entry(peer_id).or_default().insert("#Main".to_string());
    }

    if replaced_existing {
        debug!(
            peer = %peer_id.short_hex(),
            nick = %info.nickname,
            addr = %info.remote_addr,
            "Sesión P2P reemplazada"
        );
        state.emit(NetEvent::PeerUpdated(info)).await;
    } else {
        info!(
            peer = %peer_id.short_hex(),
            nick = %info.nickname,
            addr = %info.remote_addr,
            "Par P2P conectado"
        );
        state.emit(NetEvent::PeerConnected(info)).await;
    }

    // Sincronizar canales actuales del nodo local al iniciar sesión
    {
        let channels: Vec<String> = state.channel_keys.read().await.keys().cloned().collect();
        let sync_env = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: state.next_id(),
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::ChannelMembershipSync { channels },
        };
        let _ = out_tx.try_send(sync_env);
    }

    if let Some(avatar_data) = state.avatar_bytes.read().await.clone()
        && !avatar_data.is_empty()
    {
        let av_env = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: state.next_id(),
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::AvatarUpdate {
                image_bytes: avatar_data,
            },
        };
        let _ = out_tx.try_send(av_env);
    }

    let uni_conn = conn.clone();
    let uni_state = state.clone();
    let peer_uni_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_UNI_STREAMS_PER_PEER));
    let uni_task = tokio::spawn(async move {
        while let Ok(mut uni_recv) = uni_conn.accept_uni().await {
            let Ok(global_permit) = uni_state.uni_stream_sem.clone().try_acquire_owned() else {
                warn!(
                    peer = %peer_id.short_hex(),
                    "Límite global de streams unidireccionales alcanzado"
                );
                let _ = uni_recv.stop(0u32.into());
                continue;
            };
            let Ok(peer_permit) = peer_uni_sem.clone().try_acquire_owned() else {
                drop(global_permit);
                warn!(
                    peer = %peer_id.short_hex(),
                    "Límite por par de streams unidireccionales alcanzado"
                );
                let _ = uni_recv.stop(0u32.into());
                continue;
            };
            let st = uni_state.clone();
            tokio::spawn(async move {
                let _global_permit = global_permit;
                let _peer_permit = peer_permit;
                let mut prefix = [0u8; 4];
                if uni_recv.read_exact(&mut prefix).await.is_err() {
                    return;
                }
                if prefix == REMOTE_FRAME_MAGIC {
                    loop {
                        let mut rest = [0u8; REMOTE_FRAME_HEADER_LEN];
                        if uni_recv.read_exact(&mut rest).await.is_err() {
                            break;
                        }
                        let mut full = [0u8; REMOTE_FRAME_HEADER_LEN + 4];
                        full[0..4].copy_from_slice(&prefix);
                        full[4..].copy_from_slice(&rest);
                        let Some(header) = RemoteFrameHeader::decode_full(&full) else {
                            break;
                        };
                        let len = header.payload_len as usize;
                        if len == 0 || len > MAX_REMOTE_FRAME_BYTES {
                            break;
                        }
                        let authorized = st.authorized_remote_view.read().await.is_some_and(
                            |(auth_peer, auth_sid)| {
                                auth_peer == peer_id && auth_sid == header.session_id
                            },
                        );
                        if !authorized {
                            debug!(
                                peer = %peer_id.short_hex(),
                                session_id = header.session_id,
                                "Stream de vídeo remoto rechazado sin sesión activa autorizada"
                            );
                            let _ = uni_recv.stop(0u32.into());
                            break;
                        }
                        let mut payload = vec![0u8; len];
                        if uni_recv.read_exact(&mut payload).await.is_err() {
                            break;
                        }
                        st.emit(NetEvent::RemoteFrameReceived {
                            from_peer: peer_id,
                            header,
                            payload,
                        })
                        .await;
                        if uni_recv.read_exact(&mut prefix).await.is_err()
                            || prefix != REMOTE_FRAME_MAGIC
                        {
                            break;
                        }
                    }
                } else if prefix == REMOTE_INPUT_MAGIC {
                    loop {
                        let mut len_buf = [0u8; 4];
                        if uni_recv.read_exact(&mut len_buf).await.is_err() {
                            break;
                        }
                        let len = u32::from_be_bytes(len_buf) as usize;
                        if len == 0 || len > MAX_REMOTE_INPUT_PACKET_BYTES {
                            break;
                        }
                        let peer_authorized = st
                            .authorized_remote_input
                            .read()
                            .await
                            .is_some_and(|(auth_peer, _)| auth_peer == peer_id);
                        if !peer_authorized {
                            debug!(
                                peer = %peer_id.short_hex(),
                                tag = REMOTE_INPUT_STREAM_TAG,
                                "Stream de entrada remota LNRI rechazado sin control autorizado"
                            );
                            let _ = uni_recv.stop(0u32.into());
                            break;
                        }
                        let mut body = vec![0u8; len];
                        if uni_recv.read_exact(&mut body).await.is_err() {
                            break;
                        }
                        let Ok(pkt) = decode_remote_input_body(&body) else {
                            break;
                        };
                        let session_authorized =
                            st.authorized_remote_input.read().await.is_some_and(
                                |(auth_peer, auth_sid)| {
                                    auth_peer == peer_id && auth_sid == pkt.session_id
                                },
                            );
                        if !session_authorized {
                            debug!(
                                peer = %peer_id.short_hex(),
                                tag = REMOTE_INPUT_STREAM_TAG,
                                session_id = pkt.session_id,
                                "Paquete LNRI rechazado por session_id no autorizado"
                            );
                            let _ = uni_recv.stop(0u32.into());
                            break;
                        }
                        let guard_decision = st.host_input_guard.write().await.check_batch(
                            peer_id,
                            pkt.session_id,
                            pkt.seq,
                            pkt.sent_ms,
                            &pkt.events,
                            now_unix_ms(),
                        );
                        if matches!(
                            guard_decision,
                            HostInputDecision::DropWrongSession
                                | HostInputDecision::DropOutOfOrder
                                | HostInputDecision::DropStale
                        ) {
                            if uni_recv.read_exact(&mut prefix).await.is_err()
                                || prefix != REMOTE_INPUT_MAGIC
                            {
                                break;
                            }
                            continue;
                        }
                        let from_nick = st
                            .peers
                            .read()
                            .await
                            .get(&peer_id)
                            .map(|s| s.info.nickname.clone())
                            .unwrap_or_else(|| peer_id.short_hex());
                        st.emit(NetEvent::RemoteControlReceived {
                            from_peer: peer_id,
                            from_nick,
                            payload: RemoteControlPayload::InputEventBatch {
                                session_id: pkt.session_id,
                                seq: pkt.seq,
                                events: pkt.events,
                            },
                        })
                        .await;
                        if uni_recv.read_exact(&mut prefix).await.is_err()
                            || prefix != REMOTE_INPUT_MAGIC
                        {
                            break;
                        }
                    }
                } else if let Err(err) =
                    handle_inbound_file_stream_with_prefix(st, peer_id, uni_recv, prefix).await
                {
                    debug!(
                        peer = %peer_id.short_hex(),
                        error = %err,
                        "Stream de archivo finalizado"
                    );
                }
            });
        }
    });

    let heartbeat_secs = state.network_cfg.heartbeat_interval_secs.max(2);
    let timeout_secs = state.network_cfg.peer_timeout_secs.max(heartbeat_secs * 2);
    let last_rx_epoch_ms = Arc::new(AtomicU64::new(now_unix_ms()));
    let writer_last_rx = last_rx_epoch_ms.clone();
    let writer_state = state.clone();
    let writer_conn = conn.clone();
    let close_notify = Arc::new(Notify::new());
    let writer_close = close_notify.clone();

    let writer_handle = tokio::spawn(async move {
        let mut hb_tick = interval(Duration::from_secs(heartbeat_secs));
        hb_tick.tick().await;
        let reason = loop {
            tokio::select! {
                _ = writer_close.notified() => {
                    break None;
                }
                maybe_env = out_rx.recv() => {
                    let Some(out_env) = maybe_env else {
                        break Some("Cola saliente cerrada".to_string());
                    };
                    match tokio::time::timeout(CONTROL_WRITE_TIMEOUT, write_frame(&mut send, &out_env)).await {
                        Ok(Ok(())) => {}
                        Ok(Err(err)) => {
                            break Some(format!("Error escribiendo en QUIC: {err}"));
                        }
                        Err(_) => {
                            break Some("Timeout escribiendo en stream QUIC".to_string());
                        }
                    }
                }
                _ = hb_tick.tick() => {
                    let last = writer_last_rx.load(Ordering::Relaxed);
                    let elapsed_ms = now_unix_ms().saturating_sub(last);
                    if elapsed_ms > timeout_secs.saturating_mul(1000) {
                        break Some(format!("Timeout de heartbeat ({timeout_secs}s)"));
                    }
                    let hb = WireEnvelope {
                        protocol_version: PROTOCOL_VERSION,
                        msg_id: writer_state.next_id(),
                        timestamp_unix_ms: now_unix_ms(),
                        payload: WirePayload::Heartbeat { sent_at_ms: now_unix_ms() },
                    };
                    match tokio::time::timeout(CONTROL_WRITE_TIMEOUT, write_frame(&mut send, &hb)).await {
                        Ok(Ok(())) => {}
                        Ok(Err(err)) => {
                            break Some(format!("Error enviando heartbeat: {err}"));
                        }
                        Err(_) => {
                            break Some("Timeout enviando heartbeat".to_string());
                        }
                    }
                }
            }
        };
        if let Some(ref why) = reason {
            debug!(peer = %peer_id.short_hex(), reason = %why, "Cerrando escritor QUIC");
            writer_conn.close(0u32.into(), b"writer-closed");
        }
        reason
    });

    let mut decrypt_limiter = DecryptRateLimiter::new();
    let reader_reason: String = loop {
        match read_frame(&mut recv).await {
            Ok(env) => {
                let fresh = {
                    let mut windows = state.replay_windows.write().await;
                    windows
                        .entry(peer_id)
                        .or_default()
                        .check_and_insert(env.msg_id)
                };
                if !fresh {
                    warn!(
                        peer = %peer_id.short_hex(),
                        msg_id = env.msg_id,
                        "Frame descartado por anti-replay o msg_id inválido"
                    );
                    continue;
                }

                last_rx_epoch_ms.store(now_unix_ms(), Ordering::Relaxed);
                let from_nick = {
                    let peers = state.peers.read().await;
                    peers
                        .get(&peer_id)
                        .map(|p| p.info.nickname.clone())
                        .unwrap_or_else(|| peer_id.short_hex())
                };

                match env.payload {
                    WirePayload::Heartbeat { sent_at_ms } => {
                        let ack = WireEnvelope {
                            protocol_version: PROTOCOL_VERSION,
                            msg_id: state.next_id(),
                            timestamp_unix_ms: now_unix_ms(),
                            payload: WirePayload::HeartbeatAck {
                                echoed_at_ms: sent_at_ms,
                            },
                        };
                        let _ = out_tx.try_send(ack);
                    }
                    WirePayload::HeartbeatAck { .. } => {}
                    WirePayload::ChannelMembershipSync { channels } => {
                        let mut set: HashSet<String> = channels
                            .into_iter()
                            .filter(|c| !c.is_empty() && c.len() <= 64)
                            .take(64)
                            .collect();
                        set.insert("#Main".to_string());
                        state.peer_channels.write().await.insert(peer_id, set);
                    }
                    WirePayload::ChannelMembershipUpdate { channel, joined } => {
                        if !channel.is_empty() && channel.len() <= 64 {
                            let left_now = {
                                let mut pch = state.peer_channels.write().await;
                                let set = pch.entry(peer_id).or_default();
                                set.insert("#Main".to_string());
                                if joined {
                                    if set.len() < 64 {
                                        set.insert(channel.clone());
                                    }
                                    false
                                } else if channel != "#Main" {
                                    set.remove(&channel)
                                } else {
                                    false
                                }
                            };
                            if left_now {
                                let nickname = state
                                    .peers
                                    .read()
                                    .await
                                    .get(&peer_id)
                                    .map(|s| s.info.nickname.clone())
                                    .unwrap_or_else(|| "Un contacto".to_string());
                                state
                                    .emit(NetEvent::ChannelMemberLeft {
                                        peer_id,
                                        nickname,
                                        channel,
                                    })
                                    .await;
                            }
                        }
                    }
                    WirePayload::PresenceUpdate {
                        nickname,
                        status,
                        status_message,
                    } => {
                        let safe_nick: String = nickname.trim().chars().take(48).collect();
                        let safe_status: String = status_message.trim().chars().take(160).collect();
                        if safe_nick.is_empty() {
                            warn!(
                                peer = %peer_id.short_hex(),
                                "PresenceUpdate con nickname vacío descartado"
                            );
                            continue;
                        }
                        if nickname.chars().count() > 48 || status_message.chars().count() > 160 {
                            warn!(
                                peer = %peer_id.short_hex(),
                                "PresenceUpdate truncado por exceso de longitud"
                            );
                        }
                        let updated = {
                            let mut peers = state.peers.write().await;
                            if let Some(session) = peers.get_mut(&peer_id) {
                                session.info.nickname = safe_nick;
                                session.info.status = status;
                                session.info.status_message = safe_status;
                                Some(session.info.clone())
                            } else {
                                None
                            }
                        };
                        if let Some(u) = updated {
                            state.emit(NetEvent::PeerUpdated(u)).await;
                        }
                    }
                    WirePayload::ChannelMessage {
                        channel,
                        body,
                        reply_to_msg_id,
                    } => {
                        let key_entry = state.channel_keys.read().await.get(&channel).cloned();
                        let Some(local_key) = key_entry else {
                            continue;
                        };
                        match (body, local_key) {
                            (ChannelBody::PlainText(text), None) => {
                                state
                                    .emit(NetEvent::ChannelMessage {
                                        msg_id: env.msg_id,
                                        from_peer: peer_id,
                                        from_nick,
                                        channel,
                                        text,
                                        reply_to_msg_id,
                                        timestamp_unix_ms: env.timestamp_unix_ms,
                                    })
                                    .await;
                            }
                            (ChannelBody::PlainText(_), Some(_)) => {
                                warn!(
                                    peer = %peer_id.short_hex(),
                                    channel = %channel,
                                    "Mensaje en texto plano rechazado en canal protegido"
                                );
                                state
                                    .emit(NetEvent::ChannelSecurityWarning {
                                        channel: channel.clone(),
                                        message: format!(
                                            "Se rechazó un mensaje sin cifrar de {from_nick} en el canal protegido {channel}."
                                        ),
                                    })
                                    .await;
                            }
                            (enc @ ChannelBody::Encrypted { .. }, Some(key)) => {
                                if !decrypt_limiter.allow_now(Instant::now()) {
                                    warn!(
                                        peer = %peer_id.short_hex(),
                                        channel = %channel,
                                        "Rate limit de descifrado de canal excedido"
                                    );
                                    continue;
                                }
                                if let Ok(text) = decrypt_channel_message_with_key(
                                    &key, &channel, &peer_id, env.msg_id, &enc,
                                ) {
                                    state
                                        .emit(NetEvent::ChannelMessage {
                                            msg_id: env.msg_id,
                                            from_peer: peer_id,
                                            from_nick,
                                            channel,
                                            text,
                                            reply_to_msg_id,
                                            timestamp_unix_ms: env.timestamp_unix_ms,
                                        })
                                        .await;
                                }
                            }
                            (ChannelBody::Encrypted { .. }, None) => {
                                warn!(
                                    peer = %peer_id.short_hex(),
                                    channel = %channel,
                                    "Mensaje cifrado en canal abierto sin contraseña"
                                );
                                state
                                    .emit(NetEvent::ChannelSecurityWarning {
                                        channel: channel.clone(),
                                        message: format!(
                                            "{from_nick} envió un mensaje cifrado en {channel} sin clave configurada localmente. Únete con `/join {channel} <contraseña>`."
                                        ),
                                    })
                                    .await;
                            }
                        }
                    }
                    WirePayload::PrivateMessage {
                        text,
                        reply_to_msg_id,
                        ..
                    } => {
                        let ack = WireEnvelope {
                            protocol_version: PROTOCOL_VERSION,
                            msg_id: state.next_id(),
                            timestamp_unix_ms: now_unix_ms(),
                            payload: WirePayload::Ack {
                                ack_msg_id: env.msg_id,
                            },
                        };
                        let _ = out_tx.try_send(ack);
                        state
                            .emit(NetEvent::PrivateMessage {
                                msg_id: env.msg_id,
                                from_peer: peer_id,
                                from_nick,
                                text,
                                reply_to_msg_id,
                                timestamp_unix_ms: env.timestamp_unix_ms,
                            })
                            .await;
                    }
                    WirePayload::ChannelTopic { channel, topic } => {
                        let scope = ChatScope::Channel(channel.clone());
                        if let Some(ch) = protected_channel_name(&state, &scope).await {
                            warn!(
                                peer = %peer_id.short_hex(),
                                channel = %ch,
                                "Cambio de tema en texto claro descartado en canal protegido"
                            );
                            state
                                .emit(NetEvent::ChannelSecurityWarning {
                                    channel: ch.clone(),
                                    message: format!(
                                        "Se bloqueó un cambio de tema sin cifrar de {from_nick} en {ch}."
                                    ),
                                })
                                .await;
                        } else if channel == "#Main"
                            || state.channel_keys.read().await.contains_key(&channel)
                        {
                            state
                                .emit(NetEvent::ChannelTopicChanged {
                                    channel,
                                    topic,
                                    by_nick: from_nick,
                                })
                                .await;
                        }
                    }
                    WirePayload::Nudge { scope } => {
                        if let Some(ch) = protected_channel_name(&state, &scope).await {
                            warn!(
                                peer = %peer_id.short_hex(),
                                channel = %ch,
                                "Zumbido en texto claro descartado en canal protegido"
                            );
                            state
                                .emit(NetEvent::ChannelSecurityWarning {
                                    channel: ch.clone(),
                                    message: format!(
                                        "Se bloqueó un zumbido sin cifrar de {from_nick} en {ch}."
                                    ),
                                })
                                .await;
                            continue;
                        }
                        let allowed_scope = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                is_main_channel(ch)
                                    || state.channel_keys.read().await.contains_key(ch)
                            }
                            ChatScope::Private => true,
                        };
                        if allowed_scope {
                            let allow = {
                                let mut map = state.last_nudge_from.write().await;
                                let now = Instant::now();
                                let ok = map
                                    .get(&peer_id)
                                    .map(|prev| {
                                        now.duration_since(*prev).as_secs() >= NUDGE_COOLDOWN_SECS
                                    })
                                    .unwrap_or(true);
                                if ok {
                                    map.insert(peer_id, now);
                                }
                                ok
                            };
                            if allow {
                                state
                                    .emit(NetEvent::NudgeReceived {
                                        from_peer: peer_id,
                                        from_nick,
                                        scope,
                                    })
                                    .await;
                            }
                        }
                    }
                    WirePayload::MassMessage { text, urgent_popup } => {
                        state
                            .emit(NetEvent::MassMessageReceived {
                                from_nick,
                                text,
                                urgent_popup,
                            })
                            .await;
                    }
                    WirePayload::TypingIndicator { scope, is_typing } => {
                        if protected_channel_name(&state, &scope).await.is_some() {
                            continue;
                        }
                        let allowed = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                is_main_channel(ch)
                                    || state.channel_keys.read().await.contains_key(ch)
                            }
                            ChatScope::Private => true,
                        };
                        if allowed {
                            state
                                .emit(NetEvent::TypingReceived {
                                    from_peer: peer_id,
                                    from_nick,
                                    scope,
                                    is_typing,
                                })
                                .await;
                        }
                    }
                    WirePayload::FileOffer(offer) => {
                        if let Some(ch) = protected_channel_name(&state, &offer.scope).await {
                            warn!(
                                peer = %peer_id.short_hex(),
                                channel = %ch,
                                "Oferta de archivo en texto claro descartada en canal protegido"
                            );
                            state
                                .emit(NetEvent::ChannelSecurityWarning {
                                    channel: ch.clone(),
                                    message: format!(
                                        "Se bloqueó una oferta de archivos sin cifrar de {from_nick} en {ch}."
                                    ),
                                })
                                .await;
                            continue;
                        }
                        if let Err(err) = validate_file_offer_header(&offer) {
                            warn!(
                                peer = %peer_id.short_hex(),
                                error = %err,
                                "FileOffer inválido rechazado"
                            );
                            continue;
                        }
                        let transfer_id = offer.transfer_id;
                        let now = std::time::Instant::now();
                        prune_expired_inbound_offers(&state, now).await;

                        let is_folder = offer_is_folder(&offer.entries);
                        let summary = if is_folder {
                            offer
                                .entries
                                .first()
                                .and_then(|e| folder_name_from_rel(&e.relative_path))
                                .unwrap_or_else(|| "carpeta".to_string())
                        } else {
                            offer
                                .entries
                                .first()
                                .map(|e| e.relative_path.clone())
                                .unwrap_or_else(|| "archivos".to_string())
                        };
                        let file_count = offer.entries.len();
                        let total_bytes = offer.total_bytes;
                        let has_dangerous = offer_contains_dangerous_executable(&offer.entries);

                        let is_chat_media = !is_folder
                            && file_count == 1
                            && total_bytes <= 20 * 1024 * 1024
                            && (is_image_file_ext(&summary) || is_audio_file_ext(&summary));

                        let auto_eligible = {
                            let cfg = state.transfers_cfg.read().await;
                            should_auto_accept(
                                &cfg,
                                peer_trust,
                                total_bytes,
                                is_chat_media,
                                has_dangerous,
                            )
                        };

                        // Comprobación y reserva atómica bajo un único lock de escritura.
                        let reserved = {
                            let mut inbound = state.inbound_transfers.write().await;
                            let per_peer =
                                inbound.values().filter(|p| p.peer_id == peer_id).count();
                            if inbound.contains_key(&transfer_id)
                                || inbound.len() >= MAX_PENDING_OFFERS_GLOBAL
                                || per_peer >= MAX_PENDING_OFFERS_PER_PEER
                            {
                                false
                            } else {
                                inbound.insert(
                                    transfer_id,
                                    PendingInboundTransfer {
                                        peer_id,
                                        offer,
                                        accepted: false,
                                        created_at: now,
                                    },
                                );
                                true
                            }
                        };
                        if !reserved {
                            warn!(
                                peer = %peer_id.short_hex(),
                                transfer_id,
                                "FileOffer rechazado por cuota de ofertas pendientes o ID duplicado"
                            );
                            let reject = WireEnvelope {
                                protocol_version: PROTOCOL_VERSION,
                                msg_id: state.next_id(),
                                timestamp_unix_ms: now_unix_ms(),
                                payload: WirePayload::FileReject {
                                    transfer_id,
                                    reason: "Límite de ofertas pendientes alcanzado".to_string(),
                                },
                            };
                            try_send_envelope(&out_tx, reject, "file_offer_quota_reject");
                            continue;
                        }

                        let ctrl = TransferControl::new();
                        state
                            .transfer_controls
                            .write()
                            .await
                            .insert(transfer_id, ctrl);

                        let auto_accepted = if auto_eligible {
                            let accepted =
                                handle_file_offer_response(&state, transfer_id, true, None).await;
                            if !accepted {
                                continue;
                            }
                            true
                        } else {
                            false
                        };

                        state
                            .emit(NetEvent::IncomingFileOffer {
                                transfer_id,
                                from_nick,
                                summary_name: summary,
                                file_count,
                                total_bytes,
                                is_folder,
                                auto_accepted,
                            })
                            .await;
                    }
                    WirePayload::FileAccept(accept) => {
                        let st = state.clone();
                        tokio::spawn(async move {
                            run_outbound_file_stream(
                                st,
                                peer_id,
                                accept.transfer_id,
                                accept.resume_from_entry,
                                accept.resume_offset_bytes,
                            )
                            .await;
                        });
                    }
                    WirePayload::FileReject {
                        transfer_id,
                        reason,
                    } => {
                        let removed = {
                            let mut guard = state.outbound_transfers.write().await;
                            if guard
                                .get(&transfer_id)
                                .is_some_and(|t| t.peer_id == peer_id)
                            {
                                guard.remove(&transfer_id).is_some()
                            } else {
                                false
                            }
                        };
                        if removed {
                            state.transfer_controls.write().await.remove(&transfer_id);
                            state
                                .emit(NetEvent::FileTransferFailed {
                                    transfer_id,
                                    reason: format!("Rechazado: {reason}"),
                                })
                                .await;
                        } else {
                            warn!(
                                peer = %peer_id.short_hex(),
                                transfer_id,
                                "FileReject de par no propietario descartado"
                            );
                        }
                    }
                    WirePayload::FileCancel { transfer_id } => {
                        let removed_inbound = {
                            let mut inbound = state.inbound_transfers.write().await;
                            if inbound
                                .get(&transfer_id)
                                .is_some_and(|t| t.peer_id == peer_id)
                            {
                                inbound.remove(&transfer_id).is_some()
                            } else {
                                false
                            }
                        };
                        let removed_outbound = {
                            let mut outbound = state.outbound_transfers.write().await;
                            if outbound
                                .get(&transfer_id)
                                .is_some_and(|t| t.peer_id == peer_id)
                            {
                                outbound.remove(&transfer_id).is_some()
                            } else {
                                false
                            }
                        };
                        if removed_inbound || removed_outbound {
                            if let Some(ctrl) =
                                state.transfer_controls.write().await.remove(&transfer_id)
                            {
                                ctrl.cancel();
                            }
                            state
                                .emit(NetEvent::FileTransferFailed {
                                    transfer_id,
                                    reason: "Cancelado por el contacto".to_string(),
                                })
                                .await;
                        }
                    }
                    WirePayload::AvatarUpdate { image_bytes } => {
                        if image_bytes.len() <= 2 * 1024 * 1024 {
                            state
                                .emit(NetEvent::PeerAvatarUpdated {
                                    peer_id,
                                    image_bytes,
                                })
                                .await;
                        } else {
                            warn!(
                                peer = %peer_id.short_hex(),
                                bytes = image_bytes.len(),
                                "Avatar entrante supera 2 MB y fue ignorado"
                            );
                        }
                    }
                    WirePayload::EditMessage {
                        scope,
                        target_msg_id,
                        new_text,
                    } => {
                        if let Some(ch) = protected_channel_name(&state, &scope).await {
                            warn!(
                                peer = %peer_id.short_hex(),
                                channel = %ch,
                                "Edición en texto claro descartada en canal protegido"
                            );
                            state
                                .emit(NetEvent::ChannelSecurityWarning {
                                    channel: ch.clone(),
                                    message: format!(
                                        "Se bloqueó una edición sin cifrar de {from_nick} en {ch}."
                                    ),
                                })
                                .await;
                            continue;
                        }
                        let allowed = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                is_main_channel(ch)
                                    || state.channel_keys.read().await.contains_key(ch)
                            }
                            ChatScope::Private => true,
                        };
                        if allowed {
                            state
                                .emit(NetEvent::MessageEdited {
                                    from_peer: peer_id,
                                    scope,
                                    target_msg_id,
                                    new_text,
                                })
                                .await;
                        }
                    }
                    WirePayload::DeleteMessage {
                        scope,
                        target_msg_id,
                    } => {
                        if let Some(ch) = protected_channel_name(&state, &scope).await {
                            warn!(
                                peer = %peer_id.short_hex(),
                                channel = %ch,
                                "Borrado en texto claro descartado en canal protegido"
                            );
                            state
                                .emit(NetEvent::ChannelSecurityWarning {
                                    channel: ch.clone(),
                                    message: format!(
                                        "Se bloqueó un borrado sin cifrar de {from_nick} en {ch}."
                                    ),
                                })
                                .await;
                            continue;
                        }
                        let allowed = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                is_main_channel(ch)
                                    || state.channel_keys.read().await.contains_key(ch)
                            }
                            ChatScope::Private => true,
                        };
                        if allowed {
                            state
                                .emit(NetEvent::MessageDeleted {
                                    from_peer: peer_id,
                                    scope,
                                    target_msg_id,
                                })
                                .await;
                        }
                    }
                    WirePayload::Ack { ack_msg_id } => {
                        state
                            .emit(NetEvent::MessageAcked {
                                from_peer: peer_id,
                                ack_msg_id,
                            })
                            .await;
                    }
                    WirePayload::ReactionToggle {
                        scope,
                        target_sender_peer_id,
                        target_msg_id,
                        emoji,
                    } => {
                        if let Some(ch) = protected_channel_name(&state, &scope).await {
                            warn!(
                                peer = %peer_id.short_hex(),
                                channel = %ch,
                                "Reacción en texto claro descartada en canal protegido"
                            );
                            state
                                .emit(NetEvent::ChannelSecurityWarning {
                                    channel: ch.clone(),
                                    message: format!(
                                        "Se bloqueó una reacción sin cifrar de {from_nick} en {ch}."
                                    ),
                                })
                                .await;
                            continue;
                        }
                        let allowed = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                is_main_channel(ch)
                                    || state.channel_keys.read().await.contains_key(ch)
                            }
                            ChatScope::Private => true,
                        };
                        if allowed && !emoji.trim().is_empty() {
                            state
                                .emit(NetEvent::ReactionToggled {
                                    from_peer: peer_id,
                                    scope,
                                    target_sender_peer_id,
                                    target_msg_id,
                                    emoji,
                                })
                                .await;
                        }
                    }
                    WirePayload::PinMessage {
                        scope,
                        target_sender_peer_id,
                        target_msg_id,
                        pinned,
                    } => {
                        if let Some(ch) = protected_channel_name(&state, &scope).await {
                            warn!(
                                peer = %peer_id.short_hex(),
                                channel = %ch,
                                "Fijado en texto claro descartado en canal protegido"
                            );
                            state
                                .emit(NetEvent::ChannelSecurityWarning {
                                    channel: ch.clone(),
                                    message: format!(
                                        "Se bloqueó fijar un mensaje sin cifrar de {from_nick} en {ch}."
                                    ),
                                })
                                .await;
                            continue;
                        }
                        let allowed = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                is_main_channel(ch)
                                    || state.channel_keys.read().await.contains_key(ch)
                            }
                            ChatScope::Private => true,
                        };
                        if allowed {
                            state
                                .emit(NetEvent::MessagePinned {
                                    from_peer: peer_id,
                                    scope,
                                    target_sender_peer_id,
                                    target_msg_id,
                                    pinned,
                                })
                                .await;
                        }
                    }
                    WirePayload::PollCreate {
                        scope,
                        poll_id,
                        question,
                        options,
                        allow_multiple,
                        wire_msg_id,
                    } => {
                        if let Some(ch) = protected_channel_name(&state, &scope).await {
                            warn!(
                                peer = %peer_id.short_hex(),
                                channel = %ch,
                                "Encuesta en texto claro descartada en canal protegido"
                            );
                            state
                                .emit(NetEvent::ChannelSecurityWarning {
                                    channel: ch.clone(),
                                    message: format!(
                                        "Se bloqueó una encuesta sin cifrar de {from_nick} en {ch}."
                                    ),
                                })
                                .await;
                            continue;
                        }
                        let allowed = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                is_main_channel(ch)
                                    || state.channel_keys.read().await.contains_key(ch)
                            }
                            ChatScope::Private => true,
                        };
                        if allowed && !options.is_empty() {
                            let safe_q: String = question.chars().take(240).collect();
                            let safe_opts: Vec<String> = options
                                .into_iter()
                                .take(4)
                                .map(|o| o.chars().take(120).collect())
                                .collect();
                            state
                                .emit(NetEvent::PollCreated {
                                    from_peer: peer_id,
                                    from_nick,
                                    scope,
                                    poll_id,
                                    question: safe_q,
                                    options: safe_opts,
                                    allow_multiple,
                                    timestamp_unix_ms: env.timestamp_unix_ms,
                                    wire_msg_id,
                                })
                                .await;
                        }
                    }
                    WirePayload::PollVote {
                        scope,
                        poll_id,
                        option_index,
                    } => {
                        if let Some(ch) = protected_channel_name(&state, &scope).await {
                            warn!(
                                peer = %peer_id.short_hex(),
                                channel = %ch,
                                "Voto de encuesta en texto claro descartado en canal protegido"
                            );
                            state
                                .emit(NetEvent::ChannelSecurityWarning {
                                    channel: ch.clone(),
                                    message: format!(
                                        "Se bloqueó un voto sin cifrar de {from_nick} en {ch}."
                                    ),
                                })
                                .await;
                            continue;
                        }
                        let allowed = match &scope {
                            ChatScope::Channel(ch) | ChatScope::Group(ch) => {
                                is_main_channel(ch)
                                    || state.channel_keys.read().await.contains_key(ch)
                            }
                            ChatScope::Private => true,
                        };
                        if allowed {
                            state
                                .emit(NetEvent::PollVoted {
                                    from_peer: peer_id,
                                    scope,
                                    poll_id,
                                    option_index,
                                })
                                .await;
                        }
                    }
                    WirePayload::DropzoneOffer {
                        item_id,
                        name,
                        size_bytes,
                        is_clipboard,
                        ..
                    } => {
                        state
                            .emit(NetEvent::DropzoneOffered {
                                from_peer: peer_id,
                                from_nick,
                                item_id,
                                name,
                                size_bytes,
                                is_clipboard,
                            })
                            .await;
                    }
                    WirePayload::DropzoneRemove { item_id } => {
                        state
                            .emit(NetEvent::DropzoneRemoved {
                                from_peer: peer_id,
                                item_id,
                            })
                            .await;
                    }
                    WirePayload::DropzoneRequest { item_id } => {
                        state
                            .emit(NetEvent::DropzoneRequested {
                                from_peer: peer_id,
                                item_id,
                            })
                            .await;
                    }
                    WirePayload::DropzoneClipboard { text } => {
                        let is_trusted = matches!(peer_trust, TofuDecision::VerifiedPinned);
                        let allowed = state
                            .clipboard_limiter
                            .write()
                            .await
                            .allow(peer_id, std::time::Instant::now());
                        if allowed && is_trusted && text.len() <= MAX_CLIPBOARD_SYNC_BYTES {
                            state
                                .emit(NetEvent::DropzoneClipboardReceived {
                                    from_peer: peer_id,
                                    from_nick,
                                    text,
                                    is_trusted,
                                })
                                .await;
                        }
                    }
                    WirePayload::VoiceSignal {
                        scope,
                        call_id,
                        signal,
                    } => {
                        let allowed = state
                            .voice_signal_limiter
                            .write()
                            .await
                            .allow(peer_id, std::time::Instant::now());
                        if !allowed {
                            continue;
                        }
                        if !matches!(signal, VoiceSignalKind::Offer) {
                            let call_auth = state.authorized_voice_call.read().await.is_some_and(
                                |(auth_peer, auth_cid)| {
                                    auth_peer == peer_id && auth_cid == call_id
                                },
                            );
                            if !call_auth {
                                continue;
                            }
                        }
                        state
                            .emit(NetEvent::VoiceSignaled {
                                from_peer: peer_id,
                                from_nick,
                                scope,
                                call_id,
                                signal,
                            })
                            .await;
                    }
                    WirePayload::RemoteControl { payload } => {
                        let now_inst = std::time::Instant::now();
                        match &payload {
                            RemoteControlPayload::InputEventBatch {
                                session_id,
                                seq,
                                events,
                            } => {
                                let authorized =
                                    state.authorized_remote_input.read().await.is_some_and(
                                        |(auth_peer, auth_sid)| {
                                            auth_peer == peer_id && auth_sid == *session_id
                                        },
                                    );
                                if !authorized {
                                    continue;
                                }
                                let decision = state.host_input_guard.write().await.check_batch(
                                    peer_id,
                                    *session_id,
                                    *seq,
                                    0,
                                    events,
                                    now_unix_ms(),
                                );
                                if matches!(
                                    decision,
                                    HostInputDecision::DropWrongSession
                                        | HostInputDecision::DropOutOfOrder
                                        | HostInputDecision::DropStale
                                ) {
                                    continue;
                                }
                            }
                            RemoteControlPayload::ClipboardSync { .. }
                            | RemoteControlPayload::ClipboardImageSync { .. } => {
                                if !state
                                    .clipboard_limiter
                                    .write()
                                    .await
                                    .allow(peer_id, now_inst)
                                {
                                    continue;
                                }
                            }
                            RemoteControlPayload::Feedback { .. }
                            | RemoteControlPayload::CursorState { .. } => {}
                            _ => {
                                if !state
                                    .remote_ctrl_limiter
                                    .write()
                                    .await
                                    .allow(peer_id, now_inst)
                                {
                                    continue;
                                }
                            }
                        }
                        state
                            .emit(NetEvent::RemoteControlReceived {
                                from_peer: peer_id,
                                from_nick,
                                payload,
                            })
                            .await;
                    }
                    WirePayload::VoiceFrame {
                        call_id,
                        seq,
                        pcm_i16_le,
                    } if pcm_i16_le.len() <= 8192 => {
                        let call_auth = state.authorized_voice_call.read().await.is_some_and(
                            |(auth_peer, auth_cid)| auth_peer == peer_id && auth_cid == call_id,
                        );
                        if !call_auth {
                            continue;
                        }
                        if !state
                            .voice_frame_limiter
                            .write()
                            .await
                            .allow(peer_id, std::time::Instant::now())
                        {
                            continue;
                        }
                        state
                            .emit(NetEvent::VoiceFrameReceived {
                                from_peer: peer_id,
                                call_id,
                                seq,
                                pcm_i16_le,
                            })
                            .await;
                    }
                    _ => {}
                }
            }
            Err(err) => {
                break format!("Stream cerrado: {err}");
            }
        }
    };

    close_notify.notify_one();
    let writer_reason = writer_handle.await.ok().flatten();
    let disconnect_reason = writer_reason.unwrap_or(reader_reason);

    uni_task.abort();
    let removed_channels = {
        let mut peers = state.peers.write().await;
        if let Some(current) = peers.get(&peer_id)
            && current.connection.stable_id() == conn.stable_id()
        {
            peers.remove(&peer_id);
            let chs = state
                .peer_channels
                .write()
                .await
                .remove(&peer_id)
                .map(|s| s.into_iter().collect())
                .unwrap_or_default();
            Some(chs)
        } else {
            None
        }
    };
    if removed_channels.is_some() {
        cleanup_peer_session_state(&state, peer_id).await;
    }
    conn.close(0u32.into(), b"bye");
    if let Some(channels) = removed_channels {
        state
            .emit(NetEvent::PeerDisconnected {
                peer_id,
                reason: disconnect_reason,
                channels,
            })
            .await;
    }

    Ok(())
}

async fn cleanup_peer_session_state(state: &SharedState, peer_id: PeerId) {
    let mut cleanup_ids: Vec<u64> = Vec::new();
    {
        let mut inbound = state.inbound_transfers.write().await;
        let ids: Vec<u64> = inbound
            .iter()
            .filter(|(_, t)| t.peer_id == peer_id)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            inbound.remove(&id);
            cleanup_ids.push(id);
        }
    }
    {
        let mut outbound = state.outbound_transfers.write().await;
        let ids: Vec<u64> = outbound
            .iter()
            .filter(|(_, t)| t.peer_id == peer_id)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            outbound.remove(&id);
            cleanup_ids.push(id);
        }
    }
    if !cleanup_ids.is_empty() {
        let mut ctrls = state.transfer_controls.write().await;
        for id in cleanup_ids {
            if let Some(ctrl) = ctrls.remove(&id) {
                ctrl.cancel();
            }
        }
    }
    state.replay_windows.write().await.remove(&peer_id);
    state.last_nudge_from.write().await.remove(&peer_id);
    {
        let mut auth = state.authorized_remote_view.write().await;
        if auth.is_some_and(|(auth_peer, _)| auth_peer == peer_id) {
            *auth = None;
        }
    }
    {
        let mut auth_in = state.authorized_remote_input.write().await;
        if auth_in.is_some_and(|(auth_peer, _)| auth_peer == peer_id) {
            *auth_in = None;
        }
    }
    {
        let mut streams = state.remote_video_streams.write().await;
        let keys: Vec<(PeerId, u64)> = streams
            .keys()
            .copied()
            .filter(|(pid, _)| *pid == peer_id)
            .collect();
        for key in keys {
            if let Some(slot) = streams.remove(&key) {
                let drained = slot.close_and_drain();
                if drained > 0 {
                    state.remote_in_flight.fetch_sub(drained, Ordering::Relaxed);
                }
            }
        }
    }
    {
        let mut in_streams = state.remote_input_streams.write().await;
        let keys: Vec<(PeerId, u64)> = in_streams
            .keys()
            .copied()
            .filter(|(pid, _)| *pid == peer_id)
            .collect();
        for key in keys {
            if let Some(slot) = in_streams.remove(&key) {
                slot.close_and_drain();
            }
        }
    }
}

pub(super) async fn write_frame(send: &mut SendStream, env: &WireEnvelope) -> Result<()> {
    let framed = encode_envelope(env)?;
    send.write_all(&framed)
        .await
        .context("Error escribiendo bytes en stream QUIC")
}

async fn read_frame_raw(recv: &mut RecvStream) -> Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    recv.read_exact(&mut len_buf)
        .await
        .context("Error leyendo prefijo de frame QUIC")?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(anyhow!("Tamaño de frame fuera de rango: {len}"));
    }
    let mut payload = vec![0u8; len];
    recv.read_exact(&mut payload)
        .await
        .context("Error leyendo cuerpo de frame QUIC")?;
    Ok(payload)
}

async fn read_handshake_frame(recv: &mut RecvStream) -> Result<WireEnvelope> {
    let payload = read_frame_raw(recv).await?;
    Ok(decode_envelope_body_allow_version_mismatch(&payload)?)
}

pub(super) async fn read_frame(recv: &mut RecvStream) -> Result<WireEnvelope> {
    let payload = read_frame_raw(recv).await?;
    Ok(decode_envelope_body(&payload)?)
}

pub(super) fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::{TransferAcceptPolicy, TrustedPeerEntry};
    use crate::core::crypto::bytes_to_hex;
    use crate::core::protocol::HandshakeHello;

    fn test_net_cfg() -> NetworkConfig {
        NetworkConfig {
            quic_port: 0,
            enable_mdns: false,
            enable_multicast: false,
            enable_broadcast_fallback: false,
            ..NetworkConfig::default()
        }
    }

    async fn wait_listening(rx: &mut mpsc::Receiver<NetEvent>) -> SocketAddr {
        loop {
            match tokio::time::timeout(Duration::from_secs(3), rx.recv())
                .await
                .expect("timeout escuchando")
            {
                Some(NetEvent::Listening { bind_addr }) => {
                    return SocketAddr::V4(SocketAddrV4::new(
                        Ipv4Addr::LOCALHOST,
                        bind_addr.port(),
                    ));
                }
                Some(_) => continue,
                None => panic!("canal cerrado antes de Listening"),
            }
        }
    }

    async fn wait_peer_connected(rx: &mut mpsc::Receiver<NetEvent>, expected: PeerId) {
        for _ in 0..16 {
            if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(3), rx.recv()).await
                && let NetEvent::PeerConnected(info) = ev
                && info.peer_id == expected
            {
                return;
            }
        }
        panic!("timeout esperando PeerConnected");
    }

    #[tokio::test]
    async fn two_local_nodes_transfer_file_with_blake3_verification() {
        let temp_base = std::env::temp_dir().join(format!("laneco_p2p_ft_{}", std::process::id()));
        let src_dir = temp_base.join("src");
        let dl_dir = temp_base.join("dl");
        let _ = std::fs::remove_dir_all(&temp_base);
        std::fs::create_dir_all(&src_dir).expect("src_dir");
        std::fs::create_dir_all(&dl_dir).expect("dl_dir");

        let src_file = src_dir.join("documento.txt");
        let content = vec![0x5A; 300_000];
        std::fs::write(&src_file, &content).expect("escribir archivo origen");

        let id1 = NodeIdentity::generate_ephemeral();
        let id2 = NodeIdentity::generate_ephemeral();
        let peer_id_1 = id1.peer_id();
        let receptor_privacy = PrivacyConfig {
            trusted_peers: vec![TrustedPeerEntry {
                peer_id: id2.peer_id().to_string(),
                public_key_hex: bytes_to_hex(&id2.public_key_bytes()),
                alias: Some("Emisor".to_string()),
                verified_at_unix: 1,
            }],
            ..PrivacyConfig::default()
        };

        let t_cfg = TransfersConfig {
            accept_policy: TransferAcceptPolicy::AutoAcceptBelowLimit,
            auto_accept_max_mb: 5,
            download_dir: Some(dl_dir.clone()),
            ..TransfersConfig::default()
        };

        let (h1, mut rx1) = P2pEngine::start(
            id1,
            "Receptor".to_string(),
            test_net_cfg(),
            receptor_privacy,
            t_cfg.clone(),
            dl_dir.clone(),
            vec![],
        )
        .expect("Nodo 1");
        let addr1 = wait_listening(&mut rx1).await;

        let (h2, mut rx2) = P2pEngine::start(
            id2,
            "Emisor".to_string(),
            test_net_cfg(),
            PrivacyConfig::default(),
            t_cfg,
            src_dir,
            vec![addr1],
        )
        .expect("Nodo 2");
        wait_peer_connected(&mut rx2, peer_id_1).await;

        h2.send_command(NetCommand::OfferFiles {
            target_peer: peer_id_1,
            scope: ChatScope::Private,
            paths: vec![src_file],
        })
        .await
        .expect("ofertar archivo");

        let mut completed = false;
        for _ in 0..30 {
            if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(5), rx1.recv()).await
                && let NetEvent::FileTransferCompleted {
                    summary_name,
                    outbound: false,
                    ..
                } = ev
            {
                assert_eq!(summary_name, "documento.txt");
                completed = true;
                break;
            }
        }
        assert!(completed, "El receptor debe completar la descarga");
        let downloaded = std::fs::read(dl_dir.join("documento.txt")).expect("leer descargado");
        assert_eq!(downloaded, content);

        let _ = h1.send_command(NetCommand::Shutdown).await;
        let _ = h2.send_command(NetCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&temp_base);
    }

    #[tokio::test]
    async fn unpinned_peer_requires_manual_consent_and_v2_handshake_sets_cap_all() {
        let temp_base =
            std::env::temp_dir().join(format!("laneco_p2p_consent_{}", std::process::id()));
        let src_dir = temp_base.join("src");
        let dl_dir = temp_base.join("dl");
        let _ = std::fs::remove_dir_all(&temp_base);
        std::fs::create_dir_all(&src_dir).expect("src_dir");
        std::fs::create_dir_all(&dl_dir).expect("dl_dir");

        let src_file = src_dir.join("nota.txt");
        let content = b"consentimiento explicito para par no fijado".to_vec();
        std::fs::write(&src_file, &content).expect("escribir archivo origen");

        let id1 = NodeIdentity::generate_ephemeral();
        let id2 = NodeIdentity::generate_ephemeral();
        let peer_id_1 = id1.peer_id();

        let t_cfg = TransfersConfig {
            accept_policy: TransferAcceptPolicy::AutoAcceptBelowLimit,
            auto_accept_max_mb: 5,
            download_dir: Some(dl_dir.clone()),
            ..TransfersConfig::default()
        };

        let (h1, mut rx1) = P2pEngine::start(
            id1,
            "Receptor".to_string(),
            test_net_cfg(),
            PrivacyConfig::default(),
            t_cfg.clone(),
            dl_dir.clone(),
            vec![],
        )
        .expect("Nodo 1");
        let addr1 = wait_listening(&mut rx1).await;

        let (h2, mut rx2) = P2pEngine::start(
            id2,
            "Emisor".to_string(),
            test_net_cfg(),
            PrivacyConfig::default(),
            t_cfg,
            src_dir,
            vec![addr1],
        )
        .expect("Nodo 2");

        let mut peer1_caps = None;
        for _ in 0..16 {
            if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(3), rx2.recv()).await
                && let NetEvent::PeerConnected(info) = ev
                && info.peer_id == peer_id_1
            {
                peer1_caps = Some(info.capabilities);
                break;
            }
        }
        assert_eq!(
            peer1_caps,
            Some(CAP_ALL),
            "El handshake saliente compatible v2 debe conservar CAP_ALL"
        );

        h2.send_command(NetCommand::OfferFiles {
            target_peer: peer_id_1,
            scope: ChatScope::Private,
            paths: vec![src_file],
        })
        .await
        .expect("ofertar archivo");

        let mut offered_tid = None;
        for _ in 0..16 {
            if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(3), rx1.recv()).await
                && let NetEvent::IncomingFileOffer {
                    transfer_id,
                    auto_accepted,
                    ..
                } = ev
            {
                assert!(
                    !auto_accepted,
                    "Un par FirstUseUnpinned nunca debe autoaceptar aunque AutoAcceptBelowLimit esté activo"
                );
                offered_tid = Some(transfer_id);
                break;
            }
        }
        let transfer_id = offered_tid.expect("debe llegar IncomingFileOffer");

        h1.send_command(NetCommand::RespondFileOffer {
            transfer_id,
            accept: true,
            reject_reason: None,
        })
        .await
        .expect("aceptar manualmente");

        let mut completed = false;
        for _ in 0..20 {
            if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(3), rx1.recv()).await
                && let NetEvent::FileTransferCompleted {
                    transfer_id: completed_id,
                    outbound: false,
                    ..
                } = ev
                && completed_id == transfer_id
            {
                completed = true;
                break;
            }
        }
        assert!(
            completed,
            "La descarga debe completarse tras aceptación manual"
        );
        assert_eq!(
            std::fs::read(dl_dir.join("nota.txt")).expect("leer descargado"),
            content
        );

        let _ = h1.send_command(NetCommand::Shutdown).await;
        let _ = h2.send_command(NetCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&temp_base);
    }

    #[tokio::test]
    async fn impersonation_by_replaying_captured_hello_is_rejected() {
        let victim = NodeIdentity::generate_ephemeral();
        let defender = NodeIdentity::generate_ephemeral();
        let attacker = NodeIdentity::generate_ephemeral();
        let tmp = std::env::temp_dir().join(format!("laneco_replay_hs_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);

        let (h_def, mut rx_def) = P2pEngine::start(
            defender,
            "Defensor".to_string(),
            test_net_cfg(),
            PrivacyConfig::default(),
            TransfersConfig::default(),
            tmp.clone(),
            vec![],
        )
        .expect("defensor");
        let def_addr = wait_listening(&mut rx_def).await;

        // El atacante captura un HandshakeHello firmado por la víctima con otra sesión TLS/cert
        let (_v_srv, _v_cli, victim_cert_hash) = build_quic_configs(&victim, 5, 18).unwrap();
        let captured_exporter = [0x42u8; 32];
        let captured_hello = HandshakeHello {
            peer_id: victim.peer_id(),
            ed25519_pubkey: victim.public_key_bytes(),
            tls_cert_blake3: victim_cert_hash,
            ed25519_signature: victim.sign_tls_binding(
                HandshakeRole::Client,
                &victim_cert_hash,
                &captured_exporter,
            ),
            nickname: "Victima".to_string(),
            status: PresenceStatus::Available,
            status_message: String::new(),
            listening_quic_port: 49999,
            capabilities: CAP_ALL,
        };

        // El atacante establece su propia conexión QUIC mTLS y reenvía el HandshakeHello capturado
        let (_a_srv, a_cli, _) = build_quic_configs(&attacker, 5, 18).unwrap();
        let mut att_ep =
            Endpoint::client(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)))
                .expect("client ep");
        att_ep.set_default_client_config(a_cli);
        let conn = att_ep
            .connect(def_addr, "localhost")
            .unwrap()
            .await
            .expect("conexión TLS atacante");
        let (mut send, mut recv) = conn.open_bi().await.expect("bi stream");
        let env = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: 777,
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::HandshakeHello(captured_hello),
        };
        write_frame(&mut send, &env).await.expect("enviar replay");

        let reply = read_frame(&mut recv).await;
        if let Ok(WireEnvelope {
            payload: WirePayload::HandshakeAck(ack),
            ..
        }) = reply
        {
            assert!(
                !ack.accepted,
                "El servidor debe rechazar el HandshakeHello repetido"
            );
        }

        // Asegurar que el defensor no emitió PeerConnected
        let got_connected = tokio::time::timeout(Duration::from_millis(250), async {
            while let Some(ev) = rx_def.recv().await {
                if matches!(ev, NetEvent::PeerConnected(_)) {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);
        assert!(
            !got_connected,
            "No debe aceptarse suplantación por replay de HandshakeHello"
        );

        let _ = h_def.send_command(NetCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn channel_membership_scoping_and_downgrade_rejection() {
        let id_a = NodeIdentity::generate_ephemeral();
        let id_b = NodeIdentity::generate_ephemeral();
        let pid_a = id_a.peer_id();
        let pid_b = id_b.peer_id();
        let tmp = std::env::temp_dir().join(format!("laneco_ch_sec_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);

        let (ha, mut rxa) = P2pEngine::start(
            id_a,
            "Alice".to_string(),
            test_net_cfg(),
            PrivacyConfig::default(),
            TransfersConfig::default(),
            tmp.clone(),
            vec![],
        )
        .unwrap();
        let addr_a = wait_listening(&mut rxa).await;

        let (hb, mut rxb) = P2pEngine::start(
            id_b,
            "Bob".to_string(),
            test_net_cfg(),
            PrivacyConfig::default(),
            TransfersConfig::default(),
            tmp.clone(),
            vec![addr_a],
        )
        .unwrap();
        wait_peer_connected(&mut rxa, pid_b).await;
        wait_peer_connected(&mut rxb, pid_a).await;

        // Alice se une a #Secreto, Bob todavía NO es miembro
        ha.send_command(NetCommand::JoinChannel {
            channel: "#Secreto".to_string(),
            password: Some("clave_fuerte".to_string()),
        })
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(120)).await;

        ha.send_command(NetCommand::SendChannelMessage {
            channel: "#Secreto".to_string(),
            text: "Mensaje solo para miembros".to_string(),
            reply_to_msg_id: None,
            client_msg_id: None,
        })
        .await
        .unwrap();

        // Bob no debe recibir ningún ChannelMessage mientras no pertenezca a #Secreto
        let leaked = tokio::time::timeout(Duration::from_millis(250), async {
            while let Some(ev) = rxb.recv().await {
                if let NetEvent::ChannelMessage { channel, .. } = ev
                    && channel == "#Secreto"
                {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);
        assert!(
            !leaked,
            "Un par no miembro no debe recibir mensajes de #Secreto"
        );

        // Bob se une ahora al canal con contraseña -> ambos se ven y reciben mensaje cifrado
        hb.send_command(NetCommand::JoinChannel {
            channel: "#Secreto".to_string(),
            password: Some("clave_fuerte".to_string()),
        })
        .await
        .unwrap();

        let mut got_enc = false;
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_millis(150)).await;
            ha.send_command(NetCommand::SendChannelMessage {
                channel: "#Secreto".to_string(),
                text: "Hola Bob cifrado".to_string(),
                reply_to_msg_id: None,
                client_msg_id: None,
            })
            .await
            .unwrap();

            if tokio::time::timeout(Duration::from_millis(250), async {
                while let Some(ev) = rxb.recv().await {
                    if let NetEvent::ChannelMessage { channel, text, .. } = ev
                        && channel == "#Secreto"
                        && text == "Hola Bob cifrado"
                    {
                        return true;
                    }
                }
                false
            })
            .await
            .unwrap_or(false)
            {
                got_enc = true;
                break;
            }
        }
        assert!(
            got_enc,
            "El miembro legítimo con contraseña debe descifrar el mensaje"
        );

        // Prueba de rechazo de downgrade a texto plano: conectamos un peer C que
        // se anuncia miembro de #Secreto y envía ChannelBody::PlainText("downgrade")
        // a Alice
        let id_c = NodeIdentity::generate_ephemeral();
        let (_c_srv, c_cli, c_cert) = build_quic_configs(&id_c, 5, 18).unwrap();
        let mut ep_c =
            Endpoint::client(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))).unwrap();
        ep_c.set_default_client_config(c_cli);
        let conn_c = ep_c.connect(addr_a, "localhost").unwrap().await.unwrap();
        let exporter_c = export_handshake_binding(&conn_c).unwrap();
        let (mut sc, mut rc) = conn_c.open_bi().await.unwrap();
        let hello_c = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: 9001,
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::HandshakeHello(HandshakeHello {
                peer_id: id_c.peer_id(),
                ed25519_pubkey: id_c.public_key_bytes(),
                tls_cert_blake3: c_cert,
                ed25519_signature: id_c.sign_tls_binding(
                    HandshakeRole::Client,
                    &c_cert,
                    &exporter_c,
                ),
                nickname: "Mallory".to_string(),
                status: PresenceStatus::Available,
                status_message: String::new(),
                listening_quic_port: 49998,
                capabilities: CAP_ALL,
            }),
        };
        write_frame(&mut sc, &hello_c).await.unwrap();
        let _ack_c = read_frame(&mut rc).await.unwrap();

        let plain_downgrade = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: 9002,
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::ChannelMessage {
                channel: "#Secreto".to_string(),
                body: ChannelBody::PlainText("downgrade silencioso".to_string()),
                reply_to_msg_id: None,
            },
        };
        write_frame(&mut sc, &plain_downgrade).await.unwrap();

        let mut saw_warning = false;
        let mut accepted_plaintext = false;
        let _ = tokio::time::timeout(Duration::from_millis(400), async {
            while let Some(ev) = rxa.recv().await {
                match ev {
                    NetEvent::ChannelSecurityWarning { channel, .. } if channel == "#Secreto" => {
                        saw_warning = true;
                        break;
                    }
                    NetEvent::ChannelMessage { channel, text, .. }
                        if channel == "#Secreto" && text == "downgrade silencioso" =>
                    {
                        accepted_plaintext = true;
                        break;
                    }
                    _ => {}
                }
            }
        })
        .await;
        assert!(
            saw_warning,
            "Debe emitirse advertencia de seguridad ante downgrade a texto plano"
        );
        assert!(
            !accepted_plaintext,
            "El texto plano en canal con contraseña debe rechazarse"
        );

        let _ = ha.send_command(NetCommand::Shutdown).await;
        let _ = hb.send_command(NetCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn inbound_handshake_without_hello_closes_on_timeout() {
        let srv_id = NodeIdentity::generate_ephemeral();
        let cli_id = NodeIdentity::generate_ephemeral();
        let (srv_cfg, _s_cli, srv_cert) = build_quic_configs(&srv_id, 5, 18).unwrap();
        let (_c_srv, cli_cfg, _) = build_quic_configs(&cli_id, 5, 18).unwrap();

        let srv_ep = Endpoint::server(
            srv_cfg,
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)),
        )
        .unwrap();
        let srv_addr = srv_ep.local_addr().unwrap();

        let mut cli_ep =
            Endpoint::client(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))).unwrap();
        cli_ep.set_default_client_config(cli_cfg);

        let (event_tx, _rx) = mpsc::channel(16);
        let state = Arc::new(SharedState {
            identity: srv_id,
            network_cfg: test_net_cfg(),
            privacy_cfg: RwLock::new(PrivacyConfig::default()),
            transfers_cfg: RwLock::new(TransfersConfig::default()),
            downloads_dir: std::env::temp_dir(),
            cert_blake3: srv_cert,
            nickname: RwLock::new("Srv".to_string()),
            status: RwLock::new(PresenceStatus::Available),
            status_message: RwLock::new(String::new()),
            avatar_bytes: RwLock::new(None),
            channel_keys: RwLock::new(HashMap::new()),
            peer_channels: RwLock::new(HashMap::new()),
            peers: Arc::new(RwLock::new(HashMap::new())),
            known_peer_addrs: RwLock::new(HashMap::new()),
            connecting_addrs: RwLock::new(HashSet::new()),
            outbound_transfers: RwLock::new(HashMap::new()),
            inbound_transfers: RwLock::new(HashMap::new()),
            transfer_controls: RwLock::new(HashMap::new()),
            last_nudge_from: RwLock::new(HashMap::new()),
            replay_windows: RwLock::new(HashMap::new()),
            discovery_limiter: RwLock::new(DiscoveryRateLimiter::new()),
            uni_stream_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_UNI_STREAMS_GLOBAL)),
            authorized_remote_view: RwLock::new(None),
            authorized_remote_input: RwLock::new(None),
            authorized_voice_call: RwLock::new(None),
            host_input_guard: RwLock::new(HostInputGuard::new()),
            voice_frame_limiter: RwLock::new(SlidingWindowLimiter::new(
                Duration::from_secs(1),
                100,
                128,
            )),
            voice_signal_limiter: RwLock::new(SlidingWindowLimiter::new(
                Duration::from_secs(1),
                12,
                128,
            )),
            remote_ctrl_limiter: RwLock::new(SlidingWindowLimiter::new(
                Duration::from_secs(1),
                30,
                128,
            )),
            clipboard_limiter: RwLock::new(SlidingWindowLimiter::new(
                Duration::from_secs(1),
                8,
                128,
            )),
            remote_in_flight: Arc::new(AtomicUsize::new(0)),
            remote_video_streams: RwLock::new(HashMap::new()),
            remote_input_streams: RwLock::new(HashMap::new()),
            event_tx,
        });

        let srv_task = tokio::spawn(async move {
            let incoming = srv_ep.accept().await.unwrap();
            let conn = incoming.await.unwrap();
            handle_inbound_connection_with_timeout(state, conn, Duration::from_millis(250)).await
        });

        let cli_conn = cli_ep
            .connect(srv_addr, "localhost")
            .unwrap()
            .await
            .unwrap();
        // Mantenemos el stream abierto sin enviar HandshakeHello
        let (_s, _r) = cli_conn.open_bi().await.unwrap();

        let res = tokio::time::timeout(Duration::from_secs(2), srv_task)
            .await
            .expect("el servidor debe expirar en ~250ms")
            .unwrap();
        assert!(
            res.is_err(),
            "Handshake sin Hello debe abortarse por timeout"
        );
    }

    #[tokio::test]
    async fn replay_window_and_duplicate_frame_are_rejected() {
        let mut w = PeerReplayWindow::default();
        assert!(w.check_and_insert(101));
        assert!(!w.check_and_insert(101), "msg_id duplicado rechazado");
        assert!(!w.check_and_insert(0), "msg_id 0 rechazado");
        assert!(
            w.check_and_insert(102),
            "msg_id fresco aceptado independientemente de reloj local"
        );

        // Integración QUIC: un par envía dos frames PrivateMessage con el mismo msg_id
        let id_srv = NodeIdentity::generate_ephemeral();
        let id_cli = NodeIdentity::generate_ephemeral();
        let tmp = std::env::temp_dir().join(format!("laneco_dup_msg_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);

        let (h_srv, mut rx_srv) = P2pEngine::start(
            id_srv,
            "Receptor".to_string(),
            test_net_cfg(),
            PrivacyConfig::default(),
            TransfersConfig::default(),
            tmp.clone(),
            vec![],
        )
        .unwrap();
        let srv_addr = wait_listening(&mut rx_srv).await;

        let (_c_srv, cli_cfg, cli_cert) = build_quic_configs(&id_cli, 5, 18).unwrap();
        let mut cli_ep =
            Endpoint::client(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))).unwrap();
        cli_ep.set_default_client_config(cli_cfg);
        let conn = cli_ep
            .connect(srv_addr, "localhost")
            .unwrap()
            .await
            .unwrap();
        let exporter = export_handshake_binding(&conn).unwrap();
        let (mut sc, mut rc) = conn.open_bi().await.unwrap();
        let hello = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: 1,
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::HandshakeHello(HandshakeHello {
                peer_id: id_cli.peer_id(),
                ed25519_pubkey: id_cli.public_key_bytes(),
                tls_cert_blake3: cli_cert,
                ed25519_signature: id_cli.sign_tls_binding(
                    HandshakeRole::Client,
                    &cli_cert,
                    &exporter,
                ),
                nickname: "Sender".to_string(),
                status: PresenceStatus::Available,
                status_message: String::new(),
                listening_quic_port: 48888,
                capabilities: CAP_ALL,
            }),
        };
        write_frame(&mut sc, &hello).await.unwrap();
        let _ack = read_frame(&mut rc).await.unwrap();

        let pm = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: 55_555,
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::PrivateMessage {
                group_id: None,
                text: "Solo una vez".to_string(),
                reply_to_msg_id: None,
            },
        };
        write_frame(&mut sc, &pm).await.unwrap();
        write_frame(&mut sc, &pm).await.unwrap();

        let mut received_count = 0usize;
        let _ = tokio::time::timeout(Duration::from_millis(350), async {
            while let Some(ev) = rx_srv.recv().await {
                if let NetEvent::PrivateMessage { msg_id, .. } = ev
                    && msg_id == 55_555
                {
                    received_count += 1;
                }
            }
        })
        .await;
        assert_eq!(
            received_count, 1,
            "El frame repetido con igual msg_id debe descartarse"
        );

        let _ = h_srv.send_command(NetCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn session_guard_keeps_healthy_session_and_prefers_loopback_in_race() {
        let low = PeerId::from_pubkey(&[1u8; 32]);
        let high = PeerId::from_pubkey(&[2u8; 32]);
        let (local, remote) = if low < high { (low, high) } else { (high, low) };

        // Sesión sana consolidada (>= 2 s): nunca se reemplaza
        assert!(!should_replace_existing_session(
            true,
            false,
            Duration::from_secs(5),
            true,
            local,
            remote,
            false,
        ));
        // Sesión caída: siempre se acepta reemplazo
        assert!(should_replace_existing_session(
            false,
            true,
            Duration::from_secs(20),
            false,
            local,
            remote,
            false,
        ));
        // Carrera simultánea (< 2 s): loopback gana sobre IP de red
        assert!(should_replace_existing_session(
            true,
            false,
            Duration::from_millis(100),
            true,
            local,
            remote,
            false,
        ));
        assert!(!should_replace_existing_session(
            true,
            true,
            Duration::from_millis(100),
            false,
            local,
            remote,
            true,
        ));
    }

    #[test]
    fn try_send_envelope_never_blocks_when_queue_full() {
        let (tx, _rx) = mpsc::channel(1);
        let env = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: 1,
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::Heartbeat { sent_at_ms: 1 },
        };
        try_send_envelope(&tx, env.clone(), "test_1");
        try_send_envelope(&tx, env, "test_2_full");
    }

    #[tokio::test]
    async fn handshake_rejects_incompatible_protocol_version_and_missing_cap_base() {
        let srv_id = NodeIdentity::generate_ephemeral();
        let cli_id = NodeIdentity::generate_ephemeral();
        let tmp = std::env::temp_dir().join(format!("laneco_hs_ver_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);

        let (h_srv, mut rx_srv) = P2pEngine::start(
            srv_id,
            "Srv".to_string(),
            test_net_cfg(),
            PrivacyConfig::default(),
            TransfersConfig::default(),
            tmp.clone(),
            vec![],
        )
        .unwrap();
        let srv_addr = wait_listening(&mut rx_srv).await;

        let (_c_srv, cli_cfg, cli_cert) = build_quic_configs(&cli_id, 5, 18).unwrap();
        let mut cli_ep =
            Endpoint::client(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))).unwrap();
        cli_ep.set_default_client_config(cli_cfg);

        // Caso 1: versión de protocolo incompatible debe devolver HandshakeAck rechazado.
        let conn_ver = cli_ep
            .connect(srv_addr, "localhost")
            .unwrap()
            .await
            .unwrap();
        let exporter_ver = export_handshake_binding(&conn_ver).unwrap();
        let (mut sc_ver, mut rc_ver) = conn_ver.open_bi().await.unwrap();
        let bad_ver_hello = WireEnvelope {
            protocol_version: PROTOCOL_VERSION + 99,
            msg_id: 1,
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::HandshakeHello(HandshakeHello {
                peer_id: cli_id.peer_id(),
                ed25519_pubkey: cli_id.public_key_bytes(),
                tls_cert_blake3: cli_cert,
                ed25519_signature: cli_id.sign_tls_binding(
                    HandshakeRole::Client,
                    &cli_cert,
                    &exporter_ver,
                ),
                nickname: "OldClient".to_string(),
                status: PresenceStatus::Available,
                status_message: String::new(),
                listening_quic_port: 49111,
                capabilities: CAP_ALL,
            }),
        };
        write_frame(&mut sc_ver, &bad_ver_hello).await.unwrap();
        let ack_ver = read_frame(&mut rc_ver)
            .await
            .expect("debe recibir HandshakeAck de rechazo por versión incompatible");
        assert!(matches!(
            ack_ver.payload,
            WirePayload::HandshakeAck(ref a)
                if !a.accepted
                    && a.reject_reason
                        .as_deref()
                        .is_some_and(|r| r.contains("incompatible"))
        ));
        let close_ver = tokio::time::timeout(Duration::from_secs(2), conn_ver.closed())
            .await
            .expect("el servidor debe cerrar la conexión incompatible");
        assert!(matches!(
            close_ver,
            quinn::ConnectionError::ApplicationClosed(ref close)
                if close.error_code == 1u32.into() && close.reason.as_ref() == b"handshake-rejected"
        ));

        // Caso 2: versión v2 válida pero sin CAP_BASE debe rechazarse también.
        let conn_cap = cli_ep
            .connect(srv_addr, "localhost")
            .unwrap()
            .await
            .unwrap();
        let exporter_cap = export_handshake_binding(&conn_cap).unwrap();
        let (mut sc_cap, mut rc_cap) = conn_cap.open_bi().await.unwrap();
        let bad_cap_hello = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: 2,
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::HandshakeHello(HandshakeHello {
                peer_id: cli_id.peer_id(),
                ed25519_pubkey: cli_id.public_key_bytes(),
                tls_cert_blake3: cli_cert,
                ed25519_signature: cli_id.sign_tls_binding(
                    HandshakeRole::Client,
                    &cli_cert,
                    &exporter_cap,
                ),
                nickname: "NoBaseCap".to_string(),
                status: PresenceStatus::Available,
                status_message: String::new(),
                listening_quic_port: 49112,
                capabilities: 0,
            }),
        };
        write_frame(&mut sc_cap, &bad_cap_hello).await.unwrap();
        let ack_cap = read_frame(&mut rc_cap)
            .await
            .expect("debe recibir HandshakeAck de rechazo por falta de CAP_BASE");
        assert!(matches!(
            ack_cap.payload,
            WirePayload::HandshakeAck(ref a)
                if !a.accepted
                    && a.reject_reason
                        .as_deref()
                        .is_some_and(|r| r.contains("Capacidades base"))
        ));
        let close_cap = tokio::time::timeout(Duration::from_secs(2), conn_cap.closed())
            .await
            .expect("el servidor debe cerrar la conexión sin CAP_BASE");
        assert!(matches!(
            close_cap,
            quinn::ConnectionError::ApplicationClosed(ref close)
                if close.error_code == 1u32.into() && close.reason.as_ref() == b"handshake-rejected"
        ));

        let got_connected = tokio::time::timeout(Duration::from_millis(150), async {
            while let Some(ev) = rx_srv.recv().await {
                if matches!(ev, NetEvent::PeerConnected(_)) {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);
        assert!(
            !got_connected,
            "Ningún handshake rechazado debe establecer sesión"
        );

        let _ = h_srv.send_command(NetCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn protected_channel_blocks_plaintext_actions_with_security_warning() {
        let id_a = NodeIdentity::generate_ephemeral();
        let tmp = std::env::temp_dir().join(format!("laneco_prot_blk_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);

        let (ha, mut rxa) = P2pEngine::start(
            id_a,
            "Alice".to_string(),
            test_net_cfg(),
            PrivacyConfig::default(),
            TransfersConfig::default(),
            tmp.clone(),
            vec![],
        )
        .unwrap();
        let _ = wait_listening(&mut rxa).await;

        ha.send_command(NetCommand::JoinChannel {
            channel: "#Priv".to_string(),
            password: Some("secreto123".to_string()),
        })
        .await
        .unwrap();
        ha.send_command(NetCommand::SetChannelTopic {
            channel: "#Priv".to_string(),
            topic: "Nuevo tema en claro".to_string(),
        })
        .await
        .unwrap();

        // Argon2id en compilación debug de CI puede tardar >400 ms; esperamos
        // con holgura a que JoinChannel inserte la clave y SetChannelTopic emita el aviso.
        let mut warned = false;
        let _ = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(ev) = rxa.recv().await {
                match ev {
                    NetEvent::ChannelSecurityWarning { channel, .. } if channel == "#Priv" => {
                        warned = true;
                        break;
                    }
                    NetEvent::ChannelTopicChanged { channel, .. } if channel == "#Priv" => {
                        panic!(
                            "No debe emitirse ChannelTopicChanged en claro en un canal protegido"
                        );
                    }
                    _ => {}
                }
            }
        })
        .await;
        assert!(
            warned,
            "Debe emitir ChannelSecurityWarning al bloquear acción en claro"
        );

        let _ = ha.send_command(NetCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn inbound_unaccepted_file_stream_and_unauthorized_video_are_rejected() {
        use crate::core::protocol::{FileChunkPacket, FileOfferEntry, FileOfferHeader};
        use crate::core::remote::{REMOTE_FLAG_KEYFRAME, VideoCodec};

        let id_srv = NodeIdentity::generate_ephemeral();
        let id_cli = NodeIdentity::generate_ephemeral();
        let tmp = std::env::temp_dir().join(format!("laneco_consent_net_{}", std::process::id()));
        let dl_dir = tmp.join("dl");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&dl_dir).unwrap();

        let (h_srv, mut rx_srv) = P2pEngine::start(
            id_srv,
            "Defensor".to_string(),
            test_net_cfg(),
            PrivacyConfig::default(),
            TransfersConfig {
                accept_policy: TransferAcceptPolicy::AskAlways,
                download_dir: Some(dl_dir.clone()),
                ..TransfersConfig::default()
            },
            dl_dir.clone(),
            vec![],
        )
        .unwrap();
        let srv_addr = wait_listening(&mut rx_srv).await;

        let (_c_srv, cli_cfg, cli_cert) = build_quic_configs(&id_cli, 5, 18).unwrap();
        let mut cli_ep =
            Endpoint::client(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))).unwrap();
        cli_ep.set_default_client_config(cli_cfg);
        let conn = cli_ep
            .connect(srv_addr, "localhost")
            .unwrap()
            .await
            .unwrap();
        let exporter = export_handshake_binding(&conn).unwrap();
        let (mut sc, mut rc) = conn.open_bi().await.unwrap();
        let hello = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: 1,
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::HandshakeHello(HandshakeHello {
                peer_id: id_cli.peer_id(),
                ed25519_pubkey: id_cli.public_key_bytes(),
                tls_cert_blake3: cli_cert,
                ed25519_signature: id_cli.sign_tls_binding(
                    HandshakeRole::Client,
                    &cli_cert,
                    &exporter,
                ),
                nickname: "Attacker".to_string(),
                status: PresenceStatus::Available,
                status_message: String::new(),
                listening_quic_port: 49222,
                capabilities: CAP_ALL,
            }),
        };
        write_frame(&mut sc, &hello).await.unwrap();
        let _ack = read_frame(&mut rc).await.unwrap();

        let payload_bytes = b"no consent".to_vec();
        let file_hash = *blake3::hash(&payload_bytes).as_bytes();
        let tid = 777_001u64;
        let offer_env = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: 2,
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::FileOffer(FileOfferHeader {
                transfer_id: tid,
                scope: ChatScope::Private,
                total_bytes: payload_bytes.len() as u64,
                entries: vec![FileOfferEntry {
                    relative_path: "sin_permiso.txt".to_string(),
                    size_bytes: payload_bytes.len() as u64,
                    blake3_hash: file_hash,
                }],
            }),
        };
        write_frame(&mut sc, &offer_env).await.unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;

        // Intentar enviar chunks directamente sin FileAccept del receptor
        let mut file_uni = conn.open_uni().await.unwrap();
        let chunk_env = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: 3,
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::FileChunk(FileChunkPacket {
                transfer_id: tid,
                entry_index: 0,
                offset_bytes: 0,
                chunk_blake3: file_hash,
                data: payload_bytes,
            }),
        };
        write_frame(&mut file_uni, &chunk_env).await.unwrap();
        let _ = file_uni.finish();

        // Intentar enviar un stream de vídeo remoto sin sesión autorizada
        let mut vid_uni = conn.open_uni().await.unwrap();
        let fake_video = vec![0xABu8; 64];
        let hdr = RemoteFrameHeader {
            session_id: 99_123,
            seq: 1,
            timestamp_ms: 10,
            width: 1280,
            height: 720,
            codec: VideoCodec::H264,
            flags: REMOTE_FLAG_KEYFRAME,
            payload_len: fake_video.len() as u32,
        };
        vid_uni.write_all(&hdr.encode_full()).await.unwrap();
        vid_uni.write_all(&fake_video).await.unwrap();
        let _ = vid_uni.finish();

        let mut saw_forbidden = false;
        let _ = tokio::time::timeout(Duration::from_millis(400), async {
            while let Some(ev) = rx_srv.recv().await {
                if matches!(
                    ev,
                    NetEvent::FileTransferCompleted { .. } | NetEvent::RemoteFrameReceived { .. }
                ) {
                    saw_forbidden = true;
                    break;
                }
            }
        })
        .await;
        assert!(
            !saw_forbidden,
            "Ni los chunks sin aceptar ni el vídeo sin sesión autorizada deben procesarse"
        );
        assert!(
            !dl_dir.join("sin_permiso.txt").exists(),
            "No debe escribirse el archivo rechazado"
        );

        let _ = h_srv.send_command(NetCommand::Shutdown).await;
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
