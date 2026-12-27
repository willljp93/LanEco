use anyhow::{Context, Result, anyhow};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageMode {
    Portable,
    Installed,
}

impl StorageMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Portable => "Portable (junto al ejecutable)",
            Self::Installed => "Instalado (%APPDATA%)",
        }
    }
}

pub struct ProfilePaths {
    pub mode: StorageMode,
    pub profile_name: String,
    pub profile_dir: PathBuf,
    pub config_path: PathBuf,
    pub logs_dir: PathBuf,
    pub downloads_dir: PathBuf,
}

pub fn sanitize_profile_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();

    if cleaned.is_empty() {
        "default".to_string()
    } else {
        cleaned
    }
}

pub fn explorer_registry_subkeys() -> [&'static str; 2] {
    [
        r"HKCU\Software\Classes\*\shell\LanEcoSend",
        r"HKCU\Software\Classes\Directory\shell\LanEcoSend",
    ]
}

pub fn build_explorer_send_command(exe_path: &Path, profile: &str, portable: bool) -> String {
    let exe_raw = exe_path.to_string_lossy();
    let exe = exe_raw.strip_prefix(r"\\?\").unwrap_or(&exe_raw);
    let prof = sanitize_profile_name(profile);
    let mut cmd = format!("\"{exe}\" --profile \"{prof}\"");
    if portable {
        cmd.push_str(" --portable");
    }
    cmd.push_str(" --send-files \"%1\"");
    cmd
}

/// Eventos emitidos por la píldora flotante nativa layered (Win32).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayeredPillEvent {
    StopClicked,
    RevokeControlClicked,
    Moved { x: i32, y: i32 },
    ModeChanged { minimized: bool },
}

pub const PILL_SHADOW_PAD: i32 = 10;
pub const PILL_MINI_CORE_W: i32 = 42;
pub const PILL_MINI_CORE_H: i32 = 42;
pub const PILL_EXP_CORE_W: i32 = 392;
pub const PILL_EXP_CORE_H: i32 = 44;
pub const PILL_CTRL_CORE_W: i32 = 548;
pub const PILL_CTRL_CORE_H: i32 = 46;

/// Dimensiones totales del lienzo distinguiendo Solo ver vs Control activo.
pub fn layered_pill_canvas_size_ex(minimized: bool, control_active: bool) -> (i32, i32) {
    if minimized {
        (
            PILL_MINI_CORE_W + PILL_SHADOW_PAD * 2,
            PILL_MINI_CORE_H + PILL_SHADOW_PAD * 2,
        )
    } else if control_active {
        (
            PILL_CTRL_CORE_W + PILL_SHADOW_PAD * 2,
            PILL_CTRL_CORE_H + PILL_SHADOW_PAD * 2,
        )
    } else {
        (
            PILL_EXP_CORE_W + PILL_SHADOW_PAD * 2,
            PILL_EXP_CORE_H + PILL_SHADOW_PAD * 2,
        )
    }
}

/// Rectángulo del botón «Detener control» cuando el control remoto está activo.
pub fn layered_pill_revoke_rect() -> (i32, i32, i32, i32) {
    let l = PILL_SHADOW_PAD + 282;
    let t = PILL_SHADOW_PAD + 10;
    (l, t, l + 118, t + 26)
}

/// Rectángulo del botón «Desconectar» distinguiendo Solo ver vs Control activo.
pub fn layered_pill_stop_rect_ex(control_active: bool) -> (i32, i32, i32, i32) {
    if control_active {
        let l = PILL_SHADOW_PAD + 406;
        let t = PILL_SHADOW_PAD + 10;
        (l, t, l + 102, t + 26)
    } else {
        let l = PILL_SHADOW_PAD + 256;
        let t = PILL_SHADOW_PAD + 9;
        (l, t, l + 96, t + 26)
    }
}

/// Rectángulo del botón «Contraer» distinguiendo Solo ver vs Control activo.
pub fn layered_pill_collapse_rect_ex(control_active: bool) -> (i32, i32, i32, i32) {
    if control_active {
        let l = PILL_SHADOW_PAD + 514;
        let t = PILL_SHADOW_PAD + 11;
        (l, t, l + 24, t + 24)
    } else {
        let l = PILL_SHADOW_PAD + 358;
        let t = PILL_SHADOW_PAD + 10;
        (l, t, l + 24, t + 24)
    }
}

fn sdf_round_box(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - hw + r;
    let qy = (py - cy).abs() - hh + r;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

fn sdf_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let denom = vx * vx + vy * vy;
    let t = if denom > 1e-6 {
        ((wx * vx + wy * vy) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = px - (ax + vx * t);
    let dy = py - (ay + vy * t);
    (dx * dx + dy * dy).sqrt()
}

fn cov_aa(dist: f32) -> f32 {
    (0.65 - dist).clamp(0.0, 1.0)
}

#[inline]
fn blend_premul(dst: &mut u32, sr: u8, sg: u8, sb: u8, sa: f32) {
    if sa <= 0.001 {
        return;
    }
    let a = sa.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    let db = (*dst & 0xFF) as f32;
    let dg = ((*dst >> 8) & 0xFF) as f32;
    let dr = ((*dst >> 16) & 0xFF) as f32;
    let da = ((*dst >> 24) & 0xFF) as f32;
    let ob = (sb as f32 * a + db * inv).round().clamp(0.0, 255.0) as u32;
    let og = (sg as f32 * a + dg * inv).round().clamp(0.0, 255.0) as u32;
    let or = (sr as f32 * a + dr * inv).round().clamp(0.0, 255.0) as u32;
    let oa = (a * 255.0 + da * inv).round().clamp(0.0, 255.0) as u32;
    *dst = (oa << 24) | (or << 16) | (og << 8) | ob;
}

/// Renderiza la píldora distinguiendo Solo viendo (rojo) vs Control activo (ámbar + «Detener control»).
pub fn render_layered_pill_canvas_ex(
    minimized: bool,
    control_active: bool,
    dark_mode: bool,
    hover_stop: bool,
    hover_revoke: bool,
    hover_collapse: bool,
    hover_mini: bool,
) -> (i32, i32, Vec<u32>) {
    let (cw, ch) = layered_pill_canvas_size_ex(minimized, control_active);
    let mut buf = vec![0u32; (cw * ch) as usize];
    let pad = PILL_SHADOW_PAD as f32;
    let (core_w, core_h, radius) = if minimized {
        (PILL_MINI_CORE_W as f32, PILL_MINI_CORE_H as f32, 21.0)
    } else if control_active {
        (PILL_CTRL_CORE_W as f32, PILL_CTRL_CORE_H as f32, 23.0)
    } else {
        (PILL_EXP_CORE_W as f32, PILL_EXP_CORE_H as f32, 22.0)
    };
    let cx = pad + core_w * 0.5;
    let cy = pad + core_h * 0.5;
    let hw = core_w * 0.5;
    let hh = core_h * 0.5;

    let (bg_r, bg_g, bg_b, bg_a) = if dark_mode {
        (24u8, 24u8, 27u8, 0.94_f32)
    } else {
        (255u8, 255u8, 255u8, 0.96_f32)
    };
    let (bd_r, bd_g, bd_b, bd_a) = if control_active {
        (245u8, 158u8, 11u8, if dark_mode { 0.85 } else { 0.78 })
    } else if dark_mode {
        (255u8, 255u8, 255u8, if hover_mini { 0.34 } else { 0.18 })
    } else {
        (15u8, 23u8, 42u8, if hover_mini { 0.24 } else { 0.12 })
    };
    let (fg_r, fg_g, fg_b) = if dark_mode {
        (244u8, 244u8, 245u8)
    } else {
        (24u8, 24u8, 27u8)
    };
    let (accent_r, accent_g, accent_b) = if control_active {
        (245u8, 158u8, 11u8)
    } else {
        (239u8, 68u8, 68u8)
    };

    let (rl, rt, rr_btn, rb_btn) = layered_pill_revoke_rect();
    let rcx = (rl + rr_btn) as f32 * 0.5;
    let rcy = (rt + rb_btn) as f32 * 0.5;
    let rhw = (rr_btn - rl) as f32 * 0.5;
    let rhh = (rb_btn - rt) as f32 * 0.5;

    let (sl, st, sr, sb) = layered_pill_stop_rect_ex(control_active);
    let scx = (sl + sr) as f32 * 0.5;
    let scy = (st + sb) as f32 * 0.5;
    let shw = (sr - sl) as f32 * 0.5;
    let shh = (sb - st) as f32 * 0.5;

    let (cl, ct, cr, cb) = layered_pill_collapse_rect_ex(control_active);
    let ccx = (cl + cr) as f32 * 0.5;
    let ccy = (ct + cb) as f32 * 0.5;

    for y in 0..ch {
        let py = y as f32 + 0.5;
        let row = (y * cw) as usize;
        for x in 0..cw {
            let px = x as f32 + 0.5;
            let dst = &mut buf[row + x as usize];

            // Sombra suave desplazada 2px hacia abajo.
            let ds = sdf_round_box(px, py - 2.0, cx, cy, hw, hh, radius);
            if ds > -1.0 && ds < 9.0 {
                let sh_t = (1.0 - (ds + 0.5) / 9.0).clamp(0.0, 1.0);
                let sh_a = sh_t * sh_t * if dark_mode { 0.42 } else { 0.22 };
                blend_premul(dst, 0, 0, 0, sh_a);
            }

            // Superficie principal redondeada con antialias analítico.
            let d = sdf_round_box(px, py, cx, cy, hw, hh, radius);
            let fill_c = cov_aa(d);
            if fill_c > 0.0 {
                blend_premul(dst, bg_r, bg_g, bg_b, fill_c * bg_a);
                let border_band = (if control_active {
                    1.5 - (d + 0.75).abs()
                } else {
                    1.0 - (d + 0.5).abs()
                })
                .clamp(0.0, 1.0)
                    * fill_c;
                if border_band > 0.0 {
                    blend_premul(dst, bd_r, bd_g, bd_b, border_band * bd_a);
                }
            }

            if minimized {
                // Ojo estilizado centrado + punto vivo (ámbar si hay control activo, rojo si solo ver).
                let ex = px - cx;
                let ey = py - (cy + 0.5);
                let eye_top = ((ex / 10.5).powi(2) + ((ey + 4.8) / 7.2).powi(2)).sqrt() - 1.0;
                let eye_bot = ((ex / 10.5).powi(2) + ((ey - 4.8) / 7.2).powi(2)).sqrt() - 1.0;
                let eye_edge = eye_top.abs().min(eye_bot.abs()) * 7.8;
                if ex.abs() <= 10.8 && ey.abs() <= 6.8 {
                    let stroke = cov_aa(eye_edge - 0.85);
                    if stroke > 0.0 {
                        blend_premul(dst, fg_r, fg_g, fg_b, stroke * 0.92);
                    }
                }
                let pupil_d = (ex * ex + ey * ey).sqrt() - 3.0;
                blend_premul(dst, accent_r, accent_g, accent_b, cov_aa(pupil_d));
                let dot_dx = px - (cx + 12.0);
                let dot_dy = py - (cy - 11.5);
                let ring_d = (dot_dx * dot_dx + dot_dy * dot_dy).sqrt() - 5.2;
                blend_premul(dst, bg_r, bg_g, bg_b, cov_aa(ring_d));
                let dot_d = (dot_dx * dot_dx + dot_dy * dot_dy).sqrt() - 3.8;
                blend_premul(dst, accent_r, accent_g, accent_b, cov_aa(dot_d));
            } else {
                // Punto vivo con halo sutil (ámbar si controlando, rojo si solo viendo).
                let dx = px - (pad + 18.0);
                let dy = py - cy;
                let halo_d = (dx * dx + dy * dy).sqrt() - 7.5;
                blend_premul(dst, accent_r, accent_g, accent_b, cov_aa(halo_d) * 0.24);
                let dot_d = (dx * dx + dy * dy).sqrt() - 4.0;
                blend_premul(dst, accent_r, accent_g, accent_b, cov_aa(dot_d));

                if control_active {
                    // Botón ámbar «Detener control».
                    let rd = sdf_round_box(px, py, rcx, rcy, rhw, rhh, 13.0);
                    let rcov = cov_aa(rd);
                    if rcov > 0.0 {
                        let (rr, rg, rb) = if hover_revoke {
                            (180u8, 83u8, 9u8)
                        } else {
                            (217u8, 119u8, 6u8)
                        };
                        blend_premul(dst, rr, rg, rb, rcov);
                    }
                }

                // Botón rojo «Desconectar».
                let sd = sdf_round_box(px, py, scx, scy, shw, shh, 13.0);
                let scov = cov_aa(sd);
                if scov > 0.0 {
                    let (rr, rg, rb) = if hover_stop {
                        (185u8, 28u8, 28u8)
                    } else {
                        (220u8, 38u8, 38u8)
                    };
                    blend_premul(dst, rr, rg, rb, scov);
                }

                // Botón circular contraer («—»).
                let cdx = px - ccx;
                let cdy = py - ccy;
                let cd = (cdx * cdx + cdy * cdy).sqrt() - 12.0;
                if hover_collapse {
                    let alpha = if dark_mode { 0.16 } else { 0.08 };
                    blend_premul(dst, fg_r, fg_g, fg_b, cov_aa(cd) * alpha);
                }
                let seg = sdf_segment(px, py, ccx - 4.5, ccy, ccx + 4.5, ccy) - 0.9;
                blend_premul(dst, fg_r, fg_g, fg_b, cov_aa(seg) * 0.85);
            }
        }
    }
    (cw, ch, buf)
}

pub fn resolve_profile_paths(force_portable: bool, profile: &str) -> Result<ProfilePaths> {
    let exe_path = env::current_exe().context("No se pudo obtener la ruta del ejecutable")?;
    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| anyhow!("El ejecutable no tiene directorio padre"))?;

    let portable_flag_exists = exe_dir.join("portable.flag").exists();
    let is_portable = force_portable || portable_flag_exists;

    let (mode, base_dir) = if is_portable {
        (StorageMode::Portable, exe_dir.join("data"))
    } else {
        let app_data = env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| exe_dir.join("data"));
        (StorageMode::Installed, app_data.join("LanEco"))
    };

    let safe_profile = sanitize_profile_name(profile);
    let profile_dir = base_dir.join("profiles").join(&safe_profile);
    let config_path = profile_dir.join("config.toml");
    let logs_dir = profile_dir.join("logs");
    let downloads_dir = profile_dir.join("downloads");

    fs::create_dir_all(&profile_dir)?;
    fs::create_dir_all(&logs_dir)?;
    fs::create_dir_all(&downloads_dir)?;
    restrict_profile_dir_acl(&profile_dir);

    Ok(ProfilePaths {
        mode,
        profile_name: safe_profile,
        profile_dir,
        config_path,
        logs_dir,
        downloads_dir,
    })
}

#[derive(Debug, Clone)]
pub struct ClipboardImageRgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

const MAX_LOCAL_CLIPBOARD_IMAGE_DIM: u32 = 8192;
const MAX_LOCAL_CLIPBOARD_RGBA_BYTES: usize = 64 * 1024 * 1024;

pub fn read_clipboard_image_rgba() -> Result<ClipboardImageRgba> {
    let mut clipboard =
        arboard::Clipboard::new().context("No se pudo acceder al portapapeles de Windows")?;
    let img = clipboard
        .get_image()
        .context("No hay ninguna captura/imagen en el portapapeles")?;
    let w = u32::try_from(img.width).unwrap_or(0);
    let h = u32::try_from(img.height).unwrap_or(0);
    let expected = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
        .unwrap_or(0);
    if w == 0
        || h == 0
        || w > MAX_LOCAL_CLIPBOARD_IMAGE_DIM
        || h > MAX_LOCAL_CLIPBOARD_IMAGE_DIM
        || expected == 0
        || expected > MAX_LOCAL_CLIPBOARD_RGBA_BYTES
        || img.bytes.len() < expected
    {
        return Err(anyhow!(
            "Imagen del portapapeles con dimensiones inválidas ({}x{})",
            img.width,
            img.height
        ));
    }
    Ok(ClipboardImageRgba {
        width: w,
        height: h,
        rgba: img.bytes[..expected].to_vec(),
    })
}

pub fn copy_image_to_clipboard(width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| anyhow!("Dimensiones inválidas para copiar imagen"))?;
    if width == 0
        || height == 0
        || width > MAX_LOCAL_CLIPBOARD_IMAGE_DIM
        || height > MAX_LOCAL_CLIPBOARD_IMAGE_DIM
        || rgba.len() != expected
    {
        return Err(anyhow!("Búfer RGBA inválido al escribir en portapapeles"));
    }
    let mut clipboard =
        arboard::Clipboard::new().context("No se pudo acceder al portapapeles de Windows")?;
    clipboard
        .set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: std::borrow::Cow::Borrowed(rgba),
        })
        .context("No se pudo copiar imagen al portapapeles")
}

pub fn clipboard_has_image() -> bool {
    read_clipboard_image_rgba().is_ok() || win32_impl::read_clipboard_png_raw().is_some()
}

pub fn save_clipboard_image_to_temp(profile_dir: &Path) -> Result<PathBuf> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    if let Ok(img) = read_clipboard_image_rgba() {
        let w = img.width;
        let h = img.height;
        let row_bytes = (w * 3).div_ceil(4) * 4;
        let pixel_data_size = row_bytes
            .checked_mul(h)
            .ok_or_else(|| anyhow!("Tamaño de imagen excede límite BMP"))?;
        let file_size = 54u32
            .checked_add(pixel_data_size)
            .ok_or_else(|| anyhow!("Archivo BMP excede límite de 32 bits"))?;

        let mut bmp = Vec::with_capacity(file_size as usize);
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&file_size.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&54u32.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&(w as i32).to_le_bytes());
        bmp.extend_from_slice(&(h as i32).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&24u16.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&pixel_data_size.to_le_bytes());
        bmp.extend_from_slice(&2835i32.to_le_bytes());
        bmp.extend_from_slice(&2835i32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());

        let src = img.rgba.as_slice();
        let pad = (row_bytes - w * 3) as usize;
        for y in (0..h as usize).rev() {
            for x in 0..w as usize {
                let idx = (y * (w as usize) + x) * 4;
                let r = src.get(idx).copied().unwrap_or(0);
                let g = src.get(idx + 1).copied().unwrap_or(0);
                let b = src.get(idx + 2).copied().unwrap_or(0);
                bmp.extend_from_slice(&[b, g, r]);
            }
            bmp.resize(bmp.len() + pad, 0);
        }

        let out_path = profile_dir.join(format!("captura_{ts}.bmp"));
        fs::write(&out_path, bmp)?;
        return Ok(out_path);
    }

    if let Some(png_bytes) = win32_impl::read_clipboard_png_raw() {
        let out_path = profile_dir.join(format!("captura_{ts}.png"));
        fs::write(&out_path, png_bytes)?;
        return Ok(out_path);
    }

    Err(anyhow!(
        "No hay ninguna imagen (CF_DIB/CF_BITMAP/PNG) en el portapapeles"
    ))
}

pub fn copy_text_to_clipboard(text: &str) -> Result<()> {
    let mut clipboard =
        arboard::Clipboard::new().context("No se pudo acceder al portapapeles de Windows")?;
    clipboard
        .set_text(text.to_string())
        .context("No se pudo copiar texto al portapapeles")
}

pub fn read_clipboard_text() -> Result<String> {
    let mut clipboard =
        arboard::Clipboard::new().context("No se pudo acceder al portapapeles de Windows")?;
    clipboard
        .get_text()
        .context("No hay texto disponible en el portapapeles")
}

