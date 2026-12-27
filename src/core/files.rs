use crate::core::config::{
    FileConflictPolicy, MediaAutoDownload, TransferAcceptPolicy, TransfersConfig,
};
use crate::core::crypto::TofuDecision;
use crate::core::protocol::{FILE_CHUNK_SIZE, FileOfferEntry, FileOfferHeader};
use anyhow::{Context, Result, anyhow};
use std::collections::HashSet;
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

/// Límite máximo permitido por oferta de transferencia (10 GiB).
pub const MAX_TRANSFER_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// Margen de espacio libre reservado en disco antes de aceptar una transferencia (64 MiB).
pub const DISK_SPACE_SAFETY_MARGIN_BYTES: u64 = 64 * 1024 * 1024;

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

/// Detecta rutas de red UNC (`\\server\share` o `//server/share` o `\\?\UNC\`).
pub fn is_unc_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let norm = raw.replace('/', "\\");
    if let Some(rest) = norm.strip_prefix("\\\\?\\") {
        return rest.starts_with("UNC\\") || rest.starts_with("unc\\");
    }
    norm.starts_with("\\\\")
}

/// Detecta extensiones potencialmente ejecutables, scripts o contenedores de riesgo que requieren
/// confirmación explícita antes de abrir y quedan excluidas de la autoaceptación.
pub fn is_dangerous_executable(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "exe"
            | "bat"
            | "cmd"
            | "com"
            | "ps1"
            | "ps2"
            | "psc1"
            | "psm1"
            | "psd1"
            | "vbs"
            | "vbe"
            | "js"
            | "jse"
            | "wsf"
            | "wsh"
            | "msi"
            | "msp"
            | "msix"
            | "msixbundle"
            | "appx"
            | "appxbundle"
            | "appref-ms"
            | "scr"
            | "pif"
            | "hta"
            | "lnk"
            | "url"
            | "reg"
            | "dll"
            | "ocx"
            | "cpl"
            | "msc"
            | "inf"
            | "chm"
            | "jar"
            | "iso"
            | "img"
            | "vhd"
            | "vhdx"
            | "cab"
            | "sys"
            | "drv"
            | "vxd"
            | "py"
            | "pyw"
            | "rb"
            | "pl"
            | "sh"
            | "zip"
            | "rar"
            | "7z"
            | "tar"
            | "gz"
            | "tgz"
            | "bz2"
            | "xz"
            | "zst"
            | "dmg"
            | "wim"
            | "esd"
            | "docm"
            | "xlsm"
            | "pptm"
            | "dotm"
            | "xltm"
            | "potm"
            | "slk"
            | "iqy"
            | "gadget"
            | "scf"
            | "settingcontent-ms"
            | "library-ms"
            | "search-ms"
            | "diagcab"
            | "theme"
            | "themepack"
            | "mht"
            | "mhtml"
            | "swf"
            | "xpi"
            | "vsix"
            | "crx"
            | "deb"
            | "rpm"
            | "appimage"
            | "pkg"
    )
}

pub fn offer_contains_dangerous_executable(entries: &[FileOfferEntry]) -> bool {
    entries
        .iter()
        .any(|e| is_dangerous_executable(Path::new(&e.relative_path)))
}

/// Verifica que una ruta local existente esté contenida dentro de alguno de los directorios
/// permitidos tras canonicalizar (bloqueando UNC, `..`, symlinks y junctions de Windows).
pub fn is_path_contained_in_roots(path: &Path, roots: &[&Path]) -> bool {
    if is_unc_path(path) {
        return false;
    }
    let Ok(canon_target) = fs::canonicalize(path) else {
        return false;
    };
    if is_unc_path(&canon_target) {
        return false;
    }
    for root in roots {
        if is_unc_path(root) {
            continue;
        }
        if let Ok(canon_root) = fs::canonicalize(root)
            && canon_target.starts_with(&canon_root)
        {
            return true;
        }
    }
    false
}

