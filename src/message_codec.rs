use rand::Rng;
use rand::rand_core::UnwrapErr;
use rand::rngs::SysRng;
use std::path::{Path, PathBuf};

const IMAGE_BODY_PREFIX: &str = "[[IMAGE:";
const FOLDER_BODY_PREFIX: &str = "[[FOLDER:";
const FILE_BODY_PREFIX: &str = "[[FILE:";
const AUDIO_BODY_PREFIX: &str = "[[AUDIO:";
pub const QUOTE_BODY_PREFIX: &str = "[[QUOTE:";
const POLL_BODY_PREFIX: &str = "[[POLL:";

/// Neutraliza etiquetas internas de adjuntos o encuestas en texto remoto no confiable.
pub fn neutralize_untrusted_media_tags(text: &str) -> String {
    text.replace(IMAGE_BODY_PREFIX, "[\u{200B}[IMAGE:")
        .replace(FILE_BODY_PREFIX, "[\u{200B}[FILE:")
        .replace(AUDIO_BODY_PREFIX, "[\u{200B}[AUDIO:")
        .replace(FOLDER_BODY_PREFIX, "[\u{200B}[FOLDER:")
        .replace(POLL_BODY_PREFIX, "[\u{200B}[POLL:")
}

/// Genera un identificador de mensaje CSPRNG no nulo de 63 bits compatible con `i64` en SQLite.
pub fn random_wire_id() -> u64 {
    loop {
        let candidate = UnwrapErr(SysRng).next_u64() & ((1u64 << 63) - 1);
        if candidate != 0 {
            return candidate;
        }
    }
}

pub fn extract_first_url(text: &str) -> String {
    for token in text.split_whitespace() {
        let trimmed = token.trim_end_matches([',', '.', ')', ']', ';', '!']);
        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            return trimmed.to_string();
        }
    }
    String::new()
}

pub fn soft_wrap_long_tokens(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    let mut run = 0usize;
    for ch in input.chars() {
        if ch.is_whitespace() || ch == '-' || ch == '\u{200B}' {
            out.push(ch);
            run = 0;
        } else {
            if run >= 14 {
                out.push('\u{200B}');
                run = 0;
            }
            out.push(ch);
            run += 1;
        }
    }
    out
}

pub fn parse_hex_color(raw: &str, fallback_dark: bool) -> slint::Color {
    let clean = raw.trim().trim_start_matches('#');
    if clean.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        )
    {
        return slint::Color::from_rgb_u8(r, g, b);
    }
    if fallback_dark {
        slint::Color::from_rgb_u8(30, 41, 59)
    } else {
        slint::Color::from_rgb_u8(226, 232, 240)
    }
}

pub fn encode_poll_body(poll_id: &str) -> String {
    format!("{POLL_BODY_PREFIX}{poll_id}]]")
}

pub fn parse_poll_body(body: &str) -> Option<&str> {
    let rest = body.strip_prefix(POLL_BODY_PREFIX)?;
    let end_idx = rest.find("]]")?;
    Some(rest[..end_idx].trim())
}

pub fn detect_image_ext(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "jpg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "gif"
    } else if bytes.starts_with(b"BM") {
        "bmp"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        "png"
    }
}

pub fn sanitize_token(s: &str, max_chars: usize) -> String {
    let cleaned = s
        .replace(['|', '\r', '\n'], " ")
        .replace("]]", "]")
        .trim()
        .to_string();
    cleaned.chars().take(max_chars).collect()
}

pub fn count_dir_files(dir: &Path) -> usize {
    let mut stack = vec![dir.to_path_buf()];
    let mut total = 0usize;
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.is_file() {
                total = total.saturating_add(1);
                if total >= 50_000 {
                    return total;
                }
            }
        }
    }
    total
}

pub fn format_bytes_human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn encode_image_body(path: &Path, caption: &str) -> String {
    let p = path.to_string_lossy();
    if caption.is_empty() {
        format!("{IMAGE_BODY_PREFIX}{p}]]")
    } else {
        format!("{IMAGE_BODY_PREFIX}{p}]]\n{caption}")
    }
}

