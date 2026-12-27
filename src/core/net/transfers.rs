use super::{NetEvent, SharedState, read_frame, send_to_peer, write_frame};
use crate::core::files::{
    DISK_SPACE_SAFETY_MARGIN_BYTES, OutboundFileSource, TransferControl, atomic_replace_part_file,
    collect_outbound_sources, hash_file_streaming, resolve_safe_destination,
    sanitize_relative_path, throttle_bandwidth, validate_file_offer_header,
    write_verified_part_chunk,
};
use crate::core::protocol::{
    ChatScope, FILE_CHUNK_SIZE, FileAcceptPayload, FileChunkPacket, FileOfferEntry,
    FileOfferHeader, MAX_FRAME_BYTES, PROTOCOL_VERSION, PeerId, WireEnvelope, WirePayload,
    decode_envelope_body,
};
use crate::platform::windows::{apply_zone_identifier_ads, available_disk_space_bytes};
use anyhow::{Result, anyhow};
use quinn::RecvStream;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tracing::{debug, info, warn};

const PROGRESS_MIN_INTERVAL: Duration = Duration::from_millis(125);
pub(super) const MAX_PENDING_OFFERS_PER_PEER: usize = 8;
pub(super) const MAX_PENDING_OFFERS_GLOBAL: usize = 64;
pub(super) const PENDING_OFFER_TTL: Duration = Duration::from_secs(10 * 60);
pub(super) const MAX_DUPLICATE_CHUNKS_PER_TRANSFER: usize = 8;

/// Rastreador compacto de cobertura por rangos `[start, end)` para cada archivo entrante.
/// Valida alineación a `FILE_CHUNK_SIZE`, rechaza solapamientos parciales, limita duplicados
/// exactos y comprueba que se haya cubierto exactamente `[0, entry_size)` antes de entregar.
#[derive(Debug, Clone)]
pub(super) struct ChunkCoverage {
    entry_size: u64,
    ranges: Vec<(u64, u64)>,
    duplicate_count: usize,
}

impl ChunkCoverage {
    pub(super) fn new(entry_size: u64) -> Self {
        Self {
            entry_size,
            ranges: Vec::new(),
            duplicate_count: 0,
        }
    }

    /// Devuelve `Ok(true)` para chunk nuevo o `Ok(false)` para duplicado exacto tolerado.
    pub(super) fn record(&mut self, offset: u64, data_len: usize) -> Result<bool> {
        validate_chunk_bounds(offset, data_len, self.entry_size)?;
        if data_len == 0 {
            if self.entry_size != 0 || offset != 0 {
                return Err(anyhow!(
                    "Chunk vacío inválido para archivo de {} bytes",
                    self.entry_size
                ));
            }
            if !self.ranges.is_empty() {
                self.duplicate_count = self.duplicate_count.saturating_add(1);
                if self.duplicate_count > MAX_DUPLICATE_CHUNKS_PER_TRANSFER {
                    return Err(anyhow!(
                        "Demasiados chunks duplicados en la transferencia (>{MAX_DUPLICATE_CHUNKS_PER_TRANSFER})"
                    ));
                }
                return Ok(false);
            }
            self.ranges.push((0, 0));
            return Ok(true);
        }

        let end = offset
            .checked_add(data_len as u64)
            .ok_or_else(|| anyhow!("Desbordamiento de offset en chunk"))?;
        if data_len > FILE_CHUNK_SIZE {
            return Err(anyhow!(
                "Chunk excede tamaño máximo permitido ({data_len} > {FILE_CHUNK_SIZE})"
            ));
        }
        if !offset.is_multiple_of(FILE_CHUNK_SIZE as u64) {
            return Err(anyhow!(
                "Chunk desalineado respecto a FILE_CHUNK_SIZE (offset {offset})"
            ));
        }
        if end < self.entry_size && data_len != FILE_CHUNK_SIZE {
            return Err(anyhow!(
                "Chunk intermedio con tamaño inválido ({data_len} != {FILE_CHUNK_SIZE})"
            ));
        }

        for &(r_start, r_end) in &self.ranges {
            if r_start <= offset && end <= r_end {
                self.duplicate_count = self.duplicate_count.saturating_add(1);
                if self.duplicate_count > MAX_DUPLICATE_CHUNKS_PER_TRANSFER {
                    return Err(anyhow!(
                        "Demasiados chunks duplicados en la transferencia (>{MAX_DUPLICATE_CHUNKS_PER_TRANSFER})"
                    ));
                }
                return Ok(false);
            }
            if offset < r_end && end > r_start {
                return Err(anyhow!(
                    "Chunk solapado detectado ({offset}..{end} cruza {r_start}..{r_end})"
                ));
            }
        }

        // Insertar y fusionar rangos adyacentes para mantener O(1)/mínima memoria en archivos GB.
        let pos = self.ranges.partition_point(|&(s, _)| s < offset);
        self.ranges.insert(pos, (offset, end));
        let mut merged: Vec<(u64, u64)> = Vec::with_capacity(self.ranges.len());
        for (s, e) in self.ranges.drain(..) {
            if let Some(last) = merged.last_mut()
                && last.1 == s
            {
                last.1 = e;
            } else {
                merged.push((s, e));
            }
        }
        self.ranges = merged;
        Ok(true)
    }