/// Valida integridad de cabecera de oferta de transferencia antes de aceptarla o reservar memoria.
pub fn validate_file_offer_header(offer: &FileOfferHeader) -> Result<()> {
    if offer.entries.is_empty() {
        return Err(anyhow!("La oferta de transferencia no contiene archivos"));
    }
    if offer.entries.len() > 20_000 {
        return Err(anyhow!("La oferta excede el máximo de archivos permitidos"));
    }
    let mut sum: u64 = 0;
    let mut seen: HashSet<String> = HashSet::with_capacity(offer.entries.len());
    for entry in &offer.entries {
        let sanitized = sanitize_relative_path(&entry.relative_path)?;
        let key = sanitized.to_string_lossy().to_ascii_lowercase();
        if !seen.insert(key) {
            return Err(anyhow!(
                "Ruta duplicada en oferta (sin distinguir mayúsculas): {}",
                entry.relative_path
            ));
        }
        sum = sum
            .checked_add(entry.size_bytes)
            .ok_or_else(|| anyhow!("Desbordamiento calculando tamaño total de la oferta"))?;
    }
    if sum != offer.total_bytes {
        return Err(anyhow!(
            "Tamaño declarado ({}) no coincide con suma real ({})",
            offer.total_bytes,
            sum
        ));
    }
    if offer.total_bytes > MAX_TRANSFER_BYTES {
        return Err(anyhow!(
            "La transferencia supera el tamaño máximo permitido ({} bytes)",
            MAX_TRANSFER_BYTES
        ));
    }
    Ok(())
}

