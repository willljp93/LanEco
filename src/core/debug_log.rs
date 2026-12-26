use anyhow::{Context, Result, anyhow};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

pub const DEBUG_LOG_FILE_NAME: &str = "laneco-debug.log";
const PREV_DEBUG_LOG_FILE_NAME: &str = "laneco-debug.prev.log";
const MAX_DEBUG_LOG_BYTES: u64 = 8 * 1024 * 1024;
const DEBUG_LOG_KEEP_ARCHIVES: usize = 3;
const MAX_DAILY_LOG_FILES: usize = 7;

static DEBUG_LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
static DEBUG_LOG_STATE: OnceLock<Arc<Mutex<RotatingDebugFile>>> = OnceLock::new();
static PANIC_HOOK_INSTALLED: OnceLock<()> = OnceLock::new();

struct RotatingDebugFile {
    dir: PathBuf,
    file: Option<File>,
    bytes_written: u64,
    max_bytes: u64,
    keep_archives: usize,
}

impl RotatingDebugFile {
    fn open(dir: &Path, max_bytes: u64, keep_archives: usize) -> (PathBuf, Self) {
        let _ = std::fs::create_dir_all(dir);
        let path = dir.join(DEBUG_LOG_FILE_NAME);
        let current_len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if current_len >= max_bytes {
            rotate_debug_archives(dir, keep_archives);
        }
        let existing_len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        let _ = prune_old_daily_logs(dir, MAX_DAILY_LOG_FILES);
        (
            path,
            Self {
                dir: dir.to_path_buf(),
                file,
                bytes_written: existing_len,
                max_bytes,
                keep_archives,
            },
        )
    }

    fn write_bytes(&mut self, buf: &[u8]) -> std::io::Result<()> {
        if self.bytes_written > 0
            && self.bytes_written.saturating_add(buf.len() as u64) > self.max_bytes
        {
            self.rotate_now();
        }
        if self.file.is_none() {
            let path = self.dir.join(DEBUG_LOG_FILE_NAME);
            self.file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .ok();
            self.bytes_written = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        }
        if let Some(ref mut f) = self.file {
            f.write_all(buf)?;
            f.flush()?;
            self.bytes_written = self.bytes_written.saturating_add(buf.len() as u64);
        }
        Ok(())
    }

    fn rotate_now(&mut self) {
        if let Some(ref mut f) = self.file {
            let _ = f.flush();
        }
        self.file = None;
        rotate_debug_archives(&self.dir, self.keep_archives);
        let _ = prune_old_daily_logs(&self.dir, MAX_DAILY_LOG_FILES);
        let path = self.dir.join(DEBUG_LOG_FILE_NAME);
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        self.bytes_written = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(ref mut f) = self.file {
            f.flush()?;
        }
        Ok(())
    }
}

fn archive_log_path(dir: &Path, index: usize) -> PathBuf {
    dir.join(format!("laneco-debug.{index}.log"))
}

fn rotate_debug_archives(dir: &Path, keep_archives: usize) {
    let legacy_prev = dir.join(PREV_DEBUG_LOG_FILE_NAME);
    if legacy_prev.exists() {
        let _ = std::fs::remove_file(&legacy_prev);
    }
    if keep_archives == 0 {
        let _ = std::fs::remove_file(dir.join(DEBUG_LOG_FILE_NAME));
        return;
    }
    let oldest = archive_log_path(dir, keep_archives);
    if oldest.exists() {
        let _ = std::fs::remove_file(&oldest);
    }
    for idx in (1..keep_archives).rev() {
        let src = archive_log_path(dir, idx);
        let dst = archive_log_path(dir, idx + 1);
        if src.exists() {
            let _ = std::fs::remove_file(&dst);
            let _ = std::fs::rename(&src, &dst);
        }
    }
    let current = dir.join(DEBUG_LOG_FILE_NAME);
    if current.exists() {
        let first_archive = archive_log_path(dir, 1);
        let _ = std::fs::remove_file(&first_archive);
        let _ = std::fs::rename(&current, &first_archive);
    }
}

