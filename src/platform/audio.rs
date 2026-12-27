use crate::core::config::{NotificationsConfig, SoundRule};
use anyhow::{Context, Result};
use rodio::buffer::SamplesBuffer;
use rodio::{Decoder, DeviceSinkBuilder, Player, nz};
use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DEFAULT_MSG_WAV: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/msg.wav"));
const DEFAULT_NUDGE_WAV: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/nudge.wav"));
const DEFAULT_FILE_WAV: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/file.wav"));
const DEFAULT_RINGTONE_WAV: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ringtone.wav"));
const DEFAULT_UI_ACTION_WAV: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ui_action.wav"));
const DEFAULT_REMOTE_REQUEST_WAV: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/remote_request.wav"));

#[derive(Debug, Clone, Copy)]
pub enum SoundEvent {
    PublicMessage,
    PrivateMessage,
    FileTransfer,
    PeerPresence,
    Nudge,
    MassMessage,
    UiInteraction,
    RemoteRequest,
}

pub fn play_sound_for_event(cfg: &NotificationsConfig, event: SoundEvent) {
    if cfg.mute_all {
        return;
    }

    let (rule, fallback_bytes): (&SoundRule, &'static [u8]) = match event {
        SoundEvent::PublicMessage => (&cfg.sounds.public_message, DEFAULT_MSG_WAV),
        SoundEvent::PrivateMessage => (&cfg.sounds.private_message, DEFAULT_MSG_WAV),
        SoundEvent::FileTransfer => (&cfg.sounds.file_transfer, DEFAULT_FILE_WAV),
        SoundEvent::PeerPresence => (&cfg.sounds.peer_presence, DEFAULT_MSG_WAV),
        SoundEvent::Nudge => (&cfg.sounds.nudge, DEFAULT_NUDGE_WAV),
        SoundEvent::MassMessage => (&cfg.sounds.mass_message, DEFAULT_NUDGE_WAV),
        SoundEvent::UiInteraction => (&cfg.sounds.ui_interactions, DEFAULT_UI_ACTION_WAV),
        SoundEvent::RemoteRequest => (&cfg.sounds.remote_request, DEFAULT_REMOTE_REQUEST_WAV),
    };

    if !rule.enabled {
        return;
    }

    let custom_path = rule.custom_wav_path.clone();
    let _ = std::thread::Builder::new()
        .name("laneco-audio".to_string())
        .spawn(move || {
            let custom_bytes = custom_path.and_then(|p| fs::read(p).ok());
            let bytes = custom_bytes.unwrap_or_else(|| fallback_bytes.to_vec());

            let Ok(mut device_sink) = DeviceSinkBuilder::open_default_sink() else {
                return;
            };
            device_sink.log_on_drop(false);
            let player = Player::connect_new(device_sink.mixer());
            if let Ok(source) = Decoder::new_wav(Cursor::new(bytes)) {
                player.append(source);
                player.sleep_until_end();
            }
        });
}

pub fn wav_duration_secs(path: &Path) -> Option<u32> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut offset = 12usize;
    let mut byte_rate: u32 = 0;
    let mut data_size: u32 = 0;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let chunk_sz = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]);
        let payload_start = offset + 8;
        if id == b"fmt " && payload_start + 12 <= bytes.len() {
            byte_rate = u32::from_le_bytes([
                bytes[payload_start + 8],
                bytes[payload_start + 9],
                bytes[payload_start + 10],
                bytes[payload_start + 11],
            ]);
        } else if id == b"data" {
            data_size = chunk_sz;
            break;
        }
        let step = (chunk_sz as usize).saturating_add((chunk_sz as usize) & 1);
        let next_offset = payload_start.saturating_add(step);
        if next_offset <= offset {
            break;
        }
        offset = next_offset;
    }
    if byte_rate > 0 && data_size > 0 {
        Some((data_size.saturating_add(byte_rate / 2) / byte_rate).max(1))
    } else {
        None
    }
}

pub fn format_duration_mm_ss(secs: u32) -> String {
    let m = secs / 60;
    let s = secs % 60;
    format!("{m}:{s:02}")
}

struct ActivePlayback {
    path_key: String,
    stop_flag: Arc<AtomicBool>,
}

#[derive(Clone, Default)]
pub struct VoicePlayer {
    active: Arc<Mutex<Option<ActivePlayback>>>,
}

