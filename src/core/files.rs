use crate::core::config::{FileConflictPolicy, TransferAcceptPolicy, TransfersConfig};
use crate::core::crypto::TofuDecision;
use crate::core::protocol::{FILE_CHUNK_SIZE, FileOfferEntry};
use anyhow::{Context, Result, anyhow};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, SeekFrom};
use tokio::sync::watch;

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const INVALID_WIN_CHARS: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

#[derive(Debug, Clone)]
pub struct OutboundFileSource {
    pub local_path: PathBuf,
    pub entry: FileOfferEntry,
}

#[derive(Clone)]
pub struct TransferControl {
    pause_tx: watch::Sender<bool>,
    pause_rx: watch::Receiver<bool>,
    cancelled: Arc<AtomicBool>,
}

impl TransferControl {
    pub fn new() -> Self {
        let (pause_tx, pause_rx) = watch::channel(false);
        Self {
            pause_tx,
            pause_rx,
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_paused(&self, paused: bool) {
        let _ = self.pause_tx.send(paused);
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let _ = self.pause_tx.send(false);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub async fn wait_if_paused(&mut self) -> bool {
        loop {
            if self.is_cancelled() {
                return false;
            }
            if !*self.pause_rx.borrow() {
                return true;
            }
            if self.pause_rx.changed().await.is_err() {
                return false;
            }
        }
    }
}

impl Default for TransferControl {
    fn default() -> Self {
        Self::new()
    }
}

/// Sanitiza estrictamente una ruta relativa recibida por red contra Path Traversal,
/// rutas absolutas, caracteres prohibidos y nombres reservados de Windows (`CON`, `NUL`, etc.).
pub fn sanitize_relative_path(raw: &str) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Ruta de archivo vacía"));
    }

    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err(anyhow!("Ruta absoluta rechazada: {raw}"));
    }

    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(anyhow!("Prefijo de unidad Windows rechazado: {raw}"));
    }

    let mut clean = PathBuf::new();
    for segment in trimmed.split(['/', '\\']) {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(anyhow!("Segmento de ruta inseguro en '{raw}'"));
        }
        if segment.ends_with(' ') || segment.ends_with('.') {
            return Err(anyhow!(
                "Segmento termina en espacio o punto (inválido en Windows): '{segment}'"
            ));
        }
        if segment
            .chars()
            .any(|c| c.is_control() || INVALID_WIN_CHARS.contains(&c))
        {
            return Err(anyhow!("Carácter inválido de Windows en '{segment}'"));
        }

        let stem = segment.split('.').next().unwrap_or(segment);
        if WINDOWS_RESERVED_NAMES
            .iter()
            .any(|r| r.eq_ignore_ascii_case(stem))
        {
            return Err(anyhow!(
                "Nombre reservado de Windows rechazado: '{segment}'"
            ));
        }

        clean.push(segment);
    }

    if clean.as_os_str().is_empty()
        || !clean
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(anyhow!("La ruta sanitizada no es relativa normal: {raw}"));
    }

    Ok(clean)
}

pub fn resolve_safe_destination(
    download_root: &Path,
    sanitized_rel: &Path,
    conflict: FileConflictPolicy,
) -> Result<Option<PathBuf>> {
    if !sanitized_rel
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(anyhow!("Ruta relativa no normalizada"));
    }

    let candidate = download_root.join(sanitized_rel);
    if !candidate.exists() {
        return Ok(Some(candidate));
    }

    match conflict {
        FileConflictPolicy::Overwrite => Ok(Some(candidate)),
        FileConflictPolicy::Skip => Ok(None),
        FileConflictPolicy::Rename => {
            let parent = candidate.parent().unwrap_or(download_root);
            let stem = candidate
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("archivo");
            let ext = candidate.extension().and_then(|e| e.to_str());

            for idx in 1..=10_000 {
                let new_name = match ext {
                    Some(e) => format!("{stem} ({idx}).{e}"),
                    None => format!("{stem} ({idx})"),
                };
                let next = parent.join(new_name);
                if !next.exists() {
                    return Ok(Some(next));
                }
            }
            Err(anyhow!(
                "Demasiados archivos duplicados para {:?}",
                candidate
            ))
        }
    }
}

pub fn should_auto_accept(cfg: &TransfersConfig, trust: TofuDecision, total_bytes: u64) -> bool {
    match cfg.accept_policy {
        TransferAcceptPolicy::AskAlways => false,
        TransferAcceptPolicy::AutoAcceptTrusted => trust == TofuDecision::VerifiedPinned,
        TransferAcceptPolicy::AutoAcceptBelowLimit => {
            let limit_bytes = cfg.auto_accept_max_mb.saturating_mul(1024 * 1024);
            total_bytes <= limit_bytes
        }
    }
}