    pub(super) fn is_complete(&self) -> bool {
        if self.entry_size == 0 {
            return self.ranges.len() == 1 && self.ranges[0] == (0, 0);
        }
        self.ranges.len() == 1 && self.ranges[0] == (0, self.entry_size)
    }
}

pub(super) fn validate_chunk_bounds(
    offset_bytes: u64,
    data_len: usize,
    entry_size: u64,
) -> Result<()> {
    let end = offset_bytes
        .checked_add(data_len as u64)
        .ok_or_else(|| anyhow!("Desbordamiento de offset en chunk"))?;
    if end > entry_size {
        return Err(anyhow!(
            "Chunk fuera de rango ({offset_bytes}+{data_len} > {entry_size})"
        ));
    }
    Ok(())
}

pub(super) struct PendingOutboundTransfer {
    pub(super) peer_id: PeerId,
    pub(super) scope: ChatScope,
    pub(super) sources: Vec<OutboundFileSource>,
    pub(super) display_local_path: Option<PathBuf>,
    pub(super) file_count: usize,
    pub(super) is_folder: bool,
    pub(super) total_bytes: u64,
    pub(super) control: TransferControl,
}

pub(super) struct PendingInboundTransfer {
    pub(super) peer_id: PeerId,
    pub(super) offer: FileOfferHeader,
    pub(super) accepted: bool,
    pub(super) created_at: Instant,
}

pub(super) fn ensure_download_disk_space(dir: &Path, total_bytes: u64) -> Result<()> {
    let required = total_bytes.saturating_add(DISK_SPACE_SAFETY_MARGIN_BYTES);
    match available_disk_space_bytes(dir) {
        Ok(free) if free < required => Err(anyhow!(
            "Espacio libre insuficiente en disco ({free} B disponibles, {required} B requeridos)"
        )),
        Ok(_) => Ok(()),
        Err(err) => {
            debug!(
                error = %err,
                dir = %dir.display(),
                "No se pudo consultar el espacio libre en disco"
            );
            Ok(())
        }
    }
}

pub(super) async fn prune_expired_inbound_offers(state: &SharedState, now: Instant) {
    let expired_ids: Vec<u64> = {
        let mut inbound = state.inbound_transfers.write().await;
        let ids: Vec<u64> = inbound
            .iter()
            .filter(|(_, t)| !t.accepted && now.duration_since(t.created_at) >= PENDING_OFFER_TTL)
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            inbound.remove(id);
        }
        ids
    };
    if !expired_ids.is_empty() {
        let mut ctrls = state.transfer_controls.write().await;
        for id in expired_ids {
            ctrls.remove(&id);
        }
    }
}