/// Comprueba si un ancestro existente dentro de `download_root` es symlink o junction hacia afuera.
fn ensure_no_escape_within_root(download_root: &Path, candidate: &Path) -> Result<()> {
    let _ = fs::create_dir_all(download_root);
    let canon_root = fs::canonicalize(download_root)
        .with_context(|| format!("No se pudo resolver directorio {:?}", download_root))?;
    if is_unc_path(&canon_root) {
        return Err(anyhow!("El directorio de descargas no puede ser UNC"));
    }
    let mut cur = candidate.parent();
    while let Some(dir) = cur {
        if dir.exists() {
            let meta = fs::symlink_metadata(dir)?;
            if meta.file_type().is_symlink() {
                return Err(anyhow!("Se rechazó enlace simbólico/junction en {:?}", dir));
            }
            let canon_dir = fs::canonicalize(dir)?;
            if !canon_dir.starts_with(&canon_root) {
                return Err(anyhow!("La ruta escapa del directorio de descargas"));
            }
            break;
        }
        if dir == download_root {
            break;
        }
        cur = dir.parent();
    }
    if candidate.exists() {
        let meta = fs::symlink_metadata(candidate)?;
        if meta.file_type().is_symlink() {
            return Err(anyhow!("El destino es un enlace simbólico/junction"));
        }
    }
    Ok(())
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
    ensure_no_escape_within_root(download_root, &candidate)?;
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
                    ensure_no_escape_within_root(download_root, &next)?;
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

/// Reemplazo atómico de archivo `.part` al destino final sin borrar el archivo previo antes de
/// que el renombrado tenga éxito.
pub async fn atomic_replace_part_file(part_path: &Path, final_path: &Path) -> Result<()> {
    if final_path.exists() {
        let mut old_os = final_path.as_os_str().to_os_string();
        old_os.push(".laneco.old");
        let old_backup = PathBuf::from(old_os);
        if old_backup.exists() {
            let _ = tokio::fs::remove_file(&old_backup).await;
        }
        tokio::fs::rename(final_path, &old_backup).await?;
        if let Err(err) = tokio::fs::rename(part_path, final_path).await {
            let _ = tokio::fs::rename(&old_backup, final_path).await;
            return Err(err.into());
        }
        let _ = tokio::fs::remove_file(&old_backup).await;
        Ok(())
    } else {
        tokio::fs::rename(part_path, final_path).await?;
        Ok(())
    }
}

pub fn should_auto_accept(
    cfg: &TransfersConfig,
    trust: TofuDecision,
    total_bytes: u64,
    is_chat_media: bool,
    has_dangerous_executable: bool,
) -> bool {
    if has_dangerous_executable || trust != TofuDecision::VerifiedPinned {
        return false;
    }
    if is_chat_media {
        return match cfg.media_auto_download {
            MediaAutoDownload::Never => false,
            MediaAutoDownload::TrustedOnly | MediaAutoDownload::Always => {
                cfg.accept_policy != TransferAcceptPolicy::AskAlways
            }
        };
    }
    match cfg.accept_policy {
        TransferAcceptPolicy::AskAlways => false,
        TransferAcceptPolicy::AutoAcceptTrusted => true,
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
        let root_meta = fs::symlink_metadata(root)
            .with_context(|| format!("No se pudo inspeccionar {:?}", root))?;
        if root_meta.file_type().is_symlink() {
            return Err(anyhow!(
                "Por seguridad no se permite enviar enlaces simbólicos o junctions: {:?}",
                root
            ));
        }

        if root_meta.is_file() {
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
        } else if root_meta.is_dir() {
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
                    let meta = fs::symlink_metadata(&path)?;
                    if meta.file_type().is_symlink() {
                        tracing::warn!(
                            path = %path.display(),
                            "Omitiendo enlace simbólico o junction NTFS en transferencia saliente"
                        );
                        continue;
                    }
                    let fname = entry.file_name();
                    let next_rel = rel_prefix.join(&fname);
                    if meta.is_dir() {
                        stack.push((path, next_rel));
                    } else if meta.is_file() {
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
    let link_meta = tokio::fs::symlink_metadata(path)
        .await
        .with_context(|| format!("No se pudo inspeccionar {:?}", path))?;
    if link_meta.file_type().is_symlink() {
        return Err(anyhow!(
            "Enlace simbólico o junction rechazado al leer {:?}",
            path
        ));
    }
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

/// Reconoce únicamente archivos temporales creados por LanEco con patrón `<nombre>.laneco.<id>.part`.
pub fn is_laneco_orphan_part_name(file_name: &str) -> bool {
    let Some(stem) = file_name.strip_suffix(".part") else {
        return false;
    };
    let Some((_, id_part)) = stem.rsplit_once(".laneco.") else {
        return false;
    };
    !id_part.is_empty() && id_part.chars().all(|c| c.is_ascii_digit())
}

/// Limpia de forma segura archivos `.laneco.<id>.part` huérfanos más antiguos que `max_age`.
/// Nunca toca archivos normales ni `.part` recientes de transferencias activas.
pub fn sweep_stale_laneco_part_files(dir: &Path, max_age: Duration) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let now = std::time::SystemTime::now();
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_laneco_orphan_part_name(name) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let Ok(age) = now.duration_since(modified) else {
            continue;
        };
        if age >= max_age && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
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

    #[test]
    fn rejects_lying_total_bytes_and_duplicate_case_entries() {
        use crate::core::protocol::ChatScope;

        let lying = FileOfferHeader {
            transfer_id: 1,
            scope: ChatScope::Private,
            total_bytes: 999,
            entries: vec![FileOfferEntry {
                relative_path: "foto.png".to_string(),
                size_bytes: 100,
                blake3_hash: [0u8; 32],
            }],
        };
        assert!(validate_file_offer_header(&lying).is_err());

        let dup_case = FileOfferHeader {
            transfer_id: 2,
            scope: ChatScope::Private,
            total_bytes: 20,
            entries: vec![
                FileOfferEntry {
                    relative_path: "Doc.txt".to_string(),
                    size_bytes: 10,
                    blake3_hash: [0u8; 32],
                },
                FileOfferEntry {
                    relative_path: "doc.txt".to_string(),
                    size_bytes: 10,
                    blake3_hash: [0u8; 32],
                },
            ],
        };
        assert!(validate_file_offer_header(&dup_case).is_err());

        let valid = FileOfferHeader {
            transfer_id: 3,
            scope: ChatScope::Private,
            total_bytes: 30,
            entries: vec![
                FileOfferEntry {
                    relative_path: "a.bin".to_string(),
                    size_bytes: 10,
                    blake3_hash: [0u8; 32],
                },
                FileOfferEntry {
                    relative_path: "b.bin".to_string(),
                    size_bytes: 20,
                    blake3_hash: [0u8; 32],
                },
            ],
        };
        assert!(validate_file_offer_header(&valid).is_ok());
    }

    #[test]
    fn detects_unc_paths_and_dangerous_executables() {
        assert!(is_unc_path(Path::new(r"\\server\share\file.exe")));
        assert!(is_unc_path(Path::new("//server/share/file.exe")));
        assert!(!is_unc_path(Path::new("C:\\Users\\demo\\foto.png")));
        assert!(is_dangerous_executable(Path::new("setup.exe")));
        assert!(is_dangerous_executable(Path::new("script.PS1")));
        assert!(is_dangerous_executable(Path::new("app.msix")));
        assert!(is_dangerous_executable(Path::new("disk.vhd")));
        assert!(is_dangerous_executable(Path::new("link.URL")));
        assert!(!is_dangerous_executable(Path::new("nota.txt")));
    }

    #[test]
    fn media_and_auto_accept_require_trusted_peer_and_safe_files() {
        let cfg = TransfersConfig {
            accept_policy: TransferAcceptPolicy::AskAlways,
            media_auto_download: MediaAutoDownload::Always,
            ..TransfersConfig::default()
        };
        assert!(!should_auto_accept(
            &cfg,
            TofuDecision::VerifiedPinned,
            1024,
            true,
            false
        ));

        let below_cfg = TransfersConfig {
            accept_policy: TransferAcceptPolicy::AutoAcceptBelowLimit,
            auto_accept_max_mb: 10,
            media_auto_download: MediaAutoDownload::Always,
            ..TransfersConfig::default()
        };
        assert!(!should_auto_accept(
            &below_cfg,
            TofuDecision::FirstUseUnpinned,
            1024,
            false,
            false
        ));
        assert!(!should_auto_accept(
            &below_cfg,
            TofuDecision::VerifiedPinned,
            1024,
            false,
            true
        ));
        assert!(should_auto_accept(
            &below_cfg,
            TofuDecision::VerifiedPinned,
            1024,
            false,
            false
        ));
    }

    #[test]
    fn rejects_offers_exceeding_max_transfer_bytes() {
        use crate::core::protocol::ChatScope;

        let oversized = FileOfferHeader {
            transfer_id: 99,
            scope: ChatScope::Private,
            total_bytes: MAX_TRANSFER_BYTES + 1,
            entries: vec![FileOfferEntry {
                relative_path: "enorme.bin".to_string(),
                size_bytes: MAX_TRANSFER_BYTES + 1,
                blake3_hash: [0u8; 32],
            }],
        };
        assert!(validate_file_offer_header(&oversized).is_err());
    }

    #[tokio::test]
    async fn outbound_collection_rejects_symlinks_and_skips_nested_symlinks() {
        let base = std::env::temp_dir().join(format!("laneco_sym_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("folder")).unwrap();
        let target = base.join("secret.txt");
        let safe = base.join("folder").join("ok.txt");
        let nested_link = base.join("folder").join("linked_secret.txt");
        fs::write(&target, b"secret").unwrap();
        fs::write(&safe, b"hola").unwrap();

        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&target, &nested_link).is_ok();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&target, &nested_link).is_ok();
        #[cfg(not(any(unix, windows)))]
        let linked = false;

        if linked {
            assert!(collect_outbound_sources(&[nested_link]).await.is_err());
            let (sources, _) = collect_outbound_sources(&[base.join("folder")])
                .await
                .unwrap();
            assert_eq!(sources.len(), 1);
            assert!(sources[0].entry.relative_path.ends_with("ok.txt"));
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn flags_archives_containers_macros_and_shell_handlers_as_dangerous() {
        for name in [
            "archivo.zip",
            "backup.7z",
            "paquete.rar",
            "disco.iso",
            "imagen.wim",
            "mac.dmg",
            "factura.docm",
            "tabla.xlsm",
            "busqueda.search-ms",
            "biblioteca.library-ms",
            "tema.themepack",
            "soporte.diagcab",
        ] {
            assert!(
                is_dangerous_executable(Path::new(name)),
                "{name} debe marcarse como peligroso"
            );
        }
        for safe in [
            "nota.txt",
            "foto.png",
            "manual.pdf",
            "audio.wav",
            "resumen.md",
        ] {
            assert!(
                !is_dangerous_executable(Path::new(safe)),
                "{safe} no debe marcarse como peligroso"
            );
        }
    }

    #[test]
    fn sweeps_only_old_laneco_part_files_and_ignores_regular_files() {
        let dir = std::env::temp_dir().join(format!("laneco_part_sweep_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("crear dir temp");

        assert!(is_laneco_orphan_part_name("foto.png.laneco.12345.part"));
        assert!(!is_laneco_orphan_part_name("foto.png.part"));
        assert!(!is_laneco_orphan_part_name("foto.png.laneco.abc.part"));
        assert!(!is_laneco_orphan_part_name("documento.pdf"));

        let orphan = dir.join("video.mp4.laneco.99.part");
        let regular = dir.join("notas.txt");
        let foreign_part = dir.join("descarga.part");
        fs::write(&orphan, b"temp").expect("escribir orphan");
        fs::write(&regular, b"ok").expect("escribir regular");
        fs::write(&foreign_part, b"ajeno").expect("escribir ajeno");

        // Con max_age alto no borra recientes.
        assert_eq!(
            sweep_stale_laneco_part_files(&dir, Duration::from_secs(3600)),
            0
        );
        assert!(orphan.exists());

        // Con max_age 0 borra solo el patrón .laneco.<id>.part.
        assert_eq!(sweep_stale_laneco_part_files(&dir, Duration::ZERO), 1);
        assert!(!orphan.exists());
        assert!(regular.exists());
        assert!(foreign_part.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
