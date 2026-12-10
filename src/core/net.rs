use crate::core::config::{NetworkConfig, PrivacyConfig, TransfersConfig};
use crate::core::crypto::{
    NodeIdentity, TofuDecision, build_quic_configs, decrypt_channel_message,
    encrypt_channel_message, evaluate_peer_trust, verify_tls_binding,
};
use crate::core::files::{
    OutboundFileSource, TransferControl, collect_outbound_sources, hash_file_streaming,
    resolve_safe_destination, sanitize_relative_path, should_auto_accept, throttle_bandwidth,
    write_verified_part_chunk,
};
use crate::core::protocol::{
    CAP_ALL, ChannelBody, ChatScope, DiscoveryBeacon, FILE_CHUNK_SIZE, FileAcceptPayload,
    FileChunkPacket, FileOfferEntry, FileOfferHeader, HandshakeAck, HandshakeHello,
    MAX_FRAME_BYTES, PROTOCOL_VERSION, PeerId, PresenceStatus, VoiceSignalKind, WireEnvelope,
    WirePayload, decode_envelope_body, encode_envelope,
};
use anyhow::{Context, Result, anyhow};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use quinn::{Connection, Endpoint, RecvStream, SendStream};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tokio::net::UdpSocket;
use tokio::sync::{RwLock, mpsc};
use tokio::time::{Instant, interval};
use tracing::{debug, info, warn};

const MDNS_SERVICE_TYPE: &str = "_laneco._udp.local.";
const DISCOVERY_INTERVAL_SECS: u64 = 12;
const NUDGE_COOLDOWN_SECS: u64 = 10;

#[derive(Debug, Clone)]
pub struct NetworkInterfaceInfo {
    pub name: String,
    pub ip: Ipv4Addr,
    pub is_loopback: bool,
    pub is_likely_virtual: bool,
}

pub fn list_network_interfaces() -> Vec<NetworkInterfaceInfo> {
    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };

    ifaces
        .into_iter()
        .filter_map(|iface| match iface.addr.ip() {
            IpAddr::V4(ip) => {
                let is_loopback = iface.is_loopback();
                let lower = iface.name.to_ascii_lowercase();
                let is_likely_virtual = lower.contains("docker")
                    || lower.contains("wsl")
                    || lower.contains("vethernet")
                    || lower.contains("virtualbox")
                    || lower.contains("vmware")
                    || lower.contains("vbox");
                Some(NetworkInterfaceInfo {
                    name: iface.name,
                    ip,
                    is_loopback,
                    is_likely_virtual,
                })
            }
            IpAddr::V6(_) => None,
        })
        .collect()
}

fn resolve_preferred_ipv4(preferred_iface: Option<&str>) -> Ipv4Addr {
    let list = list_network_interfaces();
    if let Some(pref) = preferred_iface
        && let Some(found) = list.iter().find(|n| n.name == pref)
    {
        return found.ip;
    }
    list.iter()
        .find(|n| !n.is_loopback && !n.is_likely_virtual)
        .map(|n| n.ip)
        .unwrap_or(Ipv4Addr::UNSPECIFIED)
}

#[derive(Debug, Clone)]
pub struct ConnectedPeerInfo {
    pub peer_id: PeerId,
    pub ed25519_pubkey: [u8; 32],
    pub nickname: String,
    pub remote_addr: SocketAddr,
    pub status: PresenceStatus,
    pub status_message: String,
    pub trust: TofuDecision,
}

#[derive(Debug, Clone)]
pub enum NetEvent {
    Listening {
        bind_addr: SocketAddr,
    },
    PeerConnected(ConnectedPeerInfo),
    PeerUpdated(ConnectedPeerInfo),
    PeerDisconnected {
        peer_id: PeerId,
        reason: String,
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
        from_nick: String,
    },
    MassMessageReceived {
        from_nick: String,
        text: String,
        urgent_popup: bool,
    },
    TypingReceived {
        from_nick: String,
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
        target_msg_id: u64,
        emoji: String,
    },
    MessagePinned {
        from_peer: PeerId,
        scope: ChatScope,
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
        target_msg_id: u64,
        emoji: String,
    },
    PinMessage {
        scope: ChatScope,
        target_peer: Option<PeerId>,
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
    RediscoverPeers,
    ConnectStatic(SocketAddr),
    Shutdown,
}

#[derive(Clone)]
pub struct P2pHandle {
    cmd_tx: mpsc::Sender<NetCommand>,
}

impl P2pHandle {
    pub async fn send_command(&self, cmd: NetCommand) -> Result<()> {
        self.cmd_tx
            .send(cmd)
            .await
            .map_err(|_| anyhow!("El motor P2P ya se ha detenido"))
    }
}

struct ActivePeerSession {
    info: ConnectedPeerInfo,
    outbound_tx: mpsc::Sender<WireEnvelope>,
    connection: Connection,
}

struct PendingOutboundTransfer {
    peer_id: PeerId,
    scope: ChatScope,
    sources: Vec<OutboundFileSource>,
    display_local_path: Option<PathBuf>,
    file_count: usize,
    is_folder: bool,
    total_bytes: u64,
    control: TransferControl,
}

struct PendingInboundTransfer {
    peer_id: PeerId,
    offer: FileOfferHeader,
}

struct SharedState {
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
    channel_keys: RwLock<HashMap<String, Option<String>>>,
    peers: RwLock<HashMap<PeerId, ActivePeerSession>>,
    connecting_addrs: RwLock<HashSet<SocketAddr>>,
    outbound_transfers: RwLock<HashMap<u64, PendingOutboundTransfer>>,
    inbound_transfers: RwLock<HashMap<u64, PendingInboundTransfer>>,
    transfer_controls: RwLock<HashMap<u64, TransferControl>>,
    last_nudge_from: RwLock<HashMap<PeerId, Instant>>,
    event_tx: mpsc::Sender<NetEvent>,
    next_msg_id: AtomicU64,
}

impl SharedState {
    fn next_id(&self) -> u64 {
        self.next_msg_id.fetch_add(1, Ordering::Relaxed)
    }

    async fn emit(&self, ev: NetEvent) {
        let _ = self.event_tx.send(ev).await;
    }

    async fn build_hello(&self) -> HandshakeHello {
        HandshakeHello {
            peer_id: self.identity.peer_id(),
            ed25519_pubkey: self.identity.public_key_bytes(),
            tls_cert_blake3: self.cert_blake3,
            ed25519_signature: self.identity.sign_tls_binding(&self.cert_blake3),
            nickname: self.nickname.read().await.clone(),
            status: *self.status.read().await,
            status_message: self.status_message.read().await.clone(),
            listening_quic_port: self.network_cfg.quic_port,
            capabilities: CAP_ALL,
        }
    }

