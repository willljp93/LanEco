use std::env;
use std::error::Error;
use std::f32::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn resolve_build_label() -> String {
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.2.4".to_string());
    let build_number = env::var("LANECO_BUILD_NUMBER").unwrap_or_default();
    let build_number = build_number.trim();
    let raw_sha = env::var("LANECO_GIT_SHA").unwrap_or_default();
    let mut short_sha: String = raw_sha.trim().chars().take(7).collect();

    if short_sha.is_empty()
        && let Ok(out) = Command::new("git")
            .args(["rev-parse", "--short=7", "HEAD"])
            .output()
        && out.status.success()
    {
        short_sha = String::from_utf8_lossy(&out.stdout)
            .trim()
            .chars()
            .take(7)
            .collect();
    }

    if !build_number.is_empty() {
        if short_sha.is_empty() {
            format!("LanEco v{version} · build {build_number}")
        } else {
            format!("LanEco v{version} · build {build_number} ({short_sha})")
        }
    } else if !short_sha.is_empty() {
        format!("LanEco v{version} · local ({short_sha})")
    } else {
        format!("LanEco v{version} · local (dev)")
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-env-changed=LANECO_BUILD_NUMBER");
    println!("cargo:rerun-if-env-changed=LANECO_GIT_SHA");
    if Path::new(".git/HEAD").exists() {
        println!("cargo:rerun-if-changed=.git/HEAD");
    }
    println!(
        "cargo:rustc-env=LANECO_BUILD_LABEL={}",
        resolve_build_label()
    );

    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/icon.png");
    println!("cargo:rerun-if-changed=assets/tray_icon.rgba");
    println!("cargo:rerun-if-changed=assets/sounds/msg.wav");
    println!("cargo:rerun-if-changed=assets/sounds/nudge.wav");
    println!("cargo:rerun-if-changed=assets/sounds/file.wav");
    println!("cargo:rerun-if-changed=assets/sounds/ringtone.wav");
    println!("cargo:rerun-if-changed=assets/sounds/ui_action.wav");
    println!("cargo:rerun-if-changed=assets/sounds/remote_request.wav");

    let slint_config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", slint_config)?;

    generate_embedded_tray_rgba()?;
    ensure_wav_asset("assets/sounds/msg.wav", "msg.wav", 880.0, 90)?;
    ensure_wav_asset("assets/sounds/nudge.wav", "nudge.wav", 520.0, 260)?;
    ensure_wav_asset("assets/sounds/file.wav", "file.wav", 660.0, 140)?;
    ensure_ringtone_wav_asset("assets/sounds/ringtone.wav", "ringtone.wav")?;
    ensure_ui_action_wav_asset("assets/sounds/ui_action.wav", "ui_action.wav")?;
    ensure_remote_request_wav_asset("assets/sounds/remote_request.wav", "remote_request.wav")?;

    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut res = winresource::WindowsResource::new();
        res.set_manifest_file("app.manifest");
        res.set("FileDescription", "LanEco - Mensajería LAN/VLAN");
        res.set("ProductName", "LanEco");
        res.set("OriginalFilename", "laneco.exe");

        let custom_icon = Path::new("assets/icon.ico");
        if custom_icon.exists() {
            res.set_icon("assets/icon.ico");
        } else {
            let fallback_ico = generate_fallback_ico()?;
            res.set_icon(&fallback_ico.to_string_lossy());
        }

        res.compile()?;
    }

    Ok(())
}

fn generate_embedded_tray_rgba() -> Result<(), Box<dyn Error>> {
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let rgba_path = out_dir.join("tray_icon.rgba");
    let custom_rgba = Path::new("assets/tray_icon.rgba");
    if custom_rgba.exists() {
        fs::copy(custom_rgba, &rgba_path)?;
        return Ok(());
    }

    const SIZE: usize = 32;
    let mut buf = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = (x as f32) - 15.5;
            let dy = (y as f32) - 15.5;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > 15.0 {
                buf.extend_from_slice(&[0, 0, 0, 0]);
            } else if dist < 6.0 {
                buf.extend_from_slice(&[255, 255, 255, 255]);
            } else {
                buf.extend_from_slice(&[16, 185, 129, 255]);
            }
        }
    }
    fs::write(rgba_path, buf)?;
    Ok(())
}

fn ensure_wav_asset(
    custom_rel: &str,
    out_name: &str,
    freq_hz: f32,
    duration_ms: u32,
) -> Result<(), Box<dyn Error>> {
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let out_path = out_dir.join(out_name);
    let custom = Path::new(custom_rel);
    if custom.exists() {
        fs::copy(custom, out_path)?;
        return Ok(());
    }

    let sample_rate: u32 = 44_100;
    let total_samples = (sample_rate * duration_ms) / 1000;
    let data_bytes = total_samples * 2;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for i in 0..total_samples {
        let t = (i as f32) / (sample_rate as f32);
        let fade_out = 1.0 - ((i as f32) / (total_samples as f32));
        let sample = ((2.0 * PI * freq_hz * t).sin() * 0.25 * fade_out * 32767.0) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }

    fs::write(out_path, wav)?;
    Ok(())
}