pub fn parse_image_body(body: &str) -> Option<(PathBuf, String)> {
    let rest = body.strip_prefix(IMAGE_BODY_PREFIX)?;
    let end_idx = rest.find("]]")?;
    let path_str = &rest[..end_idx];
    let caption = rest[end_idx + 2..]
        .trim_start_matches(['\r', '\n'])
        .to_string();
    Some((PathBuf::from(path_str), caption))
}

pub fn encode_folder_body(path: &Path, file_count: usize, name: &str) -> String {
    let p = path.to_string_lossy();
    let safe_name = sanitize_token(name, 160);
    format!("{FOLDER_BODY_PREFIX}{p}|{file_count}|{safe_name}]]")
}

pub fn parse_folder_body(body: &str) -> Option<(PathBuf, usize, String)> {
    let rest = body.strip_prefix(FOLDER_BODY_PREFIX)?;
    let end_idx = rest.find("]]")?;
    let inner = &rest[..end_idx];
    let mut parts = inner.splitn(3, '|');
    let path_str = parts.next()?;
    let count = parts
        .next()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let name = parts
        .next()
        .map(ToString::to_string)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            Path::new(path_str)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Carpeta".to_string())
        });
    Some((PathBuf::from(path_str), count, name))
}

pub fn encode_file_body(path: &Path, meta: &str, name: &str) -> String {
    let p = path.to_string_lossy();
    let safe_meta = sanitize_token(meta, 80);
    let safe_name = sanitize_token(name, 160);
    format!("{FILE_BODY_PREFIX}{p}|{safe_meta}|{safe_name}]]")
}

pub fn parse_file_body(body: &str) -> Option<(PathBuf, String, String)> {
    let rest = body.strip_prefix(FILE_BODY_PREFIX)?;
    let end_idx = rest.find("]]")?;
    let inner = &rest[..end_idx];
    let mut parts = inner.splitn(3, '|');
    let path_str = parts.next()?;
    let meta = parts.next().unwrap_or_default().to_string();
    let name = parts
        .next()
        .map(ToString::to_string)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            Path::new(path_str)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Archivo".to_string())
        });
    Some((PathBuf::from(path_str), meta, name))
}

pub fn encode_audio_body(path: &Path, duration_secs: u32) -> String {
    let p = path.to_string_lossy();
    format!("{AUDIO_BODY_PREFIX}{p}|{duration_secs}]]")
}

pub fn parse_audio_body(body: &str) -> Option<(PathBuf, u32)> {
    let rest = body.strip_prefix(AUDIO_BODY_PREFIX)?;
    let end_idx = rest.find("]]")?;
    let inner = &rest[..end_idx];
    let mut parts = inner.splitn(2, '|');
    let path_str = parts.next()?;
    let secs = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    Some((PathBuf::from(path_str), secs))
}

pub fn encode_quote_prefix(sender: &str, preview: &str, body: &str) -> String {
    let s = sanitize_token(sender, 48);
    let p = sanitize_token(preview, 140);
    format!("{QUOTE_BODY_PREFIX}{s}|{p}]]\n{body}")
}

pub fn extract_quote_prefix(body: &str) -> (String, String, &str) {
    if let Some(rest) = body.strip_prefix(QUOTE_BODY_PREFIX)
        && let Some(end_idx) = rest.find("]]")
    {
        let header = &rest[..end_idx];
        let clean = rest[end_idx + 2..].trim_start_matches(['\r', '\n']);
        if let Some((snd, prv)) = header.split_once('|') {
            return (snd.trim().to_string(), prv.trim().to_string(), clean);
        }
        return (String::new(), header.trim().to_string(), clean);
    }
    if let Some(rest) = body.strip_prefix("[Cita: ")
        && let Some(end_idx) = rest.find("] ")
    {
        let inner = &rest[..end_idx];
        let clean = &rest[end_idx + 2..];
        if let Some((snd, prv)) = inner.split_once(": ") {
            return (snd.trim().to_string(), prv.trim().to_string(), clean);
        }
        return (String::new(), inner.trim().to_string(), clean);
    }
    if let Some(rest) = body.strip_prefix("[Resp #")
        && let Some(end_idx) = rest.find("] ")
    {
        let num = &rest[..end_idx];
        let clean = &rest[end_idx + 2..];
        return (
            format!("Mensaje #{num}"),
            "Respuesta al mensaje citado".to_string(),
            clean,
        );
    }
    (String::new(), String::new(), body)
}

