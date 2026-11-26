use crate::core::config::{NotificationsConfig, SoundRule};
use rodio::{Decoder, OutputStream, Sink};
use std::fs;
use std::io::Cursor;

const DEFAULT_MSG_WAV: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/msg.wav"));
const DEFAULT_NUDGE_WAV: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/nudge.wav"));
const DEFAULT_FILE_WAV: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/file.wav"));

#[derive(Debug, Clone, Copy)]
pub enum SoundEvent {
    PublicMessage,
    PrivateMessage,
    FileTransfer,
    PeerPresence,
    Nudge,
    MassMessage,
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

            let Ok((_stream, handle)) = OutputStream::try_default() else {
                return;
            };
            let Ok(sink) = Sink::try_new(&handle) else {
                return;
            };
            if let Ok(source) = Decoder::new_wav(Cursor::new(bytes)) {
                sink.append(source);
                sink.sleep_until_end();
            }
        });
}