pub fn prune_old_daily_logs(logs_dir: &Path, keep_max: usize) -> usize {
    let Ok(entries) = std::fs::read_dir(logs_dir) else {
        return 0;
    };
    let mut dated: Vec<(String, PathBuf)> = entries
        .filter_map(|res| res.ok())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("laneco.log.") && entry.path().is_file() {
                Some((name, entry.path()))
            } else {
                None
            }
        })
        .collect();
    // Nombres `laneco.log.YYYY-MM-DD`: orden descendente conserva los más recientes primero.
    dated.sort_by(|a, b| b.0.cmp(&a.0));
    let mut removed = 0usize;
    for (_, path) in dated.into_iter().skip(keep_max) {
        if std::fs::remove_file(path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[derive(Clone)]
struct SyncFileWriter {
    state: Arc<Mutex<RotatingDebugFile>>,
}

struct SyncFileGuard<'a> {
    state: &'a Mutex<RotatingDebugFile>,
}

impl Write for SyncFileGuard<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Ok(mut guard) = self.state.lock() {
            guard.write_bytes(buf)?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Ok(mut guard) = self.state.lock() {
            guard.flush()?;
        }
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for SyncFileWriter {
    type Writer = SyncFileGuard<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        SyncFileGuard { state: &self.state }
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn format_utc_timestamp(unix_ms: u64) -> String {
    let total_secs = (unix_ms / 1000) as i64;
    let millis = unix_ms % 1000;
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    // Conversión civil desde días UNIX (algoritmo de Howard Hinnant).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if month <= 2 { 1 } else { 0 };

    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{millis:03} UTC")
}

fn append_raw_block(block: &str) {
    if let Some(shared) = DEBUG_LOG_STATE.get()
        && let Ok(mut guard) = shared.lock()
    {
        let _ = guard.write_bytes(block.as_bytes());
        return;
    }

    let fallback_path = DEBUG_LOG_PATH
        .get()
        .cloned()
        .unwrap_or_else(|| std::env::temp_dir().join("laneco-bootstrap-error.log"));
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(fallback_path)
    {
        let _ = f.write_all(block.as_bytes());
        let _ = f.flush();
    }
}

pub fn install_panic_hook() {
    PANIC_HOOK_INSTALLED.get_or_init(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "Payload de panic no textual".to_string()
            };
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "ubicación desconocida".to_string());
            let thread_name = std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_string();
            let ts = format_utc_timestamp(now_unix_ms());
            let entry = format!(
                "\n=== PANIC CRÍTICO [{ts}] ===\nHilo: {thread_name}\nUbicación: {location}\nMensaje: {msg}\n"
            );
            append_raw_block(&entry);
            prev(info);
        }));
    });
}

pub fn init_debug_logging(logs_dir: &Path, with_console: bool) -> (WorkerGuard, PathBuf) {
    let (debug_path, rotating) =
        RotatingDebugFile::open(logs_dir, MAX_DEBUG_LOG_BYTES, DEBUG_LOG_KEEP_ARCHIVES);
    let _ = DEBUG_LOG_PATH.set(debug_path.clone());
    let shared_state = DEBUG_LOG_STATE
        .get_or_init(|| Arc::new(Mutex::new(rotating)))
        .clone();

    install_panic_hook();

    let file_appender = tracing_appender::rolling::daily(logs_dir, "laneco.log");
    let (non_blocking_file, guard) = tracing_appender::non_blocking(file_appender);

    let default_level = if cfg!(debug_assertions) || with_console {
        "laneco=debug,warn"
    } else {
        "laneco=info,warn"
    };
    let env_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_level));

    let rolling_layer = tracing_subscriber::fmt::layer()
        .with_writer(non_blocking_file)
        .with_ansi(false);
    let debug_layer = tracing_subscriber::fmt::layer()
        .with_writer(SyncFileWriter {
            state: shared_state,
        })
        .with_ansi(false);

    if with_console {
        let stderr_layer = tracing_subscriber::fmt::layer()
            .with_writer(std::io::stderr)
            .with_ansi(true);
        let _ = tracing_subscriber::registry()
            .with(env_filter)
            .with(rolling_layer)
            .with(debug_layer)
            .with(stderr_layer)
            .try_init();
    } else {
        let _ = tracing_subscriber::registry()
            .with(env_filter)
            .with(rolling_layer)
            .with(debug_layer)
            .try_init();
    }

    (guard, debug_path)
}