pub fn extract_forward_prefix(body: &str) -> (bool, String, &str) {
    if let Some(rest) = body.strip_prefix("[Reenviado de ")
        && let Some(end_idx) = rest.find(']')
        && !rest[..end_idx].contains('\n')
    {
        let after = &rest[end_idx + 1..];
        if after.starts_with(' ') || after.starts_with('\n') || after.starts_with('\r') {
            return (
                true,
                rest[..end_idx].trim().to_string(),
                after.trim_start_matches([' ', '\r', '\n']),
            );
        }
    }
    if let Some(after) = body.strip_prefix("[Reenviado]")
        && (after.starts_with(' ') || after.starts_with('\n') || after.starts_with('\r'))
    {
        return (
            true,
            String::new(),
            after.trim_start_matches([' ', '\r', '\n']),
        );
    }
    (false, String::new(), body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_wire_ids_are_nonzero_63bit_and_non_sequential() {
        let a = random_wire_id();
        let b = random_wire_id();
        assert_ne!(a, 0);
        assert_ne!(b, 0);
        assert_ne!(a, b);
        assert!(a < (1u64 << 63));
        assert!(b < (1u64 << 63));
    }

    #[test]
    fn roundtrips_media_poll_and_quote_codecs() {
        let p = Path::new("C:/tmp/foto.png");
        let img = encode_image_body(p, "captura");
        assert_eq!(
            parse_image_body(&img),
            Some((p.to_path_buf(), "captura".into()))
        );

        let fld = encode_folder_body(Path::new("C:/tmp/docs"), 12, "Docs | v1");
        assert_eq!(
            parse_folder_body(&fld),
            Some((PathBuf::from("C:/tmp/docs"), 12, "Docs   v1".into()))
        );

        let fil = encode_file_body(Path::new("C:/tmp/a.pdf"), "1.5 MB", "a.pdf");
        assert_eq!(
            parse_file_body(&fil),
            Some((
                PathBuf::from("C:/tmp/a.pdf"),
                "1.5 MB".into(),
                "a.pdf".into(),
            ))
        );

        let aud = encode_audio_body(Path::new("C:/tmp/v.wav"), 42);
        assert_eq!(
            parse_audio_body(&aud),
            Some((PathBuf::from("C:/tmp/v.wav"), 42))
        );

        let pol = encode_poll_body("poll_123");
        assert_eq!(parse_poll_body(&pol), Some("poll_123"));

        let q = encode_quote_prefix("Alice", "Hola mundo", "Respuesta");
        assert_eq!(
            extract_quote_prefix(&q),
            ("Alice".into(), "Hola mundo".into(), "Respuesta")
        );
    }

    #[test]
    fn extracts_forwarded_prefixes_without_modifying_body() {
        assert_eq!(
            extract_forward_prefix("[Reenviado de Elena] Hola equipo"),
            (true, "Elena".into(), "Hola equipo")
        );
        assert_eq!(
            extract_forward_prefix("[Reenviado] Enlace útil"),
            (true, String::new(), "Enlace útil")
        );
        assert_eq!(
            extract_forward_prefix("[Reenviado de Carlos]\nTexto en línea"),
            (true, "Carlos".into(), "Texto en línea")
        );
        assert_eq!(
            extract_forward_prefix("Mensaje normal [Reenviado de otro]"),
            (false, String::new(), "Mensaje normal [Reenviado de otro]")
        );
    }

    #[test]
    fn formats_urls_tokens_and_image_magic() {
        assert_eq!(
            extract_first_url("Mira https://laneco.local/doc,"),
            "https://laneco.local/doc"
        );
        assert_eq!(detect_image_ext(b"\x89PNG\r\n\x1a\nxxxx"), "png");
        assert_eq!(detect_image_ext(&[0xFF, 0xD8, 0xFF, 0xE0]), "jpg");
        assert_eq!(format_bytes_human(1536), "1.5 KB");
        assert!(soft_wrap_long_tokens("abcdefghijklmnop").contains('\u{200B}'));
    }
}