fn ensure_ringtone_wav_asset(custom_rel: &str, out_name: &str) -> Result<(), Box<dyn Error>> {
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let out_path = out_dir.join(out_name);
    let custom = Path::new(custom_rel);
    if custom.exists() {
        fs::copy(custom, out_path)?;
        return Ok(());
    }

    let sample_rate: u32 = 44_100;
    let duration_ms: u32 = 1_100;
    let total_samples = (sample_rate * duration_ms) / 1000;
    let data_bytes = total_samples * 2;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for i in 0..total_samples {
        let t = (i as f32) / (sample_rate as f32);
        // Dos pulsos melodicos agradables tipo timbre VoIP (0.00-0.42s y 0.56-0.98s)
        let amp = if t < 0.42 {
            let local = t / 0.42;
            let env = (local * PI).sin().powf(0.45);
            let f1 = (2.0 * PI * 587.33 * t).sin();
            let f2 = (2.0 * PI * 783.99 * t).sin();
            (f1 * 0.55 + f2 * 0.45) * 0.24 * env
        } else if (0.56..0.98).contains(&t) {
            let local = (t - 0.56) / 0.42;
            let env = (local * PI).sin().powf(0.45);
            let f1 = (2.0 * PI * 659.25 * t).sin();
            let f2 = (2.0 * PI * 880.00 * t).sin();
            (f1 * 0.5 + f2 * 0.5) * 0.26 * env
        } else {
            0.0
        };
        let sample = (amp * 32767.0).clamp(-32767.0, 32767.0) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }

    fs::write(out_path, wav)?;
    Ok(())
}

fn ensure_ui_action_wav_asset(custom_rel: &str, out_name: &str) -> Result<(), Box<dyn Error>> {
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let out_path = out_dir.join(out_name);
    let custom = Path::new(custom_rel);
    if custom.exists() {
        fs::copy(custom, out_path)?;
        return Ok(());
    }

    let sample_rate: u32 = 44_100;
    let duration_ms: u32 = 42;
    let total_samples = (sample_rate * duration_ms) / 1000;
    let data_bytes = total_samples * 2;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for i in 0..total_samples {
        let t = (i as f32) / (sample_rate as f32);
        let prog = (i as f32) / (total_samples as f32);
        let env = (1.0 - prog).powf(2.2);
        let freq = 1040.0 - 260.0 * prog;
        let sample = ((2.0 * PI * freq * t).sin() * 0.14 * env * 32767.0) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }

    fs::write(out_path, wav)?;
    Ok(())
}

fn ensure_remote_request_wav_asset(custom_rel: &str, out_name: &str) -> Result<(), Box<dyn Error>> {
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let out_path = out_dir.join(out_name);
    let custom = Path::new(custom_rel);
    if custom.exists() {
        fs::copy(custom, out_path)?;
        return Ok(());
    }

    let sample_rate: u32 = 44_100;
    let duration_ms: u32 = 520;
    let total_samples = (sample_rate * duration_ms) / 1000;
    let data_bytes = total_samples * 2;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for i in 0..total_samples {
        let t = (i as f32) / (sample_rate as f32);
        // Dos notas suaves ascendentes (C5 -> E5) distintivas para solicitud de asistencia remota
        let amp = if t < 0.22 {
            let local = t / 0.22;
            let env = (local * PI).sin().powf(0.5);
            let tone = (2.0 * PI * 523.25 * t).sin() * 0.7 + (2.0 * PI * 1046.5 * t).sin() * 0.3;
            tone * 0.22 * env
        } else if (0.18..0.50).contains(&t) {
            let local = (t - 0.18) / 0.32;
            let env = (local * PI).sin().powf(0.6);
            let tone = (2.0 * PI * 659.25 * t).sin() * 0.75 + (2.0 * PI * 987.77 * t).sin() * 0.25;
            tone * 0.24 * env
        } else {
            0.0
        };
        let sample = (amp * 32767.0).clamp(-32767.0, 32767.0) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }

    fs::write(out_path, wav)?;
    Ok(())
}

fn generate_fallback_ico() -> Result<PathBuf, Box<dyn Error>> {
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let ico_path = out_dir.join("fallback_laneco.ico");

    const W: usize = 16;
    const H: usize = 16;
    const PIXEL_BYTES: usize = W * H * 4;
    const MASK_BYTES: usize = (W / 8) * H * 2;
    const DIB_HEADER_SIZE: u32 = 40;
    let image_size = DIB_HEADER_SIZE as usize + PIXEL_BYTES + MASK_BYTES;

    let mut data = Vec::with_capacity(22 + image_size);
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.push(W as u8);
    data.push(H as u8);
    data.push(0);
    data.push(0);
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&32u16.to_le_bytes());
    data.extend_from_slice(&(image_size as u32).to_le_bytes());
    data.extend_from_slice(&22u32.to_le_bytes());
    data.extend_from_slice(&DIB_HEADER_SIZE.to_le_bytes());
    data.extend_from_slice(&(W as i32).to_le_bytes());
    data.extend_from_slice(&((H * 2) as i32).to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&32u16.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&((PIXEL_BYTES + MASK_BYTES) as u32).to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());

    for y in 0..H {
        for x in 0..W {
            let corner = (x == 0 || x == W - 1) && (y == 0 || y == H - 1);
            if corner {
                data.extend_from_slice(&[0, 0, 0, 0]);
            } else if (4..12).contains(&x) && (4..12).contains(&y) {
                data.extend_from_slice(&[255, 255, 255, 255]);
            } else {
                data.extend_from_slice(&[215, 120, 0, 255]);
            }
        }
    }
    data.resize(data.len() + MASK_BYTES, 0);
    fs::write(&ico_path, data)?;
    Ok(ico_path)
}