    async fn build_ack(&self, accepted: bool, reject_reason: Option<String>) -> HandshakeAck {
        HandshakeAck {
            accepted,
            peer_id: self.identity.peer_id(),
            ed25519_pubkey: self.identity.public_key_bytes(),
            tls_cert_blake3: self.cert_blake3,
            ed25519_signature: self.identity.sign_tls_binding(&self.cert_blake3),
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
            peers: RwLock::new(HashMap::new()),
            connecting_addrs: RwLock::new(HashSet::new()),
            outbound_transfers: RwLock::new(HashMap::new()),
            inbound_transfers: RwLock::new(HashMap::new()),
            transfer_controls: RwLock::new(HashMap::new()),
            last_nudge_from: RwLock::new(HashMap::new()),
            event_tx,
            next_msg_id: AtomicU64::new(1),
        });

        let handle = P2pHandle {
            cmd_tx: cmd_tx.clone(),
        };

        tokio::spawn(async move {
            state
                .emit(NetEvent::Listening {
                    bind_addr: actual_addr,
                })
                .await;

            let accept_endpoint = endpoint.clone();
            let accept_state = state.clone();
            tokio::spawn(async move {
                while let Some(incoming) = accept_endpoint.accept().await {
                    let st = accept_state.clone();
                    tokio::spawn(async move {
                        match incoming.await {
                            Ok(conn) => {
                                if let Err(err) = handle_inbound_connection(st, conn).await {
                                    debug!(error = %err, "Conexión entrante cerrada");
                                }
                            }
                            Err(err) => {
                                debug!(error = %err, "Error aceptando conexión QUIC");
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
                    try_connect_peer(st, ep, target).await;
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
                                try_connect_peer(st, ep, target).await;
                            });
                        }
                    }
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            NetCommand::JoinChannel { channel, password } => {
                                state.channel_keys.write().await.insert(channel, password);
                            }
                            NetCommand::LeaveChannel(channel) => {
                                if channel != "#Main" {
                                    state.channel_keys.write().await.remove(&channel);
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

                                let body = match key_opt {
                                    Some(pass) => match encrypt_channel_message(&pass, &text) {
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
                                    msg_id: client_msg_id.unwrap_or_else(|| state.next_id()),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::ChannelMessage {
                                        channel,
                                        body,
                                        reply_to_msg_id,
                                    },
                                };
                                broadcast_envelope(&state, env).await;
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
                                match target_peer {
                                    Some(p) => send_to_peer(&state, p, env).await,
                                    None => broadcast_envelope(&state, env).await,
                                }
                            }
                            NetCommand::DeleteMessage {
                                scope,
                                target_peer,
                                target_msg_id,
                            } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::DeleteMessage {
                                        scope,
                                        target_msg_id,
                                    },
                                };
                                match target_peer {
                                    Some(p) => send_to_peer(&state, p, env).await,
                                    None => broadcast_envelope(&state, env).await,
                                }
                            }
                            NetCommand::SetChannelTopic { channel, topic } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::ChannelTopic { channel, topic },
                                };
                                broadcast_envelope(&state, env).await;
                            }
                            NetCommand::SendNudge { target_peer, scope } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::Nudge { scope },
                                };
                                match target_peer {
                                    Some(p) => send_to_peer(&state, p, env).await,
                                    None => broadcast_envelope(&state, env).await,
                                }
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
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::TypingIndicator { scope, is_typing },
                                };
                                match target_peer {
                                    Some(p) => send_to_peer(&state, p, env).await,
                                    None => broadcast_envelope(&state, env).await,
                                }
                            }
                            NetCommand::OfferFiles { target_peer, scope, paths } => {
                                let st = state.clone();
                                tokio::spawn(async move {
                                    if let Err(err) = initiate_file_offer(st.clone(), target_peer, scope, paths).await {
                                        warn!(error = %err, "Error ofreciendo archivos");
                                        st.emit(NetEvent::FileTransferFailed {
                                            transfer_id: 0,
                                            reason: err.to_string(),
                                        }).await;
                                    }
                                });
                            }
                            NetCommand::RespondFileOffer { transfer_id, accept, reject_reason } => {
                                handle_file_offer_response(&state, transfer_id, accept, reject_reason).await;
                            }
                            NetCommand::PauseTransfer { transfer_id, paused } => {
                                if let Some(ctrl) = state.transfer_controls.read().await.get(&transfer_id) {
                                    ctrl.set_paused(paused);
                                }
                            }
                            NetCommand::CancelTransfer { transfer_id } => {
                                if let Some(ctrl) = state.transfer_controls.read().await.get(&transfer_id) {
                                    ctrl.cancel();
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
                                *state.privacy_cfg.write().await = privacy;
                                *state.transfers_cfg.write().await = transfers;
                                static_targets = static_peers;
                                for addr in &static_targets {
                                    let st = state.clone();
                                    let ep = endpoint.clone();
                                    let target = *addr;
                                    tokio::spawn(async move {
                                        try_connect_peer(st, ep, target).await;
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
                                        try_connect_peer(st, ep, target).await;
                                    });
                                }
                            }
                            NetCommand::ToggleReaction {
                                scope,
                                target_peer,
                                target_msg_id,
                                emoji,
                            } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::ReactionToggle {
                                        scope,
                                        target_msg_id,
                                        emoji,
                                    },
                                };
                                match target_peer {
                                    Some(p) => send_to_peer(&state, p, env).await,
                                    None => broadcast_envelope(&state, env).await,
                                }
                            }
                            NetCommand::PinMessage {
                                scope,
                                target_peer,
                                target_msg_id,
                                pinned,
                            } => {
                                let env = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::PinMessage {
                                        scope,
                                        target_msg_id,
                                        pinned,
                                    },
                                };
                                match target_peer {
                                    Some(p) => send_to_peer(&state, p, env).await,
                                    None => broadcast_envelope(&state, env).await,
                                }
                            }
                            NetCommand::CreatePoll {
                                scope,
                                target_peer,
                                poll_id,
                                question,
                                options,
                                allow_multiple,
                            } => {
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
                                    },
                                };
                                match target_peer {
                                    Some(p) => send_to_peer(&state, p, env).await,
                                    None => broadcast_envelope(&state, env).await,
                                }
                            }
                            NetCommand::VotePoll {
                                scope,
                                target_peer,
                                poll_id,
                                option_index,
                            } => {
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
                                match target_peer {
                                    Some(p) => send_to_peer(&state, p, env).await,
                                    None => broadcast_envelope(&state, env).await,
                                }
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
                                for tx in trusted_senders {
                                    let _ = tx.send(env.clone()).await;
                                }
                            }
                            NetCommand::SendVoiceSignal {
                                target_peer,
                                scope,
                                call_id,
                                signal,
                            } => {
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
                                match target_peer {
                                    Some(p) => send_to_peer(&state, p, env).await,
                                    None => broadcast_envelope(&state, env).await,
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
                            NetCommand::ConnectStatic(addr) => {
                                if !static_targets.contains(&addr) {
                                    static_targets.push(addr);
                                }
                                let st = state.clone();
                                let ep = endpoint.clone();
                                tokio::spawn(async move {
                                    try_connect_peer(st, ep, addr).await;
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

async fn initiate_file_offer(
    state: Arc<SharedState>,
    target_peer: PeerId,
    scope: ChatScope,
    paths: Vec<PathBuf>,
) -> Result<()> {
    let (sources, total_bytes) = collect_outbound_sources(&paths).await?;
    let transfer_id = state.next_id();
    let entries: Vec<FileOfferEntry> = sources.iter().map(|s| s.entry.clone()).collect();
    let is_folder = offer_is_folder(&entries) || (paths.len() == 1 && paths[0].is_dir());
    let file_count = sources.len();
    let display_local_path = if paths.len() == 1 && paths[0].is_dir() {
        Some(paths[0].clone())
    } else {
        sources.first().map(|s| s.local_path.clone())
    };
    let ctrl = TransferControl::new();

    state
        .transfer_controls
        .write()
        .await
        .insert(transfer_id, ctrl.clone());
    state.outbound_transfers.write().await.insert(
        transfer_id,
        PendingOutboundTransfer {
            peer_id: target_peer,
            scope: scope.clone(),
            sources,
            display_local_path,
            file_count,
            is_folder,
            total_bytes,
            control: ctrl,
        },
    );

    let env = WireEnvelope {
        protocol_version: PROTOCOL_VERSION,
        msg_id: state.next_id(),
        timestamp_unix_ms: now_unix_ms(),
        payload: WirePayload::FileOffer(FileOfferHeader {
            transfer_id,
            scope,
            total_bytes,
            entries,
        }),
    };
    send_to_peer(&state, target_peer, env).await;
    Ok(())
}

async fn handle_file_offer_response(
    state: &Arc<SharedState>,
    transfer_id: u64,
    accept: bool,
    reject_reason: Option<String>,
) {
    let peer_id_opt = state
        .inbound_transfers
        .read()
        .await
        .get(&transfer_id)
        .map(|t| t.peer_id);

    let Some(peer_id) = peer_id_opt else {
        return;
    };

    if accept {
        let env = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: state.next_id(),
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::FileAccept(FileAcceptPayload {
                transfer_id,
                resume_from_entry: 0,
                resume_offset_bytes: 0,
            }),
        };
        send_to_peer(state, peer_id, env).await;
    } else {
        state.inbound_transfers.write().await.remove(&transfer_id);
        state.transfer_controls.write().await.remove(&transfer_id);
        let env = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: state.next_id(),
            timestamp_unix_ms: now_unix_ms(),
            payload: WirePayload::FileReject {
                transfer_id,
                reason: reject_reason.unwrap_or_else(|| "Rechazado por el usuario".to_string()),
            },
        };
        send_to_peer(state, peer_id, env).await;
    }
}

async fn run_outbound_file_stream(
    state: Arc<SharedState>,
    transfer_id: u64,
    resume_entry: u32,
    resume_offset: u64,
) {
    let pending = state.outbound_transfers.write().await.remove(&transfer_id);
    let Some(mut transfer) = pending else {
        return;
    };

    let conn_opt = state
        .peers
        .read()
        .await
        .get(&transfer.peer_id)
        .map(|p| p.connection.clone());
    let Some(conn) = conn_opt else {
        state
            .emit(NetEvent::FileTransferFailed {
                transfer_id,
                reason: "El par se desconectó antes de iniciar transferencia".to_string(),
            })
            .await;
        return;
    };

    let Ok(mut send_stream) = conn.open_uni().await else {
        state
            .emit(NetEvent::FileTransferFailed {
                transfer_id,
                reason: "No se pudo abrir stream QUIC de archivo".to_string(),
            })
            .await;
        return;
    };

    let summary_name = if transfer.is_folder {
        transfer
            .sources
            .first()
            .and_then(|s| folder_name_from_rel(&s.entry.relative_path))
            .unwrap_or_else(|| "carpeta".to_string())
    } else {
        transfer
            .sources
            .first()
            .map(|s| s.entry.relative_path.clone())
            .unwrap_or_else(|| "archivos".to_string())
    };
    let limit_kbps = state.transfers_cfg.read().await.bandwidth_limit_kbps;

    let mut sent_total: u64 = 0;
    let mut bundle_hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; FILE_CHUNK_SIZE];

    for (idx, src) in transfer.sources.iter().enumerate() {
        if (idx as u32) < resume_entry {
            continue;
        }

        let mut file = match tokio::fs::File::open(&src.local_path).await {
            Ok(f) => f,
            Err(err) => {
                state
                    .emit(NetEvent::FileTransferFailed {
                        transfer_id,
                        reason: format!("No se pudo leer {:?}: {err}", src.local_path),
                    })
                    .await;
                return;
            }
        };

        let mut offset = if (idx as u32) == resume_entry {
            resume_offset
        } else {
            0
        };
        if offset > 0 && file.seek(SeekFrom::Start(offset)).await.is_err() {
            offset = 0;
        }
        sent_total = sent_total.saturating_add(offset);

        loop {
            if !transfer.control.wait_if_paused().await {
                let cancel_env = WireEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    msg_id: state.next_id(),
                    timestamp_unix_ms: now_unix_ms(),
                    payload: WirePayload::FileCancel { transfer_id },
                };
                let _ = write_frame(&mut send_stream, &cancel_env).await;
                let _ = send_stream.finish();
                state
                    .emit(NetEvent::FileTransferFailed {
                        transfer_id,
                        reason: "Transferencia cancelada".to_string(),
                    })
                    .await;
                state.transfer_controls.write().await.remove(&transfer_id);
                return;
            }

            let n = match file.read(&mut buf).await {
                Ok(n) => n,
                Err(err) => {
                    state
                        .emit(NetEvent::FileTransferFailed {
                            transfer_id,
                            reason: format!("Error leyendo disco: {err}"),
                        })
                        .await;
                    return;
                }
            };
            if n == 0 {
                if offset == 0 {
                    let pkt = WireEnvelope {
                        protocol_version: PROTOCOL_VERSION,
                        msg_id: state.next_id(),
                        timestamp_unix_ms: now_unix_ms(),
                        payload: WirePayload::FileChunk(FileChunkPacket {
                            transfer_id,
                            entry_index: idx as u32,
                            offset_bytes: 0,
                            chunk_blake3: *blake3::hash(&[]).as_bytes(),
                            data: Vec::new(),
                        }),
                    };
                    if let Err(err) = write_frame(&mut send_stream, &pkt).await {
                        state
                            .emit(NetEvent::FileTransferFailed {
                                transfer_id,
                                reason: format!("Error enviando chunk QUIC: {err}"),
                            })
                            .await;
                        return;
                    }
                }
                break;
            }

            let chunk_slice = &buf[..n];
            let chunk_hash = *blake3::hash(chunk_slice).as_bytes();
            bundle_hasher.update(chunk_slice);

            let pkt = WireEnvelope {
                protocol_version: PROTOCOL_VERSION,
                msg_id: state.next_id(),
                timestamp_unix_ms: now_unix_ms(),
                payload: WirePayload::FileChunk(FileChunkPacket {
                    transfer_id,
                    entry_index: idx as u32,
                    offset_bytes: offset,
                    chunk_blake3: chunk_hash,
                    data: chunk_slice.to_vec(),
                }),
            };

            if let Err(err) = write_frame(&mut send_stream, &pkt).await {
                state
                    .emit(NetEvent::FileTransferFailed {
                        transfer_id,
                        reason: format!("Error enviando chunk QUIC: {err}"),
                    })
                    .await;
                return;
            }

            offset = offset.saturating_add(n as u64);
            sent_total = sent_total.saturating_add(n as u64);

            state
                .emit(NetEvent::FileTransferProgress {
                    transfer_id,
                    file_name: src.entry.relative_path.clone(),
                    bytes_transferred: sent_total,
                    total_bytes: transfer.total_bytes,
                    outbound: true,
                })
                .await;

            throttle_bandwidth(n, limit_kbps).await;
        }
    }

    let complete_env = WireEnvelope {
        protocol_version: PROTOCOL_VERSION,
        msg_id: state.next_id(),
        timestamp_unix_ms: now_unix_ms(),
        payload: WirePayload::FileComplete {
            transfer_id,
            bundle_blake3: *bundle_hasher.finalize().as_bytes(),
        },
    };
    let _ = write_frame(&mut send_stream, &complete_env).await;
    let _ = send_stream.finish();
    let _ = send_stream.stopped().await;

    state.transfer_controls.write().await.remove(&transfer_id);
    let peer_nick = state
        .peers
        .read()
        .await
        .get(&transfer.peer_id)
        .map(|p| p.info.nickname.clone())
        .unwrap_or_else(|| transfer.peer_id.short_hex());
    state
        .emit(NetEvent::FileTransferCompleted {
            transfer_id,
            peer_id: transfer.peer_id,
            from_nick: peer_nick,
            scope: transfer.scope,
            summary_name,
            file_count: transfer.file_count,
            is_folder: transfer.is_folder,
            saved_path: transfer.display_local_path,
            outbound: true,
        })
        .await;
}

async fn handle_inbound_file_stream(
    state: Arc<SharedState>,
    peer_id: PeerId,
    mut recv: RecvStream,
) -> Result<()> {
    let mut active_transfer_id: Option<u64> = None;
    let mut offer_opt: Option<FileOfferHeader> = None;
    let mut received_total: u64 = 0;
    let mut part_files: HashMap<u32, (PathBuf, PathBuf)> = HashMap::new();

    let (download_root, conflict_policy) = {
        let cfg = state.transfers_cfg.read().await;
        let dir = cfg
            .download_dir
            .clone()
            .unwrap_or_else(|| state.downloads_dir.clone());
        (dir, cfg.conflict_policy)
    };

    loop {
        let env = read_frame(&mut recv).await?;
        match env.payload {
            WirePayload::FileChunk(chunk) => {
                if active_transfer_id.is_none() {
                    active_transfer_id = Some(chunk.transfer_id);
                    let inbound = state.inbound_transfers.read().await;
                    let pending = inbound
                        .get(&chunk.transfer_id)
                        .filter(|p| p.peer_id == peer_id)
                        .ok_or_else(|| {
                            anyhow!("Transferencia no autorizada {}", chunk.transfer_id)
                        })?;
                    offer_opt = Some(pending.offer.clone());
                }

                let transfer_id = active_transfer_id.unwrap_or(chunk.transfer_id);
                if let Some(ctrl) = state
                    .transfer_controls
                    .read()
                    .await
                    .get(&transfer_id)
                    .cloned()
                    && ctrl.is_cancelled()
                {
                    return Err(anyhow!("Transferencia cancelada localmente"));
                }

                let offer = offer_opt
                    .as_ref()
                    .ok_or_else(|| anyhow!("Oferta de transferencia ausente"))?;
                let entry = offer
                    .entries
                    .get(chunk.entry_index as usize)
                    .ok_or_else(|| anyhow!("Índice de archivo inválido {}", chunk.entry_index))?;

                let (part_path, final_path) =
                    if let Some(paths) = part_files.get(&chunk.entry_index) {
                        paths.clone()
                    } else {
                        let sanitized = sanitize_relative_path(&entry.relative_path)?;
                        let Some(dest) =
                            resolve_safe_destination(&download_root, &sanitized, conflict_policy)?
                        else {
                            continue;
                        };
                        let mut part_os = dest.as_os_str().to_os_string();
                        part_os.push(".laneco.part");
                        let part = PathBuf::from(part_os);
                        part_files.insert(chunk.entry_index, (part.clone(), dest.clone()));
                        (part, dest)
                    };

                write_verified_part_chunk(
                    &part_path,
                    chunk.offset_bytes,
                    &chunk.chunk_blake3,
                    &chunk.data,
                )
                .await?;

                received_total = received_total.saturating_add(chunk.data.len() as u64);
                state
                    .emit(NetEvent::FileTransferProgress {
                        transfer_id,
                        file_name: final_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("archivo")
                            .to_string(),
                        bytes_transferred: received_total,
                        total_bytes: offer.total_bytes,
                        outbound: false,
                    })
                    .await;
            }
            WirePayload::FileCancel { transfer_id } => {
                for (_, (part, _)) in part_files.drain() {
                    let _ = tokio::fs::remove_file(part).await;
                }
                state.inbound_transfers.write().await.remove(&transfer_id);
                state.transfer_controls.write().await.remove(&transfer_id);
                state
                    .emit(NetEvent::FileTransferFailed {
                        transfer_id,
                        reason: "Cancelado por el remitente".to_string(),
                    })
                    .await;
                return Ok(());
            }
            WirePayload::FileComplete { transfer_id, .. } => {
                let offer = offer_opt
                    .as_ref()
                    .ok_or_else(|| anyhow!("FileComplete sin oferta previa"))?;

                let mut first_saved: Option<(PathBuf, String)> = None;
                for (idx, (part_path, final_path)) in part_files.drain() {
                    let entry = &offer.entries[idx as usize];
                    let (sz, actual_hash) = hash_file_streaming(&part_path).await?;
                    if sz != entry.size_bytes || actual_hash != entry.blake3_hash {
                        let _ = tokio::fs::remove_file(&part_path).await;
                        state
                            .emit(NetEvent::FileTransferFailed {
                                transfer_id,
                                reason: format!(
                                    "Hash BLAKE3 final inválido para {}",
                                    entry.relative_path
                                ),
                            })
                            .await;
                        return Err(anyhow!("Hash BLAKE3 final inválido"));
                    }
                    if final_path.exists() {
                        let _ = tokio::fs::remove_file(&final_path).await;
                    }
                    tokio::fs::rename(&part_path, &final_path).await?;
                    if idx == 0 || first_saved.is_none() {
                        first_saved = Some((final_path, entry.relative_path.clone()));
                    }
                }

                let is_folder = offer_is_folder(&offer.entries);
                let file_count = offer.entries.len();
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
                let saved_path = first_saved.map(|(p, rel)| {
                    if is_folder {
                        resolve_saved_folder_root(&p, &rel)
                    } else {
                        p
                    }
                });
                let scope = offer.scope.clone();
                let from_nick = state
                    .peers
                    .read()
                    .await
                    .get(&peer_id)
                    .map(|p| p.info.nickname.clone())
                    .unwrap_or_else(|| peer_id.short_hex());
                state.inbound_transfers.write().await.remove(&transfer_id);
                state.transfer_controls.write().await.remove(&transfer_id);
                state
                    .emit(NetEvent::FileTransferCompleted {
                        transfer_id,
                        peer_id,
                        from_nick,
                        scope,
                        summary_name: summary,
                        file_count,
                        is_folder,
                        saved_path,
                        outbound: false,
                    })
                    .await;
                return Ok(());
            }
            _ => return Err(anyhow!("Frame inesperado en stream de transferencia")),
        }
    }
}

async fn broadcast_envelope(state: &SharedState, env: WireEnvelope) {
    let senders: Vec<mpsc::Sender<WireEnvelope>> = {
        let guard = state.peers.read().await;
        guard.values().map(|p| p.outbound_tx.clone()).collect()
    };
    for tx in senders {
        let _ = tx.send(env.clone()).await;
    }
}

async fn send_to_peer(state: &SharedState, target: PeerId, env: WireEnvelope) {
    let tx_opt = {
        let guard = state.peers.read().await;
        guard.get(&target).map(|p| p.outbound_tx.clone())
    };
    if let Some(tx) = tx_opt {
        let _ = tx.send(env).await;
    }
}

async fn try_connect_peer(state: Arc<SharedState>, endpoint: Endpoint, target: SocketAddr) {
    {
        let peers = state.peers.read().await;
        if peers.values().any(|p| p.info.remote_addr == target) {
            return;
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

    if let Err(err) = res {
        debug!(target = %target, error = %err, "Intento de conexión P2P no completado");
    }
}

async fn connect_and_handshake(
    state: Arc<SharedState>,
    endpoint: Endpoint,
    target: SocketAddr,
) -> Result<()> {
    let connecting = endpoint
        .connect(target, "localhost")
        .with_context(|| format!("Error iniciando conexión QUIC a {target}"))?;
    let conn = tokio::time::timeout(Duration::from_secs(5), connecting)
        .await
        .map_err(|_| anyhow!("Timeout conectando a {target}"))?
        .with_context(|| format!("Fallo handshake TLS/QUIC con {target}"))?;

    let (mut send, mut recv) = conn
        .open_bi()
        .await
        .context("No se pudo abrir stream de control QUIC")?;

    let hello = WireEnvelope {
        protocol_version: PROTOCOL_VERSION,
        msg_id: state.next_id(),
        timestamp_unix_ms: now_unix_ms(),
        payload: WirePayload::HandshakeHello(state.build_hello().await),
    };
    write_frame(&mut send, &hello).await?;

    let ack_env = read_frame(&mut recv).await?;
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
        conn.close(0u32.into(), b"self");
        return Err(anyhow!("Ignorando conexión hacia nuestro propio PeerId"));
    }

    if state.peers.read().await.contains_key(&ack.peer_id) {
        conn.close(0u32.into(), b"already-connected");
        return Ok(());
    }

    verify_tls_binding(
        ack.peer_id,
        &ack.ed25519_pubkey,
        &ack.tls_cert_blake3,
        &ack.ed25519_signature,
    )?;

    let trust = {
        let priv_cfg = state.privacy_cfg.read().await;
        evaluate_peer_trust(&priv_cfg, ack.peer_id, &ack.ed25519_pubkey)
    };
    if trust == TofuDecision::Blocked {
        conn.close(1u32.into(), b"blocked");
        return Err(anyhow!("Par bloqueado localmente"));
    }

    let info = ConnectedPeerInfo {
        peer_id: ack.peer_id,
        ed25519_pubkey: ack.ed25519_pubkey,
        nickname: ack.nickname,
        remote_addr: conn.remote_address(),
        status: ack.status,
        status_message: ack.status_message,
        trust,
    };

    run_peer_session(state, conn, send, recv, info).await
}

async fn handle_inbound_connection(state: Arc<SharedState>, conn: Connection) -> Result<()> {
    let (mut send, mut recv) = conn
        .accept_bi()
        .await
        .context("No se pudo aceptar stream de control entrante")?;

    let hello_env = read_frame(&mut recv).await?;
    let WirePayload::HandshakeHello(hello) = hello_env.payload else {
        return Err(anyhow!("Primer frame entrante no es HandshakeHello"));
    };

    if hello.peer_id == state.identity.peer_id() {
        let ack = state
            .build_ack(false, Some("Mismo PeerId local".to_string()))
            .await;
        let _ = write_frame(
            &mut send,
            &WireEnvelope {
                protocol_version: PROTOCOL_VERSION,
                msg_id: state.next_id(),
                timestamp_unix_ms: now_unix_ms(),
                payload: WirePayload::HandshakeAck(ack),
            },
        )
        .await;
        return Err(anyhow!("Ignorando auto-conexión por PeerId"));
    }

    if let Err(err) = verify_tls_binding(
        hello.peer_id,
        &hello.ed25519_pubkey,
        &hello.tls_cert_blake3,
        &hello.ed25519_signature,
    ) {
        let ack = state.build_ack(false, Some(err.to_string())).await;
        let _ = write_frame(
            &mut send,
            &WireEnvelope {
                protocol_version: PROTOCOL_VERSION,
                msg_id: state.next_id(),
                timestamp_unix_ms: now_unix_ms(),
                payload: WirePayload::HandshakeAck(ack),
            },
        )
        .await;
        return Err(err);
    }

    let trust = {
        let priv_cfg = state.privacy_cfg.read().await;
        evaluate_peer_trust(&priv_cfg, hello.peer_id, &hello.ed25519_pubkey)
    };
    if trust == TofuDecision::Blocked {
        let ack = state
            .build_ack(false, Some("Peer bloqueado".to_string()))
            .await;
        let _ = write_frame(
            &mut send,
            &WireEnvelope {
                protocol_version: PROTOCOL_VERSION,
                msg_id: state.next_id(),
                timestamp_unix_ms: now_unix_ms(),
                payload: WirePayload::HandshakeAck(ack),
            },
        )
        .await;
        return Err(anyhow!("Peer bloqueado"));
    }

    {
        let peers = state.peers.read().await;
        if peers.contains_key(&hello.peer_id) && state.identity.peer_id() < hello.peer_id {
            let ack = state
                .build_ack(false, Some("Sesión duplicada (desempate)".to_string()))
                .await;
            let _ = write_frame(
                &mut send,
                &WireEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    msg_id: state.next_id(),
                    timestamp_unix_ms: now_unix_ms(),
                    payload: WirePayload::HandshakeAck(ack),
                },
            )
            .await;
            return Ok(());
        }
    }

    let ack = state.build_ack(true, None).await;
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
    };

    run_peer_session(state, conn, send, recv, info).await
}