impl VoicePlayer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn stop(&self) {
        if let Ok(mut guard) = self.active.lock()
            && let Some(prev) = guard.take()
        {
            prev.stop_flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn toggle_play<F>(&self, path: &Path, on_finished: F) -> Result<bool>
    where
        F: FnOnce() + Send + 'static,
    {
        let key = path.to_string_lossy().into_owned();
        if let Ok(mut guard) = self.active.lock()
            && let Some(prev) = guard.take()
        {
            prev.stop_flag.store(true, Ordering::SeqCst);
            if prev.path_key == key {
                return Ok(false);
            }
        }

        let bytes = fs::read(path)
            .with_context(|| format!("No se pudo leer el audio {}", path.display()))?;
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_flag.clone();
        let active_arc = self.active.clone();
        let key_clone = key.clone();

        if let Ok(mut guard) = self.active.lock() {
            *guard = Some(ActivePlayback {
                path_key: key,
                stop_flag,
            });
        }

        std::thread::Builder::new()
            .name("laneco-voice-play".to_string())
            .spawn(move || {
                if let Ok(mut device_sink) = DeviceSinkBuilder::open_default_sink() {
                    device_sink.log_on_drop(false);
                    let player = Player::connect_new(device_sink.mixer());
                    if let Ok(source) = Decoder::new_wav(Cursor::new(bytes)) {
                        player.append(source);
                        while !player.empty() && !stop_clone.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(55));
                        }
                        player.stop();
                    }
                }
                if let Ok(mut guard) = active_arc.lock()
                    && guard.as_ref().is_some_and(|a| {
                        a.path_key == key_clone && Arc::ptr_eq(&a.stop_flag, &stop_clone)
                    })
                {
                    *guard = None;
                }
                on_finished();
            })
            .context("No se pudo iniciar reproducción de audio")?;

        Ok(true)
    }
}

#[derive(Clone)]
pub struct LiveVoicePlayback {
    tx: std::sync::mpsc::SyncSender<Vec<u8>>,
}

impl LiveVoicePlayback {
    pub fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(16);
        let _ = std::thread::Builder::new()
            .name("laneco-voice-live-out".to_string())
            .spawn(move || {
                let Ok(mut device_sink) = DeviceSinkBuilder::open_default_sink() else {
                    while rx.recv().is_ok() {}
                    return;
                };
                device_sink.log_on_drop(false);
                let player = Player::connect_new(device_sink.mixer());
                while let Ok(frame_bytes) = rx.recv() {
                    if frame_bytes.len() < 2 {
                        continue;
                    }
                    // Mantiene latencia baja descartando cola si supera ~6 frames
                    if player.len() > 6 {
                        player.clear();
                    }
                    let mut samples = Vec::with_capacity(frame_bytes.len() / 2);
                    for chunk in frame_bytes.as_chunks::<2>().0 {
                        samples.push(f32::from(i16::from_le_bytes(*chunk)) / 32768.0);
                    }
                    let buf = SamplesBuffer::new(nz!(1), nz!(16_000), samples);
                    player.append(buf);
                }
            });
        Self { tx }
    }

    pub fn push_pcm_i16_le(&self, pcm_bytes: Vec<u8>) {
        let _ = self.tx.try_send(pcm_bytes);
    }
}

impl Default for LiveVoicePlayback {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Default)]
pub struct CallRingtonePlayer {
    stop_flag: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

impl CallRingtonePlayer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn stop(&self) {
        if let Ok(mut guard) = self.stop_flag.lock()
            && let Some(prev) = guard.take()
        {
            prev.store(true, Ordering::SeqCst);
        }
    }

    pub fn start(&self, cfg: &NotificationsConfig) {
        self.stop();
        if cfg.mute_all || !cfg.sounds.incoming_call.enabled {
            return;
        }
        let custom_path = cfg.sounds.incoming_call.custom_wav_path.clone();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_flag.clone();
        if let Ok(mut guard) = self.stop_flag.lock() {
            *guard = Some(stop_flag);
        }

        let _ = std::thread::Builder::new()
            .name("laneco-ringtone".to_string())
            .spawn(move || {
                let custom_bytes = custom_path.and_then(|p| fs::read(p).ok());
                let bytes = custom_bytes.unwrap_or_else(|| DEFAULT_RINGTONE_WAV.to_vec());
                let Ok(mut device_sink) = DeviceSinkBuilder::open_default_sink() else {
                    return;
                };
                device_sink.log_on_drop(false);
                let player = Player::connect_new(device_sink.mixer());
                while !stop_clone.load(Ordering::SeqCst) {
                    if let Ok(source) = Decoder::new_wav(Cursor::new(bytes.clone())) {
                        player.append(source);
                        while !player.empty() && !stop_clone.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(60));
                        }
                        if stop_clone.load(Ordering::SeqCst) {
                            player.stop();
                            break;
                        }
                    } else {
                        break;
                    }
                    // Pausa de ~1.3s entre timbres verificando cancelación
                    for _ in 0..22 {
                        if stop_clone.load(Ordering::SeqCst) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(60));
                    }
                }
                player.stop();
            });
    }
}