#[derive(Debug, Clone)]
pub enum WinSystemEvent {
    HotkeyToggleWindow,
    RemoteStopHotkey,
    RemoteControlBrakeHotkey,
    PowerResumed,
    FilesDropped(Vec<PathBuf>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackdropReport {
    pub requested_material: u8,
    pub effective_material: u8,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowPlacementSnapshot {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
    pub is_normal_rect: bool,
}

pub const DEFAULT_ACCENT_RGB: (u8, u8, u8) = (0x00, 0x78, 0xD4);

/// Convierte DWORD `0xAABBGGRR` de `HKCU\Software\Microsoft\Windows\DWM\AccentColor` a `(R, G, B)`.
pub fn parse_dwm_abgr_to_rgb(dword: u32) -> (u8, u8, u8) {
    let r = (dword & 0xFF) as u8;
    let g = ((dword >> 8) & 0xFF) as u8;
    let b = ((dword >> 16) & 0xFF) as u8;
    (r, g, b)
}

/// Convierte DWORD `0xAARRGGBB` de `ColorizationColor` a `(R, G, B)`.
pub fn parse_dwm_colorization_to_rgb(dword: u32) -> (u8, u8, u8) {
    let r = ((dword >> 16) & 0xFF) as u8;
    let g = ((dword >> 8) & 0xFF) as u8;
    let b = (dword & 0xFF) as u8;
    (r, g, b)
}

/// Detecta si la configuración regional de Windows usa reloj de 24 h (`true`) o 12 h (`false`).
pub fn parse_windows_is_24h(i_time: Option<&str>, s_time_format: Option<&str>) -> Option<bool> {
    if let Some(fmt) = s_time_format {
        let trimmed = fmt.trim();
        if !trimmed.is_empty() {
            if trimmed.contains('H') {
                return Some(true);
            }
            if trimmed.contains('h') {
                return Some(false);
            }
        }
    }
    match i_time.map(str::trim) {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

/// Algoritmo de Howard Hinnant para convertir fecha gregoriana a días desde época Unix.
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Especificación validada de atajo de teclado (sin fallback silencioso).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u32,
}

/// Convierte un token de tecla (F1-F24, teclas nombradas, dígitos/letras ASCII) a código VK Win32.
pub fn vk_from_token(token: &str) -> Option<u32> {
    let t = token.trim().to_ascii_uppercase();
    if t.is_empty() {
        return None;
    }
    match t.as_str() {
        "SPACE" | "ESPACIO" | "SPACEBAR" => Some(0x20),
        "ENTER" | "RETURN" | "INTRO" => Some(0x0D),
        "TAB" => Some(0x09),
        "ESC" | "ESCAPE" => Some(0x1B),
        "BACKSPACE" | "RETROCESO" => Some(0x08),
        "DELETE" | "DEL" | "SUPR" | "SUPRIMIR" => Some(0x2E),
        "INSERT" | "INS" => Some(0x2D),
        "HOME" | "INICIO" => Some(0x24),
        "END" | "FIN" => Some(0x23),
        "PAGEUP" | "PGUP" | "REPAG" => Some(0x21),
        "PAGEDOWN" | "PGDN" | "AVPAG" => Some(0x22),
        "UP" | "ARRIBA" => Some(0x26),
        "DOWN" | "ABAJO" => Some(0x28),
        "LEFT" | "IZQUIERDA" => Some(0x25),
        "RIGHT" | "DERECHA" => Some(0x27),
        "PAUSE" | "PAUSA" => Some(0x13),
        "CAPSLOCK" | "BLOQMAYUS" => Some(0x14),
        "NUMLOCK" | "BLOQNUM" => Some(0x90),
        "SCROLLLOCK" | "BLOQDESPL" => Some(0x91),
        "PRINTSCREEN" | "PRTSC" | "IMPPNT" => Some(0x2C),
        s if s.starts_with("NUMPAD") && s.len() == 7 => {
            let d = s.as_bytes()[6];
            if d.is_ascii_digit() {
                Some(0x60 + u32::from(d - b'0'))
            } else {
                None
            }
        }
        s if s.starts_with('F') && s.len() >= 2 && s.len() <= 3 => {
            if let Ok(n) = s[1..].parse::<u32>()
                && (1..=24).contains(&n)
            {
                Some(0x70 + n - 1)
            } else {
                None
            }
        }
        single if single.len() == 1 => {
            let b = single.as_bytes()[0];
            if b.is_ascii_alphanumeric() {
                Some(u32::from(b))
            } else {
                match b {
                    b';' | b':' => Some(0xBA),
                    b'=' | b'+' => Some(0xBB),
                    b',' | b'<' => Some(0xBC),
                    b'-' | b'_' => Some(0xBD),
                    b'.' | b'>' => Some(0xBE),
                    b'/' | b'?' => Some(0xBF),
                    b'`' | b'~' => Some(0xC0),
                    b'[' | b'{' => Some(0xDB),
                    b'\\' | b'|' => Some(0xDC),
                    b']' | b'}' => Some(0xDD),
                    b'\'' | b'"' => Some(0xDE),
                    _ => None,
                }
            }
        }
        _ => None,
    }
}

/// Parsea y valida una combinación como `Ctrl+Alt+L` o `F9`. Nunca hace fallback silencioso.
pub fn parse_hotkey_spec(spec: &str) -> std::result::Result<ParsedHotkey, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("El atajo de teclado no puede estar vacío.".to_string());
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut win = false;
    let mut main_vk: Option<u32> = None;

    for raw_token in trimmed.split('+') {
        let token = raw_token.trim().to_ascii_uppercase();
        if token.is_empty() {
            return Err(format!("Combinación de atajo inválida: '{trimmed}'"));
        }
        match token.as_str() {
            "CTRL" | "CONTROL" => ctrl = true,
            "ALT" => alt = true,
            "SHIFT" | "MAYUS" => shift = true,
            "WIN" | "SUPER" | "META" => win = true,
            other => {
                if main_vk.is_some() {
                    return Err(format!(
                        "Solo se permite una tecla principal en el atajo '{trimmed}'."
                    ));
                }
                let code = vk_from_token(other)
                    .ok_or_else(|| format!("Tecla no reconocida '{other}' en '{trimmed}'."))?;
                main_vk = Some(code);
            }
        }
    }

    let vk = main_vk.ok_or_else(|| {
        format!("El atajo '{trimmed}' necesita una tecla principal (p. ej. F9, L o Space).")
    })?;
    Ok(ParsedHotkey {
        ctrl,
        alt,
        shift,
        win,
        vk,
    })
}

#[cfg(windows)]
mod win32_impl {
    use super::{BackdropReport, WinSystemEvent, WindowPlacementSnapshot};
    use crate::core::config::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, MonitorRect};
    use anyhow::{Context, Result, anyhow};
    use std::fs;
    use std::mem::size_of;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::{Mutex, OnceLock};
    use tauri_winrt_notification::Toast;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, HMODULE, HWND,
        LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::{
        CreateRoundRectRgn, DeleteObject, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
        MONITORINFO, SetWindowRgn,
    };
    use windows::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_SZ, REG_VALUE_TYPE,
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::Win32::System::SystemInformation::{
        GetLocalTime, GetTickCount, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, OpenProcessToken};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetLastInputInfo, HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD,
        KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, LASTINPUTINFO, MOD_ALT, MOD_CONTROL,
        MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, SendInput, UnregisterHotKey, VIRTUAL_KEY,
        VK_CONTROL, VK_LWIN, VK_MENU, VK_OEM_PERIOD, VK_RWIN, VK_SHIFT,
    };
    use windows::Win32::UI::Shell::{
        DragAcceptFiles, DragFinish, DragQueryFileW, HDROP,
        SetCurrentProcessExplicitAppUserModelID, ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, CreateWindowExW, DefWindowProcW, DispatchMessageW, FLASHW_TIMERNOFG,
        FLASHW_TRAY, FLASHWINFO, FindWindowW, FlashWindowEx, GWL_EXSTYLE, GWL_STYLE, GWLP_WNDPROC,
        GetCursorPos, GetForegroundWindow, GetMessageW, GetSystemMetrics, GetWindowLongPtrW,
        GetWindowRect, HWND_TOPMOST, IsIconic, IsZoomed, LoadIconW, MB_ICONERROR, MB_OK,
        MINMAXINFO, MSG, MessageBoxW, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PostMessageW,
        RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN, SM_REMOTESESSION, SPI_GETCLIENTAREAANIMATION,
        SW_HIDE, SW_MAXIMIZE, SW_RESTORE, SW_SHOWNORMAL, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOSIZE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_ACTION,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage, WM_APP, WM_DROPFILES,
        WM_GETMINMAXINFO, WM_HOTKEY, WM_POWERBROADCAST, WM_SETICON, WNDCLASSEXW, WNDPROC,
        WS_CAPTION, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_OVERLAPPEDWINDOW,
    };
    use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, s, w};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const FIREWALL_RULE_NAME: &str = "LanEco P2P";
    const LANECO_AUMID: &str = "LanEco.Desktop";
    const TOAST_ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

    static AUMID_SET: OnceLock<()> = OnceLock::new();
    static WIN_EVENT_TX: OnceLock<Sender<WinSystemEvent>> = OnceLock::new();
    static PREV_MAIN_WNDPROC: AtomicIsize = AtomicIsize::new(0);
    static HIDDEN_EVENT_HWND: AtomicIsize = AtomicIsize::new(0);
    static LAST_APPLIED_DWM: Mutex<Option<(isize, u8, bool, BackdropReport)>> = Mutex::new(None);
    const HOTKEY_ID_REMOTE_STOP: i32 = 2;
    const HOTKEY_ID_REMOTE_CONTROL_BRAKE: i32 = 3;
    const WM_LANECO_REMOTE_HOTKEY: u32 = WM_APP + 1;
    const WM_LANECO_CONTROL_HOTKEY: u32 = WM_APP + 2;
    const VK_END_CODE: u32 = 0x23;
    const VK_L_CODE: u32 = 0x4C;