pub(super) async fn initiate_file_offer(
    state: Arc<SharedState>,
    target_peer: PeerId,
    scope: ChatScope,
    paths: Vec<PathBuf>,
) -> Result<()> {
    if let Some(ch) = super::protected_channel_name(&state, &scope).await {
        super::emit_protected_plaintext_blocked(&state, &ch, "enviar archivos").await;
        return Err(anyhow!(
            "No se pueden enviar archivos sin cifrar en el canal protegido {ch}."
        ));
    }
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
        timestamp_unix_ms: super::now_unix_ms(),
        payload: WirePayload::FileOffer(FileOfferHeader {
            transfer_id,
            scope,
            total_bytes,
            entries,
        }),
    };
    info!(
        transfer_id,
        peer = %target_peer.short_hex(),
        file_count,
        is_folder,
        total_bytes,
        "Oferta de transferencia saliente enviada"
    );
    send_to_peer(&state, target_peer, env).await;
    Ok(())
}

pub(super) async fn handle_file_offer_response(
    state: &Arc<SharedState>,
    transfer_id: u64,
    accept: bool,
    reject_reason: Option<String>,
) -> bool {
    let (peer_id, total_bytes) = {
        let guard = state.inbound_transfers.read().await;
        let Some(entry) = guard.get(&transfer_id) else {
            warn!(
                transfer_id,
                accept,
                "Respuesta a oferta descartada: transfer_id no encontrado en ofertas entrantes"
            );
            return false;
        };
        (entry.peer_id, entry.offer.total_bytes)
    };

    if accept {
        let download_root = {
            let cfg = state.transfers_cfg.read().await;
            cfg.download_dir
                .clone()
                .unwrap_or_else(|| state.downloads_dir.clone())
        };
        if let Err(err) = ensure_download_disk_space(&download_root, total_bytes) {
            state.inbound_transfers.write().await.remove(&transfer_id);
            state.transfer_controls.write().await.remove(&transfer_id);
            let reason = err.to_string();
            warn!(
                transfer_id,
                peer = %peer_id.short_hex(),
                error = %reason,
                "Transferencia entrante rechazada por espacio insuficiente"
            );
            let env = WireEnvelope {
                protocol_version: PROTOCOL_VERSION,
                msg_id: state.next_id(),
                timestamp_unix_ms: super::now_unix_ms(),
                payload: WirePayload::FileReject {
                    transfer_id,
                    reason: reason.clone(),
                },
            };
            send_to_peer(state, peer_id, env).await;
            state
                .emit(NetEvent::FileTransferFailed {
                    transfer_id,
                    reason,
                })
                .await;
            return false;
        }
        {
            let mut guard = state.inbound_transfers.write().await;
            if let Some(entry) = guard.get_mut(&transfer_id) {
                entry.accepted = true;
            } else {
                warn!(
                    transfer_id,
                    "Oferta entrante desapareció antes de enviar FileAccept"
                );
                return false;
            }
        }
        info!(
            transfer_id,
            peer = %peer_id.short_hex(),
            total_bytes,
            "Oferta de transferencia entrante aceptada; enviando FileAccept"
        );
        let env = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: state.next_id(),
            timestamp_unix_ms: super::now_unix_ms(),
            payload: WirePayload::FileAccept(FileAcceptPayload {
                transfer_id,
                resume_from_entry: 0,
                resume_offset_bytes: 0,
            }),
        };
        send_to_peer(state, peer_id, env).await;
        true
    } else {
        state.inbound_transfers.write().await.remove(&transfer_id);
        state.transfer_controls.write().await.remove(&transfer_id);
        info!(
            transfer_id,
            peer = %peer_id.short_hex(),
            "Oferta de transferencia entrante rechazada; enviando FileReject"
        );
        let env = WireEnvelope {
            protocol_version: PROTOCOL_VERSION,
            msg_id: state.next_id(),
            timestamp_unix_ms: super::now_unix_ms(),
            payload: WirePayload::FileReject {
                transfer_id,
                reason: reject_reason.unwrap_or_else(|| "Rechazado por el usuario".to_string()),
            },
        };
        send_to_peer(state, peer_id, env).await;
        true
    }
}