#[allow(clippy::too_many_arguments)]
pub fn log_startup_banner(
    profile: &str,
    storage_mode: &str,
    profile_dir: &Path,
    peer_id_short: &str,
    quic_port: u16,
    discovery_port: u16,
    nics_summary: &str,
) {
    let ts = format_utc_timestamp(now_unix_ms());
    let version = env!("CARGO_PKG_VERSION");
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let mode_build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release-dev"
    };
    let nics = if nics_summary.is_empty() {
        "Solo loopback"
    } else {
        nics_summary
    };
    let banner = format!(
        "\n============================================================\n\
LanEco v{version} ({mode_build}) | {os}/{arch} | {ts}\n\
Perfil: {profile} | Almacenamiento: {storage_mode}\n\
Carpeta perfil: {}\n\
PeerId: {peer_id_short} | QUIC: {quic_port} | Descubrimiento UDP: {discovery_port}\n\
NICs: {nics}\n\
============================================================\n",
        profile_dir.display()
    );
    append_raw_block(&banner);
}

pub fn record_fatal_error(err: &anyhow::Error) -> Option<PathBuf> {
    let ts = format_utc_timestamp(now_unix_ms());
    let block = format!("\n=== ERROR FATAL [{ts}] ===\n{err:#}\n");
    append_raw_block(&block);
    DEBUG_LOG_PATH.get().cloned()
}

pub fn export_debug_log(src_path: &Path, dest_path: &Path) -> Result<u64> {
    if let Some(shared) = DEBUG_LOG_STATE.get()
        && let Ok(mut guard) = shared.lock()
    {
        let _ = guard.flush();
    }
    if !src_path.is_file() {
        return Err(anyhow!(
            "No existe el archivo de log en {}",
            src_path.display()
        ));
    }
    if let Some(parent) = dest_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).with_context(|| {
            format!(
                "No se pudo crear el directorio destino {}",
                parent.display()
            )
        })?;
    }
    std::fs::copy(src_path, dest_path)
        .with_context(|| format!("No se pudo copiar el log hacia {}", dest_path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_timestamp_epoch_and_known_date() {
        assert_eq!(format_utc_timestamp(0), "1970-01-01 00:00:00.000 UTC");
        assert_eq!(
            format_utc_timestamp(1_700_000_000_123),
            "2023-11-14 22:13:20.123 UTC"
        );
    }

    #[test]
    fn export_copies_debug_log_contents() {
        let dir = std::env::temp_dir().join(format!("laneco_dbg_test_{}", now_unix_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join(DEBUG_LOG_FILE_NAME);
        let dst = dir.join("exported").join("copia.log");
        std::fs::write(&src, b"linea 1\nERROR prueba\n").unwrap();

        let copied = export_debug_log(&src, &dst).unwrap();
        assert!(copied > 0);
        assert_eq!(
            std::fs::read_to_string(&dst).unwrap(),
            "linea 1\nERROR prueba\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn debug_log_rotates_live_by_size_and_caps_archives() {
        let dir = std::env::temp_dir().join(format!("laneco_rot_test_{}", now_unix_ms()));
        let (path, mut rot) = RotatingDebugFile::open(&dir, 64, 2);
        for i in 0..8 {
            let line = format!("evento-{i}-0123456789abcdef0123456789abcdef\n");
            rot.write_bytes(line.as_bytes()).unwrap();
        }
        rot.flush().unwrap();
        assert!(path.is_file());
        assert!(archive_log_path(&dir, 1).is_file());
        assert!(archive_log_path(&dir, 2).is_file());
        assert!(!archive_log_path(&dir, 3).exists());
        assert!(std::fs::metadata(&path).unwrap().len() <= 64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn daily_log_pruner_keeps_latest_days() {
        let dir = std::env::temp_dir().join(format!("laneco_prune_test_{}", now_unix_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        for day in 1..=10 {
            let f = dir.join(format!("laneco.log.2026-12-{day:02}"));
            std::fs::write(&f, b"log\n").unwrap();
        }
        let unrelated = dir.join("otro.txt");
        std::fs::write(&unrelated, b"keep").unwrap();

        let removed = prune_old_daily_logs(&dir, 4);
        assert_eq!(removed, 6);
        assert!(dir.join("laneco.log.2026-12-10").is_file());
        assert!(dir.join("laneco.log.2026-12-07").is_file());
        assert!(!dir.join("laneco.log.2026-12-06").exists());
        assert!(unrelated.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