    pub struct SingleInstanceGuard {
        handle: HANDLE,
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.handle.is_invalid() {
                // SAFETY: Handle válido obtenido desde CreateMutexW.
                let _ = unsafe { CloseHandle(self.handle) };
            }
        }
    }

    pub fn attach_or_alloc_console() {
        // SAFETY: AttachConsole / AllocConsole no reciben punteros externos.
        unsafe {
            if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
                let _ = AllocConsole();
            }
        }
    }

    pub fn try_acquire_profile_mutex(profile: &str) -> Result<Option<SingleInstanceGuard>> {
        let mutex_name = format!("Local\\LanEco_{profile}");
        let wide_name = HSTRING::from(&mutex_name);

        // SAFETY: wide_name permanece vivo durante CreateMutexW.
        let handle = unsafe { CreateMutexW(None, false, &wide_name) }
            .with_context(|| format!("No se pudo crear el Mutex de perfil {mutex_name}"))?;

        // SAFETY: Lectura inmediata tras CreateMutexW en el mismo hilo.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            let _ = unsafe { CloseHandle(handle) };
            return Ok(None);
        }

        Ok(Some(SingleInstanceGuard { handle }))
    }

    pub fn idle_seconds() -> u64 {
        let mut lii = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: Estructura correctamente inicializada con cbSize.
        let ok = unsafe { GetLastInputInfo(&mut lii) };
        if !ok.as_bool() {
            return 0;
        }
        // SAFETY: GetTickCount usa aritmética modular a 49.7 días.
        let now = unsafe { GetTickCount() };
        u64::from(now.wrapping_sub(lii.dwTime) / 1000)
    }

    pub fn is_windows_dark_mode() -> bool {
        let subkey = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let mut hkey = HKEY::default();
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, Some(0), KEY_READ, &mut hkey) };
        if status != ERROR_SUCCESS {
            return false;
        }
        let mut value_type = REG_VALUE_TYPE::default();
        let mut data: u32 = 1;
        let mut data_len = size_of::<u32>() as u32;
        let query_res = unsafe {
            RegQueryValueExW(
                hkey,
                w!("AppsUseLightTheme"),
                None,
                Some(&mut value_type),
                Some((&mut data as *mut u32).cast::<u8>()),
                Some(&mut data_len),
            )
        };
        let _ = unsafe { RegCloseKey(hkey) };
        query_res == ERROR_SUCCESS && value_type == REG_DWORD && data_len == 4 && data == 0
    }

    pub fn windows_accent_color_rgb() -> (u8, u8, u8) {
        let subkey = w!("Software\\Microsoft\\Windows\\DWM");
        let mut hkey = HKEY::default();
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, Some(0), KEY_READ, &mut hkey) };
        if status != ERROR_SUCCESS {
            return super::DEFAULT_ACCENT_RGB;
        }
        let read_dword = |name: PCWSTR| -> Option<u32> {
            let mut value_type = REG_VALUE_TYPE::default();
            let mut data: u32 = 0;
            let mut data_len = size_of::<u32>() as u32;
            let res = unsafe {
                RegQueryValueExW(
                    hkey,
                    name,
                    None,
                    Some(&mut value_type),
                    Some((&mut data as *mut u32).cast::<u8>()),
                    Some(&mut data_len),
                )
            };
            if res == ERROR_SUCCESS && value_type == REG_DWORD && data_len == 4 {
                Some(data)
            } else {
                None
            }
        };
        let accent = read_dword(w!("AccentColor"))
            .filter(|v| (*v & 0x00FF_FFFF) != 0)
            .map(super::parse_dwm_abgr_to_rgb)
            .or_else(|| {
                read_dword(w!("ColorizationColor"))
                    .filter(|v| (*v & 0x00FF_FFFF) != 0)
                    .map(super::parse_dwm_colorization_to_rgb)
            })
            .unwrap_or(super::DEFAULT_ACCENT_RGB);
        let _ = unsafe { RegCloseKey(hkey) };
        accent
    }

    fn read_hkcu_sz(subkey: PCWSTR, name: PCWSTR) -> Option<String> {
        let mut hkey = HKEY::default();
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, Some(0), KEY_READ, &mut hkey) };
        if status != ERROR_SUCCESS {
            return None;
        }
        let mut value_type = REG_VALUE_TYPE::default();
        let mut buf = [0u16; 64];
        let mut data_len = (buf.len() * size_of::<u16>()) as u32;
        let res = unsafe {
            RegQueryValueExW(
                hkey,
                name,
                None,
                Some(&mut value_type),
                Some(buf.as_mut_ptr().cast::<u8>()),
                Some(&mut data_len),
            )
        };
        let _ = unsafe { RegCloseKey(hkey) };
        if res == ERROR_SUCCESS && value_type == REG_SZ && data_len >= 2 {
            let u16_len = (data_len as usize / 2).min(buf.len());
            let end = buf[..u16_len]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(u16_len);
            Some(String::from_utf16_lossy(&buf[..end]))
        } else {
            None
        }
    }

    pub fn is_windows_24h_time() -> bool {
        let subkey = w!("Control Panel\\International");
        let s_fmt = read_hkcu_sz(subkey, w!("sTimeFormat"));
        let i_time = read_hkcu_sz(subkey, w!("iTime"));
        super::parse_windows_is_24h(i_time.as_deref(), s_fmt.as_deref()).unwrap_or(true)
    }

    pub fn local_utc_offset_secs() -> i64 {
        let st = unsafe { GetLocalTime() };
        let days = super::days_from_civil(
            i64::from(st.wYear),
            u32::from(st.wMonth),
            u32::from(st.wDay),
        );
        let local_secs = days * 86_400
            + i64::from(st.wHour) * 3_600
            + i64::from(st.wMinute) * 60
            + i64::from(st.wSecond);
        let utc_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(local_secs);
        let raw_diff = local_secs - utc_secs;
        let rounded_min = ((raw_diff as f64) / 60.0).round() as i64;
        (rounded_min * 60).clamp(-14 * 3_600, 14 * 3_600)
    }

    pub fn is_windows_reduced_motion() -> bool {
        let mut client_anim_enabled: i32 = 1;
        // SAFETY: Puntero válido a BOOL (i32) inicializado para consultar
        // SPI_GETCLIENTAREAANIMATION.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut client_anim_enabled as *mut i32).cast()),
                Default::default(),
            )
        };
        ok.is_ok() && client_anim_enabled == 0
    }

    pub fn set_windows_startup(enabled: bool, profile: &str, start_minimized: bool) -> Result<()> {
        let subkey = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let value_name = HSTRING::from(if profile == "default" {
            "LanEco".to_string()
        } else {
            format!("LanEco_{profile}")
        });

        let mut hkey = HKEY::default();
        // SAFETY: HKEY_CURRENT_USER válido y escritura sobre subclave Run del usuario actual.
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, Some(0), KEY_SET_VALUE, &mut hkey) };
        if status != ERROR_SUCCESS {
            return Err(anyhow!(
                "Error al registrar inicio en Windows: {:?}",
                status
            ));
        }

        let res = if enabled {
            let exe = std::env::current_exe()?;
            let mut cmd = format!("\"{}\"", exe.display());
            if profile != "default" {
                cmd.push_str(&format!(" --profile {profile}"));
            }
            if start_minimized {
                cmd.push_str(" --minimized");
            }
            let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: Slice de bytes alineado al tamaño exacto de la cadena UTF-16
            // terminada en nulo.
            let byte_slice =
                unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };
            let err =
                unsafe { RegSetValueExW(hkey, &value_name, Some(0), REG_SZ, Some(byte_slice)) };
            if err == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(anyhow!(
                    "Error escribiendo valor Run en registro: {:?}",
                    err
                ))
            }
        } else {
            // SAFETY: Elimina la entrada si existe.
            let _ = unsafe { RegDeleteValueW(hkey, &value_name) };
            Ok(())
        };

        let _ = unsafe { RegCloseKey(hkey) };
        res
    }

    pub fn set_explorer_context_menu(enabled: bool, profile: &str, portable: bool) -> Result<()> {
        let keys = super::explorer_registry_subkeys();
        if !enabled {
            for key in keys {
                let _ = Command::new("reg")
                    .args(["delete", key, "/f"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
            return Ok(());
        }
        let exe = std::env::current_exe().context("No se pudo localizar el ejecutable")?;
        let exe_clean = clean_win_path(&exe);
        let icon_val = format!("\"{exe_clean}\",0");
        let cmd_val = super::build_explorer_send_command(&exe, profile, portable);
        for key in keys {
            let cmd_key = format!("{key}\\command");
            let reg_cmds: [&[&str]; 4] = [
                &[
                    "add",
                    key,
                    "/ve",
                    "/t",
                    "REG_SZ",
                    "/d",
                    "Enviar con LanEco",
                    "/f",
                ],
                &[
                    "add",
                    key,
                    "/v",
                    "Icon",
                    "/t",
                    "REG_SZ",
                    "/d",
                    icon_val.as_str(),
                    "/f",
                ],
                &[
                    "add",
                    key,
                    "/v",
                    "MultiSelectModel",
                    "/t",
                    "REG_SZ",
                    "/d",
                    "Player",
                    "/f",
                ],
                &[
                    "add",
                    cmd_key.as_str(),
                    "/ve",
                    "/t",
                    "REG_SZ",
                    "/d",
                    cmd_val.as_str(),
                    "/f",
                ],
            ];
            for args in reg_cmds {
                let out = Command::new("reg")
                    .args(args)
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .context("No se pudo ejecutar reg.exe para el menú contextual")?;
                if !out.status.success() {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    return Err(anyhow!(
                        "Error registrando menú contextual en {key}: {stderr}"
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn is_firewall_rule_present() -> bool {
        let output = Command::new("netsh")
            .args([
                "advfirewall",
                "firewall",
                "show",
                "rule",
                &format!("name={FIREWALL_RULE_NAME}"),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        match output {
            Ok(out) => out.status.success(),
            Err(_) => true,
        }
    }

    pub fn request_firewall_rule_uac() -> Result<()> {
        let exe = std::env::current_exe()?;
        let params = format!(
            "advfirewall firewall add rule name=\"{FIREWALL_RULE_NAME}\" dir=in action=allow program=\"{}\" enable=yes profile=private,domain",
            exe.display()
        );
        let params_w = HSTRING::from(&params);

        // SAFETY: ShellExecuteW invoca elevación UAC estándar de Windows.
        let hinst =
            unsafe { ShellExecuteW(None, w!("runas"), w!("netsh.exe"), &params_w, None, SW_HIDE) };

        if (hinst.0 as isize) <= 32 {
            return Err(anyhow!(
                "El usuario canceló o falló la elevación UAC del Firewall"
            ));
        }
        Ok(())
    }

    pub fn is_current_process_elevated() -> bool {
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut info = TOKEN_ELEVATION::default();
            let mut ret_len = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                Some(&mut info as *mut _ as *mut std::ffi::c_void),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut ret_len,
            );
            let _ = CloseHandle(token);
            ok.is_ok() && info.TokenIsElevated != 0
        }
    }

    pub fn relaunch_self_as_admin(profile_name: &str, portable: bool) -> Result<()> {
        let exe = std::env::current_exe()?;
        let exe_str = exe.to_string_lossy();
        let exe_clean = exe_str.strip_prefix(r"\\?\").unwrap_or(&exe_str);
        let exe_w = HSTRING::from(exe_clean);
        let prof = super::sanitize_profile_name(profile_name);
        let mut params = format!("--profile \"{prof}\"");
        if portable {
            params.push_str(" --portable");
        }
        let params_w = HSTRING::from(&params);
        // SAFETY: ShellExecuteW lanza una nueva instancia elevada bajo UAC.
        let hinst =
            unsafe { ShellExecuteW(None, w!("runas"), &exe_w, &params_w, None, SW_SHOWNORMAL) };
        if (hinst.0 as isize) <= 32 {
            return Err(anyhow!(
                "No se completó el relanzamiento como administrador (UAC cancelado o bloqueado)."
            ));
        }
        Ok(())
    }

    fn ensure_toast_icon_file() -> Option<PathBuf> {
        let base_dir = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("LanEco"))
            .unwrap_or_else(std::env::temp_dir);
        let _ = std::fs::create_dir_all(&base_dir);
        let icon_path = base_dir.join("laneco-toast-icon.png");
        let needs_write = std::fs::metadata(&icon_path)
            .map(|m| m.len() as usize != TOAST_ICON_PNG.len())
            .unwrap_or(true);
        if needs_write {
            std::fs::write(&icon_path, TOAST_ICON_PNG).ok()?;
        }
        Some(icon_path)
    }

    pub fn register_windows_toast_identity(_app_name: &str) {
        AUMID_SET.get_or_init(|| {
            // SAFETY: Literal UTF-16 constante y válido para el AppUserModelId del proceso.
            unsafe {
                let _ = SetCurrentProcessExplicitAppUserModelID(w!("LanEco.Desktop"));
            }
        });

        let display_name = "LanEco";

        let key = format!("HKCU\\Software\\Classes\\AppUserModelId\\{LANECO_AUMID}");
        let _ = Command::new("reg")
            .args([
                "add",
                &key,
                "/v",
                "DisplayName",
                "/t",
                "REG_SZ",
                "/d",
                display_name,
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        let _ = Command::new("reg")
            .args([
                "add",
                &key,
                "/v",
                "IconBackgroundColor",
                "/t",
                "REG_SZ",
                "/d",
                "FF0E7490",
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        let _ = Command::new("reg")
            .args([
                "add",
                &key,
                "/v",
                "ShowInSettings",
                "/t",
                "REG_DWORD",
                "/d",
                "1",
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        if let Some(icon_path) = ensure_toast_icon_file() {
            let icon_str = icon_path.to_string_lossy().to_string();
            let _ = Command::new("reg")
                .args([
                    "add", &key, "/v", "IconUri", "/t", "REG_SZ", "/d", &icon_str, "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
    }

    pub fn show_toast_notification(title: &str, body: &str) {
        let _ = Toast::new(LANECO_AUMID).title(title).text1(body).show();
    }

    pub fn flash_taskbar_by_title(window_title: &str) {
        let title_w = HSTRING::from(window_title);
        // SAFETY: Búsqueda de ventana top-level por título exacto.
        let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR::null(), &title_w) }) else {
            return;
        };
        if hwnd.0.is_null() {
            return;
        }
        let info = FLASHWINFO {
            cbSize: size_of::<FLASHWINFO>() as u32,
            hwnd,
            dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
            uCount: 3,
            dwTimeout: 0,
        };
        // SAFETY: FLASHWINFO válido con HWND no nulo.
        let _ = unsafe { FlashWindowEx(&info) };
    }

    pub fn shake_window_by_title(window_title: &str) {
        let title = window_title.to_string();
        let _ = std::thread::Builder::new()
            .name("laneco-shake".to_string())
            .spawn(move || {
                let title_w = HSTRING::from(&title);
                let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR::null(), &title_w) }) else {
                    return;
                };
                if hwnd.0.is_null() {
                    return;
                }
                let mut rect = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
                    return;
                }
                let base_x = rect.left;
                let base_y = rect.top;
                let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                for dx in [-8, 8, -6, 6, -3, 3, 0] {
                    let _ = unsafe { SetWindowPos(hwnd, None, base_x + dx, base_y, 0, 0, flags) };
                    std::thread::sleep(std::time::Duration::from_millis(32));
                }
            });
    }

    pub fn open_external_url(url: &str) -> Result<()> {
        let trimmed = url.trim();
        if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
            return Err(anyhow!("Solo se permiten enlaces http:// o https://"));
        }
        let url_w = HSTRING::from(trimmed);
        let hinst = unsafe { ShellExecuteW(None, w!("open"), &url_w, None, None, SW_SHOWNORMAL) };
        if (hinst.0 as isize) <= 32 {
            return Err(anyhow!("No se pudo abrir el enlace externo"));
        }
        Ok(())
    }

    fn clean_win_path(path: &std::path::Path) -> String {
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let raw = canon.to_string_lossy();
        raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string()
    }

    pub fn open_local_file(path: &std::path::Path) -> Result<()> {
        if !path.exists() {
            return Err(anyhow!("El archivo o carpeta local ya no existe"));
        }
        let clean = clean_win_path(path);
        let path_w = HSTRING::from(clean.as_str());
        let hinst = unsafe { ShellExecuteW(None, w!("open"), &path_w, None, None, SW_SHOWNORMAL) };
        if (hinst.0 as isize) <= 32 {
            return Err(anyhow!("No se pudo abrir el elemento local"));
        }
        Ok(())
    }

    pub fn reveal_in_explorer(path: &std::path::Path) -> Result<()> {
        let target = if path.exists() {
            path.to_path_buf()
        } else if let Some(parent) = path.parent().filter(|p| p.exists()) {
            parent.to_path_buf()
        } else {
            return Err(anyhow!("La ruta local ya no existe"));
        };
        let clean = clean_win_path(&target);
        let args_w = HSTRING::from(format!("/select,\"{clean}\""));
        let hinst = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("explorer.exe"),
                &args_w,
                None,
                SW_SHOWNORMAL,
            )
        };
        if (hinst.0 as isize) <= 32 {
            return Err(anyhow!("No se pudo abrir la ubicación en el Explorador"));
        }
        Ok(())
    }

    type GetDpiForWindowFn = unsafe extern "system" fn(HWND) -> u32;

    fn get_window_dpi(hwnd: HWND) -> u32 {
        static FN_CACHE: OnceLock<Option<GetDpiForWindowFn>> = OnceLock::new();
        let dpi_fn = FN_CACHE.get_or_init(|| unsafe {
            let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
            let proc_addr = GetProcAddress(user32, s!("GetDpiForWindow"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                GetDpiForWindowFn,
            >(proc_addr))
        });
        if let Some(f) = dpi_fn {
            let dpi = unsafe { f(hwnd) };
            if dpi > 0 {
                return dpi;
            }
        }
        96
    }

    unsafe extern "system" fn drag_drop_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_DROPFILES {
            let hdrop = HDROP(wparam.0 as *mut std::ffi::c_void);
            let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
            let mut paths = Vec::new();
            for i in 0..count {
                let len = unsafe { DragQueryFileW(hdrop, i, None) } as usize;
                if len > 0 {
                    let mut buf = vec![0u16; len + 1];
                    let written = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) } as usize;
                    let s = String::from_utf16_lossy(&buf[..written]);
                    if !s.is_empty() {
                        paths.push(PathBuf::from(s));
                    }
                }
            }
            unsafe { DragFinish(hdrop) };
            if !paths.is_empty()
                && let Some(tx) = WIN_EVENT_TX.get()
            {
                let _ = tx.send(WinSystemEvent::FilesDropped(paths));
            }
            return LRESULT(0);
        }

        let prev_raw = PREV_MAIN_WNDPROC.load(Ordering::SeqCst);
        let res = if prev_raw != 0 {
            let prev: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(prev_raw) };
            unsafe { CallWindowProcW(prev, hwnd, msg, wparam, lparam) }
        } else {
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        };

        if msg == WM_GETMINMAXINFO && lparam.0 != 0 {
            let dpi = get_window_dpi(hwnd);
            let min_w = ((u64::from(MIN_WINDOW_WIDTH) * u64::from(dpi)) / 96) as i32;
            let min_h = ((u64::from(MIN_WINDOW_HEIGHT) * u64::from(dpi)) / 96) as i32;
            // SAFETY: lparam en WM_GETMINMAXINFO apunta a una estructura MINMAXINFO
            // válida de Win32.
            let mmi = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
            mmi.ptMinTrackSize.x = mmi.ptMinTrackSize.x.max(min_w);
            mmi.ptMinTrackSize.y = mmi.ptMinTrackSize.y.max(min_h);
            return LRESULT(0);
        }

        res
    }

    pub fn enable_drag_drop_by_title(window_title: &str) {
        let title_w = HSTRING::from(window_title);
        let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR::null(), &title_w) }) else {
            return;
        };
        if hwnd.0.is_null() {
            return;
        }
        unsafe {
            DragAcceptFiles(hwnd, true);
            let new_proc = drag_drop_wnd_proc as *const () as isize;
            let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, new_proc);
            if prev != 0 && prev != new_proc {
                let _ =
                    PREV_MAIN_WNDPROC.compare_exchange(0, prev, Ordering::SeqCst, Ordering::SeqCst);
            }
        }
    }

    #[repr(C)]
    struct DwmMargins {
        cx_left_width: i32,
        cx_right_width: i32,
        cy_top_height: i32,
        cy_bottom_height: i32,
    }

    #[repr(C)]
    struct HighContrastW {
        cb_size: u32,
        dw_flags: u32,
        lpsz_default_scheme: *mut u16,
    }

    type DwmIsCompositionEnabledFn = unsafe extern "system" fn(*mut i32) -> i32;
    type DwmExtendFrameFn = unsafe extern "system" fn(HWND, *const DwmMargins) -> i32;
    type DwmSetAttrFn = unsafe extern "system" fn(HWND, u32, *const std::ffi::c_void, u32) -> i32;

    #[derive(Clone, Copy)]
    struct DwmBackdropApi {
        is_composition_enabled: Option<DwmIsCompositionEnabledFn>,
        extend_frame: Option<DwmExtendFrameFn>,
        set_attr: Option<DwmSetAttrFn>,
    }

    fn load_dwm_backdrop_api() -> &'static DwmBackdropApi {
        static API: OnceLock<DwmBackdropApi> = OnceLock::new();
        API.get_or_init(|| unsafe {
            let mut api = DwmBackdropApi {
                is_composition_enabled: None,
                extend_frame: None,
                set_attr: None,
            };
            if let Ok(dwm) = LoadLibraryW(w!("dwmapi.dll")) {
                if let Some(p) = GetProcAddress(dwm, s!("DwmIsCompositionEnabled")) {
                    api.is_composition_enabled = Some(std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        DwmIsCompositionEnabledFn,
                    >(p));
                }
                if let Some(p) = GetProcAddress(dwm, s!("DwmExtendFrameIntoClientArea")) {
                    api.extend_frame = Some(std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        DwmExtendFrameFn,
                    >(p));
                }
                if let Some(p) = GetProcAddress(dwm, s!("DwmSetWindowAttribute")) {
                    api.set_attr = Some(std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        DwmSetAttrFn,
                    >(p));
                }
            }
            api
        })
    }

    pub fn is_windows_transparency_enabled() -> bool {
        let subkey = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let mut hkey = HKEY::default();
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, Some(0), KEY_READ, &mut hkey) };
        if status != ERROR_SUCCESS {
            return true;
        }
        let mut value_type = REG_VALUE_TYPE::default();
        let mut data: u32 = 1;
        let mut data_len = size_of::<u32>() as u32;
        let query_res = unsafe {
            RegQueryValueExW(
                hkey,
                w!("EnableTransparency"),
                None,
                Some(&mut value_type),
                Some((&mut data as *mut u32).cast::<u8>()),
                Some(&mut data_len),
            )
        };
        let _ = unsafe { RegCloseKey(hkey) };
        if query_res == ERROR_SUCCESS && value_type == REG_DWORD && data_len == 4 {
            data != 0
        } else {
            true
        }
    }

    pub fn is_windows_high_contrast() -> bool {
        const SPI_GETHIGHCONTRAST: u32 = 0x0042;
        const HCF_HIGHCONTRASTON: u32 = 0x0001;
        let mut hc = HighContrastW {
            cb_size: size_of::<HighContrastW>() as u32,
            dw_flags: 0,
            lpsz_default_scheme: std::ptr::null_mut(),
        };
        let ok = unsafe {
            SystemParametersInfoW(
                SYSTEM_PARAMETERS_INFO_ACTION(SPI_GETHIGHCONTRAST),
                hc.cb_size,
                Some((&raw mut hc).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        ok.is_ok() && (hc.dw_flags & HCF_HIGHCONTRASTON) != 0
    }

    fn material_label(material: u8) -> &'static str {
        match material {
            1 => "Translúcido suave",
            2 => "Cristal esmerilado",
            3 => "Translúcido intenso",
            _ => "Sólido",
        }
    }

    /// Aplica el icono incrustado de LanEco (recurso ID 1) a la barra de título y barra de tareas.
    // MAKEINTRESOURCE(1) codifica el ID entero 1 en un PCWSTR; no es un puntero en memoria.
    #[allow(clippy::manual_dangling_ptr)]
    pub fn set_window_icon_by_title(window_title: &str) {
        let title_w = HSTRING::from(window_title);
        let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR::null(), &title_w) }) else {
            return;
        };
        if hwnd.0.is_null() {
            return;
        }
        unsafe {
            let Ok(hmod) = GetModuleHandleW(None) else {
                return;
            };
            // winresource incrusta assets/icon.ico bajo el ID de recurso 1 (MAKEINTRESOURCE(1)).
            let Ok(hicon) = LoadIconW(Some(hmod.into()), PCWSTR(1 as *const u16)) else {
                return;
            };
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(0)),
                Some(LPARAM(hicon.0 as isize)),
            );
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(1)),
                Some(LPARAM(hicon.0 as isize)),
            );
        }
    }

    pub fn get_cursor_screen_pos() -> Option<(i32, i32)> {
        let mut pt = POINT::default();
        unsafe {
            if GetCursorPos(&mut pt).is_ok() {
                Some((pt.x, pt.y))
            } else {
                None
            }
        }
    }

    pub fn get_raw_window_rect_by_title(window_title: &str) -> Option<(i32, i32, u32, u32)> {
        let title_w = HSTRING::from(window_title);
        let hwnd = unsafe { FindWindowW(PCWSTR::null(), &title_w) }.ok()?;
        if hwnd.0.is_null() {
            return None;
        }
        let mut rect = RECT::default();
        unsafe {
            if GetWindowRect(hwnd, &mut rect).is_err() {
                return None;
            }
        }
        let w = u32::try_from((rect.right - rect.left).max(0)).unwrap_or(0);
        let h = u32::try_from((rect.bottom - rect.top).max(0)).unwrap_or(0);
        Some((rect.left, rect.top, w, h))
    }

    pub fn focus_window_by_title(window_title: &str) {
        let title_w = HSTRING::from(window_title);
        let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR::null(), &title_w) }) else {
            return;
        };
        if hwnd.0.is_null() {
            return;
        }
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }

    const WDA_MONITOR_FLAG: u32 = 0x0000_0001;
    const WDA_EXCLUDEFROMCAPTURE_FLAG: u32 = 0x0000_0011;

    /// Excluye un HWND de nivel superior de capturas DXGI/BitBlt/WGC manteniendo su visibilidad local.
    /// Usa `WDA_EXCLUDEFROMCAPTURE` (Windows 10 2004+ / 11) con respaldo a `WDA_MONITOR` si el build no lo soporta.
    pub(crate) fn exclude_hwnd_from_capture(hwnd: HWND, label: &str) -> bool {
        if hwnd.0.is_null() {
            return false;
        }
        type SetWindowDisplayAffinityFn = unsafe extern "system" fn(HWND, u32) -> BOOL;
        static FN_CACHE: OnceLock<Option<SetWindowDisplayAffinityFn>> = OnceLock::new();
        let Some(set_affinity) = FN_CACHE.get_or_init(|| unsafe {
            let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
            let proc_addr = GetProcAddress(user32, s!("SetWindowDisplayAffinity"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                SetWindowDisplayAffinityFn,
            >(proc_addr))
        }) else {
            tracing::warn!(
                window = label,
                "SetWindowDisplayAffinity no disponible en user32.dll; el overlay podría aparecer en captura"
            );
            return false;
        };
        let ok = unsafe { set_affinity(hwnd, WDA_EXCLUDEFROMCAPTURE_FLAG) }.as_bool();
        if ok {
            tracing::info!(
                window = label,
                affinity = "WDA_EXCLUDEFROMCAPTURE",
                "Overlay excluido de la captura de pantalla"
            );
            return true;
        }
        let err_excl = unsafe { GetLastError() };
        let ok_mon = unsafe { set_affinity(hwnd, WDA_MONITOR_FLAG) }.as_bool();
        if ok_mon {
            tracing::warn!(
                window = label,
                error_code = err_excl.0,
                affinity = "WDA_MONITOR",
                "WDA_EXCLUDEFROMCAPTURE falló; aplicado respaldo WDA_MONITOR"
            );
            true
        } else {
            let err_mon = unsafe { GetLastError() };
            tracing::warn!(
                window = label,
                error_exclude = err_excl.0,
                error_monitor = err_mon.0,
                "No se pudo excluir el overlay de la captura de pantalla"
            );
            false
        }
    }

    /// Posiciona, oculta de Taskbar/Alt+Tab, excluye de captura DXGI y recorta la píldora flotante siempre encima.
    pub fn position_and_round_pill_window(
        window_title: &str,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        corner_radius: u32,
    ) {
        let title_w = HSTRING::from(window_title);
        let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR::null(), &title_w) }) else {
            return;
        };
        if hwnd.0.is_null() {
            return;
        }
        let wi = i32::try_from(w).unwrap_or(452);
        let hi = i32::try_from(h).unwrap_or(52);
        let diam = i32::try_from(corner_radius.saturating_mul(2)).unwrap_or(hi);
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let tool_flags = (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as isize;
            let app_flag = WS_EX_APPWINDOW.0 as isize;
            let desired_ex = (ex | tool_flags) & !app_flag;
            if desired_ex != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired_ex);
            }
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                wi,
                hi,
                SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            let rgn = CreateRoundRectRgn(0, 0, wi, hi, diam, diam);
            if !rgn.is_invalid() && SetWindowRgn(hwnd, Some(rgn), true) == 0 {
                let _ = DeleteObject(rgn.into());
            }
        }
        let _ = exclude_hwnd_from_capture(hwnd, window_title);
    }

    /// Lee el formato registrado `"PNG"` del portapapeles Win32 cuando el origen no publicó CF_DIB.
    pub(crate) fn read_clipboard_png_raw() -> Option<Vec<u8>> {
        type RegisterClipboardFormatWFn = unsafe extern "system" fn(PCWSTR) -> u32;
        type IsClipboardFormatAvailableFn = unsafe extern "system" fn(u32) -> BOOL;
        type OpenClipboardFn = unsafe extern "system" fn(HWND) -> BOOL;
        type CloseClipboardFn = unsafe extern "system" fn() -> BOOL;
        type GetClipboardDataFn = unsafe extern "system" fn(u32) -> *mut core::ffi::c_void;
        type GlobalLockFn = unsafe extern "system" fn(*mut core::ffi::c_void) -> *const u8;
        type GlobalUnlockFn = unsafe extern "system" fn(*mut core::ffi::c_void) -> BOOL;
        type GlobalSizeFn = unsafe extern "system" fn(*mut core::ffi::c_void) -> usize;

        struct ClipApis {
            register_fmt: RegisterClipboardFormatWFn,
            is_avail: IsClipboardFormatAvailableFn,
            open: OpenClipboardFn,
            close: CloseClipboardFn,
            get_data: GetClipboardDataFn,
            g_lock: GlobalLockFn,
            g_unlock: GlobalUnlockFn,
            g_size: GlobalSizeFn,
        }
        static APIS: OnceLock<Option<ClipApis>> = OnceLock::new();
        let apis = APIS
            .get_or_init(|| unsafe {
                let u32_mod = GetModuleHandleW(w!("user32.dll")).ok()?;
                let k32_mod = GetModuleHandleW(w!("kernel32.dll")).ok()?;
                Some(ClipApis {
                    register_fmt: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        RegisterClipboardFormatWFn,
                    >(GetProcAddress(
                        u32_mod,
                        s!("RegisterClipboardFormatW"),
                    )?),
                    is_avail: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        IsClipboardFormatAvailableFn,
                    >(GetProcAddress(
                        u32_mod,
                        s!("IsClipboardFormatAvailable"),
                    )?),
                    open: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        OpenClipboardFn,
                    >(GetProcAddress(u32_mod, s!("OpenClipboard"))?),
                    close: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        CloseClipboardFn,
                    >(GetProcAddress(u32_mod, s!("CloseClipboard"))?),
                    get_data: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        GetClipboardDataFn,
                    >(GetProcAddress(u32_mod, s!("GetClipboardData"))?),
                    g_lock: std::mem::transmute::<unsafe extern "system" fn() -> isize, GlobalLockFn>(
                        GetProcAddress(k32_mod, s!("GlobalLock"))?,
                    ),
                    g_unlock: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        GlobalUnlockFn,
                    >(GetProcAddress(k32_mod, s!("GlobalUnlock"))?),
                    g_size: std::mem::transmute::<unsafe extern "system" fn() -> isize, GlobalSizeFn>(
                        GetProcAddress(k32_mod, s!("GlobalSize"))?,
                    ),
                })
            })
            .as_ref()?;

        const MAX_CLIP_PNG_BYTES: usize = 16 * 1024 * 1024;
        const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

        unsafe {
            let fmt = (apis.register_fmt)(w!("PNG"));
            if fmt == 0 || !(apis.is_avail)(fmt).as_bool() {
                return None;
            }
            if !(apis.open)(HWND::default()).as_bool() {
                return None;
            }
            let mut out = None;
            let handle = (apis.get_data)(fmt);
            if !handle.is_null() {
                let sz = (apis.g_size)(handle);
                if (PNG_SIG.len()..=MAX_CLIP_PNG_BYTES).contains(&sz) {
                    let ptr = (apis.g_lock)(handle);
                    if !ptr.is_null() {
                        let slice = std::slice::from_raw_parts(ptr, sz);
                        if slice.starts_with(&PNG_SIG) {
                            out = Some(slice.to_vec());
                        }
                        let _ = (apis.g_unlock)(handle);
                    }
                }
            }
            let _ = (apis.close)();
            out
        }
    }

    pub fn set_window_appearance_by_title(
        window_title: &str,
        requested_material: u8,
        is_dark: bool,
        force: bool,
    ) -> BackdropReport {
        let req = requested_material.min(3);
        let transparency_enabled = is_windows_transparency_enabled();
        let high_contrast = is_windows_high_contrast();

        let title_w = HSTRING::from(window_title);
        let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR::null(), &title_w) }) else {
            let eff = if req == 0 || !transparency_enabled || high_contrast {
                0
            } else {
                req
            };
            return BackdropReport {
                requested_material: req,
                effective_material: eff,
                message: format!("Material {} pendiente de ventana", material_label(eff)),
            };
        };
        if hwnd.0.is_null() {
            return BackdropReport {
                requested_material: req,
                effective_material: 0,
                message: "Ventana principal aún no inicializada".to_string(),
            };
        }

        let api = load_dwm_backdrop_api();
        let dwm_enabled = unsafe {
            if let Some(f) = api.is_composition_enabled {
                let mut enabled: i32 = 0;
                f(&mut enabled) >= 0 && enabled != 0
            } else {
                false
            }
        };

        let target_effective = if req == 0 || !dwm_enabled || high_contrast || !transparency_enabled
        {
            0
        } else {
            req
        };

        let hwnd_key = hwnd.0 as isize;
        if !force
            && let Ok(guard) = LAST_APPLIED_DWM.lock()
            && let Some((cached_hwnd, cached_eff, cached_dark, ref cached_report)) = *guard
            && cached_hwnd == hwnd_key
            && cached_eff == target_effective
            && cached_dark == is_dark
            && cached_report.requested_material == req
        {
            return cached_report.clone();
        }

        let mut actual_effective = target_effective;
        let mut dwm_backdrop_supported = dwm_enabled;

        unsafe {
            // Nunca usar WS_EX_LAYERED en la ventana principal: evita parpadeos en
            // resize y texto translúcido.
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let layered_flag = WS_EX_LAYERED.0 as isize;
            if (ex_style & layered_flag) != 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style & !layered_flag);
            }

            if dwm_enabled {
                const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
                const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
                const DWMWA_BORDER_COLOR: u32 = 34;
                const DWMWA_CAPTION_COLOR: u32 = 35;
                const DWMWA_TEXT_COLOR: u32 = 36;
                const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
                const DWMWCP_ROUND: u32 = 2;
                const DWMSBT_NONE: u32 = 1;
                const DWMSBT_MAINWINDOW: u32 = 2;
                const DWMSBT_TRANSIENTWINDOW: u32 = 3;
                const DWMSBT_TABBEDWINDOW: u32 = 4;

                if let Some(set_attr) = api.set_attr {
                    let dark_flag: u32 = u32::from(is_dark);
                    let _ = set_attr(
                        hwnd,
                        DWMWA_USE_IMMERSIVE_DARK_MODE,
                        (&raw const dark_flag).cast(),
                        size_of::<u32>() as u32,
                    );
                    let corner_pref = DWMWCP_ROUND;
                    let _ = set_attr(
                        hwnd,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        (&raw const corner_pref).cast(),
                        size_of::<u32>() as u32,
                    );
                    // COLORREF usa orden 0x00BBGGRR: alinea la barra de título con el
                    // tema claro/oscuro y evita que el color de acento verde de
                    // Windows pinte la barra superior.
                    let caption_color: u32 = if is_dark { 0x0022_1F1D } else { 0x00F6_F4F3 };
                    let text_color: u32 = if is_dark { 0x00F5_F5F5 } else { 0x001E_1E1E };
                    let border_color: u32 = if is_dark { 0x003B_3836 } else { 0x00E0_DCDA };
                    let _ = set_attr(
                        hwnd,
                        DWMWA_CAPTION_COLOR,
                        (&raw const caption_color).cast(),
                        size_of::<u32>() as u32,
                    );
                    let _ = set_attr(
                        hwnd,
                        DWMWA_TEXT_COLOR,
                        (&raw const text_color).cast(),
                        size_of::<u32>() as u32,
                    );
                    let _ = set_attr(
                        hwnd,
                        DWMWA_BORDER_COLOR,
                        (&raw const border_color).cast(),
                        size_of::<u32>() as u32,
                    );
                }

                if target_effective == 0 {
                    if let Some(extend) = api.extend_frame {
                        let margins = DwmMargins {
                            cx_left_width: 0,
                            cx_right_width: 0,
                            cy_top_height: 0,
                            cy_bottom_height: 0,
                        };
                        let _ = extend(hwnd, &margins);
                    }
                    if let Some(set_attr) = api.set_attr {
                        let backdrop = DWMSBT_NONE;
                        dwm_backdrop_supported = set_attr(
                            hwnd,
                            DWMWA_SYSTEMBACKDROP_TYPE,
                            (&raw const backdrop).cast(),
                            size_of::<u32>() as u32,
                        ) >= 0;
                    }
                } else {
                    let mut backdrop_applied = false;
                    if let Some(set_attr) = api.set_attr {
                        let backdrop = match target_effective {
                            1 => DWMSBT_MAINWINDOW,
                            2 => DWMSBT_TRANSIENTWINDOW,
                            3 => DWMSBT_TABBEDWINDOW,
                            _ => DWMSBT_NONE,
                        };
                        backdrop_applied = set_attr(
                            hwnd,
                            DWMWA_SYSTEMBACKDROP_TYPE,
                            (&raw const backdrop).cast(),
                            size_of::<u32>() as u32,
                        ) >= 0;
                    }

                    if backdrop_applied {
                        if let Some(extend) = api.extend_frame {
                            let margins = DwmMargins {
                                cx_left_width: -1,
                                cx_right_width: -1,
                                cy_top_height: -1,
                                cy_bottom_height: -1,
                            };
                            let _ = extend(hwnd, &margins);
                        }
                        dwm_backdrop_supported = true;
                    } else {
                        // Degradar con elegancia a Sólido en Windows 10 o builds sin
                        // DWMWA_SYSTEMBACKDROP_TYPE.
                        actual_effective = 0;
                        dwm_backdrop_supported = false;
                        if let Some(extend) = api.extend_frame {
                            let margins = DwmMargins {
                                cx_left_width: 0,
                                cx_right_width: 0,
                                cy_top_height: 0,
                                cy_bottom_height: 0,
                            };
                            let _ = extend(hwnd, &margins);
                        }
                    }
                }
            }
        }

        let message = if req == 0 {
            "Fondo sólido activo".to_string()
        } else if high_contrast {
            "Alto contraste activo: usando fondo sólido para mayor claridad".to_string()
        } else if !transparency_enabled {
            "Transparencia desactivada en Windows: usando fondo sólido".to_string()
        } else if !dwm_enabled || !dwm_backdrop_supported {
            "Tu equipo usa fondo sólido (transparencia no disponible)".to_string()
        } else {
            format!("{} activo", material_label(actual_effective))
        };

        let report = BackdropReport {
            requested_material: req,
            effective_material: actual_effective,
            message,
        };

        if let Ok(mut guard) = LAST_APPLIED_DWM.lock() {
            *guard = Some((hwnd_key, actual_effective, is_dark, report.clone()));
        }

        report
    }

    unsafe extern "system" fn enum_monitor_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let out = unsafe { &mut *(lparam.0 as *mut Vec<MonitorRect>) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(hmon, &mut info) }.as_bool() {
            let rc = info.rcWork;
            let mon = MonitorRect {
                left: rc.left,
                top: rc.top,
                right: rc.right,
                bottom: rc.bottom,
            };
            if (info.dwFlags & 1) != 0 {
                out.insert(0, mon);
            } else {
                out.push(mon);
            }
        }
        BOOL(1)
    }

    pub fn enumerate_monitor_work_areas() -> Vec<MonitorRect> {
        let mut monitors: Vec<MonitorRect> = Vec::new();
        let ptr = (&raw mut monitors) as isize;
        let _ = unsafe { EnumDisplayMonitors(None, None, Some(enum_monitor_cb), LPARAM(ptr)) };
        monitors
    }

    pub fn get_window_placement_by_title(window_title: &str) -> Option<WindowPlacementSnapshot> {
        let title_w = HSTRING::from(window_title);
        let hwnd = unsafe { FindWindowW(PCWSTR::null(), &title_w) }.ok()?;
        if hwnd.0.is_null() {
            return None;
        }
        unsafe {
            if IsIconic(hwnd).as_bool() {
                return None;
            }
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let has_caption = (style & (WS_CAPTION.0 as isize)) != 0;
            if !has_caption {
                return None;
            }
            let maximized = IsZoomed(hwnd).as_bool();
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_err() {
                return None;
            }
            let w = u32::try_from((rect.right - rect.left).max(0)).unwrap_or(0);
            let h = u32::try_from((rect.bottom - rect.top).max(0)).unwrap_or(0);
            if w < 200 || h < 200 {
                return None;
            }
            Some(WindowPlacementSnapshot {
                x: rect.left,
                y: rect.top,
                width: w,
                height: h,
                maximized,
                is_normal_rect: !maximized,
            })
        }
    }

    pub fn apply_window_geometry_by_title(
        window_title: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        maximized: bool,
    ) {
        let title_w = HSTRING::from(window_title);
        let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR::null(), &title_w) }) else {
            return;
        };
        if hwnd.0.is_null() {
            return;
        }
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                x,
                y,
                i32::try_from(width).unwrap_or(1180),
                i32::try_from(height).unwrap_or(760),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if maximized {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
        }
    }

    fn parse_hotkey(spec: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
        let parsed = super::parse_hotkey_spec(spec).ok()?;
        let mut mods = MOD_NOREPEAT;
        if parsed.ctrl {
            mods |= MOD_CONTROL;
        }
        if parsed.alt {
            mods |= MOD_ALT;
        }
        if parsed.shift {
            mods |= MOD_SHIFT;
        }
        if parsed.win {
            mods |= MOD_WIN;
        }
        Some((mods, parsed.vk))
    }

    pub fn is_windows_remote_session() -> bool {
        // SAFETY: Consulta estándar de sesión remota (RDP).
        unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
    }

    pub fn is_on_battery_saver() -> bool {
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: Puntero válido a estructura en pila.
        if unsafe { GetSystemPowerStatus(&mut status) }.is_ok() {
            status.SystemStatusFlag == 1
                || (status.ACLineStatus == 0 && status.BatteryLifePercent <= 30)
        } else {
            false
        }
    }

    pub fn system_ram_mb() -> u64 {
        let mut mem = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: Puntero válido a MEMORYSTATUSEX con dwLength inicializado.
        if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok() {
            mem.ullTotalPhys / (1024 * 1024)
        } else {
            0
        }
    }

    pub fn show_fatal_error_dialog(message: &str, log_path: Option<&std::path::Path>) {
        let body = if let Some(p) = log_path {
            format!(
                "{message}\n\nRegistro técnico guardado en:\n{}",
                p.display()
            )
        } else {
            message.to_string()
        };
        let title = HSTRING::from("LanEco — Error al iniciar");
        let text = HSTRING::from(body);
        // SAFETY: MessageBoxW sin HWND propietario es seguro en arranque/error fatal.
        unsafe {
            let _ = MessageBoxW(None, &text, &title, MB_OK | MB_ICONERROR);
        }
    }

    unsafe extern "system" fn hidden_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_HOTKEY => {
                if let Some(tx) = WIN_EVENT_TX.get() {
                    match wparam.0 as i32 {
                        HOTKEY_ID_REMOTE_STOP => {
                            let _ = tx.send(WinSystemEvent::RemoteStopHotkey);
                        }
                        HOTKEY_ID_REMOTE_CONTROL_BRAKE => {
                            let _ = tx.send(WinSystemEvent::RemoteControlBrakeHotkey);
                        }
                        _ => {
                            let _ = tx.send(WinSystemEvent::HotkeyToggleWindow);
                        }
                    }
                }
                LRESULT(0)
            }
            WM_LANECO_REMOTE_HOTKEY => {
                // SAFETY: Registro/baja de hotkey de emergencia solo durante sesión remota activa.
                unsafe {
                    if wparam.0 != 0 {
                        let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
                        let _ =
                            RegisterHotKey(Some(hwnd), HOTKEY_ID_REMOTE_STOP, mods, VK_END_CODE);
                    } else {
                        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID_REMOTE_STOP);
                    }
                }
                LRESULT(0)
            }
            WM_LANECO_CONTROL_HOTKEY => {
                // SAFETY: Registro/baja de freno de emergencia Ctrl+Alt+Shift+L solo durante control remoto activo.
                unsafe {
                    if wparam.0 != 0 {
                        let mods = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
                        let _ = RegisterHotKey(
                            Some(hwnd),
                            HOTKEY_ID_REMOTE_CONTROL_BRAKE,
                            mods,
                            VK_L_CODE,
                        );
                    } else {
                        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID_REMOTE_CONTROL_BRAKE);
                    }
                }
                LRESULT(0)
            }
            WM_POWERBROADCAST => {
                let code = wparam.0 as u32;
                if (code == PBT_APMRESUMEAUTOMATIC || code == PBT_APMRESUMESUSPEND)
                    && let Some(tx) = WIN_EVENT_TX.get()
                {
                    let _ = tx.send(WinSystemEvent::PowerResumed);
                }
                LRESULT(1)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    pub fn start_system_event_listener(hotkey_spec: String, tx: Sender<WinSystemEvent>) {
        let _ = WIN_EVENT_TX.set(tx);
        let _ = std::thread::Builder::new()
            .name("laneco-win32-events".to_string())
            .spawn(move || {
                // SAFETY: Registro de clase y ventana oculta estándar Win32 en hilo dedicado.
                unsafe {
                    let hinstance = GetModuleHandleW(None).unwrap_or_default();
                    let class_name = w!("LanEcoHiddenEventsWnd");
                    let wc = WNDCLASSEXW {
                        cbSize: size_of::<WNDCLASSEXW>() as u32,
                        lpfnWndProc: Some(hidden_wnd_proc),
                        hInstance: hinstance.into(),
                        lpszClassName: class_name,
                        ..Default::default()
                    };
                    RegisterClassExW(&wc);

                    let Ok(hwnd) = CreateWindowExW(
                        Default::default(),
                        class_name,
                        w!("LanEcoEvents"),
                        WS_OVERLAPPEDWINDOW,
                        0,
                        0,
                        0,
                        0,
                        None,
                        None,
                        Some(hinstance.into()),
                        None,
                    ) else {
                        return;
                    };

                    HIDDEN_EVENT_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
                    if let Some((mods, vk)) = parse_hotkey(&hotkey_spec) {
                        let _ = RegisterHotKey(Some(hwnd), 1, mods, vk);
                    }

                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }

                    let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID_REMOTE_CONTROL_BRAKE);
                    let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID_REMOTE_STOP);
                    let _ = UnregisterHotKey(Some(hwnd), 1);
                    HIDDEN_EVENT_HWND.store(0, Ordering::SeqCst);
                }
            });
    }

    pub fn set_remote_stop_hotkey_active(active: bool) {
        let raw = HIDDEN_EVENT_HWND.load(Ordering::SeqCst);
        if raw == 0 {
            return;
        }
        let hwnd = HWND(raw as *mut std::ffi::c_void);
        // SAFETY: Envía mensaje privado a nuestra ventana oculta de eventos Win32.
        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_LANECO_REMOTE_HOTKEY,
                WPARAM(usize::from(active)),
                LPARAM(0),
            );
        }
    }

    pub fn set_remote_control_brake_hotkey_active(active: bool) {
        let raw = HIDDEN_EVENT_HWND.load(Ordering::SeqCst);
        if raw == 0 {
            return;
        }
        let hwnd = HWND(raw as *mut std::ffi::c_void);
        // SAFETY: Envía mensaje privado a nuestra ventana oculta de eventos Win32.
        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_LANECO_CONTROL_HOTKEY,
                WPARAM(usize::from(active)),
                LPARAM(0),
            );
        }
    }

    pub fn open_native_emoji_picker() {
        let make_key = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| -> INPUT {
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: 0,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        };
        let inputs = [
            make_key(VK_LWIN, Default::default()),
            make_key(VK_OEM_PERIOD, Default::default()),
            make_key(VK_OEM_PERIOD, KEYEVENTF_KEYUP),
            make_key(VK_LWIN, KEYEVENTF_KEYUP),
        ];
        // SAFETY: Array de eventos INPUT válidos en pila para abrir el selector
        // nativo Win+. de Windows.
        unsafe {
            let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
        }
    }

    type MciSendStringWFn = unsafe extern "system" fn(PCWSTR, PWSTR, u32, HWND) -> u32;

    enum MciRecCmd {
        Start(std::sync::mpsc::SyncSender<Result<()>>),
        StopAndSave(PathBuf, std::sync::mpsc::SyncSender<Result<()>>),
        Cancel,
    }

    fn load_mci_send_string() -> Result<MciSendStringWFn> {
        static FN_CACHE: OnceLock<Option<MciSendStringWFn>> = OnceLock::new();
        let cached = FN_CACHE.get_or_init(|| unsafe {
            let hmod: HMODULE = LoadLibraryW(w!("winmm.dll")).ok()?;
            let proc_addr = GetProcAddress(hmod, s!("mciSendStringW"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                MciSendStringWFn,
            >(proc_addr))
        });
        cached.ok_or_else(|| anyhow!("No se pudo cargar winmm.dll (mciSendStringW)"))
    }

    fn exec_mci(func: MciSendStringWFn, cmd: &str) -> u32 {
        let cmd_w = HSTRING::from(cmd);
        // SAFETY: Cadena HSTRING válida terminada en nulo y buffers nulos para MCI sin retorno.
        unsafe { func(PCWSTR(cmd_w.as_ptr()), PWSTR::null(), 0, HWND::default()) }
    }

    fn voice_rec_sender() -> &'static Sender<MciRecCmd> {
        static REC_TX: OnceLock<Sender<MciRecCmd>> = OnceLock::new();
        REC_TX.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<MciRecCmd>();
            let _ = std::thread::Builder::new()
                .name("laneco-voice-rec".to_string())
                .spawn(move || {
                    while let Ok(cmd) = rx.recv() {
                        match cmd {
                            MciRecCmd::Start(reply) => {
                                let res = (|| {
                                    let func = load_mci_send_string()?;
                                    let _ = exec_mci(func, "close laneco_rec");
                                    let err =
                                        exec_mci(func, "open new Type waveaudio Alias laneco_rec");
                                    if err != 0 {
                                        return Err(anyhow!(
                                            "No se pudo abrir el micrófono (MCI #{err})"
                                        ));
                                    }
                                    let fmt_ok = exec_mci(
                                        func,
                                        concat!(
                                            "set laneco_rec time format ms ",
                                            "bitspersample 16 channels 1 ",
                                            "samplespersec 16000"
                                        ),
                                    );
                                    if fmt_ok != 0 {
                                        let _ = exec_mci(func, "set laneco_rec time format ms");
                                    }
                                    let rec_err = exec_mci(func, "record laneco_rec");
                                    if rec_err != 0 {
                                        let _ = exec_mci(func, "close laneco_rec");
                                        return Err(anyhow!(
                                            "No se pudo iniciar grabación (MCI #{rec_err})"
                                        ));
                                    }
                                    Ok(())
                                })();
                                let _ = reply.send(res);
                            }
                            MciRecCmd::StopAndSave(dest, reply) => {
                                let res = (|| {
                                    let func = load_mci_send_string()?;
                                    let _ = exec_mci(func, "stop laneco_rec");
                                    if let Some(parent) = dest.parent() {
                                        std::fs::create_dir_all(parent)?;
                                    }
                                    let dest_str = clean_win_path(&dest);
                                    let save_cmd = format!("save laneco_rec \"{dest_str}\"");
                                    let save_err = exec_mci(func, &save_cmd);
                                    let _ = exec_mci(func, "close laneco_rec");
                                    if save_err != 0 || !dest.is_file() {
                                        return Err(anyhow!(
                                            "No se pudo guardar el audio (MCI #{save_err})"
                                        ));
                                    }
                                    Ok(())
                                })();
                                let _ = reply.send(res);
                            }
                            MciRecCmd::Cancel => {
                                if let Ok(func) = load_mci_send_string() {
                                    let _ = exec_mci(func, "stop laneco_rec");
                                    let _ = exec_mci(func, "close laneco_rec");
                                }
                            }
                        }
                    }
                });
            tx
        })
    }

    pub fn start_voice_recording() -> Result<()> {
        let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
        voice_rec_sender()
            .send(MciRecCmd::Start(rtx))
            .map_err(|_| anyhow!("Hilo grabador de voz no disponible"))?;
        rrx.recv()
            .map_err(|_| anyhow!("El grabador de voz no respondió"))?
    }

    pub fn stop_and_save_voice_recording(dest: &std::path::Path) -> Result<()> {
        let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
        voice_rec_sender()
            .send(MciRecCmd::StopAndSave(dest.to_path_buf(), rtx))
            .map_err(|_| anyhow!("Hilo grabador de voz no disponible"))?;
        rrx.recv()
            .map_err(|_| anyhow!("El grabador de voz no respondió"))?
    }

    pub fn cancel_voice_recording() {
        let _ = voice_rec_sender().send(MciRecCmd::Cancel);
    }

    pub fn local_hour_24() -> u8 {
        // SAFETY: GetLocalTime inicializa SYSTEMTIME válido en pila.
        let st = unsafe { GetLocalTime() };
        (st.wHour % 24) as u8
    }

    pub fn is_fullscreen_app_active(own_title: &str) -> bool {
        // SAFETY: Consulta dimensiones de pantalla y ventana en primer plano con Win32 estándar.
        unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() {
                return false;
            }
            let own_w = HSTRING::from(own_title);
            if let Ok(own_hwnd) = FindWindowW(PCWSTR::null(), &own_w)
                && own_hwnd == fg
            {
                return false;
            }
            let mut rect = RECT::default();
            if GetWindowRect(fg, &mut rect).is_err() {
                return false;
            }
            let sw = GetSystemMetrics(SM_CXSCREEN);
            let sh = GetSystemMetrics(SM_CYSCREEN);
            sw > 0
                && sh > 0
                && rect.left <= 0
                && rect.top <= 0
                && rect.right >= sw
                && rect.bottom >= sh
        }
    }

    pub fn is_ptt_hotkey_pressed(spec: &str) -> bool {
        let Ok(parsed) = super::parse_hotkey_spec(spec) else {
            return false;
        };
        let is_down = |vk: i32| -> bool {
            // SAFETY: GetAsyncKeyState consulta el estado asíncrono de tecla virtual Win32.
            (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
        };
        if parsed.ctrl && !is_down(i32::from(VK_CONTROL.0)) {
            return false;
        }
        if parsed.alt && !is_down(i32::from(VK_MENU.0)) {
            return false;
        }
        if parsed.shift && !is_down(i32::from(VK_SHIFT.0)) {
            return false;
        }
        if parsed.win && !(is_down(i32::from(VK_LWIN.0)) || is_down(i32::from(VK_RWIN.0))) {
            return false;
        }
        is_down(parsed.vk as i32)
    }

    #[repr(C, packed(1))]
    #[derive(Clone, Copy)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    type WaveInOpenFn =
        unsafe extern "system" fn(*mut isize, u32, *const WaveFormatEx, usize, usize, u32) -> u32;
    type WaveInPrepareFn = unsafe extern "system" fn(isize, *mut WaveHdr, u32) -> u32;
    type WaveInHandleFn = unsafe extern "system" fn(isize) -> u32;

    pub struct LiveMicCapture {
        stop_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl LiveMicCapture {
        pub fn start<F>(mut on_frame: F) -> Result<Self>
        where
            F: FnMut(Vec<u8>) + Send + 'static,
        {
            let stop_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let stop_clone = stop_flag.clone();
            let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<()>>(1);

            std::thread::Builder::new()
                .name("laneco-live-mic".to_string())
                .spawn(move || unsafe {
                    let Ok(hmod) = LoadLibraryW(w!("winmm.dll")) else {
                        let _ = ready_tx.send(Err(anyhow!("No se pudo cargar winmm.dll")));
                        return;
                    };
                    let Some(p_open) = GetProcAddress(hmod, s!("waveInOpen")) else {
                        let _ = ready_tx.send(Err(anyhow!("Falta waveInOpen")));
                        return;
                    };
                    let Some(p_prep) = GetProcAddress(hmod, s!("waveInPrepareHeader")) else {
                        let _ = ready_tx.send(Err(anyhow!("Falta waveInPrepareHeader")));
                        return;
                    };
                    let Some(p_unprep) = GetProcAddress(hmod, s!("waveInUnprepareHeader")) else {
                        let _ = ready_tx.send(Err(anyhow!("Falta waveInUnprepareHeader")));
                        return;
                    };
                    let Some(p_add) = GetProcAddress(hmod, s!("waveInAddBuffer")) else {
                        let _ = ready_tx.send(Err(anyhow!("Falta waveInAddBuffer")));
                        return;
                    };
                    let Some(p_start) = GetProcAddress(hmod, s!("waveInStart")) else {
                        let _ = ready_tx.send(Err(anyhow!("Falta waveInStart")));
                        return;
                    };
                    let Some(p_stop) = GetProcAddress(hmod, s!("waveInStop")) else {
                        let _ = ready_tx.send(Err(anyhow!("Falta waveInStop")));
                        return;
                    };
                    let Some(p_reset) = GetProcAddress(hmod, s!("waveInReset")) else {
                        let _ = ready_tx.send(Err(anyhow!("Falta waveInReset")));
                        return;
                    };
                    let Some(p_close) = GetProcAddress(hmod, s!("waveInClose")) else {
                        let _ = ready_tx.send(Err(anyhow!("Falta waveInClose")));
                        return;
                    };

                    let wave_in_open: WaveInOpenFn = std::mem::transmute(p_open);
                    let wave_in_prepare: WaveInPrepareFn = std::mem::transmute(p_prep);
                    let wave_in_unprepare: WaveInPrepareFn = std::mem::transmute(p_unprep);
                    let wave_in_add: WaveInPrepareFn = std::mem::transmute(p_add);
                    let wave_in_start: WaveInHandleFn = std::mem::transmute(p_start);
                    let wave_in_stop: WaveInHandleFn = std::mem::transmute(p_stop);
                    let wave_in_reset: WaveInHandleFn = std::mem::transmute(p_reset);
                    let wave_in_close: WaveInHandleFn = std::mem::transmute(p_close);

                    let wfx = WaveFormatEx {
                        w_format_tag: 1,
                        n_channels: 1,
                        n_samples_per_sec: 16_000,
                        n_avg_bytes_per_sec: 32_000,
                        n_block_align: 2,
                        w_bits_per_sample: 16,
                        cb_size: 0,
                    };

                    let mut hwi: isize = 0;
                    let err = wave_in_open(&mut hwi, 0xFFFF_FFFF, &wfx, 0, 0, 0);
                    if err != 0 || hwi == 0 {
                        let _ = ready_tx.send(Err(anyhow!("No hay micrófono disponible (#{err})")));
                        return;
                    }

                    const FRAME_BYTES: usize = 640; // 20 ms a 16kHz mono 16-bit
                    let mut buf_a = vec![0u8; FRAME_BYTES];
                    let mut buf_b = vec![0u8; FRAME_BYTES];
                    let hdr_sz = size_of::<WaveHdr>() as u32;
                    let mut hdr_a = WaveHdr {
                        lp_data: buf_a.as_mut_ptr(),
                        dw_buffer_length: FRAME_BYTES as u32,
                        dw_bytes_recorded: 0,
                        dw_user: 0,
                        dw_flags: 0,
                        dw_loops: 0,
                        lp_next: std::ptr::null_mut(),
                        reserved: 0,
                    };
                    let mut hdr_b = WaveHdr {
                        lp_data: buf_b.as_mut_ptr(),
                        dw_buffer_length: FRAME_BYTES as u32,
                        dw_bytes_recorded: 0,
                        dw_user: 0,
                        dw_flags: 0,
                        dw_loops: 0,
                        lp_next: std::ptr::null_mut(),
                        reserved: 0,
                    };

                    let _ = wave_in_prepare(hwi, &mut hdr_a, hdr_sz);
                    let _ = wave_in_prepare(hwi, &mut hdr_b, hdr_sz);
                    let _ = wave_in_add(hwi, &mut hdr_a, hdr_sz);
                    let _ = wave_in_add(hwi, &mut hdr_b, hdr_sz);
                    let _ = wave_in_start(hwi);
                    let _ = ready_tx.send(Ok(()));

                    while !stop_clone.load(std::sync::atomic::Ordering::SeqCst) {
                        for (hdr, buf) in [(&mut hdr_a, &mut buf_a), (&mut hdr_b, &mut buf_b)] {
                            if (hdr.dw_flags & 1) != 0 {
                                let n = (hdr.dw_bytes_recorded as usize).min(buf.len());
                                if n > 0 {
                                    on_frame(buf[..n].to_vec());
                                }
                                let _ = wave_in_unprepare(hwi, hdr, hdr_sz);
                                hdr.dw_flags = 0;
                                hdr.dw_bytes_recorded = 0;
                                let _ = wave_in_prepare(hwi, hdr, hdr_sz);
                                let _ = wave_in_add(hwi, hdr, hdr_sz);
                            }
                        }
                        std::thread::sleep(std::time::Duration::from_millis(8));
                    }

                    let _ = wave_in_stop(hwi);
                    let _ = wave_in_reset(hwi);
                    let _ = wave_in_unprepare(hwi, &mut hdr_a, hdr_sz);
                    let _ = wave_in_unprepare(hwi, &mut hdr_b, hdr_sz);
                    let _ = wave_in_close(hwi);
                })
                .context("No se pudo iniciar captura de micrófono")?;

            ready_rx
                .recv()
                .map_err(|_| anyhow!("El hilo de micrófono no respondió"))??;
            Ok(Self { stop_flag })
        }

        pub fn stop(&self) {
            self.stop_flag
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    impl Drop for LiveMicCapture {
        fn drop(&mut self) {
            self.stop();
        }
    }

    #[repr(C)]
    struct CryptoApiBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    type CryptProtectDataFn = unsafe extern "system" fn(
        *const CryptoApiBlob,
        PCWSTR,
        *const CryptoApiBlob,
        *const std::ffi::c_void,
        *const std::ffi::c_void,
        u32,
        *mut CryptoApiBlob,
    ) -> i32;

    type CryptUnprotectDataFn = unsafe extern "system" fn(
        *const CryptoApiBlob,
        *mut PWSTR,
        *const CryptoApiBlob,
        *const std::ffi::c_void,
        *const std::ffi::c_void,
        u32,
        *mut CryptoApiBlob,
    ) -> i32;

    type LocalFreeFn = unsafe extern "system" fn(*mut std::ffi::c_void) -> *mut std::ffi::c_void;

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
    const DPAPI_ENTROPY: &[u8] = b"LanEco.Identity.v2";

    fn load_dpapi_fns() -> Result<(CryptProtectDataFn, CryptUnprotectDataFn, LocalFreeFn)> {
        type DpapiFns = (CryptProtectDataFn, CryptUnprotectDataFn, LocalFreeFn);
        static FNS: OnceLock<Option<DpapiFns>> = OnceLock::new();
        let cached = FNS.get_or_init(|| unsafe {
            let crypt32 = LoadLibraryW(w!("crypt32.dll")).ok()?;
            let kernel32 = LoadLibraryW(w!("kernel32.dll")).ok()?;
            let p_protect = GetProcAddress(crypt32, s!("CryptProtectData"))?;
            let p_unprotect = GetProcAddress(crypt32, s!("CryptUnprotectData"))?;
            let p_local_free = GetProcAddress(kernel32, s!("LocalFree"))?;
            Some((
                std::mem::transmute::<unsafe extern "system" fn() -> isize, CryptProtectDataFn>(
                    p_protect,
                ),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, CryptUnprotectDataFn>(
                    p_unprotect,
                ),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, LocalFreeFn>(
                    p_local_free,
                ),
            ))
        });
        cached.ok_or_else(|| anyhow!("No se pudo cargar DPAPI (crypt32.dll / CryptProtectData)"))
    }

    pub fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>> {
        let (protect_fn, _, local_free) = load_dpapi_fns()?;
        let in_blob = CryptoApiBlob {
            cb_data: u32::try_from(plaintext.len()).context("Payload DPAPI demasiado grande")?,
            pb_data: plaintext.as_ptr().cast_mut(),
        };
        let entropy_blob = CryptoApiBlob {
            cb_data: DPAPI_ENTROPY.len() as u32,
            pb_data: DPAPI_ENTROPY.as_ptr().cast_mut(),
        };
        let mut out_blob = CryptoApiBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        let descr = w!("LanEco Identity Key");
        // SAFETY: Buffers válidos en pila; scope CurrentUser (sin CRYPTPROTECT_LOCAL_MACHINE).
        let ok = unsafe {
            protect_fn(
                &in_blob,
                descr,
                &entropy_blob,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pb_data.is_null() {
            return Err(anyhow!("CryptProtectData falló para identity.key"));
        }
        let protected = unsafe {
            std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec()
        };
        unsafe {
            local_free(out_blob.pb_data.cast());
        }
        Ok(protected)
    }

    pub fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>> {
        let (_, unprotect_fn, local_free) = load_dpapi_fns()?;
        let in_blob = CryptoApiBlob {
            cb_data: u32::try_from(ciphertext.len())
                .context("Ciphertext DPAPI demasiado grande")?,
            pb_data: ciphertext.as_ptr().cast_mut(),
        };
        let entropy_blob = CryptoApiBlob {
            cb_data: DPAPI_ENTROPY.len() as u32,
            pb_data: DPAPI_ENTROPY.as_ptr().cast_mut(),
        };
        let mut out_blob = CryptoApiBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        // SAFETY: Buffers válidos; out_blob liberado inmediatamente con LocalFree.
        let ok = unsafe {
            unprotect_fn(
                &in_blob,
                std::ptr::null_mut(),
                &entropy_blob,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pb_data.is_null() {
            return Err(anyhow!(
                "CryptUnprotectData falló (clave ligada a otro usuario de Windows o corrupta)"
            ));
        }
        let mut plain = unsafe {
            std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec()
        };
        unsafe {
            std::ptr::write_bytes(out_blob.pb_data, 0, out_blob.cb_data as usize);
            local_free(out_blob.pb_data.cast());
        }
        let res = plain.clone();
        plain.fill(0);
        Ok(res)
    }

    pub fn restrict_profile_dir_acl(dir: &std::path::Path) {
        let Ok(user) = std::env::var("USERNAME") else {
            return;
        };
        if user.trim().is_empty() {
            return;
        }
        let principal = match std::env::var("USERDOMAIN") {
            Ok(dom) if !dom.trim().is_empty() => format!("{}\\{}", dom.trim(), user.trim()),
            _ => user.trim().to_string(),
        };
        let dir_str = clean_win_path(dir);
        let grant_user = format!("{principal}:(OI)(CI)F");
        // Best-effort: en USB FAT32/exFAT icacls falla de forma inocua sin romper modo portable.
        let _ = Command::new("icacls")
            .args([
                &dir_str,
                "/inheritance:r",
                "/grant:r",
                &grant_user,
                "/grant:r",
                "*S-1-5-18:(OI)(CI)F",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }

    pub fn apply_zone_identifier_ads(path: &std::path::Path) -> std::io::Result<()> {
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut ads_os = canon.into_os_string();
        ads_os.push(":Zone.Identifier");
        let ads_path = std::path::PathBuf::from(ads_os);
        fs::write(&ads_path, b"[ZoneTransfer]\r\nZoneId=3\r\n")
    }

    pub fn available_disk_space_bytes(dir: &std::path::Path) -> Result<u64> {
        type GetDiskFreeSpaceExWFn =
            unsafe extern "system" fn(PCWSTR, *mut u64, *mut u64, *mut u64) -> i32;

        let mut probe = dir.to_path_buf();
        while !probe.exists() {
            let Some(parent) = probe.parent() else {
                break;
            };
            probe = parent.to_path_buf();
        }
        let clean = clean_win_path(&probe);
        let dir_w = HSTRING::from(clean.as_str());

        let k32 = unsafe { LoadLibraryW(w!("kernel32.dll")) }
            .context("No se pudo cargar kernel32.dll")?;
        let proc = unsafe { GetProcAddress(k32, s!("GetDiskFreeSpaceExW")) }
            .ok_or_else(|| anyhow!("No se encontró GetDiskFreeSpaceExW en kernel32.dll"))?;
        let f: GetDiskFreeSpaceExWFn = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, GetDiskFreeSpaceExWFn>(proc)
        };

        let mut avail: u64 = 0;
        let ok = unsafe {
            f(
                PCWSTR(dir_w.as_ptr()),
                &mut avail,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(anyhow!(
                "No se pudo consultar el espacio libre en {:?}",
                probe
            ));
        }
        Ok(avail)
    }

    pub fn replace_file_with_backup(
        tmp_path: &std::path::Path,
        dest_path: &std::path::Path,
        backup_path: &std::path::Path,
    ) -> Result<()> {
        type ReplaceFileWFn = unsafe extern "system" fn(
            PCWSTR,
            PCWSTR,
            PCWSTR,
            u32,
            *const std::ffi::c_void,
            *const std::ffi::c_void,
        ) -> i32;

        if !dest_path.exists() {
            fs::rename(tmp_path, dest_path)
                .with_context(|| format!("No se pudo guardar {:?}", dest_path))?;
            return Ok(());
        }

        const REPLACEFILE_WRITE_THROUGH: u32 = 0x0000_0001;
        const REPLACEFILE_IGNORE_MERGE_ERRORS: u32 = 0x0000_0002;

        if let Ok(k32) = unsafe { LoadLibraryW(w!("kernel32.dll")) }
            && let Some(proc) = unsafe { GetProcAddress(k32, s!("ReplaceFileW")) }
        {
            let f: ReplaceFileWFn = unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, ReplaceFileWFn>(proc)
            };
            let dest_w = HSTRING::from(dest_path.as_os_str());
            let tmp_w = HSTRING::from(tmp_path.as_os_str());
            let bak_w = HSTRING::from(backup_path.as_os_str());
            let ok = unsafe {
                f(
                    PCWSTR(dest_w.as_ptr()),
                    PCWSTR(tmp_w.as_ptr()),
                    PCWSTR(bak_w.as_ptr()),
                    REPLACEFILE_WRITE_THROUGH | REPLACEFILE_IGNORE_MERGE_ERRORS,
                    std::ptr::null(),
                    std::ptr::null(),
                )
            };
            if ok != 0 {
                return Ok(());
            }
        }

        // Respaldo seguro sin borrar dest_path antes de que el reemplazo tenga éxito.
        let _ = fs::copy(dest_path, backup_path);
        let mut prev_tmp = dest_path.as_os_str().to_os_string();
        prev_tmp.push(".prev");
        let prev_path = std::path::PathBuf::from(prev_tmp);
        if prev_path.exists() {
            let _ = fs::remove_file(&prev_path);
        }
        fs::rename(dest_path, &prev_path)
            .with_context(|| format!("No se pudo respaldar {:?}", dest_path))?;
        if let Err(err) = fs::rename(tmp_path, dest_path) {
            let _ = fs::rename(&prev_path, dest_path);
            return Err(err).with_context(|| format!("No se pudo guardar {:?}", dest_path));
        }
        let _ = fs::remove_file(&prev_path);
        Ok(())
    }

    // ---- Píldora flotante nativa (WM_PAINT + SetWindowRgn + WDA_EXCLUDEFROMCAPTURE) ----
    mod layered_pill {
        use super::super::{
            LayeredPillEvent, PILL_CTRL_CORE_H, PILL_CTRL_CORE_W, PILL_EXP_CORE_H, PILL_EXP_CORE_W,
            PILL_MINI_CORE_H, PILL_MINI_CORE_W, PILL_SHADOW_PAD, layered_pill_collapse_rect_ex,
            layered_pill_revoke_rect, layered_pill_stop_rect_ex, render_layered_pill_canvas_ex,
        };
        use crate::core::config::MonitorRect;
        use std::ffi::c_void;
        use std::mem::size_of;
        use std::sync::{Arc, Mutex, OnceLock};
        use std::time::{Duration, Instant};
        use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
        use windows::Win32::Graphics::Gdi::{
            BeginPaint, CreateRoundRectRgn, EndPaint, InvalidateRect, PAINTSTRUCT, SetWindowRgn,
            UpdateWindow,
        };
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
            GetMessageW, GetWindowRect, HWND_TOPMOST, MSG, PostMessageW, PostQuitMessage,
            RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow, TranslateMessage, WM_APP,
            WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
            WM_TIMER, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        };
        use windows::core::{HSTRING, PCWSTR, w};

        #[repr(C)]
        struct BitmapInfoHeader {
            bi_size: u32,
            bi_width: i32,
            bi_height: i32,
            bi_planes: u16,
            bi_bit_count: u16,
            bi_compression: u32,
            bi_size_image: u32,
            bi_x_pels_per_meter: i32,
            bi_y_pels_per_meter: i32,
            bi_clr_used: u32,
            bi_clr_important: u32,
        }

        #[repr(C)]
        struct BitmapInfo {
            bmi_header: BitmapInfoHeader,
            bmi_colors: [u32; 1],
        }

        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
            fn DeleteDC(hdc: *mut c_void) -> i32;
            fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
            fn DeleteObject(h: *mut c_void) -> i32;
            fn CreateDIBSection(
                hdc: *mut c_void,
                pbmi: *const BitmapInfo,
                usage: u32,
                ppv_bits: *mut *mut c_void,
                h_section: *mut c_void,
                offset: u32,
            ) -> *mut c_void;
            fn CreateFontW(
                height: i32,
                width: i32,
                escapement: i32,
                orientation: i32,
                weight: i32,
                italic: u32,
                underline: u32,
                strike_out: u32,
                charset: u32,
                out_precision: u32,
                clip_precision: u32,
                quality: u32,
                pitch_and_family: u32,
                face_name: *const u16,
            ) -> *mut c_void;
            fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
            fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
        }

        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetDC(hwnd: *mut c_void) -> *mut c_void;
            fn ReleaseDC(hwnd: *mut c_void, hdc: *mut c_void) -> i32;
            fn DrawTextW(
                hdc: *mut c_void,
                text: *const u16,
                cch: i32,
                rc: *mut RECT,
                format: u32,
            ) -> i32;
            fn SetDIBitsToDevice(
                hdc: *mut c_void,
                x_dest: i32,
                y_dest: i32,
                w: u32,
                h: u32,
                x_src: i32,
                y_src: i32,
                start_scan: u32,
                c_lines: u32,
                bits: *const c_void,
                pbmi: *const BitmapInfo,
                color_use: u32,
            ) -> i32;
            fn SetTimer(
                hwnd: *mut c_void,
                id_event: usize,
                elapse_ms: u32,
                timer_func: *const c_void,
            ) -> usize;
            fn KillTimer(hwnd: *mut c_void, id_event: usize) -> i32;
            fn SetCapture(hwnd: *mut c_void) -> *mut c_void;
            fn ReleaseCapture() -> i32;
        }

        const MSG_SHOW: u32 = WM_APP + 101;
        const MSG_UPDATE: u32 = WM_APP + 102;
        const MSG_HIDE: u32 = WM_APP + 103;
        const MSG_DESTROY: u32 = WM_APP + 104;
        const HOVER_TIMER_ID: usize = 1;
        const AUTO_COLLAPSE_DELAY: Duration = Duration::from_millis(380);
        const TRANSPARENT_BK: i32 = 1;
        const ANTIALIASED_QUALITY: u32 = 4;
        const DT_LEFT: u32 = 0x0000_0000;
        const DT_CENTER: u32 = 0x0000_0001;
        const DT_VCENTER: u32 = 0x0000_0004;
        const DT_SINGLELINE: u32 = 0x0000_0020;
        const DT_NOPREFIX: u32 = 0x0000_0800;
        const DT_END_ELLIPSIS: u32 = 0x0000_8000;

        type EventCb = Arc<dyn Fn(LayeredPillEvent) + Send + Sync>;

        struct PillShared {
            hwnd_raw: isize,
            visible: bool,
            generation: u64,
            minimized: bool,
            control_active: bool,
            auto_expanded: bool,
            leave_since: Option<Instant>,
            dark_mode: bool,
            peer_nick: String,
            duration_text: String,
            pos: Option<(i32, i32)>,
            work_areas: Vec<MonitorRect>,
            hover_stop: bool,
            hover_revoke: bool,
            hover_collapse: bool,
            hover_mini: bool,
            dragging: bool,
            drag_start_cursor: (i32, i32),
            drag_start_win: (i32, i32),
            drag_moved: bool,
            last_win_size: (i32, i32),
            frame_w: i32,
            frame_h: i32,
            frame_pixels: Vec<u32>,
            excluded_applied: bool,
            on_event: Option<EventCb>,
        }

        impl Default for PillShared {
            fn default() -> Self {
                Self {
                    hwnd_raw: 0,
                    visible: false,
                    generation: 0,
                    minimized: false,
                    control_active: false,
                    auto_expanded: false,
                    leave_since: None,
                    dark_mode: true,
                    peer_nick: String::new(),
                    duration_text: "00:00".to_string(),
                    pos: None,
                    work_areas: Vec::new(),
                    hover_stop: false,
                    hover_revoke: false,
                    hover_collapse: false,
                    hover_mini: false,
                    dragging: false,
                    drag_start_cursor: (0, 0),
                    drag_start_win: (0, 0),
                    drag_moved: false,
                    last_win_size: (0, 0),
                    frame_w: 0,
                    frame_h: 0,
                    frame_pixels: Vec::new(),
                    excluded_applied: false,
                    on_event: None,
                }
            }
        }

        static PILL_STATE: OnceLock<Mutex<PillShared>> = OnceLock::new();
        static PILL_THREAD: OnceLock<std::sync::atomic::AtomicIsize> = OnceLock::new();
        static PILL_INIT_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

        fn state() -> &'static Mutex<PillShared> {
            PILL_STATE.get_or_init(|| Mutex::new(PillShared::default()))
        }

        fn work_area_for(areas: &[MonitorRect], x: i32, y: i32) -> MonitorRect {
            areas
                .iter()
                .copied()
                .find(|m| x >= m.left && x < m.right && y >= m.top && y < m.bottom)
                .or_else(|| areas.first().copied())
                .unwrap_or(MonitorRect {
                    left: 0,
                    top: 0,
                    right: 1366,
                    bottom: 728,
                })
        }

        fn clamp_core_pos(
            x: i32,
            y: i32,
            core_w: i32,
            core_h: i32,
            work: MonitorRect,
        ) -> (i32, i32) {
            let max_x = (work.right - core_w - 8).max(work.left + 8);
            let max_y = (work.bottom - core_h - 8).max(work.top + 8);
            (x.clamp(work.left + 8, max_x), y.clamp(work.top + 8, max_y))
        }

        fn core_size(minimized: bool, control_active: bool) -> (i32, i32) {
            if minimized {
                (PILL_MINI_CORE_W, PILL_MINI_CORE_H)
            } else if control_active {
                (PILL_CTRL_CORE_W, PILL_CTRL_CORE_H)
            } else {
                (PILL_EXP_CORE_W, PILL_EXP_CORE_H)
            }
        }

        fn create_top_down_dib(
            mem_dc: *mut c_void,
            w: i32,
            h: i32,
        ) -> Option<(*mut c_void, *mut u32)> {
            let bmi = BitmapInfo {
                bmi_header: BitmapInfoHeader {
                    bi_size: size_of::<BitmapInfoHeader>() as u32,
                    bi_width: w,
                    bi_height: -h,
                    bi_planes: 1,
                    bi_bit_count: 32,
                    bi_compression: 0,
                    bi_size_image: 0,
                    bi_x_pels_per_meter: 0,
                    bi_y_pels_per_meter: 0,
                    bi_clr_used: 0,
                    bi_clr_important: 0,
                },
                bmi_colors: [0],
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let hbmp =
                unsafe { CreateDIBSection(mem_dc, &bmi, 0, &mut bits, std::ptr::null_mut(), 0) };
            if hbmp.is_null() || bits.is_null() {
                if !hbmp.is_null() {
                    unsafe {
                        DeleteObject(hbmp);
                    }
                }
                return None;
            }
            Some((hbmp, bits.cast::<u32>()))
        }

        struct TextDraw {
            rect: (i32, i32, i32, i32),
            px_height: i32,
            weight: i32,
            format: u32,
            color: (u8, u8, u8),
        }

        fn blend_text_mask(dst: &mut [u32], cw: i32, ch: i32, text: &str, style: TextDraw) {
            if text.is_empty() {
                return;
            }
            let wide: Vec<u16> = text.encode_utf16().collect();
            let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
            unsafe {
                let screen_dc = GetDC(std::ptr::null_mut());
                let mem_dc = CreateCompatibleDC(screen_dc);
                if mem_dc.is_null() {
                    ReleaseDC(std::ptr::null_mut(), screen_dc);
                    return;
                }
                if let Some((hbmp, bits_ptr)) = create_top_down_dib(mem_dc, cw, ch) {
                    let len = (cw * ch) as usize;
                    let mask = std::slice::from_raw_parts_mut(bits_ptr, len);
                    mask.fill(0);
                    let old_bmp = SelectObject(mem_dc, hbmp);
                    let font = CreateFontW(
                        -style.px_height,
                        0,
                        0,
                        0,
                        style.weight,
                        0,
                        0,
                        0,
                        1,
                        0,
                        0,
                        ANTIALIASED_QUALITY,
                        0,
                        face.as_ptr(),
                    );
                    let old_font = if !font.is_null() {
                        SelectObject(mem_dc, font)
                    } else {
                        std::ptr::null_mut()
                    };
                    SetBkMode(mem_dc, TRANSPARENT_BK);
                    SetTextColor(mem_dc, 0x00FF_FFFF);
                    let mut rc = RECT {
                        left: style.rect.0,
                        top: style.rect.1,
                        right: style.rect.2,
                        bottom: style.rect.3,
                    };
                    DrawTextW(
                        mem_dc,
                        wide.as_ptr(),
                        wide.len() as i32,
                        &mut rc,
                        style.format,
                    );
                    let (fr, fg, fb) = style.color;
                    for i in 0..len {
                        let px = mask[i];
                        if px == 0 {
                            continue;
                        }
                        let b = (px & 0xFF) as u8;
                        let g = ((px >> 8) & 0xFF) as u8;
                        let r = ((px >> 16) & 0xFF) as u8;
                        let cov = r.max(g).max(b) as f32 / 255.0;
                        super::super::blend_premul(&mut dst[i], fr, fg, fb, cov);
                    }
                    if !old_font.is_null() {
                        SelectObject(mem_dc, old_font);
                    }
                    if !font.is_null() {
                        DeleteObject(font);
                    }
                    SelectObject(mem_dc, old_bmp);
                    DeleteObject(hbmp);
                }
                DeleteDC(mem_dc);
                ReleaseDC(std::ptr::null_mut(), screen_dc);
            }
        }

        fn paint_pill(hwnd: HWND) {
            let snap = {
                let Ok(mut s) = state().lock() else {
                    return;
                };
                let (core_w, core_h) = core_size(s.minimized, s.control_active);
                let (cx, cy) = match s.pos {
                    Some((x, y)) => {
                        let w = work_area_for(&s.work_areas, x, y);
                        clamp_core_pos(x, y, core_w, core_h, w)
                    }
                    None => {
                        let w = work_area_for(&s.work_areas, 0, 0);
                        clamp_core_pos(
                            w.right - core_w - 24,
                            w.bottom - core_h - 24,
                            core_w,
                            core_h,
                            w,
                        )
                    }
                };
                s.pos = Some((cx, cy));
                (
                    s.minimized,
                    s.control_active,
                    s.dark_mode,
                    s.hover_stop,
                    s.hover_revoke,
                    s.hover_collapse,
                    s.hover_mini,
                    s.peer_nick.clone(),
                    s.duration_text.clone(),
                    cx,
                    cy,
                )
            };
            let (
                minimized,
                control_active,
                dark,
                h_stop,
                h_revoke,
                h_col,
                h_mini,
                nick,
                dur,
                core_x,
                core_y,
            ) = snap;
            let (cw, ch, mut pixels) = render_layered_pill_canvas_ex(
                minimized,
                control_active,
                dark,
                h_stop,
                h_revoke,
                h_col,
                h_mini,
            );

            if !minimized {
                let label = if control_active {
                    if nick.is_empty() {
                        "Control remoto activo".to_string()
                    } else {
                        format!("{nick} controlando")
                    }
                } else if nick.is_empty() {
                    "Compartiendo pantalla".to_string()
                } else {
                    format!("Compartiendo · {nick}")
                };
                let fg = if control_active {
                    if dark { (254, 243, 199) } else { (120, 53, 15) }
                } else if dark {
                    (244, 244, 245)
                } else {
                    (24, 24, 27)
                };
                let muted = if dark {
                    (161, 161, 170)
                } else {
                    (100, 116, 139)
                };
                let pad = PILL_SHADOW_PAD;
                let pill_h = if control_active {
                    PILL_CTRL_CORE_H
                } else {
                    PILL_EXP_CORE_H
                };
                let label_right = if control_active { 232 } else { 204 };
                let dur_left = if control_active { 234 } else { 206 };
                let dur_right = if control_active { 278 } else { 250 };
                blend_text_mask(
                    &mut pixels,
                    cw,
                    ch,
                    &label,
                    TextDraw {
                        rect: (pad + 32, pad, pad + label_right, pad + pill_h),
                        px_height: 13,
                        weight: 600,
                        format: DT_LEFT
                            | DT_VCENTER
                            | DT_SINGLELINE
                            | DT_NOPREFIX
                            | DT_END_ELLIPSIS,
                        color: fg,
                    },
                );
                blend_text_mask(
                    &mut pixels,
                    cw,
                    ch,
                    &dur,
                    TextDraw {
                        rect: (pad + dur_left, pad, pad + dur_right, pad + pill_h),
                        px_height: 12,
                        weight: 500,
                        format: DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        color: muted,
                    },
                );
                if control_active {
                    blend_text_mask(
                        &mut pixels,
                        cw,
                        ch,
                        "Detener control",
                        TextDraw {
                            rect: layered_pill_revoke_rect(),
                            px_height: 12,
                            weight: 600,
                            format: DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                            color: (255, 255, 255),
                        },
                    );
                }
                let stop_rc = layered_pill_stop_rect_ex(control_active);
                blend_text_mask(
                    &mut pixels,
                    cw,
                    ch,
                    "Desconectar",
                    TextDraw {
                        rect: stop_rc,
                        px_height: 12,
                        weight: 600,
                        format: DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        color: (255, 255, 255),
                    },
                );
            }

            let (core_w, core_h) = core_size(minimized, control_active);
            let mut core_pixels = vec![0u32; (core_w * core_h) as usize];
            let (base_r, base_g, base_b) = if dark {
                (24u8, 24u8, 27u8)
            } else {
                (255u8, 255u8, 255u8)
            };
            for y in 0..core_h {
                let sy = (y + PILL_SHADOW_PAD) as usize;
                let src_row = sy * (cw as usize);
                let dst_row = (y * core_w) as usize;
                for x in 0..core_w {
                    let px = pixels[src_row + (x + PILL_SHADOW_PAD) as usize];
                    let a = ((px >> 24) & 0xFF) as f32 / 255.0;
                    let r_pre = ((px >> 16) & 0xFF) as f32;
                    let g_pre = ((px >> 8) & 0xFF) as f32;
                    let b_pre = (px & 0xFF) as f32;
                    let inv = 1.0 - a;
                    let r = (r_pre + base_r as f32 * inv).round().clamp(0.0, 255.0) as u32;
                    let g = (g_pre + base_g as f32 * inv).round().clamp(0.0, 255.0) as u32;
                    let b = (b_pre + base_b as f32 * inv).round().clamp(0.0, 255.0) as u32;
                    core_pixels[dst_row + x as usize] = (0xFFu32 << 24) | (r << 16) | (g << 8) | b;
                }
            }

            let size_changed = if let Ok(mut s) = state().lock() {
                let changed = s.last_win_size != (core_w, core_h);
                s.last_win_size = (core_w, core_h);
                s.frame_w = core_w;
                s.frame_h = core_h;
                s.frame_pixels = core_pixels;
                changed
            } else {
                false
            };

            unsafe {
                let flags = if size_changed {
                    SWP_NOACTIVATE | SWP_FRAMECHANGED
                } else {
                    SWP_NOACTIVATE | SWP_NOSIZE
                };
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    core_x,
                    core_y,
                    core_w,
                    core_h,
                    flags,
                );
                if size_changed {
                    let rgn = CreateRoundRectRgn(0, 0, core_w + 1, core_h + 1, core_h, core_h);
                    if !rgn.is_invalid() && SetWindowRgn(hwnd, Some(rgn), true) == 0 {
                        let _ = windows::Win32::Graphics::Gdi::DeleteObject(rgn.into());
                    }
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
                let _ = UpdateWindow(hwnd);
            }
        }

        fn hit_rect(px: i32, py: i32, rc: (i32, i32, i32, i32)) -> bool {
            px >= rc.0 && px < rc.2 && py >= rc.1 && py < rc.3
        }

        fn cursor_in_canvas(hwnd: HWND) -> Option<(i32, i32)> {
            let mut pt = POINT::default();
            let mut wr = RECT::default();
            unsafe {
                GetCursorPos(&mut pt).ok()?;
                GetWindowRect(hwnd, &mut wr).ok()?;
            }
            Some((
                pt.x - wr.left + PILL_SHADOW_PAD,
                pt.y - wr.top + PILL_SHADOW_PAD,
            ))
        }

        fn switch_mode_right_anchored(hwnd: HWND, minimized: bool, auto_exp: bool, emit: bool) {
            let cb_opt = if let Ok(mut s) = state().lock() {
                if s.minimized == minimized {
                    s.auto_expanded = auto_exp;
                    return;
                }
                let (old_w, _) = core_size(s.minimized, s.control_active);
                let (new_w, new_h) = core_size(minimized, s.control_active);
                if let Some((ox, oy)) = s.pos {
                    let right = ox + old_w;
                    let w = work_area_for(&s.work_areas, right - new_w, oy);
                    s.pos = Some(clamp_core_pos(right - new_w, oy, new_w, new_h, w));
                }
                s.minimized = minimized;
                s.auto_expanded = auto_exp;
                s.leave_since = None;
                s.hover_stop = false;
                s.hover_revoke = false;
                s.hover_collapse = false;
                s.hover_mini = false;
                if emit { s.on_event.clone() } else { None }
            } else {
                None
            };
            paint_pill(hwnd);
            if let Some(cb) = cb_opt {
                cb(LayeredPillEvent::ModeChanged { minimized });
            }
        }

        unsafe extern "system" fn pill_wndproc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            match msg {
                MSG_SHOW => {
                    let req_gen = wparam.0 as u64;
                    let should_show = state()
                        .lock()
                        .map(|s| s.visible && s.generation == req_gen)
                        .unwrap_or(false);
                    if !should_show {
                        return LRESULT(0);
                    }
                    paint_pill(hwnd);
                    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
                    let _ = unsafe {
                        SetWindowPos(
                            hwnd,
                            Some(HWND_TOPMOST),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
                        )
                    };
                    // Excluir de la captura después de ShowWindow sobre ventana no-layered para
                    // evitar error_exclude=8 (ERROR_NOT_ENOUGH_MEMORY) en drivers Intel UHD.
                    let excl_ok = super::exclude_hwnd_from_capture(hwnd, "LanEcoLayeredPill");
                    if let Ok(mut s) = state().lock()
                        && s.visible
                        && s.generation == req_gen
                    {
                        s.excluded_applied = excl_ok;
                    }
                    unsafe {
                        SetTimer(hwnd.0, HOVER_TIMER_ID, 80, std::ptr::null());
                    }
                    LRESULT(0)
                }
                MSG_UPDATE => {
                    let req_gen = wparam.0 as u64;
                    let active = state()
                        .lock()
                        .map(|s| s.visible && s.generation == req_gen)
                        .unwrap_or(false);
                    if !active {
                        return LRESULT(0);
                    }
                    paint_pill(hwnd);
                    let need_excl = state()
                        .lock()
                        .map(|s| s.visible && s.generation == req_gen && !s.excluded_applied)
                        .unwrap_or(false);
                    if need_excl {
                        let excl_ok = super::exclude_hwnd_from_capture(hwnd, "LanEcoLayeredPill");
                        if let Ok(mut s) = state().lock()
                            && s.visible
                            && s.generation == req_gen
                        {
                            s.excluded_applied = excl_ok;
                        }
                    }
                    LRESULT(0)
                }
                MSG_HIDE => {
                    unsafe {
                        KillTimer(hwnd.0, HOVER_TIMER_ID);
                    }
                    let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                    LRESULT(0)
                }
                MSG_DESTROY => {
                    unsafe {
                        KillTimer(hwnd.0, HOVER_TIMER_ID);
                        let _ = ShowWindow(hwnd, SW_HIDE);
                        let _ = DestroyWindow(hwnd);
                        PostQuitMessage(0);
                    }
                    LRESULT(0)
                }
                WM_DISPLAYCHANGE => {
                    let areas = super::enumerate_monitor_work_areas();
                    let still_visible = if let Ok(mut s) = state().lock() {
                        s.work_areas = areas;
                        if let Some((ox, oy)) = s.pos {
                            let (cw, ch) = core_size(s.minimized, s.control_active);
                            let w = work_area_for(&s.work_areas, ox, oy);
                            s.pos = Some(clamp_core_pos(ox, oy, cw, ch, w));
                        }
                        s.visible
                    } else {
                        false
                    };
                    if still_visible {
                        paint_pill(hwnd);
                        let excl_ok = super::exclude_hwnd_from_capture(hwnd, "LanEcoLayeredPill");
                        if let Ok(mut s) = state().lock() {
                            s.excluded_applied = excl_ok;
                        }
                    }
                    LRESULT(0)
                }
                WM_ERASEBKGND => LRESULT(1),
                WM_PAINT => {
                    let mut ps = PAINTSTRUCT::default();
                    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
                    if !hdc.0.is_null()
                        && let Ok(s) = state().lock()
                        && s.frame_w > 0
                        && s.frame_h > 0
                        && s.frame_pixels.len() == (s.frame_w * s.frame_h) as usize
                    {
                        let bmi = BitmapInfo {
                            bmi_header: BitmapInfoHeader {
                                bi_size: size_of::<BitmapInfoHeader>() as u32,
                                bi_width: s.frame_w,
                                bi_height: -s.frame_h,
                                bi_planes: 1,
                                bi_bit_count: 32,
                                bi_compression: 0,
                                bi_size_image: 0,
                                bi_x_pels_per_meter: 0,
                                bi_y_pels_per_meter: 0,
                                bi_clr_used: 0,
                                bi_clr_important: 0,
                            },
                            bmi_colors: [0],
                        };
                        unsafe {
                            SetDIBitsToDevice(
                                hdc.0,
                                0,
                                0,
                                s.frame_w as u32,
                                s.frame_h as u32,
                                0,
                                0,
                                0,
                                s.frame_h as u32,
                                s.frame_pixels.as_ptr().cast(),
                                &bmi,
                                0,
                            );
                        }
                    }
                    let _ = unsafe { EndPaint(hwnd, &ps) };
                    LRESULT(0)
                }
                WM_TIMER if wparam.0 == HOVER_TIMER_ID => {
                    let Some((lx, ly)) = cursor_in_canvas(hwnd) else {
                        return LRESULT(0);
                    };
                    let mut repaint = false;
                    let mut do_expand = false;
                    let mut do_collapse = false;
                    if let Ok(mut s) = state().lock() {
                        if !s.visible || s.dragging {
                            return LRESULT(0);
                        }
                        let (cw, ch) = core_size(s.minimized, s.control_active);
                        let in_core = lx >= PILL_SHADOW_PAD
                            && lx < PILL_SHADOW_PAD + cw
                            && ly >= PILL_SHADOW_PAD
                            && ly < PILL_SHADOW_PAD + ch;
                        if s.minimized {
                            if in_core {
                                do_expand = true;
                            } else if s.hover_mini {
                                s.hover_mini = false;
                                repaint = true;
                            }
                        } else {
                            let hr =
                                s.control_active && hit_rect(lx, ly, layered_pill_revoke_rect());
                            let hs = hit_rect(lx, ly, layered_pill_stop_rect_ex(s.control_active));
                            let hc =
                                hit_rect(lx, ly, layered_pill_collapse_rect_ex(s.control_active));
                            if hs != s.hover_stop || hr != s.hover_revoke || hc != s.hover_collapse
                            {
                                s.hover_stop = hs;
                                s.hover_revoke = hr;
                                s.hover_collapse = hc;
                                repaint = true;
                            }
                            if s.auto_expanded {
                                if in_core {
                                    s.leave_since = None;
                                } else {
                                    let now = Instant::now();
                                    let since = *s.leave_since.get_or_insert(now);
                                    if now.duration_since(since) >= AUTO_COLLAPSE_DELAY {
                                        do_collapse = true;
                                    }
                                }
                            }
                        }
                    }
                    if do_expand {
                        switch_mode_right_anchored(hwnd, false, true, false);
                    } else if do_collapse {
                        switch_mode_right_anchored(hwnd, true, false, false);
                    } else if repaint {
                        paint_pill(hwnd);
                    }
                    LRESULT(0)
                }
                WM_LBUTTONDOWN => {
                    let lx = (lparam.0 & 0xFFFF) as i16 as i32 + PILL_SHADOW_PAD;
                    let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 + PILL_SHADOW_PAD;
                    let action = if let Ok(mut s) = state().lock() {
                        if !s.minimized
                            && s.control_active
                            && hit_rect(lx, ly, layered_pill_revoke_rect())
                        {
                            (3u8, s.on_event.clone())
                        } else if !s.minimized
                            && hit_rect(lx, ly, layered_pill_stop_rect_ex(s.control_active))
                        {
                            (1u8, s.on_event.clone())
                        } else if !s.minimized
                            && hit_rect(lx, ly, layered_pill_collapse_rect_ex(s.control_active))
                        {
                            (2u8, None)
                        } else {
                            let mut cur = POINT::default();
                            let _ = unsafe { GetCursorPos(&mut cur) };
                            s.dragging = true;
                            s.drag_moved = false;
                            s.auto_expanded = false;
                            s.leave_since = None;
                            s.drag_start_cursor = (cur.x, cur.y);
                            s.drag_start_win = s.pos.unwrap_or((cur.x, cur.y));
                            unsafe {
                                SetCapture(hwnd.0);
                            }
                            (0u8, None)
                        }
                    } else {
                        (0u8, None)
                    };
                    match action.0 {
                        1 => {
                            if let Some(cb) = action.1 {
                                cb(LayeredPillEvent::StopClicked);
                            }
                        }
                        3 => {
                            if let Some(cb) = action.1 {
                                cb(LayeredPillEvent::RevokeControlClicked);
                            }
                        }
                        2 => switch_mode_right_anchored(hwnd, true, false, true),
                        _ => {}
                    }
                    LRESULT(0)
                }
                WM_MOUSEMOVE => {
                    let move_pos = if let Ok(mut s) = state().lock() {
                        if !s.dragging {
                            None
                        } else {
                            let mut cur = POINT::default();
                            if unsafe { GetCursorPos(&mut cur) }.is_err() {
                                None
                            } else {
                                let dx = cur.x - s.drag_start_cursor.0;
                                let dy = cur.y - s.drag_start_cursor.1;
                                if dx.abs() > 4 || dy.abs() > 4 {
                                    s.drag_moved = true;
                                }
                                let (cw, ch) = core_size(s.minimized, s.control_active);
                                let w = work_area_for(&s.work_areas, cur.x, cur.y);
                                let nx = s.drag_start_win.0 + dx;
                                let ny = s.drag_start_win.1 + dy;
                                let clamped = clamp_core_pos(nx, ny, cw, ch, w);
                                s.pos = Some(clamped);
                                Some(clamped)
                            }
                        }
                    } else {
                        None
                    };
                    if let Some((cx, cy)) = move_pos {
                        let _ = unsafe {
                            SetWindowPos(
                                hwnd,
                                Some(HWND_TOPMOST),
                                cx,
                                cy,
                                0,
                                0,
                                SWP_NOACTIVATE | SWP_NOSIZE,
                            )
                        };
                    }
                    LRESULT(0)
                }
                WM_LBUTTONUP => {
                    let end = if let Ok(mut s) = state().lock() {
                        if !s.dragging {
                            None
                        } else {
                            s.dragging = false;
                            unsafe {
                                ReleaseCapture();
                            }
                            Some((s.drag_moved, s.minimized, s.pos, s.on_event.clone()))
                        }
                    } else {
                        None
                    };
                    if let Some((moved, minimized, pos, cb_opt)) = end {
                        if moved {
                            if let (Some((x, y)), Some(cb)) = (pos, cb_opt) {
                                cb(LayeredPillEvent::Moved { x, y });
                            }
                        } else if minimized {
                            switch_mode_right_anchored(hwnd, false, false, true);
                        }
                    }
                    LRESULT(0)
                }
                _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }

        fn ensure_thread_and_hwnd() -> isize {
            let init_lock = PILL_INIT_LOCK.get_or_init(|| Mutex::new(()));
            let _guard = init_lock.lock().unwrap_or_else(|e| e.into_inner());
            let slot = PILL_THREAD.get_or_init(|| std::sync::atomic::AtomicIsize::new(0));
            let cur = slot.load(std::sync::atomic::Ordering::Acquire);
            if cur != 0 {
                return cur;
            }
            let (tx, rx) = std::sync::mpsc::sync_channel::<isize>(1);
            let _ = std::thread::Builder::new()
                .name("laneco-layered-pill".to_string())
                .spawn(move || unsafe {
                    let hinst = GetModuleHandleW(None).unwrap_or_default();
                    let cls = w!("LanEcoLayeredPill");
                    let wc = WNDCLASSEXW {
                        cbSize: size_of::<WNDCLASSEXW>() as u32,
                        lpfnWndProc: Some(pill_wndproc),
                        hInstance: hinst.into(),
                        lpszClassName: cls,
                        ..Default::default()
                    };
                    let _ = RegisterClassExW(&wc);
                    let title = HSTRING::from("LanEco Privacy Pill");
                    let hwnd_res = CreateWindowExW(
                        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                        cls,
                        PCWSTR(title.as_ptr()),
                        WS_POPUP,
                        0,
                        0,
                        10,
                        10,
                        None,
                        None,
                        Some(hinst.into()),
                        None,
                    );
                    let hwnd = match hwnd_res {
                        Ok(h) if !h.0.is_null() => h,
                        _ => {
                            let _ = tx.send(0);
                            return;
                        }
                    };
                    if let Ok(mut s) = state().lock() {
                        s.hwnd_raw = hwnd.0 as isize;
                    }
                    let _ = tx.send(hwnd.0 as isize);
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                });
            let hwnd_raw = rx.recv_timeout(Duration::from_secs(2)).unwrap_or(0);
            if hwnd_raw != 0 {
                slot.store(hwnd_raw, std::sync::atomic::Ordering::Release);
            }
            hwnd_raw
        }

        pub fn show(
            peer_nick: &str,
            duration_text: &str,
            minimized: bool,
            dark_mode: bool,
            pos: Option<(i32, i32)>,
            work_areas: Vec<MonitorRect>,
            on_event: EventCb,
        ) -> bool {
            let hwnd_raw = ensure_thread_and_hwnd();
            if hwnd_raw == 0 {
                return false;
            }
            let req_gen = if let Ok(mut s) = state().lock() {
                s.generation = s.generation.wrapping_add(1);
                s.visible = true;
                s.minimized = minimized;
                s.auto_expanded = false;
                s.leave_since = None;
                s.dark_mode = dark_mode;
                s.peer_nick = peer_nick.to_string();
                s.duration_text = duration_text.to_string();
                s.pos = pos;
                s.work_areas = work_areas;
                s.hover_stop = false;
                s.hover_revoke = false;
                s.hover_collapse = false;
                s.hover_mini = false;
                s.on_event = Some(on_event);
                s.generation
            } else {
                return false;
            };
            let _ = unsafe {
                PostMessageW(
                    Some(HWND(hwnd_raw as *mut c_void)),
                    MSG_SHOW,
                    WPARAM(req_gen as usize),
                    LPARAM(0),
                )
            };
            true
        }

        pub fn update(peer_nick: &str, duration_text: &str, dark_mode: bool, control_active: bool) {
            let (hwnd_raw, req_gen) = if let Ok(mut s) = state().lock() {
                if !s.visible {
                    return;
                }
                if s.control_active != control_active && !s.minimized {
                    let (old_w, _) = core_size(false, s.control_active);
                    let (new_w, new_h) = core_size(false, control_active);
                    if let Some((ox, oy)) = s.pos {
                        let right = ox + old_w;
                        let w = work_area_for(&s.work_areas, right - new_w, oy);
                        s.pos = Some(clamp_core_pos(right - new_w, oy, new_w, new_h, w));
                    }
                    s.hover_stop = false;
                    s.hover_revoke = false;
                    s.hover_collapse = false;
                }
                s.peer_nick = peer_nick.to_string();
                s.duration_text = duration_text.to_string();
                s.dark_mode = dark_mode;
                s.control_active = control_active;
                (s.hwnd_raw, s.generation)
            } else {
                return;
            };
            if hwnd_raw != 0 {
                let _ = unsafe {
                    PostMessageW(
                        Some(HWND(hwnd_raw as *mut c_void)),
                        MSG_UPDATE,
                        WPARAM(req_gen as usize),
                        LPARAM(0),
                    )
                };
            }
        }

        pub fn hide() {
            let hwnd_raw = if let Ok(mut s) = state().lock() {
                s.generation = s.generation.wrapping_add(1);
                s.visible = false;
                s.control_active = false;
                s.dragging = false;
                s.auto_expanded = false;
                s.leave_since = None;
                s.hwnd_raw
            } else {
                return;
            };
            if hwnd_raw != 0 {
                let _ = unsafe {
                    PostMessageW(
                        Some(HWND(hwnd_raw as *mut c_void)),
                        MSG_HIDE,
                        WPARAM(0),
                        LPARAM(0),
                    )
                };
            }
        }

        pub fn destroy() {
            let init_lock = PILL_INIT_LOCK.get_or_init(|| Mutex::new(()));
            let _guard = init_lock.lock().unwrap_or_else(|e| e.into_inner());
            let hwnd_raw = if let Ok(mut s) = state().lock() {
                s.generation = s.generation.wrapping_add(1);
                s.visible = false;
                s.control_active = false;
                s.dragging = false;
                s.auto_expanded = false;
                s.leave_since = None;
                s.on_event = None;
                let h = s.hwnd_raw;
                s.hwnd_raw = 0;
                h
            } else {
                return;
            };
            if let Some(slot) = PILL_THREAD.get() {
                slot.store(0, std::sync::atomic::Ordering::Release);
            }
            if hwnd_raw != 0 {
                let _ = unsafe {
                    PostMessageW(
                        Some(HWND(hwnd_raw as *mut c_void)),
                        MSG_DESTROY,
                        WPARAM(0),
                        LPARAM(0),
                    )
                };
            }
        }
    }

    pub fn show_layered_pill(
        peer_nick: &str,
        duration_text: &str,
        minimized: bool,
        dark_mode: bool,
        pos: Option<(i32, i32)>,
        work_areas: Vec<MonitorRect>,
        on_event: std::sync::Arc<dyn Fn(super::LayeredPillEvent) + Send + Sync>,
    ) -> bool {
        layered_pill::show(
            peer_nick,
            duration_text,
            minimized,
            dark_mode,
            pos,
            work_areas,
            on_event,
        )
    }

    pub fn update_layered_pill(
        peer_nick: &str,
        duration_text: &str,
        dark_mode: bool,
        control_active: bool,
    ) {
        layered_pill::update(peer_nick, duration_text, dark_mode, control_active);
    }

    pub fn hide_layered_pill() {
        layered_pill::hide();
    }

    pub fn destroy_layered_pill() {
        layered_pill::destroy();
    }
}

#[cfg(not(windows))]
mod win32_impl {
    use super::{BackdropReport, WinSystemEvent, WindowPlacementSnapshot};
    use crate::core::config::MonitorRect;
    use anyhow::{Context, Result};
    use std::fs;
    use std::sync::mpsc::Sender;

    pub struct SingleInstanceGuard;
    pub struct LiveMicCapture;
    impl LiveMicCapture {
        pub fn start<F>(_on_frame: F) -> Result<Self>
        where
            F: FnMut(Vec<u8>) + Send + 'static,
        {
            Ok(Self)
        }
        pub fn stop(&self) {}
    }
    pub fn attach_or_alloc_console() {}
    pub fn try_acquire_profile_mutex(_profile: &str) -> Result<Option<SingleInstanceGuard>> {
        Ok(Some(SingleInstanceGuard))
    }
    pub fn idle_seconds() -> u64 {
        0
    }
    pub fn is_windows_dark_mode() -> bool {
        false
    }
    pub fn windows_accent_color_rgb() -> (u8, u8, u8) {
        super::DEFAULT_ACCENT_RGB
    }
    pub fn is_windows_24h_time() -> bool {
        true
    }
    pub fn local_utc_offset_secs() -> i64 {
        0
    }
    pub fn is_windows_reduced_motion() -> bool {
        false
    }
    pub fn is_windows_transparency_enabled() -> bool {
        false
    }
    pub fn is_windows_high_contrast() -> bool {
        false
    }
    pub fn is_windows_remote_session() -> bool {
        false
    }
    pub fn is_on_battery_saver() -> bool {
        false
    }
    pub fn system_ram_mb() -> u64 {
        0
    }
    pub fn show_fatal_error_dialog(message: &str, log_path: Option<&std::path::Path>) {
        if let Some(p) = log_path {
            eprintln!("Error fatal: {message}\nLog: {}", p.display());
        } else {
            eprintln!("Error fatal: {message}");
        }
    }
    pub fn set_windows_startup(_e: bool, _p: &str, _m: bool) -> Result<()> {
        Ok(())
    }
    pub fn set_explorer_context_menu(_e: bool, _p: &str, _portable: bool) -> Result<()> {
        Ok(())
    }
    pub fn is_firewall_rule_present() -> bool {
        true
    }
    pub fn request_firewall_rule_uac() -> Result<()> {
        Ok(())
    }
    pub fn is_current_process_elevated() -> bool {
        false
    }
    pub fn relaunch_self_as_admin(_profile_name: &str, _portable: bool) -> Result<()> {
        Err(anyhow!("Elevación UAC solo disponible en Windows"))
    }
    pub fn register_windows_toast_identity(_app_name: &str) {}
    pub fn show_toast_notification(_title: &str, _body: &str) {}
    pub fn flash_taskbar_by_title(_title: &str) {}
    pub fn shake_window_by_title(_title: &str) {}
    pub fn open_external_url(_url: &str) -> Result<()> {
        Ok(())
    }
    pub fn open_local_file(_path: &std::path::Path) -> Result<()> {
        Ok(())
    }
    pub fn reveal_in_explorer(_path: &std::path::Path) -> Result<()> {
        Ok(())
    }
    pub fn enable_drag_drop_by_title(_title: &str) {}
    pub fn set_window_icon_by_title(_title: &str) {}
    pub fn get_cursor_screen_pos() -> Option<(i32, i32)> {
        None
    }
    pub fn get_raw_window_rect_by_title(_title: &str) -> Option<(i32, i32, u32, u32)> {
        None
    }
    pub fn focus_window_by_title(_title: &str) {}
    pub fn position_and_round_pill_window(
        _title: &str,
        _x: i32,
        _y: i32,
        _w: u32,
        _h: u32,
        _corner_radius: u32,
    ) {
    }
    pub(crate) fn read_clipboard_png_raw() -> Option<Vec<u8>> {
        None
    }
    pub fn set_window_appearance_by_title(
        _title: &str,
        _requested_material: u8,
        _is_dark: bool,
        _force: bool,
    ) -> BackdropReport {
        BackdropReport {
            requested_material: 0,
            effective_material: 0,
            message: "Efectos de ventana solo disponibles en Windows 11".to_string(),
        }
    }
    pub fn enumerate_monitor_work_areas() -> Vec<MonitorRect> {
        Vec::new()
    }
    pub fn get_window_placement_by_title(_title: &str) -> Option<WindowPlacementSnapshot> {
        None
    }
    pub fn apply_window_geometry_by_title(
        _title: &str,
        _x: i32,
        _y: i32,
        _width: u32,
        _height: u32,
        _maximized: bool,
    ) {
    }
    pub fn start_system_event_listener(_hotkey_spec: String, _tx: Sender<WinSystemEvent>) {}
    pub fn open_native_emoji_picker() {}
    pub fn start_voice_recording() -> Result<()> {
        Err(anyhow::anyhow!(
            "Grabación de voz solo disponible en Windows"
        ))
    }
    pub fn stop_and_save_voice_recording(_dest: &std::path::Path) -> Result<()> {
        Err(anyhow::anyhow!(
            "Grabación de voz solo disponible en Windows"
        ))
    }
    pub fn cancel_voice_recording() {}
    pub fn is_fullscreen_app_active(_own_title: &str) -> bool {
        false
    }
    pub fn is_ptt_hotkey_pressed(_spec: &str) -> bool {
        false
    }
    pub fn local_hour_24() -> u8 {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        ((secs / 3600) % 24) as u8
    }
    pub fn dpapi_protect(_plaintext: &[u8]) -> Result<Vec<u8>> {
        Err(anyhow::anyhow!("DPAPI solo disponible en Windows"))
    }
    pub fn dpapi_unprotect(_ciphertext: &[u8]) -> Result<Vec<u8>> {
        Err(anyhow::anyhow!("DPAPI solo disponible en Windows"))
    }
    pub fn restrict_profile_dir_acl(_dir: &std::path::Path) {}
    pub fn apply_zone_identifier_ads(_path: &std::path::Path) -> std::io::Result<()> {
        Ok(())
    }
    pub fn available_disk_space_bytes(_dir: &std::path::Path) -> Result<u64> {
        Ok(u64::MAX)
    }
    pub fn replace_file_with_backup(
        tmp_path: &std::path::Path,
        dest_path: &std::path::Path,
        backup_path: &std::path::Path,
    ) -> Result<()> {
        if dest_path.exists() {
            let _ = fs::copy(dest_path, backup_path);
        }
        fs::rename(tmp_path, dest_path)
            .with_context(|| format!("No se pudo guardar {:?}", dest_path))
    }
    pub fn set_remote_stop_hotkey_active(_active: bool) {}
    pub fn set_remote_control_brake_hotkey_active(_active: bool) {}
    pub fn show_layered_pill(
        _peer_nick: &str,
        _duration_text: &str,
        _minimized: bool,
        _dark_mode: bool,
        _pos: Option<(i32, i32)>,
        _work_areas: Vec<MonitorRect>,
        _on_event: std::sync::Arc<dyn Fn(super::LayeredPillEvent) + Send + Sync>,
    ) -> bool {
        false
    }
    pub fn update_layered_pill(
        _peer_nick: &str,
        _duration_text: &str,
        _dark_mode: bool,
        _control_active: bool,
    ) {
    }
    pub fn hide_layered_pill() {}
    pub fn destroy_layered_pill() {}
}

pub use win32_impl::{
    LiveMicCapture, apply_window_geometry_by_title, apply_zone_identifier_ads,
    attach_or_alloc_console, available_disk_space_bytes, cancel_voice_recording,
    destroy_layered_pill, dpapi_protect, dpapi_unprotect, enable_drag_drop_by_title,
    enumerate_monitor_work_areas, flash_taskbar_by_title, focus_window_by_title,
    get_cursor_screen_pos, get_raw_window_rect_by_title, get_window_placement_by_title,
    hide_layered_pill, idle_seconds, is_current_process_elevated, is_firewall_rule_present,
    is_fullscreen_app_active, is_on_battery_saver, is_ptt_hotkey_pressed, is_windows_24h_time,
    is_windows_dark_mode, is_windows_high_contrast, is_windows_reduced_motion,
    is_windows_remote_session, is_windows_transparency_enabled, local_hour_24,
    local_utc_offset_secs, open_external_url, open_local_file, open_native_emoji_picker,
    position_and_round_pill_window, register_windows_toast_identity, relaunch_self_as_admin,
    replace_file_with_backup, request_firewall_rule_uac, restrict_profile_dir_acl,
    reveal_in_explorer, set_explorer_context_menu, set_remote_control_brake_hotkey_active,
    set_remote_stop_hotkey_active, set_window_appearance_by_title, set_window_icon_by_title,
    set_windows_startup, shake_window_by_title, show_fatal_error_dialog, show_layered_pill,
    show_toast_notification, start_system_event_listener, start_voice_recording,
    stop_and_save_voice_recording, system_ram_mb, try_acquire_profile_mutex, update_layered_pill,
    windows_accent_color_rgb,
};

#[derive(Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct PillLifecycleState {
    visible: bool,
    generation: u64,
    control_active: bool,
}

#[cfg_attr(not(test), allow(dead_code))]
impl PillLifecycleState {
    pub(crate) fn begin_show(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.visible = true;
        self.generation
    }

    pub(crate) fn begin_hide(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.visible = false;
        self.control_active = false;
    }

    pub(crate) fn should_apply(&self, req_gen: u64) -> bool {
        self.visible && self.generation == req_gen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dwm_abgr_and_colorization_rgb() {
        // 0xAABBGGRR -> R=0xD4, G=0x78, B=0x00
        assert_eq!(parse_dwm_abgr_to_rgb(0xFF00_78D4), (0xD4, 0x78, 0x00));
        // #0078D4 en ABGR es 0xFFD47800
        assert_eq!(parse_dwm_abgr_to_rgb(0xFFD4_7800), (0x00, 0x78, 0xD4));
        // ColorizationColor es 0xAARRGGBB
        assert_eq!(
            parse_dwm_colorization_to_rgb(0xC400_78D4),
            (0x00, 0x78, 0xD4)
        );
    }

    #[test]
    fn detects_windows_time_format_12h_and_24h() {
        assert_eq!(parse_windows_is_24h(Some("1"), Some("HH:mm")), Some(true));
        assert_eq!(
            parse_windows_is_24h(Some("0"), Some("h:mm tt")),
            Some(false)
        );
        assert_eq!(parse_windows_is_24h(Some("1"), None), Some(true));
        assert_eq!(parse_windows_is_24h(Some("0"), None), Some(false));
        assert_eq!(parse_windows_is_24h(None, None), None);
    }

    #[test]
    fn computes_days_from_civil_correctly() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2022, 1, 8), 19_000);
    }

    #[test]
    fn parses_f9_function_keys_named_keys_and_rejects_invalid_specs() {
        let f9 = parse_hotkey_spec("F9").expect("F9 válido");
        assert_eq!(f9.vk, 0x78);
        assert!(!f9.ctrl && !f9.alt && !f9.shift && !f9.win);

        let f1 = parse_hotkey_spec("F1").expect("F1 válido");
        assert_eq!(f1.vk, 0x70);
        let f24 = parse_hotkey_spec("Ctrl+Alt+F24").expect("Ctrl+Alt+F24 válido");
        assert_eq!(f24.vk, 0x87);
        assert!(f24.ctrl && f24.alt);

        let sp = parse_hotkey_spec("Espacio").expect("Espacio válido");
        assert_eq!(sp.vk, 0x20);
        let combo = parse_hotkey_spec("Ctrl+Shift+L").expect("Ctrl+Shift+L válido");
        assert_eq!(combo.vk, u32::from(b'L'));
        assert!(combo.ctrl && combo.shift);

        assert!(parse_hotkey_spec("").is_err());
        assert!(parse_hotkey_spec("Ctrl+Alt").is_err());
        assert!(parse_hotkey_spec("TeclaInventada").is_err());
        assert!(parse_hotkey_spec("F25").is_err());
    }

    #[test]
    fn builds_explorer_send_command_and_registry_keys() {
        let keys = explorer_registry_subkeys();
        assert_eq!(
            keys,
            [
                r"HKCU\Software\Classes\*\shell\LanEcoSend",
                r"HKCU\Software\Classes\Directory\shell\LanEcoSend",
            ]
        );
        let cmd_std = build_explorer_send_command(
            Path::new(r"\\?\C:\Apps\LanEco\laneco.exe"),
            "mi perfil",
            false,
        );
        assert_eq!(
            cmd_std,
            "\"C:\\Apps\\LanEco\\laneco.exe\" --profile \"mi_perfil\" --send-files \"%1\""
        );
        let cmd_port =
            build_explorer_send_command(Path::new(r"C:\Portable\laneco.exe"), "default", true);
        assert_eq!(
            cmd_port,
            "\"C:\\Portable\\laneco.exe\" --profile \"default\" --portable --send-files \"%1\""
        );
    }

    #[test]
    fn layered_pill_canvas_has_smooth_antialiased_edges() {
        let (mw, mh, mini) =
            render_layered_pill_canvas_ex(true, false, true, false, false, false, false);
        assert_eq!((mw, mh), layered_pill_canvas_size_ex(true, false));
        let mini_alphas: Vec<u8> = mini.iter().map(|px| (px >> 24) as u8).collect();
        // Esquinas totalmente transparentes y borde suavizado (no máscara binaria).
        assert_eq!(mini_alphas[0], 0);
        assert!(mini_alphas.iter().any(|&a| a > 0 && a < 255));
        assert!(mini_alphas.iter().any(|&a| a >= 230));

        let (ew, eh, exp) =
            render_layered_pill_canvas_ex(false, false, false, true, false, true, false);
        assert_eq!((ew, eh), layered_pill_canvas_size_ex(false, false));
        let exp_alphas: Vec<u8> = exp.iter().map(|px| (px >> 24) as u8).collect();
        assert_eq!(exp_alphas[0], 0);
        assert!(exp_alphas.iter().any(|&a| a > 0 && a < 255));
        let (sl, st, sr, sb) = layered_pill_stop_rect_ex(false);
        assert!(sr > sl && sb > st && sr < ew && sb < eh);
        let (cl, ct, cr, cb) = layered_pill_collapse_rect_ex(false);
        assert!(cr > cl && cb > ct && cr < ew && cb < eh);

        let (cw, ch, ctrl) =
            render_layered_pill_canvas_ex(false, true, true, false, true, false, false);
        assert_eq!((cw, ch), layered_pill_canvas_size_ex(false, true));
        assert!(cw > ew);
        assert_eq!((ctrl[0] >> 24) as u8, 0);
        let (rl, rt, rr, rb) = layered_pill_revoke_rect();
        let (csl, cst, csr, csb) = layered_pill_stop_rect_ex(true);
        let (ccl, cct, ccr, ccb) = layered_pill_collapse_rect_ex(true);
        assert!(rr > rl && rb > rt && rr < csl);
        assert!(csr > csl && csb > cst && csr < ccl);
        assert!(ccr > ccl && ccb > cct && ccr < cw && ccb < ch);
    }

    #[test]
    fn pill_lifecycle_rejects_stale_show_and_hide_races() {
        let mut st = PillLifecycleState::default();
        let g1 = st.begin_show();
        assert!(st.should_apply(g1));
        st.control_active = true;
        // Un hide invalida cualquier MSG_SHOW/MSG_UPDATE previo aún en cola.
        st.begin_hide();
        assert!(!st.should_apply(g1));
        assert!(!st.control_active);
        // Un nuevo show emite generación nueva y descarta mensajes antiguos.
        let g2 = st.begin_show();
        assert_ne!(g1, g2);
        assert!(!st.should_apply(g1));
        assert!(st.should_apply(g2));
    }
}
