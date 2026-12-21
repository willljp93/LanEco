use super::{NetEvent, SharedState, read_frame, send_to_peer, write_frame};
use crate::core::files::{
    OutboundFileSource, TransferControl, atomic_replace_part_file, collect_outbound_sources,
    hash_file_streaming, resolve_safe_destination, sanitize_relative_path, throttle_bandwidth,
    validate_file_offer_header, write_verified_part_chunk,
};
use crate::core::protocol::{
    ChatScope, FILE_CHUNK_SIZE, FileAcceptPayload, FileChunkPacket, FileOfferEntry,
    FileOfferHeader, MAX_FRAME_BYTES, PROTOCOL_VERSION, PeerId, WireEnvelope, WirePayload,
    decode_envelope_body,
};
use anyhow::{Result, anyhow};
use quinn::RecvStream;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};

const PROGRESS_MIN_INTERVAL: Duration = Duration::from_millis(125);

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
}

pub(super) async fn initiate_file_offer(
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
        timestamp_unix_ms: super::now_unix_ms(),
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

pub(super) async fn handle_file_offer_response(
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
            timestamp_unix_ms: super::now_unix_ms(),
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
            timestamp_unix_ms: super::now_unix_ms(),
            payload: WirePayload::FileReject {
                transfer_id,
                reason: reject_reason.unwrap_or_else(|| "Rechazado por el usuario".to_string()),
            },
        };
        send_to_peer(state, peer_id, env).await;
    }
}

pub(super) async fn run_outbound_file_stream(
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
    let mut last_progress_emit = Instant::now() - PROGRESS_MIN_INTERVAL;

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

pub(super) async fn handle_inbound_file_stream_with_prefix(
    state: Arc<SharedState>,
    peer_id: PeerId,
    mut recv: RecvStream,
    first_prefix: [u8; 4],
) -> Result<()> {
    let mut active_transfer_id: Option<u64> = None;
    let mut offer_opt: Option<FileOfferHeader> = None;
    let mut received_total: u64 = 0;
    let mut part_files: HashMap<u32, (PathBuf, PathBuf)> = HashMap::new();
    let mut last_progress_emit = Instant::now() - PROGRESS_MIN_INTERVAL;
    let mut pending_prefix = Some(first_prefix);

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
                validate_file_offer_header(offer)?;
                let entry = offer
                    .entries
                    .get(chunk.entry_index as usize)
                    .ok_or_else(|| anyhow!("Índice de archivo inválido {}", chunk.entry_index))?;
                validate_chunk_bounds(chunk.offset_bytes, chunk.data.len(), entry.size_bytes)?;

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

                if conflict_policy != crate::core::config::FileConflictPolicy::Skip
                    && part_files.len() != offer.entries.len()
                {
                    for (_, (part, _)) in part_files.drain() {
                        let _ = tokio::fs::remove_file(part).await;
                    }
                    state.inbound_transfers.write().await.remove(&transfer_id);
                    state.transfer_controls.write().await.remove(&transfer_id);
                    state
                        .emit(NetEvent::FileTransferFailed {
                            transfer_id,
                            reason: "Transferencia incompleta (faltan archivos declarados)"
                                .to_string(),
                        })
                        .await;
                    return Err(anyhow!("Transferencia incompleta"));
                }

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
                    atomic_replace_part_file(&part_path, &final_path).await?;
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
    use super::validate_chunk_bounds;

    #[test]
    fn rejects_out_of_range_and_overflowing_chunks() {
        assert!(validate_chunk_bounds(0, 100, 100).is_ok());
        assert!(validate_chunk_bounds(50, 50, 100).is_ok());
        assert!(validate_chunk_bounds(51, 50, 100).is_err());
        assert!(validate_chunk_bounds(u64::MAX - 4, 16, u64::MAX).is_err());
    }
}
