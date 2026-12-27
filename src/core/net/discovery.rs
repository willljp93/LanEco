use super::{SharedState, try_connect_peer};
use crate::core::crypto::verify_discovery_beacon_signature;
use crate::core::protocol::{DiscoveryBeacon, PROTOCOL_VERSION, PeerId, PresenceStatus};
use crate::core::remote::SlidingWindowLimiter;
use anyhow::{Context, Result, anyhow};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use quinn::Endpoint;
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::time::{Instant, interval};
use tracing::warn;

const MDNS_SERVICE_TYPE: &str = "_laneco._udp.local.";
const DISCOVERY_INTERVAL_SECS: u64 = 12;
const MAX_TRACKED_RATE_ENTRIES: usize = 1024;
const BASE_BACKOFF_SECS: u64 = 2;
const MAX_BACKOFF_SECS: u64 = 60;
const MIN_RECONNECT_GAP: Duration = Duration::from_secs(2);
const DISCOVERY_TIMESTAMP_SKEW_SECS: u64 = 120;
const MAX_DISCOVERY_SEEN_NONCES: usize = 2048;
const DISCOVERY_UDP_MAX_PER_IP_SEC: usize = 10;
const DISCOVERY_UDP_MAX_GLOBAL_SEC: usize = 120;

fn presence_status_u8(status: PresenceStatus) -> u8 {
    match status {
        PresenceStatus::Available => 0,
        PresenceStatus::Away => 1,
        PresenceStatus::DoNotDisturb => 2,
        PresenceStatus::Invisible => 3,
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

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

pub(super) fn resolve_preferred_ipv4(preferred_iface: Option<&str>) -> Ipv4Addr {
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

pub(super) fn validate_discovery_beacon_at(
    beacon: &DiscoveryBeacon,
    local_peer_id: PeerId,
    src_addr: SocketAddr,
    now_secs: u64,
) -> Result<()> {
    if beacon.protocol_version != PROTOCOL_VERSION {
        return Err(anyhow!(
            "Versión incompatible en beacon: {}",
            beacon.protocol_version
        ));
    }
    if beacon.peer_id == local_peer_id {
        return Err(anyhow!("Beacon propio"));
    }
    if PeerId::from_pubkey(&beacon.ed25519_pubkey) != beacon.peer_id {
        return Err(anyhow!(
            "Beacon con peer_id inconsistente respecto a ed25519_pubkey"
        ));
    }
    if beacon.quic_port < 1024 {
        return Err(anyhow!(
            "Beacon con puerto QUIC privilegiado o inválido ({})",
            beacon.quic_port
        ));
    }
    let ip = src_addr.ip();
    if ip.is_unspecified() || ip.is_multicast() {
        return Err(anyhow!("Beacon desde IP de origen inválida: {ip}"));
    }
    if beacon.nickname.len() > 64 {
        return Err(anyhow!("Beacon con apodo excediendo límite"));
    }
    let skew = now_secs.abs_diff(beacon.timestamp_unix_s);
    if skew > DISCOVERY_TIMESTAMP_SKEW_SECS {
        return Err(anyhow!(
            "Beacon fuera de ventana temporal ({skew} s de desfase)"
        ));
    }
    verify_discovery_beacon_signature(
        beacon.protocol_version,
        beacon.peer_id,
        &beacon.ed25519_pubkey,
        &beacon.nickname,
        beacon.quic_port,
        presence_status_u8(beacon.status),
        beacon.nonce,
        beacon.timestamp_unix_s,
        &beacon.signature,
    )?;
    Ok(())
}

#[cfg(test)]
pub(super) fn validate_discovery_beacon(
    beacon: &DiscoveryBeacon,
    local_peer_id: PeerId,
    src_addr: SocketAddr,
) -> Result<()> {
    validate_discovery_beacon_at(beacon, local_peer_id, src_addr, beacon.timestamp_unix_s)
}

#[derive(Debug, Default)]
struct BeaconReplayCache {
    seen: HashSet<(PeerId, u64)>,
    order: VecDeque<(PeerId, u64)>,
}

impl BeaconReplayCache {
    fn record_if_new(&mut self, peer_id: PeerId, nonce: u64) -> bool {
        let key = (peer_id, nonce);
        if !self.seen.insert(key) {
            return false;
        }
        self.order.push_back(key);
        while self.order.len() > MAX_DISCOVERY_SEEN_NONCES {
            if let Some(old) = self.order.pop_front() {
                self.seen.remove(&old);
            }
        }
        true
    }
}

#[derive(Debug, Clone)]
struct BackoffRecord {
    last_attempt: Instant,
    next_allowed: Instant,
    failures: u32,
}

#[derive(Debug, Default)]
pub(super) struct DiscoveryRateLimiter {
    by_ip: HashMap<IpAddr, BackoffRecord>,
    by_peer: HashMap<PeerId, BackoffRecord>,
}

impl DiscoveryRateLimiter {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn allow_attempt(
        &mut self,
        ip: IpAddr,
        peer_id: Option<PeerId>,
        now: Instant,
    ) -> bool {
        if let Some(rec) = self.by_ip.get(&ip)
            && now < rec.next_allowed
        {
            return false;
        }
        if let Some(pid) = peer_id
            && let Some(rec) = self.by_peer.get(&pid)
            && now < rec.next_allowed
        {
            return false;
        }

        Self::prune_if_full(&mut self.by_ip, now);
        self.by_ip.insert(
            ip,
            BackoffRecord {
                last_attempt: now,
                next_allowed: now + MIN_RECONNECT_GAP,
                failures: self.by_ip.get(&ip).map_or(0, |r| r.failures),
            },
        );
        if let Some(pid) = peer_id {
            Self::prune_if_full(&mut self.by_peer, now);
            self.by_peer.insert(
                pid,
                BackoffRecord {
                    last_attempt: now,
                    next_allowed: now + MIN_RECONNECT_GAP,
                    failures: self.by_peer.get(&pid).map_or(0, |r| r.failures),
                },
            );
        }
        true
    }

    pub(super) fn record_failure(&mut self, ip: IpAddr, peer_id: Option<PeerId>, now: Instant) {
        Self::bump_record(&mut self.by_ip, ip, now);
        if let Some(pid) = peer_id {
            Self::bump_record(&mut self.by_peer, pid, now);
        }
    }

    pub(super) fn record_cooldown(
        &mut self,
        ip: IpAddr,
        peer_id: Option<PeerId>,
        cooldown: Duration,
        now: Instant,
    ) {
        let next = now + cooldown;
        Self::prune_if_full(&mut self.by_ip, now);
        let ip_entry = self.by_ip.entry(ip).or_insert(BackoffRecord {
            last_attempt: now,
            next_allowed: next,
            failures: 0,
        });
        ip_entry.last_attempt = now;
        if ip_entry.next_allowed < next {
            ip_entry.next_allowed = next;
        }
        if let Some(pid) = peer_id {
            Self::prune_if_full(&mut self.by_peer, now);
            let p_entry = self.by_peer.entry(pid).or_insert(BackoffRecord {
                last_attempt: now,
                next_allowed: next,
                failures: 0,
            });
            p_entry.last_attempt = now;
            if p_entry.next_allowed < next {
                p_entry.next_allowed = next;
            }
        }
    }

    pub(super) fn clear_backoff(&mut self, ip: IpAddr, peer_id: Option<PeerId>) {
        self.by_ip.remove(&ip);
        if let Some(pid) = peer_id {
            self.by_peer.remove(&pid);
        }
    }

    fn bump_record<K: Eq + std::hash::Hash + Copy>(
        map: &mut HashMap<K, BackoffRecord>,
        key: K,
        now: Instant,
    ) {
        Self::prune_if_full(map, now);
        let entry = map.entry(key).or_insert(BackoffRecord {
            last_attempt: now,
            next_allowed: now,
            failures: 0,
        });
        entry.last_attempt = now;
        entry.failures = entry.failures.saturating_add(1).min(8);
        let exp = (entry.failures - 1).min(5);
        let delay_secs = BASE_BACKOFF_SECS
            .saturating_mul(1u64 << exp)
            .min(MAX_BACKOFF_SECS);
        entry.next_allowed = now + Duration::from_secs(delay_secs);
    }

    fn prune_if_full<K: Eq + std::hash::Hash + Copy>(
        map: &mut HashMap<K, BackoffRecord>,
        now: Instant,
    ) {
        if map.len() < MAX_TRACKED_RATE_ENTRIES {
            return;
        }
        map.retain(|_, v| now < v.next_allowed);
        if map.len() >= MAX_TRACKED_RATE_ENTRIES
            && let Some(oldest_key) = map
                .iter()
                .min_by_key(|(_, v)| v.last_attempt)
                .map(|(k, _)| *k)
        {
            map.remove(&oldest_key);
        }
    }
}

pub(super) async fn run_udp_discovery(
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
    let mut nonce: u64 = now_unix_secs().wrapping_shl(16) ^ 1;
    let mut ip_packet_limiter: SlidingWindowLimiter<IpAddr> = SlidingWindowLimiter::new(
        Duration::from_secs(1),
        DISCOVERY_UDP_MAX_PER_IP_SEC,
        MAX_TRACKED_RATE_ENTRIES,
    );
    let mut global_packet_limiter: SlidingWindowLimiter<u8> = SlidingWindowLimiter::new(
        Duration::from_secs(1),
        DISCOVERY_UDP_MAX_GLOBAL_SEC,
        1,
    );
    let mut replay_cache = BeaconReplayCache::default();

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
                let now_inst = std::time::Instant::now();
                if !global_packet_limiter.allow(0, now_inst)
                    || !ip_packet_limiter.allow(src_addr.ip(), now_inst)
                {
                    continue;
                }
                let Ok(beacon) = postcard::from_bytes::<DiscoveryBeacon>(&recv_buf[..len]) else {
                    continue;
                };
                if validate_discovery_beacon_at(
                    &beacon,
                    state.identity.peer_id(),
                    src_addr,
                    now_unix_secs(),
                )
                .is_err()
                {
                    continue;
                }
                if !replay_cache.record_if_new(beacon.peer_id, beacon.nonce) {
                    continue;
                }
                {
                    let peers = state.peers.read().await;
                    if peers.contains_key(&beacon.peer_id) {
                        continue;
                    }
                }
                let mut target = src_addr;
                target.set_port(beacon.quic_port);
                let allowed = {
                    let mut limiter = state.discovery_limiter.write().await;
                    limiter.allow_attempt(target.ip(), Some(beacon.peer_id), now_inst)
                };
                if !allowed {
                    continue;
                }
                let st = state.clone();
                let ep = endpoint.clone();
                let claimed_pid = beacon.peer_id;
                tokio::spawn(async move {
                    try_connect_peer(st, ep, target, Some(claimed_pid)).await;
                });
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
    let nickname = state.nickname.read().await.clone();
    let status = *state.status.read().await;
    let timestamp_unix_s = now_unix_secs();
    let signature = state.identity.sign_discovery_beacon(
        PROTOCOL_VERSION,
        &nickname,
        state.network_cfg.quic_port,
        presence_status_u8(status),
        nonce,
        timestamp_unix_s,
    );
    let beacon = DiscoveryBeacon {
        protocol_version: PROTOCOL_VERSION,
        peer_id: state.identity.peer_id(),
        ed25519_pubkey: state.identity.public_key_bytes(),
        nickname,
        quic_port: state.network_cfg.quic_port,
        status,
        nonce,
        timestamp_unix_s,
        signature,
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

pub(super) fn start_mdns_discovery(
    state: Arc<SharedState>,
    endpoint: Endpoint,
) -> Option<ServiceDaemon> {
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
                        if let Some(proto_txt) = resolved.get_property_val_str("proto")
                            && proto_txt.parse::<u16>().ok() != Some(PROTOCOL_VERSION)
                        {
                            continue;
                        }
                        let claimed_pid = resolved
                            .get_property_val_str("peer_id")
                            .and_then(PeerId::from_hex);
                        if let Some(p_id) = claimed_pid {
                            let already = rt_handle.block_on(async {
                                st_for_mdns.peers.read().await.contains_key(&p_id)
                            });
                            if already {
                                continue;
                            }
                        }
                        let port = resolved.get_port();
                        if port < 1024 {
                            continue;
                        }
                        let addrs: Vec<Ipv4Addr> =
                            resolved.get_addresses_v4().into_iter().collect();
                        if let Some(target) = select_preferred_target(&addrs, port) {
                            let st = st_for_mdns.clone();
                            let ep = endpoint.clone();
                            rt_handle.spawn(async move {
                                let allowed = {
                                    let mut lim = st.discovery_limiter.write().await;
                                    lim.allow_attempt(target.ip(), claimed_pid, Instant::now())
                                };
                                if allowed {
                                    try_connect_peer(st, ep, target, claimed_pid).await;
                                }
                            });
                        }
                    }
                }
            });
    }

    Some(daemon)
}