pub(super) async fn run_outbound_file_stream(
    state: Arc<SharedState>,
    from_peer: PeerId,
    transfer_id: u64,
    resume_entry: u32,
    resume_offset: u64,
) {
    let pending = {
        let mut guard = state.outbound_transfers.write().await;
        if let Some(entry) = guard.get(&transfer_id) {
            if entry.peer_id != from_peer {
                warn!(
                    transfer_id,
                    expected_peer = %entry.peer_id.short_hex(),
                    actual_peer = %from_peer.short_hex(),
                    "FileAccept de un par no propietario descartado"
                );
                return;
            }
            guard.remove(&transfer_id)
        } else {
            None
        }
    };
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
        state.transfer_controls.write().await.remove(&transfer_id);
        state
            .emit(NetEvent::FileTransferFailed {
                transfer_id,
                reason: "El par se desconectó antes de iniciar transferencia".to_string(),
            })
            .await;
        return;
    };

    let Ok(mut send_stream) = conn.open_uni().await else {
        state.transfer_controls.write().await.remove(&transfer_id);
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
    let mut last_progress_emit = Instant::now() - PROGRESS_MIN_INTERVAL;

    for (idx, src) in transfer.sources.iter().enumerate() {
        if (idx as u32) < resume_entry {
            continue;
        }

        if tokio::fs::symlink_metadata(&src.local_path)
            .await
            .is_ok_and(|m| m.file_type().is_symlink())
        {
            state.transfer_controls.write().await.remove(&transfer_id);
            state
                .emit(NetEvent::FileTransferFailed {
                    transfer_id,
                    reason: format!(
                        "Se bloqueó el envío de enlace simbólico/junction {:?}",
                        src.local_path
                    ),
                })
                .await;
            return;
        }

        let mut file = match tokio::fs::File::open(&src.local_path).await {
            Ok(f) => f,
            Err(err) => {
                state.transfer_controls.write().await.remove(&transfer_id);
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
                    timestamp_unix_ms: super::now_unix_ms(),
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
                    state.transfer_controls.write().await.remove(&transfer_id);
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
                        timestamp_unix_ms: super::now_unix_ms(),
                        payload: WirePayload::FileChunk(FileChunkPacket {
                            transfer_id,
                            entry_index: idx as u32,
                            offset_bytes: 0,
                            chunk_blake3: *blake3::hash(&[]).as_bytes(),
                            data: Vec::new(),
                        }),
                    };
                    if let Err(err) = write_frame(&mut send_stream, &pkt).await {
                        state.transfer_controls.write().await.remove(&transfer_id);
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
                timestamp_unix_ms: super::now_unix_ms(),
                payload: WirePayload::FileChunk(FileChunkPacket {
                    transfer_id,
                    entry_index: idx as u32,
                    offset_bytes: offset,
                    chunk_blake3: chunk_hash,
                    data: chunk_slice.to_vec(),
                }),
            };

            if let Err(err) = write_frame(&mut send_stream, &pkt).await {
                state.transfer_controls.write().await.remove(&transfer_id);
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

            let now = Instant::now();
            if now.duration_since(last_progress_emit) >= PROGRESS_MIN_INTERVAL
                || sent_total >= transfer.total_bytes
            {
                last_progress_emit = now;
                state
                    .emit(NetEvent::FileTransferProgress {
                        transfer_id,
                        file_name: src.entry.relative_path.clone(),
                        bytes_transferred: sent_total,
                        total_bytes: transfer.total_bytes,
                        outbound: true,
                    })
                    .await;
            }

            throttle_bandwidth(n, limit_kbps).await;
        }
    }

    let complete_env = WireEnvelope {
        protocol_version: PROTOCOL_VERSION,
        msg_id: state.next_id(),
        timestamp_unix_ms: super::now_unix_ms(),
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
    info!(
        transfer_id,
        peer = %transfer.peer_id.short_hex(),
        file_count = transfer.file_count,
        is_folder = transfer.is_folder,
        total_bytes = transfer.total_bytes,
        "Transferencia saliente completada y verificada"
    );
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

pub(super) fn unique_part_path(dest: &Path, transfer_id: u64) -> PathBuf {
    let mut part_os = dest.as_os_str().to_os_string();
    part_os.push(format!(".laneco.{transfer_id}.part"));
    PathBuf::from(part_os)
}

pub(super) async fn handle_inbound_file_stream_with_prefix(
    state: Arc<SharedState>,
    peer_id: PeerId,
    recv: RecvStream,
    first_prefix: [u8; 4],
) -> Result<()> {
    let mut active_transfer_id: Option<u64> = None;
    let mut part_files: HashMap<u32, (PathBuf, PathBuf)> = HashMap::new();
    let res = run_inbound_file_stream_inner(
        &state,
        peer_id,
        recv,
        first_prefix,
        &mut active_transfer_id,
        &mut part_files,
    )
    .await;

    if let Err(ref err) = res {
        for (_, (part, _)) in part_files.drain() {
            let _ = tokio::fs::remove_file(part).await;
        }
        if let Some(tid) = active_transfer_id {
            let removed_owned = {
                let mut inbound = state.inbound_transfers.write().await;
                if inbound.get(&tid).is_some_and(|p| p.peer_id == peer_id) {
                    inbound.remove(&tid).is_some()
                } else {
                    false
                }
            };
            if removed_owned {
                state.transfer_controls.write().await.remove(&tid);
                state
                    .emit(NetEvent::FileTransferFailed {
                        transfer_id: tid,
                        reason: err.to_string(),
                    })
                    .await;
            }
        }
    }
    res
}

async fn run_inbound_file_stream_inner(
    state: &Arc<SharedState>,
    peer_id: PeerId,
    mut recv: RecvStream,
    first_prefix: [u8; 4],
    active_transfer_id: &mut Option<u64>,
    part_files: &mut HashMap<u32, (PathBuf, PathBuf)>,
) -> Result<()> {
    let mut offer_opt: Option<FileOfferHeader> = None;
    let mut received_total: u64 = 0;
    let mut last_progress_emit = Instant::now() - PROGRESS_MIN_INTERVAL;
    let mut pending_prefix = Some(first_prefix);
    let mut coverage_by_entry: HashMap<u32, ChunkCoverage> = HashMap::new();

    let (download_root, conflict_policy) = {
        let cfg = state.transfers_cfg.read().await;
        let dir = cfg
            .download_dir
            .clone()
            .unwrap_or_else(|| state.downloads_dir.clone());
        (dir, cfg.conflict_policy)
    };

    loop {
        let env = if let Some(prefix) = pending_prefix.take() {
            let len = u32::from_be_bytes(prefix) as usize;
            if len == 0 || len > MAX_FRAME_BYTES {
                return Err(anyhow!("Longitud de frame de archivo inválida: {len}"));
            }
            let mut body = vec![0u8; len];
            recv.read_exact(&mut body)
                .await
                .map_err(|_| anyhow!("Stream de archivo cerrado prematuramente"))?;
            decode_envelope_body(&body)?
        } else {
            read_frame(&mut recv).await?
        };
        match env.payload {
            WirePayload::FileChunk(chunk) => {
                if let Some(expected_tid) = *active_transfer_id {
                    if chunk.transfer_id != expected_tid {
                        return Err(anyhow!(
                            "transfer_id inconsistente en stream ({expected_tid} != {})",
                            chunk.transfer_id
                        ));
                    }
                } else {
                    let offer_clone = {
                        let inbound = state.inbound_transfers.read().await;
                        let pending = inbound
                            .get(&chunk.transfer_id)
                            .filter(|p| p.peer_id == peer_id)
                            .ok_or_else(|| {
                                anyhow!("Transferencia no autorizada {}", chunk.transfer_id)
                            })?;
                        if !pending.accepted {
                            return Err(anyhow!(
                                "Transferencia {} aún no aceptada por el usuario",
                                chunk.transfer_id
                            ));
                        }
                        pending.offer.clone()
                    };
                    validate_file_offer_header(&offer_clone)?;
                    ensure_download_disk_space(&download_root, offer_clone.total_bytes)?;
                    *active_transfer_id = Some(chunk.transfer_id);
                    offer_opt = Some(offer_clone);
                }

                let transfer_id = (*active_transfer_id)
                    .ok_or_else(|| anyhow!("Transferencia sin identificador activo"))?;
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
                let cov = coverage_by_entry
                    .entry(chunk.entry_index)
                    .or_insert_with(|| ChunkCoverage::new(entry.size_bytes));
                let is_new_chunk = cov.record(chunk.offset_bytes, chunk.data.len())?;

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
                        let part = unique_part_path(&dest, transfer_id);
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

                if is_new_chunk {
                    received_total = received_total.saturating_add(chunk.data.len() as u64);
                }
                let now = Instant::now();
                if now.duration_since(last_progress_emit) >= PROGRESS_MIN_INTERVAL
                    || received_total >= offer.total_bytes
                {
                    last_progress_emit = now;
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
            }
            WirePayload::FileCancel { transfer_id } => {
                if let Some(expected_tid) = *active_transfer_id
                    && transfer_id != expected_tid
                {
                    return Err(anyhow!(
                        "FileCancel con transfer_id inesperado ({expected_tid} != {transfer_id})"
                    ));
                }
                let owns_transfer = state
                    .inbound_transfers
                    .read()
                    .await
                    .get(&transfer_id)
                    .is_some_and(|p| p.peer_id == peer_id);
                if !owns_transfer {
                    return Err(anyhow!("FileCancel no autorizado para {transfer_id}"));
                }
                for (_, (part, _)) in part_files.drain() {
                    let _ = tokio::fs::remove_file(part).await;
                }
                state.inbound_transfers.write().await.remove(&transfer_id);
                state.transfer_controls.write().await.remove(&transfer_id);
                *active_transfer_id = None;
                state
                    .emit(NetEvent::FileTransferFailed {
                        transfer_id,
                        reason: "Cancelado por el remitente".to_string(),
                    })
                    .await;
                return Ok(());
            }
            WirePayload::FileComplete {
                transfer_id,
                bundle_blake3,
            } => {
                let Some(expected_tid) = *active_transfer_id else {
                    return Err(anyhow!("FileComplete sin oferta previa"));
                };
                if transfer_id != expected_tid {
                    return Err(anyhow!(
                        "FileComplete con transfer_id inconsistente ({expected_tid} != {transfer_id})"
                    ));
                }
                let offer = offer_opt
                    .as_ref()
                    .ok_or_else(|| anyhow!("FileComplete sin oferta previa"))?;

                if conflict_policy != crate::core::config::FileConflictPolicy::Skip
                    && part_files.len() != offer.entries.len()
                {
                    return Err(anyhow!(
                        "Transferencia incompleta (faltan archivos declarados)"
                    ));
                }

                // Verificar cobertura completa exacta de cada archivo antes de promover nada.
                for &idx in part_files.keys() {
                    let complete = coverage_by_entry
                        .get(&idx)
                        .is_some_and(ChunkCoverage::is_complete);
                    if !complete {
                        return Err(anyhow!(
                            "Archivo incompleto en la transferencia (índice {idx})"
                        ));
                    }
                }

                // Verificar hash global de paquete cuando se recibieron todos los archivos.
                if part_files.len() == offer.entries.len() && bundle_blake3 != [0u8; 32] {
                    let mut indices: Vec<u32> = part_files.keys().copied().collect();
                    indices.sort_unstable();
                    let mut bundle_hasher = blake3::Hasher::new();
                    let mut read_buf = vec![0u8; FILE_CHUNK_SIZE];
                    for idx in indices {
                        let (part_path, _) = &part_files[&idx];
                        let mut f = tokio::fs::File::open(part_path).await?;
                        loop {
                            let n = f.read(&mut read_buf).await?;
                            if n == 0 {
                                break;
                            }
                            bundle_hasher.update(&read_buf[..n]);
                        }
                    }
                    let actual_bundle = *bundle_hasher.finalize().as_bytes();
                    if actual_bundle != bundle_blake3 {
                        return Err(anyhow!("Hash BLAKE3 global de la transferencia inválido"));
                    }
                }

                let mut first_saved: Option<(PathBuf, String)> = None;
                for (idx, (part_path, final_path)) in part_files.drain() {
                    let entry = &offer.entries[idx as usize];
                    let (sz, actual_hash) = match hash_file_streaming(&part_path).await {
                        Ok(res) => res,
                        Err(err) => {
                            let _ = tokio::fs::remove_file(&part_path).await;
                            return Err(err);
                        }
                    };
                    if sz != entry.size_bytes || actual_hash != entry.blake3_hash {
                        let _ = tokio::fs::remove_file(&part_path).await;
                        return Err(anyhow!(
                            "Hash BLAKE3 final inválido para {}",
                            entry.relative_path
                        ));
                    }
                    if let Err(err) = atomic_replace_part_file(&part_path, &final_path).await {
                        let _ = tokio::fs::remove_file(&part_path).await;
                        return Err(err);
                    }
                    if let Err(err) = apply_zone_identifier_ads(&final_path) {
                        warn!(
                            path = %final_path.display(),
                            error = %err,
                            "No se pudo escribir ADS Zone.Identifier"
                        );
                        state
                            .emit(NetEvent::FileSecurityWarning {
                                transfer_id,
                                message: format!(
                                    "Aviso de seguridad: no se pudo marcar '{}' como archivo de red ({err}). Revísalo antes de abrirlo.",
                                    final_path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("archivo")
                                ),
                            })
                            .await;
                    }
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
                *active_transfer_id = None;
                info!(
                    transfer_id,
                    peer = %peer_id.short_hex(),
                    file_count,
                    is_folder,
                    "Transferencia entrante completada y verificada"
                );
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

pub(super) fn offer_is_folder(entries: &[FileOfferEntry]) -> bool {
    entries
        .iter()
        .any(|e| e.relative_path.contains('/') || e.relative_path.contains('\\'))
}

pub(super) fn folder_name_from_rel(rel: &str) -> Option<String> {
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
    use super::{
        ChunkCoverage, FILE_CHUNK_SIZE, MAX_DUPLICATE_CHUNKS_PER_TRANSFER, unique_part_path,
        validate_chunk_bounds,
    };
    use std::path::Path;

    #[test]
    fn rejects_out_of_range_and_overflowing_chunks() {
        assert!(validate_chunk_bounds(0, 100, 100).is_ok());
        assert!(validate_chunk_bounds(50, 50, 100).is_ok());
        assert!(validate_chunk_bounds(51, 50, 100).is_err());
        assert!(validate_chunk_bounds(u64::MAX - 4, 16, u64::MAX).is_err());
    }

    #[test]
    fn unique_part_path_isolates_concurrent_transfers() {
        let dest = Path::new("C:\\Downloads\\reporte.pdf");
        let p1 = unique_part_path(dest, 101);
        let p2 = unique_part_path(dest, 202);
        assert_ne!(p1, p2);
        assert!(p1.to_string_lossy().ends_with(".laneco.101.part"));
        assert!(p2.to_string_lossy().ends_with(".laneco.202.part"));
    }

    #[test]
    fn chunk_coverage_validates_order_overlap_alignment_duplicates_and_completeness() {
        let total = (FILE_CHUNK_SIZE as u64) * 2 + 123;
        let mut cov = ChunkCoverage::new(total);
        // Fuera de orden permitido si está alineado y no solapa.
        assert!(cov.record(FILE_CHUNK_SIZE as u64 * 2, 123).unwrap());
        assert!(!cov.is_complete());
        // Desalineado rechazado.
        assert!(cov.record(100, FILE_CHUNK_SIZE).is_err());
        // Chunk intermedio corto rechazado.
        assert!(cov.record(0, 100).is_err());
        // Chunk sobredimensionado rechazado.
        assert!(cov.record(0, FILE_CHUNK_SIZE + 1).is_err());
        // Solapamiento parcial rechazado.
        assert!(cov.record(0, FILE_CHUNK_SIZE).unwrap());
        assert!(cov.record(FILE_CHUNK_SIZE as u64, 123).is_err());
        // Completar el hueco restante.
        assert!(cov.record(FILE_CHUNK_SIZE as u64, FILE_CHUNK_SIZE).unwrap());
        assert!(cov.is_complete());
        // Duplicado exacto tolerado hasta el límite.
        for _ in 0..MAX_DUPLICATE_CHUNKS_PER_TRANSFER {
            assert!(!cov.record(0, FILE_CHUNK_SIZE).unwrap());
        }
        assert!(cov.record(0, FILE_CHUNK_SIZE).is_err());
        // Archivo vacío solo acepta un chunk vacío en offset 0.
        let mut empty = ChunkCoverage::new(0);
        assert!(empty.record(0, 0).unwrap());
        assert!(empty.is_complete());
        assert!(empty.record(1, 0).is_err());
    }
}