async fn run_peer_session(
    state: Arc<SharedState>,
    conn: Connection,
    mut send: SendStream,
    mut recv: RecvStream,
    info: ConnectedPeerInfo,
) -> Result<()> {
    let peer_id = info.peer_id;
    let peer_trust = info.trust;
    let (out_tx, mut out_rx) = mpsc::channel::<WireEnvelope>(256);

    let replaced_existing = {
        let mut peers = state.peers.write().await;
        if let Some(prev) = peers.insert(
            peer_id,
            ActivePeerSession {
                info: info.clone(),
                outbound_tx: out_tx.clone(),
                connection: conn.clone(),
            },
        ) {
            prev.connection.close(0u32.into(), b"replaced");
            true
        } else {
            false
        }
    };

    if replaced_existing {
        debug!(peer = %peer_id.short_hex(), nick = %info.nickname, addr = %info.remote_addr, "Sesión P2P reemplazada");
        state.emit(NetEvent::PeerUpdated(info)).await;
    } else {
        info!(peer = %peer_id.short_hex(), nick = %info.nickname, addr = %info.remote_addr, "Par P2P conectado");
        state.emit(NetEvent::PeerConnected(info)).await;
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
    let uni_task = tokio::spawn(async move {
        while let Ok(uni_recv) = uni_conn.accept_uni().await {
            let st = uni_state.clone();
            tokio::spawn(async move {
                if let Err(err) = handle_inbound_file_stream(st, peer_id, uni_recv).await {
                    debug!(peer = %peer_id.short_hex(), error = %err, "Stream de archivo finalizado");
                }
            });
        }
    });

    let heartbeat_secs = state.network_cfg.heartbeat_interval_secs.max(2);
    let timeout_secs = state.network_cfg.peer_timeout_secs.max(heartbeat_secs * 2);
    let mut hb_tick = interval(Duration::from_secs(heartbeat_secs));
    hb_tick.tick().await;
    let mut last_rx = Instant::now();

    let disconnect_reason: String = loop {
        tokio::select! {
            frame_res = read_frame(&mut recv) => {
                match frame_res {
                    Ok(env) => {
                        last_rx = Instant::now();
                        let from_nick = {
                            let peers = state.peers.read().await;
                            peers.get(&peer_id)
                                .map(|p| p.info.nickname.clone())
                                .unwrap_or_else(|| peer_id.short_hex())
                        };

                        match env.payload {
                            WirePayload::Heartbeat { sent_at_ms } => {
                                let ack = WireEnvelope {
                                    protocol_version: PROTOCOL_VERSION,
                                    msg_id: state.next_id(),
                                    timestamp_unix_ms: now_unix_ms(),
                                    payload: WirePayload::HeartbeatAck { echoed_at_ms: sent_at_ms },
                                };
                                let _ = out_tx.try_send(ack);
                            }
                            WirePayload::HeartbeatAck { .. } => {}
                            WirePayload::PresenceUpdate { nickname, status, status_message } => {
                                let updated = {
                                    let mut peers = state.peers.write().await;
                                    if let Some(session) = peers.get_mut(&peer_id) {
                                        session.info.nickname = nickname;
                                        session.info.status = status;
                                        session.info.status_message = status_message;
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
                                let key_opt = state.channel_keys.read().await.get(&channel).cloned();
                                let Some(channel_pass) = key_opt else {
                                    continue;
                                };
                                match (body, channel_pass) {
                                    (ChannelBody::PlainText(text), _) => {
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
                                    (enc @ ChannelBody::Encrypted { .. }, Some(pass)) => {
                                        if let Ok(text) = decrypt_channel_message(&pass, &enc) {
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
                                        state
                                            .emit(NetEvent::ChannelMessage {
                                                msg_id: env.msg_id,
                                                from_peer: peer_id,
                                                from_nick,
                                                channel,
                                                text: "[Mensaje cifrado: únete con contraseña mediante /join]".to_string(),
                                                reply_to_msg_id,
                                                timestamp_unix_ms: env.timestamp_unix_ms,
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
                                state.emit(NetEvent::ChannelTopicChanged {
                                    channel,
                                    topic,
                                    by_nick: from_nick,
                                }).await;
                            }
                            WirePayload::Nudge { .. } => {
                                let allow = {
                                    let mut map = state.last_nudge_from.write().await;
                                    let now = Instant::now();
                                    let ok = map
                                        .get(&peer_id)
                                        .map(|prev| now.duration_since(*prev).as_secs() >= NUDGE_COOLDOWN_SECS)
                                        .unwrap_or(true);
                                    if ok {
                                        map.insert(peer_id, now);
                                    }
                                    ok
                                };
                                if allow {
                                    state.emit(NetEvent::NudgeReceived { from_nick }).await;
                                }
                            }
                            WirePayload::MassMessage { text, urgent_popup } => {
                                state.emit(NetEvent::MassMessageReceived {
                                    from_nick,
                                    text,
                                    urgent_popup,
                                }).await;
                            }
                            WirePayload::TypingIndicator { is_typing, .. } => {
                                state.emit(NetEvent::TypingReceived {
                                    from_nick,
                                    is_typing,
                                }).await;
                            }
                            WirePayload::FileOffer(offer) => {
                                let transfer_id = offer.transfer_id;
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

                                let is_chat_media = !is_folder
                                    && file_count == 1
                                    && total_bytes <= 20 * 1024 * 1024
                                    && (is_image_file_ext(&summary)
                                        || is_audio_file_ext(&summary));

                                let auto_accepted = is_chat_media || {
                                    let cfg = state.transfers_cfg.read().await;
                                    should_auto_accept(&cfg, peer_trust, total_bytes)
                                };

                                let ctrl = TransferControl::new();
                                state.transfer_controls.write().await.insert(transfer_id, ctrl);
                                state.inbound_transfers.write().await.insert(
                                    transfer_id,
                                    PendingInboundTransfer {
                                        peer_id,
                                        offer,
                                    },
                                );

                                if auto_accepted {
                                    handle_file_offer_response(&state, transfer_id, true, None).await;
                                }

                                state.emit(NetEvent::IncomingFileOffer {
                                    transfer_id,
                                    from_nick,
                                    summary_name: summary,
                                    file_count,
                                    total_bytes,
                                    is_folder,
                                    auto_accepted,
                                }).await;
                            }
                            WirePayload::FileAccept(accept) => {
                                let st = state.clone();
                                tokio::spawn(async move {
                                    run_outbound_file_stream(
                                        st,
                                        accept.transfer_id,
                                        accept.resume_from_entry,
                                        accept.resume_offset_bytes,
                                    )
                                    .await;
                                });
                            }
                            WirePayload::FileReject { transfer_id, reason } => {
                                state.outbound_transfers.write().await.remove(&transfer_id);
                                state.transfer_controls.write().await.remove(&transfer_id);
                                state.emit(NetEvent::FileTransferFailed {
                                    transfer_id,
                                    reason: format!("Rechazado: {reason}"),
                                }).await;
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
                                let allowed = match &scope {
                                    ChatScope::Channel(ch) => {
                                        ch == "#Main"
                                            || state.channel_keys.read().await.contains_key(ch)
                                    }
                                    ChatScope::Private | ChatScope::Group(_) => true,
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
                                let allowed = match &scope {
                                    ChatScope::Channel(ch) => {
                                        ch == "#Main"
                                            || state.channel_keys.read().await.contains_key(ch)
                                    }
                                    ChatScope::Private | ChatScope::Group(_) => true,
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
                                target_msg_id,
                                emoji,
                            } => {
                                let allowed = match &scope {
                                    ChatScope::Channel(ch) => {
                                        ch == "#Main"
                                            || state.channel_keys.read().await.contains_key(ch)
                                    }
                                    ChatScope::Private | ChatScope::Group(_) => true,
                                };
                                if allowed && !emoji.trim().is_empty() {
                                    state
                                        .emit(NetEvent::ReactionToggled {
                                            from_peer: peer_id,
                                            scope,
                                            target_msg_id,
                                            emoji,
                                        })
                                        .await;
                                }
                            }
                            WirePayload::PinMessage {
                                scope,
                                target_msg_id,
                                pinned,
                            } => {
                                let allowed = match &scope {
                                    ChatScope::Channel(ch) => {
                                        ch == "#Main"
                                            || state.channel_keys.read().await.contains_key(ch)
                                    }
                                    ChatScope::Private | ChatScope::Group(_) => true,
                                };
                                if allowed {
                                    state
                                        .emit(NetEvent::MessagePinned {
                                            from_peer: peer_id,
                                            scope,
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
                            } => {
                                let allowed = match &scope {
                                    ChatScope::Channel(ch) => {
                                        ch == "#Main"
                                            || state.channel_keys.read().await.contains_key(ch)
                                    }
                                    ChatScope::Private | ChatScope::Group(_) => true,
                                };
                                if allowed && !options.is_empty() {
                                    state
                                        .emit(NetEvent::PollCreated {
                                            from_peer: peer_id,
                                            from_nick,
                                            scope,
                                            poll_id,
                                            question,
                                            options,
                                            allow_multiple,
                                            timestamp_unix_ms: env.timestamp_unix_ms,
                                        })
                                        .await;
                                }
                            }
                            WirePayload::PollVote {
                                scope,
                                poll_id,
                                option_index,
                            } => {
                                let allowed = match &scope {
                                    ChatScope::Channel(ch) => {
                                        ch == "#Main"
                                            || state.channel_keys.read().await.contains_key(ch)
                                    }
                                    ChatScope::Private | ChatScope::Group(_) => true,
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
                                if is_trusted && text.len() <= 64 * 1024 {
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
                            WirePayload::VoiceFrame {
                                call_id,
                                seq,
                                pcm_i16_le,
                            } => {
                                if pcm_i16_le.len() <= 8192 {
                                    state
                                        .emit(NetEvent::VoiceFrameReceived {
                                            from_peer: peer_id,
                                            call_id,
                                            seq,
                                            pcm_i16_le,
                                        })
                                        .await;
                                }
                            }
                            _ => {}
                        }
                    }
                    Err(err) => {
                        break format!("Stream cerrado: {err}");
                    }
                }
            }
            Some(out_env) = out_rx.recv() => {
                if let Err(err) = write_frame(&mut send, &out_env).await {
                    break format!("Error escribiendo en QUIC: {err}");
                }
            }
            _ = hb_tick.tick() => {
                if last_rx.elapsed() > Duration::from_secs(timeout_secs) {
                    break format!("Timeout de heartbeat ({timeout_secs}s)");
                }
                let hb = WireEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    msg_id: state.next_id(),
                    timestamp_unix_ms: now_unix_ms(),
                    payload: WirePayload::Heartbeat { sent_at_ms: now_unix_ms() },
                };
                if let Err(err) = write_frame(&mut send, &hb).await {
                    break format!("Error enviando heartbeat: {err}");
                }
            }
        }
    };

    uni_task.abort();
    let removed_current = {
        let mut peers = state.peers.write().await;
        if let Some(current) = peers.get(&peer_id)
            && current.connection.stable_id() == conn.stable_id()
        {
            peers.remove(&peer_id);
            true
        } else {
            false
        }
    };
    conn.close(0u32.into(), b"bye");
    if removed_current {
        state
            .emit(NetEvent::PeerDisconnected {
                peer_id,
                reason: disconnect_reason,
            })
            .await;
    }

    Ok(())
}

async fn write_frame(send: &mut SendStream, env: &WireEnvelope) -> Result<()> {
    let framed = encode_envelope(env)?;
    send.write_all(&framed)
        .await
        .context("Error escribiendo bytes en stream QUIC")
}

async fn read_frame(recv: &mut RecvStream) -> Result<WireEnvelope> {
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
    Ok(decode_envelope_body(&payload)?)
}

async fn run_udp_discovery(
    state: Arc<SharedState>,
    endpoint: Endpoint,
    mut manual_trigger: mpsc::Receiver<()>,
) -> Result<()> {
    if !state.network_cfg.enable_multicast && !state.network_cfg.enable_broadcast_fallback {
        return Ok(());
    }

    let iface_ip = resolve_preferred_ipv4(state.network_cfg.preferred_interface.as_deref());
    let mcast_ip: Ipv4Addr = state
        .network_cfg
        .multicast_group
        .parse()
        .unwrap_or(Ipv4Addr::new(239, 255, 77, 88));
    let disc_port = state.network_cfg.discovery_port;

    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
        .context("No se pudo crear socket UDP de descubrimiento")?;
    socket
        .set_reuse_address(true)
        .context("Error configurando SO_REUSEADDR")?;

    let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, disc_port));
    socket
        .bind(&SockAddr::from(bind_addr))
        .with_context(|| format!("Error en bind UDP descubrimiento en {bind_addr}"))?;

    if state.network_cfg.enable_multicast {
        if let Err(err) = socket.join_multicast_v4(&mcast_ip, &iface_ip) {
            warn!(error = %err, iface = %iface_ip, "Fallback multicast a UNSPECIFIED");
            let _ = socket.join_multicast_v4(&mcast_ip, &Ipv4Addr::UNSPECIFIED);
        }
        let _ = socket.set_multicast_loop_v4(true);
        if iface_ip != Ipv4Addr::UNSPECIFIED {
            let _ = socket.set_multicast_if_v4(&iface_ip);
        }
    }
    if state.network_cfg.enable_broadcast_fallback {
        let _ = socket.set_broadcast(true);
    }

    socket.set_nonblocking(true)?;
    let std_sock: std::net::UdpSocket = socket.into();
    let udp = UdpSocket::from_std(std_sock)?;

    let mcast_target = SocketAddr::V4(SocketAddrV4::new(mcast_ip, disc_port));
    let bcast_target = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, disc_port));

    let mut tick = interval(Duration::from_secs(DISCOVERY_INTERVAL_SECS));
    let mut recv_buf = [0u8; 2048];
    let mut nonce: u64 = 1;

    loop {
        tokio::select! {
            _ = tick.tick() => {
                nonce = nonce.wrapping_add(1);
                send_beacon(&state, &udp, mcast_target, bcast_target, nonce).await;
            }
            Some(()) = manual_trigger.recv() => {
                nonce = nonce.wrapping_add(1);
                send_beacon(&state, &udp, mcast_target, bcast_target, nonce).await;
            }
            Ok((len, src_addr)) = udp.recv_from(&mut recv_buf) => {
                if let Ok(beacon) = postcard::from_bytes::<DiscoveryBeacon>(&recv_buf[..len])
                    && beacon.protocol_version == PROTOCOL_VERSION
                    && beacon.peer_id != state.identity.peer_id()
                {
                    {
                        let peers = state.peers.read().await;
                        if peers.contains_key(&beacon.peer_id) {
                            continue;
                        }
                    }
                    let mut target = src_addr;
                    target.set_port(beacon.quic_port);
                    let st = state.clone();
                    let ep = endpoint.clone();
                    tokio::spawn(async move {
                        try_connect_peer(st, ep, target).await;
                    });
                }
            }
        }
    }
}

async fn send_beacon(
    state: &SharedState,
    udp: &UdpSocket,
    mcast_target: SocketAddr,
    bcast_target: SocketAddr,
    nonce: u64,
) {
    let beacon = DiscoveryBeacon {
        protocol_version: PROTOCOL_VERSION,
        peer_id: state.identity.peer_id(),
        ed25519_pubkey: state.identity.public_key_bytes(),
        nickname: state.nickname.read().await.clone(),
        quic_port: state.network_cfg.quic_port,
        status: *state.status.read().await,
        nonce,
    };

    let Ok(bytes) = postcard::to_allocvec(&beacon) else {
        return;
    };

    if state.network_cfg.enable_multicast {
        let _ = udp.send_to(&bytes, mcast_target).await;
    }
    if state.network_cfg.enable_broadcast_fallback {
        let _ = udp.send_to(&bytes, bcast_target).await;
    }
}

fn start_mdns_discovery(state: Arc<SharedState>, endpoint: Endpoint) -> Option<ServiceDaemon> {
    if !state.network_cfg.enable_mdns {
        return None;
    }

    let daemon = match ServiceDaemon::new() {
        Ok(d) => d,
        Err(err) => {
            warn!(error = %err, "No se pudo iniciar demonio mDNS");
            return None;
        }
    };

    let peer_hex = state.identity.peer_id().to_string();
    let short = state.identity.peer_id().short_hex();
    let instance_name = format!("laneco-{short}");
    let host_name = format!("{short}.local.");
    let pref_ip = resolve_preferred_ipv4(state.network_cfg.preferred_interface.as_deref());
    let ip_str = if pref_ip == Ipv4Addr::UNSPECIFIED {
        String::new()
    } else {
        pref_ip.to_string()
    };

    let proto_str = PROTOCOL_VERSION.to_string();
    let props = [
        ("peer_id", peer_hex.as_str()),
        ("proto", proto_str.as_str()),
    ];

    if let Ok(mut svc) = ServiceInfo::new(
        MDNS_SERVICE_TYPE,
        &instance_name,
        &host_name,
        &ip_str,
        state.network_cfg.quic_port,
        &props[..],
    ) {
        if ip_str.is_empty() {
            svc = svc.enable_addr_auto();
        }
        if let Err(err) = daemon.register(svc) {
            warn!(error = %err, "Error registrando servicio mDNS");
        }
    }

    if let Ok(receiver) = daemon.browse(MDNS_SERVICE_TYPE) {
        let rt_handle = tokio::runtime::Handle::current();
        let local_peer_hex = peer_hex;
        let st_for_mdns = state.clone();
        let _ = std::thread::Builder::new()
            .name("laneco-mdns".to_string())
            .spawn(move || {
                while let Ok(event) = receiver.recv() {
                    if let ServiceEvent::ServiceResolved(resolved) = event {
                        if resolved.get_property_val_str("peer_id") == Some(local_peer_hex.as_str())
                        {
                            continue;
                        }
                        if let Some(peer_hex_str) = resolved.get_property_val_str("peer_id")
                            && let Some(p_id) = PeerId::from_hex(peer_hex_str)
                        {
                            let already = rt_handle.block_on(async {
                                st_for_mdns.peers.read().await.contains_key(&p_id)
                            });
                            if already {
                                continue;
                            }
                        }
                        let port = resolved.get_port();
                        for ipv4 in resolved.get_addresses_v4() {
                            let target = SocketAddr::V4(SocketAddrV4::new(ipv4, port));
                            let st = st_for_mdns.clone();
                            let ep = endpoint.clone();
                            rt_handle.spawn(async move {
                                try_connect_peer(st, ep, target).await;
                            });
                        }
                    }
                }
            });
    }

    Some(daemon)
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn offer_is_folder(entries: &[FileOfferEntry]) -> bool {
    entries
        .iter()
        .any(|e| e.relative_path.contains('/') || e.relative_path.contains('\\'))
}

fn folder_name_from_rel(rel: &str) -> Option<String> {
    rel.split(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn resolve_saved_folder_root(saved_file: &Path, rel_path: &str) -> PathBuf {
    let segs = rel_path
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .count();
    let mut cur = saved_file.to_path_buf();
    if segs > 1 {
        for _ in 0..(segs - 1) {
            if let Some(p) = cur.parent() {
                cur = p.to_path_buf();
            }
        }
    } else if let Some(p) = cur.parent() {
        cur = p.to_path_buf();
    }
    cur
}

pub fn is_image_file_ext(name: &str) -> bool {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp")
    )
}

pub fn is_audio_file_ext(name: &str) -> bool {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some("wav" | "ogg" | "mp3" | "m4a" | "flac" | "opus" | "aac")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::TransferAcceptPolicy;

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

        let net_cfg = NetworkConfig {
            quic_port: 0,
            enable_mdns: false,
            enable_multicast: false,
            enable_broadcast_fallback: false,
            ..NetworkConfig::default()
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
            net_cfg.clone(),
            PrivacyConfig::default(),
            t_cfg.clone(),
            dl_dir.clone(),
            vec![],
        )
        .expect("Nodo 1");

        let addr1 = loop {
            if let Some(NetEvent::Listening { bind_addr }) =
                tokio::time::timeout(Duration::from_secs(3), rx1.recv())
                    .await
                    .expect("timeout")
            {
                break SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, bind_addr.port()));
            }
        };

        let (h2, mut rx2) = P2pEngine::start(
            id2,
            "Emisor".to_string(),
            net_cfg,
            PrivacyConfig::default(),
            t_cfg,
            src_dir,
            vec![addr1],
        )
        .expect("Nodo 2");

        for _ in 0..10 {
            if let Ok(Some(NetEvent::PeerConnected(_))) =
                tokio::time::timeout(Duration::from_secs(3), rx2.recv()).await
            {
                break;
            }
        }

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
}