pub(super) fn select_preferred_target(addrs: &[Ipv4Addr], port: u16) -> Option<SocketAddr> {
    let mut first_lan: Option<Ipv4Addr> = None;
    for &ipv4 in addrs {
        if ipv4.is_unspecified() || ipv4.is_multicast() {
            continue;
        }
        if ipv4.is_loopback() {
            return Some(SocketAddr::V4(SocketAddrV4::new(ipv4, port)));
        }
        if first_lan.is_none() {
            first_lan = Some(ipv4);
        }
    }
    first_lan.map(|ip| SocketAddr::V4(SocketAddrV4::new(ip, port)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::crypto::NodeIdentity;
    use crate::core::protocol::PresenceStatus;

    #[test]
    fn discovery_ignores_inconsistent_peer_id_and_privileged_port() {
        let local = NodeIdentity::generate_ephemeral();
        let remote = NodeIdentity::generate_ephemeral();
        let src: SocketAddr = "192.168.1.50:45556".parse().unwrap();

        let make_signed = |id: &NodeIdentity, nick: &str, port: u16, ts: u64, nonce: u64| {
            let sig = id.sign_discovery_beacon(
                PROTOCOL_VERSION,
                nick,
                port,
                presence_status_u8(PresenceStatus::Available),
                nonce,
                ts,
            );
            DiscoveryBeacon {
                protocol_version: PROTOCOL_VERSION,
                peer_id: id.peer_id(),
                ed25519_pubkey: id.public_key_bytes(),
                nickname: nick.to_string(),
                quic_port: port,
                status: PresenceStatus::Available,
                nonce,
                timestamp_unix_s: ts,
                signature: sig,
            }
        };

        let ts = 1_700_000_000u64;
        let valid = make_signed(&remote, "PeerRemoto", 45555, ts, 1);
        assert!(validate_discovery_beacon_at(&valid, local.peer_id(), src, ts).is_ok());

        // Alterar cualquier campo sin re-firmar invalida el beacon.
        let tampered_nick = DiscoveryBeacon {
            nickname: "Suplantado".to_string(),
            ..valid.clone()
        };
        assert!(validate_discovery_beacon_at(&tampered_nick, local.peer_id(), src, ts).is_err());

        let unsigned = DiscoveryBeacon {
            signature: Vec::new(),
            ..valid.clone()
        };
        assert!(validate_discovery_beacon_at(&unsigned, local.peer_id(), src, ts).is_err());

        // Fuera de ventana temporal (>120 s) se rechaza.
        assert!(
            validate_discovery_beacon_at(
                &valid,
                local.peer_id(),
                src,
                ts + DISCOVERY_TIMESTAMP_SKEW_SECS + 1
            )
            .is_err()
        );

        let mismatched_pid = DiscoveryBeacon {
            ed25519_pubkey: local.public_key_bytes(),
            ..valid.clone()
        };
        assert!(validate_discovery_beacon(&mismatched_pid, local.peer_id(), src).is_err());

        let priv_port = make_signed(&remote, "PeerRemoto", 80, ts, 2);
        assert!(validate_discovery_beacon(&priv_port, local.peer_id(), src).is_err());

        let zero_port = make_signed(&remote, "PeerRemoto", 0, ts, 3);
        assert!(validate_discovery_beacon(&zero_port, local.peer_id(), src).is_err());

        let wrong_proto = DiscoveryBeacon {
            protocol_version: PROTOCOL_VERSION + 1,
            ..valid
        };
        assert!(validate_discovery_beacon(&wrong_proto, local.peer_id(), src).is_err());

        // Caché anti-repetición de nonces.
        let mut cache = BeaconReplayCache::default();
        assert!(cache.record_if_new(remote.peer_id(), 10));
        assert!(!cache.record_if_new(remote.peer_id(), 10));
        assert!(cache.record_if_new(remote.peer_id(), 11));
    }

    #[test]
    fn discovery_rate_limiter_enforces_exponential_backoff_and_bounds() {
        let mut limiter = DiscoveryRateLimiter::new();
        let ip: IpAddr = "10.0.0.42".parse().unwrap();
        let peer = PeerId::from_pubkey(&[9u8; 32]);
        let t0 = Instant::now();

        assert!(limiter.allow_attempt(ip, Some(peer), t0));
        assert!(!limiter.allow_attempt(ip, Some(peer), t0 + Duration::from_millis(500)));

        limiter.record_failure(ip, Some(peer), t0);
        // 1 fallo => 2s backoff
        assert!(!limiter.allow_attempt(ip, Some(peer), t0 + Duration::from_secs(1)));

        limiter.record_failure(ip, Some(peer), t0 + Duration::from_secs(3));
        // 2 fallos => 4s backoff
        assert!(
            !limiter.allow_attempt(ip, Some(peer), t0 + Duration::from_secs(5)),
            "debe esperar backoff exponencial"
        );
        assert!(limiter.allow_attempt(ip, Some(peer), t0 + Duration::from_secs(8)));

        limiter.clear_backoff(ip, Some(peer));
        assert!(limiter.allow_attempt(ip, Some(peer), t0));

        // Comprobar cota máxima ante inundación de IPs distintas
        for idx in 0..1500u32 {
            let flood_ip = IpAddr::V4(Ipv4Addr::new(
                10,
                1,
                ((idx >> 8) & 0xFF) as u8,
                (idx & 0xFF) as u8,
            ));
            let _ = limiter.allow_attempt(flood_ip, None, t0);
        }
        assert!(limiter.by_ip.len() <= MAX_TRACKED_RATE_ENTRIES);
    }

    #[test]
    fn preferred_target_deduplicates_and_prefers_loopback() {
        let lan = Ipv4Addr::new(10, 32, 3, 2);
        let loopb = Ipv4Addr::LOCALHOST;
        assert_eq!(
            select_preferred_target(&[lan, loopb], 45556),
            Some(SocketAddr::V4(SocketAddrV4::new(loopb, 45556)))
        );
        assert_eq!(
            select_preferred_target(&[Ipv4Addr::UNSPECIFIED, lan], 45556),
            Some(SocketAddr::V4(SocketAddrV4::new(lan, 45556)))
        );
        assert_eq!(
            select_preferred_target(&[Ipv4Addr::UNSPECIFIED, Ipv4Addr::new(224, 0, 0, 1)], 45556),
            None
        );
    }
}