pub async fn collect_outbound_sources(paths: &[PathBuf]) -> Result<(Vec<OutboundFileSource>, u64)> {
    let mut sources = Vec::new();
    let mut total_bytes: u64 = 0;

    for root in paths {
        if root.is_file() {
            let name = root
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| anyhow!("Nombre de archivo inválido: {:?}", root))?;
            let (size, hash) = hash_file_streaming(root).await?;
            total_bytes = total_bytes.saturating_add(size);
            sources.push(OutboundFileSource {
                local_path: root.clone(),
                entry: FileOfferEntry {
                    relative_path: name.to_string(),
                    size_bytes: size,
                    blake3_hash: hash,
                },
            });
        } else if root.is_dir() {
            let base_name = root
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| anyhow!("Nombre de carpeta inválido: {:?}", root))?;
            let mut stack = vec![(root.clone(), PathBuf::from(base_name))];
            while let Some((dir, rel_prefix)) = stack.pop() {
                let entries = fs::read_dir(&dir)
                    .with_context(|| format!("No se pudo leer carpeta {:?}", dir))?;
                for item in entries {
                    let entry = item?;
                    let path = entry.path();
                    let fname = entry.file_name();
                    let next_rel = rel_prefix.join(&fname);
                    if path.is_dir() {
                        stack.push((path, next_rel));
                    } else if path.is_file() {
                        let rel_str = next_rel
                            .components()
                            .filter_map(|c| match c {
                                Component::Normal(s) => s.to_str(),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                            .join("/");
                        let (size, hash) = hash_file_streaming(&path).await?;
                        total_bytes = total_bytes.saturating_add(size);
                        sources.push(OutboundFileSource {
                            local_path: path,
                            entry: FileOfferEntry {
                                relative_path: rel_str,
                                size_bytes: size,
                                blake3_hash: hash,
                            },
                        });
                    }
                }
            }
        }
    }

    if sources.is_empty() {
        return Err(anyhow!("No se encontraron archivos válidos para enviar"));
    }

    Ok((sources, total_bytes))
}

pub async fn hash_file_streaming(path: &Path) -> Result<(u64, [u8; 32])> {
    let mut file = tokio::fs::File::open(path)
        .await
        .with_context(|| format!("No se pudo abrir {:?}", path))?;
    let meta = file.metadata().await?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; FILE_CHUNK_SIZE];

    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }

    Ok((meta.len(), *hasher.finalize().as_bytes()))
}

pub async fn throttle_bandwidth(bytes_sent: usize, limit_kbps: Option<u32>) {
    let Some(kbps) = limit_kbps.filter(|&k| k > 0) else {
        return;
    };
    let bytes_per_sec = f64::from(kbps) * 1024.0;
    let secs = (bytes_sent as f64) / bytes_per_sec;
    if secs > 0.001 {
        tokio::time::sleep(Duration::from_secs_f64(secs)).await;
    }
}

pub async fn write_verified_part_chunk(
    part_path: &Path,
    offset: u64,
    expected_chunk_hash: &[u8; 32],
    data: &[u8],
) -> Result<()> {
    let actual_hash = *blake3::hash(data).as_bytes();
    if actual_hash != *expected_chunk_hash {
        return Err(anyhow!(
            "Fallo de integridad BLAKE3 en chunk (offset {offset})"
        ));
    }

    if let Some(parent) = part_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(part_path)
        .await
        .with_context(|| format!("Error abriendo archivo temporal {:?}", part_path))?;

    file.seek(SeekFrom::Start(offset)).await?;
    file.write_all(data).await?;
    file.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_and_windows_reserved_names() {
        assert!(sanitize_relative_path("../secret.txt").is_err());
        assert!(sanitize_relative_path("fotos/../../evil.exe").is_err());
        assert!(sanitize_relative_path("C:\\Windows\\cmd.exe").is_err());
        assert!(sanitize_relative_path("/etc/passwd").is_err());
        assert!(sanitize_relative_path("carpeta/CON.txt").is_err());
        assert!(sanitize_relative_path("NUL").is_err());
        assert!(sanitize_relative_path("archivo:stream.txt").is_err());
        assert!(sanitize_relative_path("trailing_dot.").is_err());

        let ok = sanitize_relative_path("proyecto/docs/manual.pdf").expect("ruta válida");
        assert_eq!(
            ok,
            PathBuf::from("proyecto").join("docs").join("manual.pdf")
        );
    }

    #[tokio::test]
    async fn streams_and_verifies_part_chunks() {
        let tmp = std::env::temp_dir().join(format!("laneco_test_{}.part", std::process::id()));
        let _ = fs::remove_file(&tmp);

        let payload = b"contenido de prueba blake3".to_vec();
        let hash = *blake3::hash(&payload).as_bytes();
        write_verified_part_chunk(&tmp, 0, &hash, &payload)
            .await
            .expect("escritura válida");

        let wrong_hash = [0xAA; 32];
        assert!(
            write_verified_part_chunk(&tmp, 0, &wrong_hash, &payload)
                .await
                .is_err()
        );

        let (_sz, file_hash) = hash_file_streaming(&tmp).await.expect("hash streaming");
        assert_eq!(file_hash, hash);
        let _ = fs::remove_file(&tmp);
    }
}
