use crate::core::remote::{
    AccelPreference, CodecCapEntry, CodecCaps, CodecPreference, NegotiatedCodec,
    REMOTE_FLAG_KEYFRAME, REMOTE_FLAG_RAW_FALLBACK, REMOTE_FLAG_SW_FALLBACK, RemoteCursorShape,
    RemoteQuality, RemoteSourceInfo, RemoteSourceKind, VideoCodec,
};
#[cfg(windows)]
use crate::core::remote::{
    EncoderFallbackAction, EncoderStage, EncoderStallTracker, sw_fallback_limits,
};
use anyhow::{Result, anyhow};
#[cfg(windows)]
use std::time::Instant;
#[cfg(windows)]
use tracing::{debug, info, warn};

/// Señal no fatal emitida cuando una ventana compartida está minimizada (`IsIconic`).
pub const ERR_WINDOW_MINIMIZED: &str = "REMOTE_WINDOW_MINIMIZED";

pub fn is_window_minimized_err(err: &anyhow::Error) -> bool {
    err.to_string().contains(ERR_WINDOW_MINIMIZED)
}

/// Resultado de codificar un frame listo para envío por QUIC.
pub struct EncodedRemoteFrame {
    pub width: u32,
    pub height: u32,
    pub flags: u8,
    pub payload: Vec<u8>,
    pub used_raw_fallback: bool,
}

/// Comprime un frame RGBA/BGRA (4 bytes/px) a RGB565 + RLE simple.
/// Se conserva únicamente como respaldo extremo si todos los MFT de Media Foundation fallan.
pub fn encode_remote_frame_rgb565_rle(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| anyhow!("Dimensiones de frame inválidas"))?;
    if rgba.len() < expected || width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(anyhow!("Búfer inválido para codificar"));
    }

    let pixel_count = (width as usize) * (height as usize);
    let mut out = Vec::with_capacity(4 + pixel_count / 2);
    out.extend_from_slice(&(width as u16).to_be_bytes());
    out.extend_from_slice(&(height as u16).to_be_bytes());

    let to_rgb565 = |idx: usize| -> u16 {
        let base = idx * 4;
        let r = rgba[base] as u16;
        let g = rgba[base + 1] as u16;
        let b = rgba[base + 2] as u16;
        ((r & 0xF8) << 8) | ((g & 0xFC) << 3) | (b >> 3)
    };

    let mut i = 0;
    while i < pixel_count {
        let color = to_rgb565(i);
        let mut run: u16 = 1;
        while i + (run as usize) < pixel_count && run < u16::MAX {
            if to_rgb565(i + (run as usize)) == color {
                run += 1;
            } else {
                break;
            }
        }
        out.extend_from_slice(&run.to_be_bytes());
        out.extend_from_slice(&color.to_le_bytes());
        i += run as usize;
    }

    Ok(out)
}

/// Decodifica un frame RGB565+RLE validando estrictamente los límites.
pub fn decode_remote_frame_rgb565_rle(encoded: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    if encoded.len() < 4 {
        return Err(anyhow!("Frame remoto truncado"));
    }
    let width = u16::from_be_bytes([encoded[0], encoded[1]]) as u32;
    let height = u16::from_be_bytes([encoded[2], encoded[3]]) as u32;
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(anyhow!("Resolución de frame remoto fuera de rango"));
    }
    let total_pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| anyhow!("Desbordamiento de píxeles"))?;
    let mut rgba = Vec::with_capacity(total_pixels * 4);
    let mut pos = 4;
    let mut decoded_pixels = 0usize;

    while pos + 4 <= encoded.len() && decoded_pixels < total_pixels {
        let run = u16::from_be_bytes([encoded[pos], encoded[pos + 1]]) as usize;
        let color = u16::from_le_bytes([encoded[pos + 2], encoded[pos + 3]]);
        pos += 4;
        if run == 0 || run > total_pixels - decoded_pixels {
            return Err(anyhow!("Run inválido en frame remoto"));
        }
        let r = ((color >> 11) & 0x1F) as u8;
        let g = ((color >> 5) & 0x3F) as u8;
        let b = (color & 0x1F) as u8;
        let r8 = (r << 3) | (r >> 2);
        let g8 = (g << 2) | (g >> 4);
        let b8 = (b << 3) | (b >> 2);
        for _ in 0..run {
            rgba.push(r8);
            rgba.push(g8);
            rgba.push(b8);
            rgba.push(255);
        }
        decoded_pixels += run;
    }

    if decoded_pixels != total_pixels {
        return Err(anyhow!("Frame remoto incompleto al decodificar"));
    }
    Ok((width, height, rgba))
}

fn fit_dimensions(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (640, 360);
    }
    let scale_w = (max_w as f32) / (src_w as f32);
    let scale_h = (max_h as f32) / (src_h as f32);
    let scale = scale_w.min(scale_h).min(1.0);
    let w = ((src_w as f32) * scale).round().max(160.0) as u32;
    let h = ((src_h as f32) * scale).round().max(120.0) as u32;
    ((w & !1).max(160), (h & !1).max(120))
}

/// Convierte un búfer BGRA (`[B, G, R, A]`) de dimensiones pares a planar NV12 reutilizando `out`.
/// Procesa bloques 2×2 en una sola pasada para maximizar localidad de caché L1/L2.
#[cfg_attr(not(windows), allow(dead_code))]
fn bgra_to_nv12_into(bgra: &[u8], width: u32, height: u32, out: &mut Vec<u8>) {
    let w = (width & !1) as usize;
    let h = (height & !1) as usize;
    let y_len = w * h;
    let uv_len = w * (h / 2);
    out.resize(y_len + uv_len, 0);
    let stride = (width as usize) * 4;
    let (y_plane, uv_plane) = out.split_at_mut(y_len);

    for row in (0..h).step_by(2) {
        let r0 = row * stride;
        let r1 = (row + 1) * stride;
        let y0_row = row * w;
        let y1_row = (row + 1) * w;
        let uv_row = (row / 2) * w;
        for col in (0..w).step_by(2) {
            let p00 = r0 + col * 4;
            let p01 = p00 + 4;
            let p10 = r1 + col * 4;
            let p11 = p10 + 4;

            let b00 = bgra[p00] as i32;
            let g00 = bgra[p00 + 1] as i32;
            let r00 = bgra[p00 + 2] as i32;
            let b01 = bgra[p01] as i32;
            let g01 = bgra[p01 + 1] as i32;
            let r01 = bgra[p01 + 2] as i32;
            let b10 = bgra[p10] as i32;
            let g10 = bgra[p10 + 1] as i32;
            let r10 = bgra[p10 + 2] as i32;
            let b11 = bgra[p11] as i32;
            let g11 = bgra[p11 + 1] as i32;
            let r11 = bgra[p11 + 2] as i32;

            y_plane[y0_row + col] =
                (((66 * r00 + 129 * g00 + 25 * b00 + 128) >> 8) + 16).clamp(0, 255) as u8;
            y_plane[y0_row + col + 1] =
                (((66 * r01 + 129 * g01 + 25 * b01 + 128) >> 8) + 16).clamp(0, 255) as u8;
            y_plane[y1_row + col] =
                (((66 * r10 + 129 * g10 + 25 * b10 + 128) >> 8) + 16).clamp(0, 255) as u8;
            y_plane[y1_row + col + 1] =
                (((66 * r11 + 129 * g11 + 25 * b11 + 128) >> 8) + 16).clamp(0, 255) as u8;

            let b = (b00 + b01 + b10 + b11) >> 2;
            let g = (g00 + g01 + g10 + g11) >> 2;
            let r = (r00 + r01 + r10 + r11) >> 2;
            uv_plane[uv_row + col] =
                (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(0, 255) as u8;
            uv_plane[uv_row + col + 1] =
                (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(0, 255) as u8;
        }
    }
}

/// Convierte un búfer NV12 (con stride explícito) a RGBA (`[R, G, B, 255]`) para Slint.
pub fn nv12_to_rgba(nv12: &[u8], stride: usize, width: u32, height: u32) -> Result<Vec<u8>> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || stride < w {
        return Err(anyhow!("Dimensiones NV12 inválidas"));
    }
    let uv_base = stride * h;
    let needed = uv_base + stride * (h.div_ceil(2));
    if nv12.len() < needed {
        return Err(anyhow!("Búfer NV12 truncado"));
    }

    let mut rgba = vec![255u8; w * h * 4];
    for row in (0..h).step_by(2) {
        let uv_row = uv_base + (row / 2) * stride;
        let has_next_row = row + 1 < h;
        let y0_row = row * stride;
        let y1_row = (row + 1) * stride;
        let d0_row = row * w * 4;
        let d1_row = (row + 1) * w * 4;
        for col in (0..w).step_by(2) {
            let uv_idx = uv_row + col;
            let u = nv12[uv_idx] as i32 - 128;
            let v = if uv_idx + 1 < nv12.len() {
                nv12[uv_idx + 1] as i32 - 128
            } else {
                0
            };
            let rv = 409 * v + 128;
            let guv = -100 * u - 208 * v + 128;
            let bu = 516 * u + 128;
            let has_next_col = col + 1 < w;

            let c00 = 298 * (nv12[y0_row + col] as i32 - 16);
            let d00 = d0_row + col * 4;
            rgba[d00] = ((c00 + rv) >> 8).clamp(0, 255) as u8;
            rgba[d00 + 1] = ((c00 + guv) >> 8).clamp(0, 255) as u8;
            rgba[d00 + 2] = ((c00 + bu) >> 8).clamp(0, 255) as u8;

            if has_next_col {
                let c01 = 298 * (nv12[y0_row + col + 1] as i32 - 16);
                let d01 = d00 + 4;
                rgba[d01] = ((c01 + rv) >> 8).clamp(0, 255) as u8;
                rgba[d01 + 1] = ((c01 + guv) >> 8).clamp(0, 255) as u8;
                rgba[d01 + 2] = ((c01 + bu) >> 8).clamp(0, 255) as u8;
            }
            if has_next_row {
                let c10 = 298 * (nv12[y1_row + col] as i32 - 16);
                let d10 = d1_row + col * 4;
                rgba[d10] = ((c10 + rv) >> 8).clamp(0, 255) as u8;
                rgba[d10 + 1] = ((c10 + guv) >> 8).clamp(0, 255) as u8;
                rgba[d10 + 2] = ((c10 + bu) >> 8).clamp(0, 255) as u8;
                if has_next_col {
                    let c11 = 298 * (nv12[y1_row + col + 1] as i32 - 16);
                    let d11 = d10 + 4;
                    rgba[d11] = ((c11 + rv) >> 8).clamp(0, 255) as u8;
                    rgba[d11 + 1] = ((c11 + guv) >> 8).clamp(0, 255) as u8;
                    rgba[d11 + 2] = ((c11 + bu) >> 8).clamp(0, 255) as u8;
                }
            }
        }
    }
    Ok(rgba)
}

/// Convierte un búfer planar YUV420p (`I420`/`IYUV`) a RGBA (`[R, G, B, 255]`) para Slint.
pub fn i420_to_rgba(i420: &[u8], stride: usize, width: u32, height: u32) -> Result<Vec<u8>> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || stride < w {
        return Err(anyhow!("Dimensiones I420 inválidas"));
    }
    let uv_stride = stride.div_ceil(2);
    let uv_rows = h.div_ceil(2);
    let y_len = stride * h;
    let plane_uv = uv_stride * uv_rows;
    if i420.len() < y_len + plane_uv * 2 {
        return Err(anyhow!("Búfer I420 truncado"));
    }
    let u_base = y_len;
    let v_base = y_len + plane_uv;
    let mut rgba = vec![255u8; w * h * 4];
    for row in (0..h).step_by(2) {
        let uv_r = (row / 2) * uv_stride;
        let u_row = u_base + uv_r;
        let v_row = v_base + uv_r;
        let has_next_row = row + 1 < h;
        let y0_row = row * stride;
        let y1_row = (row + 1) * stride;
        let d0_row = row * w * 4;
        let d1_row = (row + 1) * w * 4;
        for col in (0..w).step_by(2) {
            let uv_col = col / 2;
            let u = i420[u_row + uv_col] as i32 - 128;
            let v = i420[v_row + uv_col] as i32 - 128;
            let rv = 409 * v + 128;
            let guv = -100 * u - 208 * v + 128;
            let bu = 516 * u + 128;
            let has_next_col = col + 1 < w;

            let c00 = 298 * (i420[y0_row + col] as i32 - 16);
            let d00 = d0_row + col * 4;
            rgba[d00] = ((c00 + rv) >> 8).clamp(0, 255) as u8;
            rgba[d00 + 1] = ((c00 + guv) >> 8).clamp(0, 255) as u8;
            rgba[d00 + 2] = ((c00 + bu) >> 8).clamp(0, 255) as u8;

            if has_next_col {
                let c01 = 298 * (i420[y0_row + col + 1] as i32 - 16);
                let d01 = d00 + 4;
                rgba[d01] = ((c01 + rv) >> 8).clamp(0, 255) as u8;
                rgba[d01 + 1] = ((c01 + guv) >> 8).clamp(0, 255) as u8;
                rgba[d01 + 2] = ((c01 + bu) >> 8).clamp(0, 255) as u8;
            }
            if has_next_row {
                let c10 = 298 * (i420[y1_row + col] as i32 - 16);
                let d10 = d1_row + col * 4;
                rgba[d10] = ((c10 + rv) >> 8).clamp(0, 255) as u8;
                rgba[d10 + 1] = ((c10 + guv) >> 8).clamp(0, 255) as u8;
                rgba[d10 + 2] = ((c10 + bu) >> 8).clamp(0, 255) as u8;
                if has_next_col {
                    let c11 = 298 * (i420[y1_row + col + 1] as i32 - 16);
                    let d11 = d10 + 4;
                    rgba[d11] = ((c11 + rv) >> 8).clamp(0, 255) as u8;
                    rgba[d11 + 1] = ((c11 + guv) >> 8).clamp(0, 255) as u8;
                    rgba[d11 + 2] = ((c11 + bu) >> 8).clamp(0, 255) as u8;
                }
            }
        }
    }
    Ok(rgba)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn bgra_crop_scale_into(
    src: &[u8],
    src_pitch: usize,
    src_size: (u32, u32),
    crop: (u32, u32, u32, u32),
    dst_size: (u32, u32),
    out_bgra: &mut Vec<u8>,
) -> bool {
    let (src_w, src_h) = src_size;
    let (dst_w, dst_h) = dst_size;
    let (cx, cy, cw, ch) = crop;
    let cw = cw.min(src_w.saturating_sub(cx)).max(1);
    let ch = ch.min(src_h.saturating_sub(cy)).max(1);
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let dst_row_bytes = dw * 4;
    out_bgra.resize(dst_row_bytes * dh, 0);

    // Ruta rápida 1:1 sin escalado: copia por fila con detección muestreada de pantalla negra.
    if cw == dst_w && ch == dst_h {
        let mut non_zero = false;
        let x_off = (cx as usize) * 4;
        let cy_u = cy as usize;
        for dy in 0..dh {
            let src_start = (cy_u + dy) * src_pitch + x_off;
            let src_end = src_start + dst_row_bytes;
            let dst_start = dy * dst_row_bytes;
            if src_end <= src.len() {
                out_bgra[dst_start..dst_start + dst_row_bytes]
                    .copy_from_slice(&src[src_start..src_end]);
                if !non_zero {
                    let row = &out_bgra[dst_start..dst_start + dst_row_bytes];
                    let step = (dw / 16).max(1) * 4;
                    let mut i = 0usize;
                    while i + 2 < row.len() {
                        if row[i] != 0 || row[i + 1] != 0 || row[i + 2] != 0 {
                            non_zero = true;
                            break;
                        }
                        i += step;
                    }
                }
            }
        }
        return !non_zero;
    }

    // Ruta escalada: precomputar índices X para evitar divisiones por píxel.
    let x_map: Vec<usize> = (0..dw)
        .map(|dx| (cx as usize + (dx * cw as usize) / dw) * 4)
        .collect();
    let mut non_zero = false;
    for dy in 0..dh {
        let sy = cy as usize + (dy * ch as usize) / dh;
        let src_row = sy * src_pitch;
        let dst_row = dy * dst_row_bytes;
        for (dx, &sx_off) in x_map.iter().enumerate() {
            let sp = src_row + sx_off;
            let dp = dst_row + dx * 4;
            if sp + 3 < src.len() {
                let b = src[sp];
                let g = src[sp + 1];
                let r = src[sp + 2];
                out_bgra[dp] = b;
                out_bgra[dp + 1] = g;
                out_bgra[dp + 2] = r;
                out_bgra[dp + 3] = 255;
                if !non_zero && (b != 0 || g != 0 || r != 0) {
                    non_zero = true;
                }
            }
        }
    }
    !non_zero
}

#[cfg(windows)]
mod impl_os {
    use super::*;
    use std::ffi::OsString;
    use std::mem::{ManuallyDrop, size_of};
    use std::os::windows::ffi::OsStringExt;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
        D3D11_SDK_VERSION, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC,
        D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
        D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
        D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
        D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
        D3D11_VPOV_DIMENSION_TEXTURE2D, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
        ID3D11Multithread, ID3D11Texture2D, ID3D11VideoContext, ID3D11VideoDevice,
        ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator, ID3D11VideoProcessorOutputView,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT,
        DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1,
        IDXGIOutputDuplication,
    };
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetDIBits,
        GetMonitorInfoW, HALFTONE, HDC, HMONITOR, MONITORINFO, ReleaseDC, SRCCOPY, SelectObject,
        SetStretchBltMode, StretchBlt,
    };
    use windows::Win32::Media::MediaFoundation::{
        ICodecAPI, IMF2DBuffer, IMFActivate, IMFDXGIDeviceManager, IMFMediaEvent,
        IMFMediaEventGenerator, IMFMediaType, IMFSample, IMFTransform,
        MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS, METransformHaveOutput, METransformNeedInput,
        MF_E_NO_EVENTS_AVAILABLE, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE,
        MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
        MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
        MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION, MFCreateDXGIDeviceManager,
        MFCreateDXGISurfaceBuffer, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
        MFMediaType_Video, MFSTARTUP_NOSOCKET, MFSampleExtension_CleanPoint, MFShutdown, MFStartup,
        MFT_CATEGORY_VIDEO_DECODER, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG,
        MFT_ENUM_FLAG_ASYNCMFT, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_LOCALMFT,
        MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT, MFT_FRIENDLY_NAME_Attribute,
        MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER,
        MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MFTEnumEx, MFVideoFormat_AV1,
        MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_NV12, MFVideoInterlace_Progressive,
    };
    use windows::Win32::System::Com::{
        COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CURSOR_SHOWING, CURSORINFO, EnumWindows, GetCursorInfo, GetDesktopWindow, GetWindowRect,
        GetWindowTextW, IDC_APPSTARTING, IDC_ARROW, IDC_HAND, IDC_IBEAM, IDC_SIZEALL, IDC_WAIT,
        IsIconic, IsWindowVisible, LoadCursorW,
    };
    use windows::core::{BOOL, GUID, Interface, s, w};

    // GUIDs estándar de <codecapi.h> para configuración de latencia baja y keyframe por demanda.
    const CODECAPI_RATE_CONTROL_MODE: GUID =
        GUID::from_u128(0x1c0608e9_370c_4710_8a58_cb6181c42423);
    const CODECAPI_MEAN_BITRATE: GUID = GUID::from_u128(0xf7222374_2144_4815_b550_a37f8e12ee52);
    const CODECAPI_LOW_LATENCY: GUID = GUID::from_u128(0x9d3ecd55_89e8_490a_970a_0c9548d5a56e);
    const CODECAPI_FORCE_KEY_FRAME: GUID = GUID::from_u128(0x398c1b98_8353_475a_9ef2_8f265d260345);
    const CODECAPI_GOP_SIZE: GUID = GUID::from_u128(0x95f31b26_95a4_41aa_9303_246a7fc6eef1);
    const CODECAPI_REALTIME: GUID = GUID::from_u128(0x143a0ff6_a131_43da_b81e_98fbb8ec378e);
    // GUIDs estándar de <mfapi.h> (definidos explícitamente para compatibilidad con windows 0.101).
    const MF_LOW_LATENCY: GUID = GUID::from_u128(0x9c27891a_ed7a_40e1_88e8_b22727a024ee);
    const MF_SA_D3D11_AWARE: GUID = GUID::from_u128(0x206b4fc8_fcf9_4c51_afe3_9764369e33a0);
    const MFT_TRANSFORM_CLSID_ATTR: GUID = GUID::from_u128(0x6821c42b_65a4_4e82_99bc_9a88205ecd0c);
    // GUIDs estándar FOURCC para YUV420 planar en decodificadores MF.
    const MF_SUBTYPE_IYUV: GUID = GUID::from_u128(0x56555949_0000_0010_8000_00aa00389b71);
    const MF_SUBTYPE_I420: GUID = GUID::from_u128(0x30323449_0000_0010_8000_00aa00389b71);
    const RPC_E_CHANGED_MODE_HR: u32 = 0x8001_0106;
    const E_FAIL_HR: u32 = 0x8000_4005;
    static CODEC_PROBE_LOGGED: OnceLock<()> = OnceLock::new();
    static CACHED_CODEC_CAPS: OnceLock<CodecCaps> = OnceLock::new();
    static FAILED_MFTS: OnceLock<std::sync::Mutex<super::MftNegativeCache>> = OnceLock::new();
    static COM_STA_WARNED: OnceLock<()> = OnceLock::new();

    fn failed_mfts() -> &'static std::sync::Mutex<super::MftNegativeCache> {
        FAILED_MFTS.get_or_init(|| std::sync::Mutex::new(super::MftNegativeCache::default()))
    }

    pub fn reset_mft_negative_cache() {
        if let Ok(mut cache) = failed_mfts().lock() {
            cache.clear();
        }
    }

    fn mft_cache_key(
        is_encoder: bool,
        codec: VideoCodec,
        is_hw: bool,
        name: &str,
        clsid: &str,
    ) -> String {
        format!(
            "{}|{}|{}|{}|{clsid}",
            if is_encoder { "enc" } else { "dec" },
            codec.label(),
            if is_hw { "hw" } else { "sw" },
            name
        )
    }

    fn is_mft_blacklisted(key: &str) -> bool {
        failed_mfts()
            .lock()
            .map(|mut s| s.is_blocked(key, Instant::now()))
            .unwrap_or(false)
    }

    fn mark_mft_failed(key: String, reason: &str) {
        if let Ok(mut s) = failed_mfts().lock()
            && s.mark_failed(key.clone(), Instant::now())
        {
            warn!(
                mft_key = %key,
                reason,
                ttl_secs = super::MFT_NEGATIVE_CACHE_TTL.as_secs(),
                "MFT marcado temporalmente en caché negativa; se reintentará al vencer o iniciar sesión"
            );
        }
    }

    fn mft_clsid_string(act: &IMFActivate) -> String {
        unsafe { act.GetGUID(&MFT_TRANSFORM_CLSID_ATTR) }
            .map(|g| format!("{g:?}"))
            .unwrap_or_else(|_| "sin-clsid".to_string())
    }

    struct MfGuard {
        com_inited: bool,
        mf_inited: bool,
    }

    impl MfGuard {
        fn init() -> Self {
            // SAFETY: Inicialización estándar COM + Media Foundation por hilo.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let com_inited = hr.is_ok();
            if hr.0 as u32 == RPC_E_CHANGED_MODE_HR && COM_STA_WARNED.set(()).is_ok() {
                warn!(
                    hresult = %format!("0x{:08X}", hr.0 as u32),
                    "Hilo ya inicializado en modo COM STA; algunos MFT hardware (p. ej. Intel Quick Sync) pueden devolver 0x80004005"
                );
            }
            let mf_res = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) };
            let mf_inited = mf_res.is_ok();
            if let Err(e) = mf_res {
                warn!(
                    hresult = %format!("0x{:08X}", e.code().0 as u32),
                    error = %e,
                    "MFStartup falló en el hilo actual"
                );
            }
            Self {
                com_inited,
                mf_inited,
            }
        }
    }

    impl Drop for MfGuard {
        fn drop(&mut self) {
            if self.mf_inited {
                unsafe {
                    let _ = MFShutdown();
                }
            }
            if self.com_inited {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    fn codec_guid(codec: VideoCodec) -> GUID {
        match codec {
            VideoCodec::Av1 => MFVideoFormat_AV1,
            VideoCodec::Hevc => MFVideoFormat_HEVC,
            VideoCodec::H264 => MFVideoFormat_H264,
        }
    }

    fn enum_mft_activates(
        category: GUID,
        flags: u32,
        input_type: Option<&MFT_REGISTER_TYPE_INFO>,
        output_type: Option<&MFT_REGISTER_TYPE_INFO>,
    ) -> Vec<IMFActivate> {
        let mut ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count: u32 = 0;
        let in_ptr = input_type.map(|t| t as *const MFT_REGISTER_TYPE_INFO);
        let out_ptr = output_type.map(|t| t as *const MFT_REGISTER_TYPE_INFO);
        let flags = MFT_ENUM_FLAG(flags as i32);
        // SAFETY: MFTEnumEx asigna un array COM liberado con CoTaskMemFree debajo.
        let hr = unsafe { MFTEnumEx(category, flags, in_ptr, out_ptr, &mut ptr, &mut count) };
        if hr.is_err() || ptr.is_null() || count == 0 {
            if !ptr.is_null() {
                unsafe { CoTaskMemFree(Some(ptr.cast())) };
            }
            return Vec::new();
        }
        let mut list = Vec::with_capacity(count as usize);
        // SAFETY: `ptr` contiene exactamente `count` elementos `Option<IMFActivate>`.
        unsafe {
            let slice = std::slice::from_raw_parts_mut(ptr, count as usize);
            for slot in slice.iter_mut() {
                if let Some(act) = slot.take() {
                    list.push(act);
                }
            }
            CoTaskMemFree(Some(ptr.cast()));
        }
        list
    }

    fn mft_friendly_name(act: &IMFActivate) -> String {
        let len = match unsafe { act.GetStringLength(&MFT_FRIENDLY_NAME_Attribute) } {
            Ok(l) if l > 0 => l,
            _ => return "MFT sin nombre".to_string(),
        };
        let mut buf = vec![0u16; (len as usize).min(256) + 1];
        let mut written: u32 = 0;
        if unsafe { act.GetString(&MFT_FRIENDLY_NAME_Attribute, &mut buf, Some(&mut written)) }
            .is_ok()
        {
            let slice_len = (written as usize).min(buf.len());
            let name = OsString::from_wide(&buf[..slice_len])
                .to_string_lossy()
                .trim_end_matches('\0')
                .trim()
                .to_string();
            if !name.is_empty() {
                return name;
            }
        }
        "MFT sin nombre".to_string()
    }

    fn create_probe_dxgi_manager() -> Option<(ID3D11Device, IMFDXGIDeviceManager)> {
        let factory = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }.ok()?;
        let adapter = unsafe { factory.EnumAdapters1(0) }.ok()?;
        let adapter_base: IDXGIAdapter = adapter.cast().ok()?;
        let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
        let mut dev_opt = None;
        let mut ctx_opt = None;
        let res = unsafe {
            D3D11CreateDevice(
                &adapter_base,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev_opt),
                None,
                Some(&mut ctx_opt),
            )
        };
        if res.is_err() {
            dev_opt = None;
            ctx_opt = None;
            unsafe {
                D3D11CreateDevice(
                    &adapter_base,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut dev_opt),
                    None,
                    Some(&mut ctx_opt),
                )
            }
            .ok()?;
        }
        let device = dev_opt?;
        if let Ok(mt) = device.cast::<ID3D11Multithread>() {
            let _ = unsafe { mt.SetMultithreadProtected(true) };
        }
        let mut reset_token: u32 = 0;
        let mut dm_opt: Option<IMFDXGIDeviceManager> = None;
        unsafe { MFCreateDXGIDeviceManager(&mut reset_token, &mut dm_opt) }.ok()?;
        let dm = dm_opt?;
        unsafe { dm.ResetDevice(&device, reset_token) }.ok()?;
        Some((device, dm))
    }

    fn activate_mft_with_retry(
        act: &IMFActivate,
        act_async: bool,
    ) -> std::result::Result<(IMFTransform, bool), windows::core::Error> {
        if act_async {
            let _ = unsafe { act.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1) };
        }
        match unsafe { act.ActivateObject::<IMFTransform>() } {
            Ok(mft) => Ok((mft, false)),
            Err(e) if act_async && e.code().0 as u32 == E_FAIL_HR => {
                // Algunos controladores (p. ej. Intel Quick Sync) fallan con E_FAIL si se
                // desbloquea MF_TRANSFORM_ASYNC_UNLOCK sobre IMFActivate antes de ActivateObject.
                let _ = unsafe { act.DeleteItem(&MF_TRANSFORM_ASYNC_UNLOCK) };
                unsafe { act.ActivateObject::<IMFTransform>() }.map(|mft| (mft, true))
            }
            Err(e) => Err(e),
        }
    }

    fn probe_test_configure_mft(
        mft: &IMFTransform,
        subtype: GUID,
        is_encoder: bool,
        dxgi_manager: Option<&IMFDXGIDeviceManager>,
    ) -> std::result::Result<(), String> {
        const PROBE_W: u32 = 1280;
        const PROBE_H: u32 = 720;
        const PROBE_FPS: u32 = 30;
        let frame_size = ((PROBE_W as u64) << 32) | (PROBE_H as u64);
        let frame_rate = ((PROBE_FPS as u64) << 32) | 1u64;
        if let Ok(attrs) = unsafe { mft.GetAttributes() } {
            let is_async = unsafe { attrs.GetUINT32(&MF_TRANSFORM_ASYNC) }.unwrap_or(0) != 0;
            if is_async {
                let _ = unsafe { attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1) };
            }
            let _ = unsafe { attrs.SetUINT32(&MF_LOW_LATENCY, 1) };
            let supports_d3d11 = unsafe { attrs.GetUINT32(&MF_SA_D3D11_AWARE) }.unwrap_or(0) != 0;
            if supports_d3d11 && let Some(dm) = dxgi_manager {
                let _ = unsafe {
                    mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, dm.as_raw() as usize)
                };
            }
        }
        let (in_id, out_id) = mft_stream_ids(mft);

        if is_encoder {
            let mut out_ok = false;
            if let Ok(out_mt) = unsafe { MFCreateMediaType() } {
                unsafe {
                    let _ = out_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
                    let _ = out_mt.SetGUID(&MF_MT_SUBTYPE, &subtype);
                    let _ = out_mt.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
                    let _ = out_mt.SetUINT64(&MF_MT_FRAME_RATE, frame_rate);
                    let _ = out_mt.SetUINT32(&MF_MT_AVG_BITRATE, 2_000_000);
                    let _ = out_mt
                        .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
                    let _ = out_mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1u64);
                    out_ok = mft.SetOutputType(out_id, &out_mt, 0).is_ok();
                }
            }
            if !out_ok {
                for idx in 0..16 {
                    let Ok(cand) = (unsafe { mft.GetOutputAvailableType(out_id, idx) }) else {
                        break;
                    };
                    if let Ok(sub) = unsafe { cand.GetGUID(&MF_MT_SUBTYPE) }
                        && sub == subtype
                    {
                        unsafe {
                            let _ = cand.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
                            let _ = cand.SetUINT64(&MF_MT_FRAME_RATE, frame_rate);
                            let _ = cand.SetUINT32(&MF_MT_AVG_BITRATE, 2_000_000);
                            if mft.SetOutputType(out_id, &cand, 0).is_ok() {
                                out_ok = true;
                                break;
                            }
                        }
                    }
                }
            }
            if !out_ok {
                return Err("SetOutputType rechazado".to_string());
            }

            let mut in_ok = false;
            if let Ok(in_mt) = unsafe { MFCreateMediaType() } {
                unsafe {
                    let _ = in_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
                    let _ = in_mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12);
                    let _ = in_mt.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
                    let _ = in_mt.SetUINT64(&MF_MT_FRAME_RATE, frame_rate);
                    let _ = in_mt
                        .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
                    in_ok = mft.SetInputType(in_id, &in_mt, 0).is_ok();
                }
            }
            if !in_ok {
                for idx in 0..16 {
                    let Ok(cand) = (unsafe { mft.GetInputAvailableType(in_id, idx) }) else {
                        break;
                    };
                    if let Ok(sub) = unsafe { cand.GetGUID(&MF_MT_SUBTYPE) }
                        && sub == MFVideoFormat_NV12
                    {
                        unsafe {
                            let _ = cand.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
                            let _ = cand.SetUINT64(&MF_MT_FRAME_RATE, frame_rate);
                            if mft.SetInputType(in_id, &cand, 0).is_ok() {
                                in_ok = true;
                                break;
                            }
                        }
                    }
                }
            }
            if !in_ok {
                return Err("SetInputType NV12 rechazado".to_string());
            }
            Ok(())
        } else {
            let mut in_ok = false;
            if let Ok(in_mt) = unsafe { MFCreateMediaType() } {
                unsafe {
                    let _ = in_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
                    let _ = in_mt.SetGUID(&MF_MT_SUBTYPE, &subtype);
                    let _ = in_mt.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
                    let _ = in_mt.SetUINT64(&MF_MT_FRAME_RATE, frame_rate);
                    let _ = in_mt
                        .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
                    in_ok = mft.SetInputType(in_id, &in_mt, 0).is_ok();
                }
            }
            if !in_ok {
                return Err("SetInputType decoder rechazado".to_string());
            }
            let mut out_ok = false;
            for idx in 0..16 {
                let Ok(cand) = (unsafe { mft.GetOutputAvailableType(out_id, idx) }) else {
                    break;
                };
                if let Ok(sub) = unsafe { cand.GetGUID(&MF_MT_SUBTYPE) }
                    && (sub == MFVideoFormat_NV12
                        || sub == MF_SUBTYPE_IYUV
                        || sub == MF_SUBTYPE_I420)
                    && unsafe { mft.SetOutputType(out_id, &cand, 0) }.is_ok()
                {
                    out_ok = true;
                    break;
                }
            }
            if !out_ok {
                return Err("SetOutputType NV12/I420 rechazado".to_string());
            }
            Ok(())
        }
    }

    fn probe_mft_kind(
        codec: VideoCodec,
        category: GUID,
        subtype: GUID,
        is_encoder: bool,
        hw: bool,
        dxgi_manager: Option<&IMFDXGIDeviceManager>,
    ) -> (bool, String) {
        let info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: subtype,
        };
        let flags = if hw {
            (MFT_ENUM_FLAG_HARDWARE.0
                | MFT_ENUM_FLAG_SYNCMFT.0
                | MFT_ENUM_FLAG_ASYNCMFT.0
                | MFT_ENUM_FLAG_SORTANDFILTER.0) as u32
        } else {
            (MFT_ENUM_FLAG_SYNCMFT.0
                | MFT_ENUM_FLAG_LOCALMFT.0
                | MFT_ENUM_FLAG_ASYNCMFT.0
                | MFT_ENUM_FLAG_SORTANDFILTER.0) as u32
        };
        let acts = if is_encoder {
            enum_mft_activates(category, flags, None, Some(&info))
        } else {
            enum_mft_activates(category, flags, Some(&info), None)
        };
        if acts.is_empty() {
            return (false, "sin MFT registrado en Media Foundation".to_string());
        }
        let mut details = Vec::new();
        for act in &acts {
            let name = mft_friendly_name(act);
            let clsid = mft_clsid_string(act);
            let is_async = unsafe { act.GetUINT32(&MF_TRANSFORM_ASYNC) }.unwrap_or(0) != 0;
            match activate_mft_with_retry(act, is_async) {
                Ok((mft, retried)) => {
                    let probe_res = probe_test_configure_mft(
                        &mft,
                        subtype,
                        is_encoder,
                        if hw { dxgi_manager } else { None },
                    );
                    unsafe {
                        let _ = mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
                    }
                    drop(mft);
                    let _ = unsafe { act.ShutdownObject() };
                    match probe_res {
                        Ok(()) => {
                            let tag = if retried {
                                "init OK, retry sin pre-unlock"
                            } else {
                                "init OK"
                            };
                            details.push(format!("{name} [{clsid}] ({tag})"));
                            return (true, details.join(", "));
                        }
                        Err(reason) => {
                            details.push(format!("{name} [{clsid}] ({reason})"));
                        }
                    }
                }
                Err(e) => {
                    let hr = e.code().0 as u32;
                    let key = mft_cache_key(is_encoder, codec, hw, &name, &clsid);
                    mark_mft_failed(key, &format!("probe ActivateObject 0x{hr:08X}"));
                    details.push(format!(
                        "{name} [{clsid}] (async={is_async}, has_dm={}, ActivateObject 0x{hr:08X}: {e})",
                        dxgi_manager.is_some()
                    ));
                }
            }
        }
        warn!(
            codec = %codec.label(),
            is_encoder,
            hw,
            detail = %details.join("; "),
            "MFT registrado en Media Foundation pero falló la prueba de inicialización"
        );
        (false, details.join("; "))
    }

    fn detect_primary_adapter_name() -> String {
        let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
            return "Adaptador de pantalla Windows".to_string();
        };
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(0) }) else {
            return "Adaptador de pantalla Windows".to_string();
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            return "Adaptador de pantalla Windows".to_string();
        };
        let end = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        let name = OsString::from_wide(&desc.Description[..end])
            .to_string_lossy()
            .trim()
            .to_string();
        if name.is_empty() {
            "Adaptador de pantalla Windows".to_string()
        } else {
            name
        }
    }

    #[derive(Clone)]
    struct MonEntry {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        is_primary: bool,
        dpi_scale_pct: u32,
    }

    unsafe extern "system" fn enum_mon_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<MonEntry>) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(hmon, &mut info) }.as_bool() {
            let r = info.rcMonitor;
            out.push(MonEntry {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
                is_primary: (info.dwFlags & 1) != 0,
                dpi_scale_pct: get_monitor_dpi_scale_pct(hmon),
            });
        }
        BOOL(1)
    }

    fn ensure_per_monitor_dpi_v2() {
        type SetThreadDpiAwarenessContextFn = unsafe extern "system" fn(isize) -> isize;
        const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
        static FN_CACHE: OnceLock<Option<SetThreadDpiAwarenessContextFn>> = OnceLock::new();
        if let Some(f) = FN_CACHE.get_or_init(|| unsafe {
            let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
            let proc_addr = GetProcAddress(user32, s!("SetThreadDpiAwarenessContext"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                SetThreadDpiAwarenessContextFn,
            >(proc_addr))
        }) {
            unsafe {
                let _ = f(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            }
        }
    }

    fn get_monitor_dpi_scale_pct(hmon: HMONITOR) -> u32 {
        type GetDpiForMonitorFn = unsafe extern "system" fn(isize, i32, *mut u32, *mut u32) -> i32;
        const MDT_EFFECTIVE_DPI: i32 = 0;
        static FN_CACHE: OnceLock<Option<GetDpiForMonitorFn>> = OnceLock::new();
        if let Some(f) = FN_CACHE.get_or_init(|| unsafe {
            let shcore = LoadLibraryW(w!("shcore.dll")).ok()?;
            let proc_addr = GetProcAddress(shcore, s!("GetDpiForMonitor"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                GetDpiForMonitorFn,
            >(proc_addr))
        }) {
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let hr = unsafe { f(hmon.0 as isize, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
            if hr == 0 && dpi_x > 0 {
                return ((dpi_x as f32 * 100.0) / 96.0).round().clamp(50.0, 500.0) as u32;
            }
        }
        100
    }

    fn get_window_dpi_scale_pct(hwnd: HWND) -> u32 {
        type GetDpiForWindowFn = unsafe extern "system" fn(HWND) -> u32;
        static FN_CACHE: OnceLock<Option<GetDpiForWindowFn>> = OnceLock::new();
        if let Some(f) = FN_CACHE.get_or_init(|| unsafe {
            let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
            let proc_addr = GetProcAddress(user32, s!("GetDpiForWindow"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                GetDpiForWindowFn,
            >(proc_addr))
        }) {
            let dpi = unsafe { f(hwnd) };
            if dpi > 0 {
                return ((dpi as f32 * 100.0) / 96.0).round().clamp(50.0, 500.0) as u32;
            }
        }
        100
    }

    fn collect_monitors() -> Vec<MonEntry> {
        ensure_per_monitor_dpi_v2();
        let mut entries: Vec<MonEntry> = Vec::new();
        let ptr = &mut entries as *mut Vec<MonEntry>;
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(enum_mon_cb), LPARAM(ptr as isize));
        }
        entries
    }

    pub fn enumerate_monitors() -> Vec<RemoteSourceInfo> {
        collect_monitors()
            .into_iter()
            .enumerate()
            .map(|(idx, m)| {
                let w = (m.right - m.left).max(0) as u32;
                let h = (m.bottom - m.top).max(0) as u32;
                let label = if m.is_primary {
                    format!("Monitor {} (Principal) · {}x{}", idx + 1, w, h)
                } else {
                    format!("Monitor {} · {}x{}", idx + 1, w, h)
                };
                RemoteSourceInfo {
                    id: format!("mon:{idx}"),
                    name: label,
                    width: w,
                    height: h,
                    is_primary: m.is_primary,
                    kind: RemoteSourceKind::Monitor,
                    dpi_scale_pct: m.dpi_scale_pct,
                    origin_x: m.left,
                    origin_y: m.top,
                }
            })
            .collect()
    }

    struct WinEnumCtx {
        out: Vec<RemoteSourceInfo>,
    }

    unsafe extern "system" fn enum_win_cb(hwnd: HWND, data: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(data.0 as *mut WinEnumCtx) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let mut title_buf = [0u16; 256];
        let len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
        if len <= 0 {
            return BOOL(1);
        }
        let title = OsString::from_wide(&title_buf[..len as usize])
            .to_string_lossy()
            .trim()
            .to_string();
        if title.is_empty() || title == "Program Manager" {
            return BOOL(1);
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
            return BOOL(1);
        }
        let w = (rect.right - rect.left).max(0) as u32;
        let h = (rect.bottom - rect.top).max(0) as u32;
        if w < 180 || h < 120 {
            return BOOL(1);
        }
        let raw_id = hwnd.0 as isize;
        ctx.out.push(RemoteSourceInfo {
            id: format!("win:{raw_id}"),
            name: format!("Ventana: {title} · {w}x{h}"),
            width: w,
            height: h,
            is_primary: false,
            kind: RemoteSourceKind::Window,
            dpi_scale_pct: get_window_dpi_scale_pct(hwnd),
            origin_x: rect.left,
            origin_y: rect.top,
        });
        BOOL(1)
    }

    pub fn enumerate_windows() -> Vec<RemoteSourceInfo> {
        ensure_per_monitor_dpi_v2();
        let mut ctx = WinEnumCtx { out: Vec::new() };
        let ptr = &mut ctx as *mut WinEnumCtx;
        unsafe {
            let _ = EnumWindows(Some(enum_win_cb), LPARAM(ptr as isize));
        }
        ctx.out.truncate(24);
        ctx.out
    }

    fn probe_local_codec_caps_mta() -> CodecCaps {
        let _guard = MfGuard::init();
        let adapter_name = detect_primary_adapter_name();
        let probe_dxgi = create_probe_dxgi_manager();
        let dm_ref = probe_dxgi.as_ref().map(|(_, dm)| dm);
        let should_log = CODEC_PROBE_LOGGED.set(()).is_ok();

        let probe_entry = |codec: VideoCodec, max_w: u32, max_h: u32, max_fps: u32| {
            let g = codec_guid(codec);
            let (hw_enc, hw_enc_msg) =
                probe_mft_kind(codec, MFT_CATEGORY_VIDEO_ENCODER, g, true, true, dm_ref);
            let (hw_dec, hw_dec_msg) =
                probe_mft_kind(codec, MFT_CATEGORY_VIDEO_DECODER, g, false, true, dm_ref);
            let (sw_enc, sw_enc_msg) = if codec == VideoCodec::Av1 {
                (false, "AV1 solo hardware".to_string())
            } else {
                probe_mft_kind(codec, MFT_CATEGORY_VIDEO_ENCODER, g, true, false, None)
            };
            let (sw_dec, sw_dec_msg) =
                probe_mft_kind(codec, MFT_CATEGORY_VIDEO_DECODER, g, false, false, None);
            if should_log {
                info!(
                    adapter = %adapter_name,
                    has_dxgi_manager = dm_ref.is_some(),
                    codec = %codec.label(),
                    hw_enc,
                    hw_enc_detail = %hw_enc_msg,
                    hw_dec,
                    hw_dec_detail = %hw_dec_msg,
                    sw_enc,
                    sw_enc_detail = %sw_enc_msg,
                    sw_dec,
                    sw_dec_detail = %sw_dec_msg,
                    "Capacidades Media Foundation detectadas en hilo COM MTA (cacheadas para la sesión)"
                );
            }
            CodecCapEntry {
                hw_enc,
                hw_dec,
                sw_enc,
                sw_dec,
                max_width: max_w,
                max_height: max_h,
                max_fps,
            }
        };

        CodecCaps {
            av1: probe_entry(VideoCodec::Av1, 3840, 2160, 60),
            hevc: probe_entry(VideoCodec::Hevc, 3840, 2160, 60),
            h264: probe_entry(VideoCodec::H264, 1920, 1080, 60),
            adapter_name,
            hdr_active: false,
            manual_override: CodecPreference::Auto,
            accel_pref: AccelPreference::Auto,
        }
    }

    /// Sondeo real de MFTs hardware y software vía `MFTEnumEx` en un hilo limpio COM MTA
    /// para evitar `RPC_E_CHANGED_MODE (0x80010106)` cuando se invoca desde el hilo STA de Slint.
    pub fn detect_local_codec_caps(
        manual_override: CodecPreference,
        accel_pref: AccelPreference,
    ) -> CodecCaps {
        let mut caps = CACHED_CODEC_CAPS
            .get_or_init(|| {
                let spawned = std::thread::Builder::new()
                    .name("laneco-codec-probe".to_string())
                    .spawn(probe_local_codec_caps_mta)
                    .ok()
                    .and_then(|h| h.join().ok());
                spawned.unwrap_or_else(probe_local_codec_caps_mta)
            })
            .clone();
        caps.manual_override = manual_override;
        caps.accel_pref = accel_pref;
        caps
    }

    pub fn sample_remote_cursor(source: &RemoteSourceInfo) -> (u16, u16, bool, RemoteCursorShape) {
        let mut ci = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetCursorInfo(&mut ci) }.is_err() {
            return (0, 0, false, RemoteCursorShape::Arrow);
        }
        let showing = (ci.flags.0 & CURSOR_SHOWING.0) != 0;
        if !showing {
            return (0, 0, false, RemoteCursorShape::Arrow);
        }
        let rect = match resolve_source_target_rect(source) {
            Ok(r) => r,
            Err(_) => return (0, 0, false, RemoteCursorShape::Arrow),
        };
        let w = (rect.right - rect.left).max(1) as f32;
        let h = (rect.bottom - rect.top).max(1) as f32;
        let inside = ci.ptScreenPos.x >= rect.left
            && ci.ptScreenPos.x <= rect.right
            && ci.ptScreenPos.y >= rect.top
            && ci.ptScreenPos.y <= rect.bottom;
        if !inside {
            return (0, 0, false, RemoteCursorShape::Arrow);
        }
        let nx = (((ci.ptScreenPos.x - rect.left) as f32) / w).clamp(0.0, 1.0);
        let ny = (((ci.ptScreenPos.y - rect.top) as f32) / h).clamp(0.0, 1.0);
        let shape = if unsafe { LoadCursorW(None, IDC_IBEAM) }.ok() == Some(ci.hCursor) {
            RemoteCursorShape::IBeam
        } else if unsafe { LoadCursorW(None, IDC_HAND) }.ok() == Some(ci.hCursor) {
            RemoteCursorShape::Hand
        } else if unsafe { LoadCursorW(None, IDC_WAIT) }.ok() == Some(ci.hCursor)
            || unsafe { LoadCursorW(None, IDC_APPSTARTING) }.ok() == Some(ci.hCursor)
        {
            RemoteCursorShape::Wait
        } else if unsafe { LoadCursorW(None, IDC_SIZEALL) }.ok() == Some(ci.hCursor) {
            RemoteCursorShape::SizeAll
        } else {
            let _ = unsafe { LoadCursorW(None, IDC_ARROW) };
            RemoteCursorShape::Arrow
        };
        (
            (nx * 65_535.0).round() as u16,
            (ny * 65_535.0).round() as u16,
            true,
            shape,
        )
    }

    const NV12_POOL_LEN: usize = 3;

    /// Conversor BGRA -> NV12 en GPU vía D3D11 Video Processor con pool circular de texturas
    /// y sincronización explícita (`Flush`) antes de entregar la superficie a Media Foundation.
    struct GpuNv12Converter {
        video_device: ID3D11VideoDevice,
        video_context: ID3D11VideoContext,
        context: ID3D11DeviceContext,
        vp_enum: ID3D11VideoProcessorEnumerator,
        vp: ID3D11VideoProcessor,
        nv12_pool: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
        pool_idx: usize,
        has_output: bool,
        in_w: u32,
        in_h: u32,
        out_w: u32,
        out_h: u32,
    }

    impl GpuNv12Converter {
        fn new(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
            in_w: u32,
            in_h: u32,
            out_w: u32,
            out_h: u32,
            fps: u32,
        ) -> Result<Self> {
            let video_device: ID3D11VideoDevice = device
                .cast()
                .map_err(|e| anyhow!("ID3D11VideoDevice no disponible: {e}"))?;
            let video_context: ID3D11VideoContext = context
                .cast()
                .map_err(|e| anyhow!("ID3D11VideoContext no disponible: {e}"))?;
            let out_w = (out_w & !1).max(160);
            let out_h = (out_h & !1).max(120);
            let rate = DXGI_RATIONAL {
                Numerator: fps.clamp(5, 60),
                Denominator: 1,
            };
            let content_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: in_w,
                InputHeight: in_h,
                OutputFrameRate: rate,
                OutputWidth: out_w,
                OutputHeight: out_h,
                Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            };
            let vp_enum = unsafe { video_device.CreateVideoProcessorEnumerator(&content_desc) }
                .map_err(|e| anyhow!("CreateVideoProcessorEnumerator falló: {e}"))?;
            let vp = unsafe { video_device.CreateVideoProcessor(&vp_enum, 0) }
                .map_err(|e| anyhow!("CreateVideoProcessor falló: {e}"))?;

            let tex_desc = D3D11_TEXTURE2D_DESC {
                Width: out_w,
                Height: out_h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let out_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            };
            let mut nv12_pool = Vec::with_capacity(NV12_POOL_LEN);
            for _ in 0..NV12_POOL_LEN {
                let mut tex = None;
                unsafe { device.CreateTexture2D(&tex_desc, None, Some(&mut tex)) }
                    .map_err(|e| anyhow!("CreateTexture2D NV12 falló: {e}"))?;
                let nv12_tex = tex.ok_or_else(|| anyhow!("CreateTexture2D NV12 devolvió None"))?;
                let mut ov = None;
                unsafe {
                    video_device.CreateVideoProcessorOutputView(
                        &nv12_tex,
                        &vp_enum,
                        &out_desc,
                        Some(&mut ov),
                    )
                }
                .map_err(|e| anyhow!("CreateVideoProcessorOutputView falló: {e}"))?;
                let out_view =
                    ov.ok_or_else(|| anyhow!("CreateVideoProcessorOutputView devolvió None"))?;
                nv12_pool.push((nv12_tex, out_view));
            }

            Ok(Self {
                video_device,
                video_context,
                context: context.clone(),
                vp_enum,
                vp,
                nv12_pool,
                pool_idx: 0,
                has_output: false,
                in_w,
                in_h,
                out_w,
                out_h,
            })
        }

        fn current_tex(&self) -> Option<&ID3D11Texture2D> {
            if !self.has_output {
                return None;
            }
            self.nv12_pool.get(self.pool_idx).map(|(tex, _)| tex)
        }

        fn convert(
            &mut self,
            src_bgra: &ID3D11Texture2D,
            src_rect: RECT,
            dst_w: u32,
            dst_h: u32,
        ) -> Result<&ID3D11Texture2D> {
            let next_idx = next_nv12_pool_index(self.pool_idx, self.nv12_pool.len());
            let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV {
                        MipSlice: 0,
                        ArraySlice: 0,
                    },
                },
            };
            let mut iv = None;
            unsafe {
                self.video_device.CreateVideoProcessorInputView(
                    src_bgra,
                    &self.vp_enum,
                    &in_desc,
                    Some(&mut iv),
                )
            }
            .map_err(|e| anyhow!("CreateVideoProcessorInputView falló: {e}"))?;
            let in_view =
                iv.ok_or_else(|| anyhow!("CreateVideoProcessorInputView devolvió None"))?;
            let dst_rect = RECT {
                left: 0,
                top: 0,
                right: dst_w as i32,
                bottom: dst_h as i32,
            };
            unsafe {
                self.video_context.VideoProcessorSetStreamSourceRect(
                    &self.vp,
                    0,
                    true,
                    Some(&src_rect),
                );
                self.video_context.VideoProcessorSetStreamDestRect(
                    &self.vp,
                    0,
                    true,
                    Some(&dst_rect),
                );
                self.video_context.VideoProcessorSetOutputTargetRect(
                    &self.vp,
                    true,
                    Some(&dst_rect),
                );
            }
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(Some(in_view)),
                ..Default::default()
            };
            let out_view = &self.nv12_pool[next_idx].1;
            let blt_res = unsafe {
                self.video_context.VideoProcessorBlt(
                    &self.vp,
                    out_view,
                    0,
                    std::slice::from_ref(&stream),
                )
            };
            // Liberar siempre el refcount COM de pInputSurface aunque VideoProcessorBlt falle.
            let _ = unsafe { ManuallyDrop::take(&mut stream.pInputSurface) };
            blt_res.map_err(|e| anyhow!("VideoProcessorBlt BGRA->NV12 falló: {e}"))?;
            // Asegurar que los comandos GPU queden enviados antes de entregar la superficie NV12 al MFT.
            unsafe {
                self.context.Flush();
            }
            self.pool_idx = next_idx;
            self.has_output = true;
            Ok(&self.nv12_pool[self.pool_idx].0)
        }
    }

    enum DxgiFrameResult {
        GpuNv12 {
            width: u32,
            height: u32,
        },
        CpuBgra {
            width: u32,
            height: u32,
            all_black: bool,
        },
        Unchanged,
    }

    struct DxgiCaptureSession {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        duplication: IDXGIOutputDuplication,
        dxgi_manager: Option<IMFDXGIDeviceManager>,
        gpu_conv: Option<GpuNv12Converter>,
        staging: Option<ID3D11Texture2D>,
        staging_w: u32,
        staging_h: u32,
        output_rect: RECT,
        dirty_buf: Vec<u8>,
    }

    impl DxgiCaptureSession {
        fn open(source: &RemoteSourceInfo) -> Result<Self> {
            let target_rect = resolve_source_target_rect(source)?;
            let factory = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }
                .map_err(|e| anyhow!("No se pudo crear IDXGIFactory1: {e}"))?;

            let mut best: Option<(IDXGIAdapter1, IDXGIOutput1, RECT, i64)> = None;
            let mut adapter_idx = 0u32;
            while let Ok(adapter) = unsafe { factory.EnumAdapters1(adapter_idx) } {
                adapter_idx += 1;
                let mut out_idx = 0u32;
                while let Ok(output) = unsafe { adapter.EnumOutputs(out_idx) } {
                    out_idx += 1;
                    let Ok(desc) = (unsafe { output.GetDesc() }) else {
                        continue;
                    };
                    let r = desc.DesktopCoordinates;
                    let ix = (r.right.min(target_rect.right) - r.left.max(target_rect.left)).max(0)
                        as i64;
                    let iy = (r.bottom.min(target_rect.bottom) - r.top.max(target_rect.top)).max(0)
                        as i64;
                    let area = ix * iy;
                    if let Ok(output1) = output.cast::<IDXGIOutput1>()
                        && best.as_ref().is_none_or(|b| area > b.3)
                    {
                        best = Some((adapter.clone(), output1, r, area));
                    }
                }
            }

            let (adapter, output1, output_rect, area) =
                best.ok_or_else(|| anyhow!("No se encontró salida DXGI disponible."))?;
            if area <= 0 {
                let msg = match source.kind {
                    RemoteSourceKind::Window => {
                        "La ventana seleccionada está fuera de los monitores visibles."
                    }
                    RemoteSourceKind::Monitor => {
                        "El monitor seleccionado ya no está conectado o visible."
                    }
                };
                return Err(anyhow!(msg));
            }

            let adapter_base: IDXGIAdapter = adapter
                .cast()
                .map_err(|e| anyhow!("Error convirtiendo adaptador DXGI: {e}"))?;
            let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
            let mut device = None;
            let mut context = None;
            // Intentar habilitar VIDEO_SUPPORT para GPU zero-copy; si el driver lo rechaza,
            // caer automáticamente a BGRA_SUPPORT estándar.
            let create_res = unsafe {
                D3D11CreateDevice(
                    Some(&adapter_base),
                    D3D_DRIVER_TYPE_UNKNOWN,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            };
            if create_res.is_err() {
                device = None;
                context = None;
                unsafe {
                    D3D11CreateDevice(
                        Some(&adapter_base),
                        D3D_DRIVER_TYPE_UNKNOWN,
                        HMODULE::default(),
                        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                        Some(&levels),
                        D3D11_SDK_VERSION,
                        Some(&mut device),
                        None,
                        Some(&mut context),
                    )
                }
                .map_err(|e| anyhow!("Error inicializando D3D11CreateDevice: {e}"))?;
            }

            let device =
                device.ok_or_else(|| anyhow!("D3D11CreateDevice no devolvió dispositivo"))?;
            let context =
                context.ok_or_else(|| anyhow!("D3D11CreateDevice no devolvió contexto"))?;
            if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                unsafe {
                    let _ = mt.SetMultithreadProtected(true);
                }
            }
            let duplication = unsafe { output1.DuplicateOutput(&device) }
                .map_err(|e| anyhow!("No se pudo iniciar DXGI DuplicateOutput: {e}"))?;

            let mut reset_token: u32 = 0;
            let mut dm_opt: Option<IMFDXGIDeviceManager> = None;
            let dxgi_manager = unsafe { MFCreateDXGIDeviceManager(&mut reset_token, &mut dm_opt) }
                .ok()
                .and(dm_opt)
                .and_then(|dm| {
                    unsafe { dm.ResetDevice(&device, reset_token) }
                        .ok()
                        .map(|()| dm)
                });

            Ok(Self {
                device,
                context,
                duplication,
                dxgi_manager,
                gpu_conv: None,
                staging: None,
                staging_w: 0,
                staging_h: 0,
                output_rect,
                dirty_buf: Vec::new(),
            })
        }

        fn dxgi_manager(&self) -> Option<&IMFDXGIDeviceManager> {
            self.dxgi_manager.as_ref()
        }

        fn current_gpu_nv12(&self) -> Option<&ID3D11Texture2D> {
            self.gpu_conv.as_ref().and_then(|c| c.current_tex())
        }

        fn acquire_frame(
            &mut self,
            source: &RemoteSourceInfo,
            max_w: u32,
            max_h: u32,
            fps: u32,
            prefer_gpu: bool,
            bgra_scratch: &mut Vec<u8>,
        ) -> Result<DxgiFrameResult> {
            let crop_rect = if source.kind == RemoteSourceKind::Window {
                let win_r = resolve_source_target_rect(source)?;
                let left = (win_r.left.max(self.output_rect.left) - self.output_rect.left).max(0);
                let top = (win_r.top.max(self.output_rect.top) - self.output_rect.top).max(0);
                let right =
                    (win_r.right.min(self.output_rect.right) - self.output_rect.left).max(left + 1);
                let bottom =
                    (win_r.bottom.min(self.output_rect.bottom) - self.output_rect.top).max(top + 1);
                Some((
                    left as u32,
                    top as u32,
                    (right - left) as u32,
                    (bottom - top) as u32,
                ))
            } else {
                None
            };

            let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource = None;
            let res = unsafe {
                self.duplication
                    .AcquireNextFrame(4, &mut frame_info, &mut resource)
            };
            if let Err(err) = res {
                if err.code() == DXGI_ERROR_WAIT_TIMEOUT {
                    return Ok(DxgiFrameResult::Unchanged);
                }
                if err.code() == DXGI_ERROR_ACCESS_LOST {
                    return Err(anyhow!("DXGI_ACCESS_LOST"));
                }
                return Err(anyhow!("Error AcquireNextFrame: {err}"));
            }

            if frame_info.TotalMetadataBufferSize == 0
                && frame_info.LastPresentTime == 0
                && frame_info.LastMouseUpdateTime == 0
            {
                unsafe {
                    let _ = self.duplication.ReleaseFrame();
                }
                return Ok(DxgiFrameResult::Unchanged);
            }

            if frame_info.TotalMetadataBufferSize > 0
                && let Some(crop) = crop_rect
            {
                let buf_bytes = frame_info.TotalMetadataBufferSize as usize;
                if buf_bytes <= 1024 * 1024 {
                    if self.dirty_buf.len() < buf_bytes {
                        self.dirty_buf.resize(buf_bytes, 0);
                    }
                    let mut req: u32 = 0;
                    let dirty_res = unsafe {
                        self.duplication.GetFrameDirtyRects(
                            self.dirty_buf.len() as u32,
                            self.dirty_buf.as_mut_ptr() as *mut RECT,
                            &mut req,
                        )
                    };
                    if dirty_res.is_ok() {
                        let rect_sz = std::mem::size_of::<RECT>();
                        let count = (req as usize) / rect_sz;
                        if count > 0 {
                            let rects_slice = unsafe {
                                std::slice::from_raw_parts(
                                    self.dirty_buf.as_ptr() as *const RECT,
                                    count,
                                )
                            };
                            let tuples: Vec<(i32, i32, i32, i32)> = rects_slice
                                .iter()
                                .map(|r| (r.left, r.top, r.right, r.bottom))
                                .collect();
                            if !rects_intersect_crop(&tuples, crop) {
                                unsafe {
                                    let _ = self.duplication.ReleaseFrame();
                                }
                                return Ok(DxgiFrameResult::Unchanged);
                            }
                        }
                    }
                }
            }

            let tex_res = resource.and_then(|r| r.cast::<ID3D11Texture2D>().ok());
            let Some(desktop_tex) = tex_res else {
                unsafe {
                    let _ = self.duplication.ReleaseFrame();
                }
                return Ok(DxgiFrameResult::Unchanged);
            };

            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe { desktop_tex.GetDesc(&mut desc) };

            if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                unsafe {
                    let _ = self.duplication.ReleaseFrame();
                }
                return Err(anyhow!("DXGI_FORMAT_UNSUPPORTED:{:?}", desc.Format));
            }

            let (cx, cy, cw, ch) = crop_rect.unwrap_or((0, 0, desc.Width, desc.Height));
            let (dst_w, dst_h) = fit_dimensions(cw, ch, max_w, max_h);

            if prefer_gpu {
                let need_init = self.gpu_conv.as_ref().is_none_or(|c| {
                    c.in_w != desc.Width
                        || c.in_h != desc.Height
                        || c.out_w != dst_w
                        || c.out_h != dst_h
                });
                if need_init {
                    match GpuNv12Converter::new(
                        &self.device,
                        &self.context,
                        desc.Width,
                        desc.Height,
                        dst_w,
                        dst_h,
                        fps,
                    ) {
                        Ok(conv) => self.gpu_conv = Some(conv),
                        Err(e) => {
                            warn!(
                                error = %e,
                                "VideoProcessor D3D11 no disponible; usando ruta CPU DXGI"
                            );
                            self.gpu_conv = None;
                        }
                    }
                }
                if let Some(ref mut conv) = self.gpu_conv {
                    let src_rect = RECT {
                        left: cx as i32,
                        top: cy as i32,
                        right: (cx + cw) as i32,
                        bottom: (cy + ch) as i32,
                    };
                    let conv_res = conv
                        .convert(&desktop_tex, src_rect, dst_w, dst_h)
                        .map(|_| ());
                    unsafe {
                        let _ = self.duplication.ReleaseFrame();
                    }
                    match conv_res {
                        Ok(()) => {
                            return Ok(DxgiFrameResult::GpuNv12 {
                                width: dst_w,
                                height: dst_h,
                            });
                        }
                        Err(e) => {
                            warn!(
                                error = %e,
                                "Fallo conversión GPU BGRA->NV12; cambiando a ruta CPU"
                            );
                            self.gpu_conv = None;
                            return Err(anyhow!("GPU_CONVERT_FAILED:{e}"));
                        }
                    }
                }
            }

            if self.staging.is_none()
                || self.staging_w != desc.Width
                || self.staging_h != desc.Height
            {
                let staging_desc = D3D11_TEXTURE2D_DESC {
                    Width: desc.Width,
                    Height: desc.Height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut st = None;
                unsafe {
                    self.device
                        .CreateTexture2D(&staging_desc, None, Some(&mut st))
                }
                .map_err(|e| {
                    unsafe {
                        let _ = self.duplication.ReleaseFrame();
                    }
                    anyhow!("Error creando textura staging D3D11: {e}")
                })?;
                self.staging = st;
                self.staging_w = desc.Width;
                self.staging_h = desc.Height;
            }

            let Some(ref staging_tex) = self.staging else {
                unsafe {
                    let _ = self.duplication.ReleaseFrame();
                }
                return Err(anyhow!("Textura staging D3D11 no disponible"));
            };

            unsafe { self.context.CopyResource(staging_tex, &desktop_tex) };
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            let map_res = unsafe {
                self.context
                    .Map(staging_tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            };
            unsafe {
                let _ = self.duplication.ReleaseFrame();
            }
            map_res.map_err(|e| anyhow!("Error mapeando textura staging D3D11: {e}"))?;

            let row_pitch = mapped.RowPitch as usize;
            let src_len = row_pitch.saturating_mul(desc.Height as usize);
            let src_slice =
                unsafe { std::slice::from_raw_parts(mapped.pData as *const u8, src_len) };
            let all_black = bgra_crop_scale_into(
                src_slice,
                row_pitch,
                (desc.Width, desc.Height),
                (cx, cy, cw, ch),
                (dst_w, dst_h),
                bgra_scratch,
            );
            unsafe { self.context.Unmap(staging_tex, 0) };

            Ok(DxgiFrameResult::CpuBgra {
                width: dst_w,
                height: dst_h,
                all_black,
            })
        }
    }

    fn resolve_source_target_rect(source: &RemoteSourceInfo) -> Result<RECT> {
        match source.kind {
            RemoteSourceKind::Monitor => {
                let idx = source
                    .id
                    .strip_prefix("mon:")
                    .and_then(|s| s.parse::<usize>().ok())
                    .ok_or_else(|| anyhow!("Identificador de monitor no válido."))?;
                let mons = collect_monitors();
                let m = mons.get(idx).ok_or_else(|| {
                    anyhow!("El monitor seleccionado desapareció; no se compartirá otro monitor.")
                })?;
                Ok(RECT {
                    left: m.left,
                    top: m.top,
                    right: m.right,
                    bottom: m.bottom,
                })
            }
            RemoteSourceKind::Window => {
                let raw = source
                    .id
                    .strip_prefix("win:")
                    .and_then(|s| s.parse::<isize>().ok())
                    .ok_or_else(|| anyhow!("Identificador de ventana no válido."))?;
                let hwnd = HWND(raw as *mut std::ffi::c_void);
                if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
                    return Err(anyhow!(
                        "La ventana compartida se cerró o dejó de estar visible."
                    ));
                }
                if unsafe { IsIconic(hwnd) }.as_bool() {
                    return Err(anyhow!(ERR_WINDOW_MINIMIZED));
                }
                let mut rect = RECT::default();
                unsafe { GetWindowRect(hwnd, &mut rect) }
                    .map_err(|_| anyhow!("No se pudo leer el rectángulo de la ventana."))?;
                Ok(rect)
            }
        }
    }

    fn capture_gdi_fallback(
        source: &RemoteSourceInfo,
        max_w: u32,
        max_h: u32,
    ) -> Result<(u32, u32, Vec<u8>, bool)> {
        let (src_x, src_y, src_w, src_h, target_hwnd, win_screen_rect) = match source.kind {
            RemoteSourceKind::Monitor => {
                let r = resolve_source_target_rect(source)?;
                (
                    r.left,
                    r.top,
                    (r.right - r.left).max(1),
                    (r.bottom - r.top).max(1),
                    unsafe { GetDesktopWindow() },
                    None,
                )
            }
            RemoteSourceKind::Window => {
                let raw = source
                    .id
                    .strip_prefix("win:")
                    .and_then(|s| s.parse::<isize>().ok())
                    .ok_or_else(|| anyhow!("Identificador de ventana no válido."))?;
                let hwnd = HWND(raw as *mut std::ffi::c_void);
                let r = resolve_source_target_rect(source)?;
                (
                    0,
                    0,
                    (r.right - r.left).max(1),
                    (r.bottom - r.top).max(1),
                    hwnd,
                    Some(r),
                )
            }
        };
        let (dst_w, dst_h) = fit_dimensions(src_w as u32, src_h as u32, max_w, max_h);
        if let Ok(frame) = capture_gdi_region(target_hwnd, src_x, src_y, src_w, src_h, dst_w, dst_h)
            && !(win_screen_rect.is_some() && frame.3)
        {
            return Ok(frame);
        }
        // Si una ventana cruza monitores o devuelve negro con GetDC(hwnd), capturar su región
        // directamente desde el DC virtual del escritorio.
        if let Some(r) = win_screen_rect {
            return capture_gdi_region(
                unsafe { GetDesktopWindow() },
                r.left,
                r.top,
                (r.right - r.left).max(1),
                (r.bottom - r.top).max(1),
                dst_w,
                dst_h,
            );
        }
        Err(anyhow!(
            "Windows no permitió capturar la pantalla (bloqueo, UAC o contenido protegido)."
        ))
    }

    fn capture_gdi_region(
        target_hwnd: HWND,
        src_x: i32,
        src_y: i32,
        src_w: i32,
        src_h: i32,
        dst_w: u32,
        dst_h: u32,
    ) -> Result<(u32, u32, Vec<u8>, bool)> {
        unsafe {
            let src_dc = GetDC(Some(target_hwnd));
            if src_dc.is_invalid() {
                return Err(anyhow!(
                    "Windows bloqueó la captura (pantalla bloqueada o UAC)."
                ));
            }
            let mem_dc = CreateCompatibleDC(Some(src_dc));
            if mem_dc.is_invalid() {
                let _ = ReleaseDC(Some(target_hwnd), src_dc);
                return Err(anyhow!("No se pudo inicializar búfer GDI."));
            }
            let bmp = CreateCompatibleBitmap(src_dc, dst_w as i32, dst_h as i32);
            if bmp.is_invalid() {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(Some(target_hwnd), src_dc);
                return Err(anyhow!("No se pudo crear bitmap GDI."));
            }
            let old_obj = SelectObject(mem_dc, bmp.into());
            let ok = if (src_w as u32) == dst_w && (src_h as u32) == dst_h {
                BitBlt(
                    mem_dc,
                    0,
                    0,
                    dst_w as i32,
                    dst_h as i32,
                    Some(src_dc),
                    src_x,
                    src_y,
                    SRCCOPY,
                )
                .is_ok()
            } else {
                let _ = SetStretchBltMode(mem_dc, HALFTONE);
                StretchBlt(
                    mem_dc,
                    0,
                    0,
                    dst_w as i32,
                    dst_h as i32,
                    Some(src_dc),
                    src_x,
                    src_y,
                    src_w,
                    src_h,
                    SRCCOPY,
                )
                .as_bool()
            };
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: dst_w as i32,
                    biHeight: -(dst_h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bgra = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
            let rows = if ok {
                GetDIBits(
                    mem_dc,
                    bmp,
                    0,
                    dst_h,
                    Some(bgra.as_mut_ptr().cast()),
                    &mut bmi,
                    DIB_RGB_COLORS,
                )
            } else {
                0
            };
            let _ = SelectObject(mem_dc, old_obj);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(Some(target_hwnd), src_dc);
            if rows == 0 {
                return Err(anyhow!(
                    "Windows no permitió capturar la pantalla (bloqueo, UAC o contenido protegido)."
                ));
            }
            let mut non_zero = false;
            for px in bgra.as_chunks_mut::<4>().0 {
                px[3] = 255;
                if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                    non_zero = true;
                }
            }
            Ok((dst_w, dst_h, bgra, !non_zero))
        }
    }

    fn mft_stream_ids(mft: &IMFTransform) -> (u32, u32) {
        let mut in_ids = [0u32; 1];
        let mut out_ids = [0u32; 1];
        if unsafe { mft.GetStreamIDs(&mut in_ids, &mut out_ids) }.is_ok() {
            (in_ids[0], out_ids[0])
        } else {
            (0, 0)
        }
    }

    fn is_encoded_keyframe(codec: VideoCodec, data: &[u8]) -> bool {
        match codec {
            VideoCodec::H264 => {
                let mut i = 0;
                while i + 4 < data.len() {
                    if data[i] == 0 && data[i + 1] == 0 {
                        let start = if data[i + 2] == 1 {
                            Some(i + 3)
                        } else if data[i + 2] == 0 && data.get(i + 3) == Some(&1) {
                            Some(i + 4)
                        } else {
                            None
                        };
                        if let Some(pos) = start
                            && let Some(&hdr) = data.get(pos)
                        {
                            let nalu = hdr & 0x1F;
                            if nalu == 5 || nalu == 7 {
                                return true;
                            }
                            i = pos;
                            continue;
                        }
                    }
                    i += 1;
                }
                false
            }
            VideoCodec::Hevc => {
                let mut i = 0;
                while i + 4 < data.len() {
                    if data[i] == 0 && data[i + 1] == 0 {
                        let start = if data[i + 2] == 1 {
                            Some(i + 3)
                        } else if data[i + 2] == 0 && data.get(i + 3) == Some(&1) {
                            Some(i + 4)
                        } else {
                            None
                        };
                        if let Some(pos) = start
                            && let Some(&hdr) = data.get(pos)
                        {
                            let nalu = (hdr >> 1) & 0x3F;
                            if (16..=21).contains(&nalu) || nalu == 32 {
                                return true;
                            }
                            i = pos;
                            continue;
                        }
                    }
                    i += 1;
                }
                false
            }
            VideoCodec::Av1 => !data.is_empty() && ((data[0] >> 3) & 0x0F) == 1,
        }
    }

    fn read_sample_bytes(sample: &IMFSample) -> Result<Vec<u8>> {
        let buf = unsafe { sample.ConvertToContiguousBuffer() }
            .map_err(|e| anyhow!("Error extrayendo búfer de IMFSample: {e}"))?;
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut cur_len: u32 = 0;
        unsafe { buf.Lock(&mut ptr, None, Some(&mut cur_len)) }
            .map_err(|e| anyhow!("Error bloqueando IMFMediaBuffer: {e}"))?;
        let bytes = if ptr.is_null() || cur_len == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(ptr, cur_len as usize) }.to_vec()
        };
        unsafe {
            let _ = buf.Unlock();
        }
        Ok(bytes)
    }

    fn alloc_sample_from_bytes(
        data: &[u8],
        pts_100ns: i64,
        dur_100ns: i64,
        cached_buf: &mut Option<(u32, IMFMediaBuffer)>,
    ) -> Result<IMFSample> {
        let needed = data.len().max(1) as u32;
        let buf = match cached_buf.as_ref() {
            Some((cap, existing)) if *cap >= needed => existing.clone(),
            _ => {
                let created = unsafe { MFCreateMemoryBuffer(needed) }
                    .map_err(|e| anyhow!("MFCreateMemoryBuffer falló: {e}"))?;
                *cached_buf = Some((needed, created.clone()));
                created
            }
        };
        let mut ptr: *mut u8 = std::ptr::null_mut();
        unsafe { buf.Lock(&mut ptr, None, None) }
            .map_err(|e| anyhow!("Error Lock en buffer de entrada: {e}"))?;
        if !ptr.is_null() && !data.is_empty() {
            unsafe {
                std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
            }
        }
        unsafe {
            let _ = buf.Unlock();
            buf.SetCurrentLength(data.len() as u32)
                .map_err(|e| anyhow!("SetCurrentLength falló: {e}"))?;
        }
        let sample =
            unsafe { MFCreateSample() }.map_err(|e| anyhow!("MFCreateSample falló: {e}"))?;
        unsafe {
            sample
                .AddBuffer(&buf)
                .map_err(|e| anyhow!("AddBuffer falló: {e}"))?;
            let _ = sample.SetSampleTime(pts_100ns);
            let _ = sample.SetSampleDuration(dur_100ns);
        }
        Ok(sample)
    }

    fn make_out_sample(cb_size: u32) -> Result<IMFSample> {
        let buf = unsafe { MFCreateMemoryBuffer(cb_size.max(65_536)) }
            .map_err(|e| anyhow!("MFCreateMemoryBuffer salida falló: {e}"))?;
        let sample =
            unsafe { MFCreateSample() }.map_err(|e| anyhow!("MFCreateSample salida falló: {e}"))?;
        unsafe {
            sample
                .AddBuffer(&buf)
                .map_err(|e| anyhow!("AddBuffer salida falló: {e}"))?;
        }
        Ok(sample)
    }

    fn pull_mft_output_sample(
        mft: &IMFTransform,
        out_id: u32,
        provides_samples: bool,
        min_cb_size: u32,
    ) -> std::result::Result<IMFSample, windows::core::Error> {
        let caller_sample = if provides_samples {
            None
        } else {
            make_out_sample(min_cb_size).ok()
        };
        let mut out_buf = MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: out_id,
            pSample: ManuallyDrop::new(caller_sample),
            dwStatus: 0,
            pEvents: ManuallyDrop::new(None),
        };
        let mut status: u32 = 0;
        let res = unsafe { mft.ProcessOutput(0, std::slice::from_mut(&mut out_buf), &mut status) };
        let sample_opt = unsafe { ManuallyDrop::take(&mut out_buf.pSample) };
        let _events = unsafe { ManuallyDrop::take(&mut out_buf.pEvents) };
        res?;
        sample_opt.ok_or_else(|| windows::core::Error::from(MF_E_TRANSFORM_NEED_MORE_INPUT))
    }

    struct MfVideoEncoder {
        _guard: MfGuard,
        mft: IMFTransform,
        event_gen: Option<IMFMediaEventGenerator>,
        codec_api: Option<ICodecAPI>,
        in_id: u32,
        out_id: u32,
        provides_samples: bool,
        out_buf_size: u32,
        async_need_input: u32,
        codec: VideoCodec,
        width: u32,
        height: u32,
        fps: u32,
        is_hw: bool,
        d3d11_aware: bool,
        nv12_scratch: Vec<u8>,
        input_buf_cache: Option<(u32, IMFMediaBuffer)>,
    }

    impl MfVideoEncoder {
        fn new(
            codec: VideoCodec,
            prefer_hw: bool,
            width: u32,
            height: u32,
            fps: u32,
            bitrate_kbps: u32,
            dxgi_manager: Option<&IMFDXGIDeviceManager>,
        ) -> Result<Self> {
            let guard = MfGuard::init();
            let w = (width & !1).max(160);
            let h = (height & !1).max(120);
            let fps = fps.clamp(5, 60);
            let out_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: codec_guid(codec),
            };

            let mut attempts: Vec<(bool, IMFActivate)> = Vec::new();
            let mut seen_clsids: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            if prefer_hw {
                let hw_flags = (MFT_ENUM_FLAG_HARDWARE.0
                    | MFT_ENUM_FLAG_ASYNCMFT.0
                    | MFT_ENUM_FLAG_SORTANDFILTER.0) as u32;
                for act in
                    enum_mft_activates(MFT_CATEGORY_VIDEO_ENCODER, hw_flags, None, Some(&out_info))
                {
                    let clsid = mft_clsid_string(&act);
                    if seen_clsids.insert(format!("hw|{clsid}")) {
                        attempts.push((true, act));
                    }
                }
                let hw_sync_flags = (MFT_ENUM_FLAG_HARDWARE.0
                    | MFT_ENUM_FLAG_SYNCMFT.0
                    | MFT_ENUM_FLAG_SORTANDFILTER.0) as u32;
                for act in enum_mft_activates(
                    MFT_CATEGORY_VIDEO_ENCODER,
                    hw_sync_flags,
                    None,
                    Some(&out_info),
                ) {
                    let clsid = mft_clsid_string(&act);
                    if seen_clsids.insert(format!("hw|{clsid}")) {
                        attempts.push((true, act));
                    }
                }
            }
            let sw_flags = (MFT_ENUM_FLAG_SYNCMFT.0
                | MFT_ENUM_FLAG_LOCALMFT.0
                | MFT_ENUM_FLAG_SORTANDFILTER.0) as u32;
            for act in
                enum_mft_activates(MFT_CATEGORY_VIDEO_ENCODER, sw_flags, None, Some(&out_info))
            {
                let clsid = mft_clsid_string(&act);
                if seen_clsids.insert(format!("sw|{clsid}")) {
                    attempts.push((false, act));
                }
            }

            let mut last_err = anyhow!("No se encontraron MFTs de codificación para {:?}", codec);
            for (is_hw, activate) in attempts {
                let name = mft_friendly_name(&activate);
                let clsid = mft_clsid_string(&activate);
                let key = mft_cache_key(true, codec, is_hw, &name, &clsid);
                if is_mft_blacklisted(&key) {
                    debug!(
                        codec = %codec.label(),
                        mft = %name,
                        clsid = %clsid,
                        hw = is_hw,
                        "Omitiendo MFT de codificación en caché negativa"
                    );
                    continue;
                }
                match Self::try_activate(
                    &activate,
                    codec,
                    is_hw,
                    w,
                    h,
                    fps,
                    bitrate_kbps,
                    if is_hw { dxgi_manager } else { None },
                ) {
                    Ok(mut enc) => {
                        info!(
                            codec = %codec.label(),
                            mft = %name,
                            clsid = %clsid,
                            hw = is_hw,
                            d3d11_zero_copy = enc.d3d11_aware,
                            width = w,
                            height = h,
                            fps,
                            bitrate_kbps,
                            "Codificador Media Foundation inicializado"
                        );
                        enc._guard = guard;
                        return Ok(enc);
                    }
                    Err(e) => {
                        let reason = e.to_string();
                        warn!(
                            codec = %codec.label(),
                            mft = %name,
                            clsid = %clsid,
                            hw = is_hw,
                            width = w,
                            height = h,
                            fps,
                            error = %reason,
                            "Intento de codificador Media Foundation falló"
                        );
                        mark_mft_failed(key, &reason);
                        last_err = e;
                    }
                }
            }
            Err(last_err)
        }

        #[allow(clippy::too_many_arguments)]
        fn try_activate(
            activate: &IMFActivate,
            codec: VideoCodec,
            is_hw: bool,
            w: u32,
            h: u32,
            fps: u32,
            bitrate_kbps: u32,
            dxgi_manager: Option<&IMFDXGIDeviceManager>,
        ) -> Result<Self> {
            let act_async = unsafe { activate.GetUINT32(&MF_TRANSFORM_ASYNC) }.unwrap_or(0) != 0;
            let act_d3d11 = unsafe { activate.GetUINT32(&MF_SA_D3D11_AWARE) }.unwrap_or(0) != 0;
            let (mft, retried) = activate_mft_with_retry(activate, act_async).map_err(|e| {
                anyhow!(
                    "ActivateObject 0x{:08X} (async={act_async}, act_d3d11={act_d3d11}, has_dm={}): {e}",
                    e.code().0 as u32,
                    dxgi_manager.is_some()
                )
            })?;
            if retried {
                debug!(
                    codec = %codec.label(),
                    hw = is_hw,
                    "MFT codificador activado en reintento sin pre-unlock de MF_TRANSFORM_ASYNC_UNLOCK"
                );
            }
            let mft_attrs = unsafe { mft.GetAttributes() }.ok();
            let mft_async = mft_attrs
                .as_ref()
                .and_then(|a| unsafe { a.GetUINT32(&MF_TRANSFORM_ASYNC) }.ok())
                .unwrap_or(0)
                != 0;
            let is_async = act_async || mft_async;
            let mut d3d11_aware = false;
            if let Some(ref attrs) = mft_attrs {
                if is_async {
                    let _ = unsafe { attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1) };
                }
                let _ = unsafe { attrs.SetUINT32(&MF_LOW_LATENCY, 1) };
                let supports_d3d11 =
                    unsafe { attrs.GetUINT32(&MF_SA_D3D11_AWARE) }.unwrap_or(0) != 0;
                if supports_d3d11
                    && let Some(dm) = dxgi_manager
                    && unsafe {
                        mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, dm.as_raw() as usize)
                    }
                    .is_ok()
                {
                    d3d11_aware = true;
                }
            }
            let event_gen = if is_async {
                mft.cast::<IMFMediaEventGenerator>().ok()
            } else {
                None
            };
            let (in_id, out_id) = mft_stream_ids(&mft);

            let frame_size = ((w as u64) << 32) | (h as u64);
            let frame_rate = ((fps as u64) << 32) | 1u64;
            let bps = bitrate_kbps.saturating_mul(1000).max(200_000);
            let mut out_ok = false;
            let out_mt: IMFMediaType = unsafe { MFCreateMediaType() }.map_err(|e| {
                anyhow!("MFCreateMediaType salida 0x{:08X}: {e}", e.code().0 as u32)
            })?;
            unsafe {
                out_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                out_mt.SetGUID(&MF_MT_SUBTYPE, &codec_guid(codec))?;
                out_mt.SetUINT64(&MF_MT_FRAME_SIZE, frame_size)?;
                out_mt.SetUINT64(&MF_MT_FRAME_RATE, frame_rate)?;
                out_mt.SetUINT32(&MF_MT_AVG_BITRATE, bps)?;
                out_mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                let _ = out_mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1u64);
                if mft.SetOutputType(out_id, &out_mt, 0).is_ok() {
                    out_ok = true;
                }
            }
            if !out_ok {
                let mut last_out_err = String::new();
                for idx in 0..16 {
                    let Ok(cand) = (unsafe { mft.GetOutputAvailableType(out_id, idx) }) else {
                        break;
                    };
                    if let Ok(sub) = unsafe { cand.GetGUID(&MF_MT_SUBTYPE) }
                        && sub == codec_guid(codec)
                    {
                        unsafe {
                            let _ = cand.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
                            let _ = cand.SetUINT64(&MF_MT_FRAME_RATE, frame_rate);
                            let _ = cand.SetUINT32(&MF_MT_AVG_BITRATE, bps);
                            let _ = cand.SetUINT32(
                                &MF_MT_INTERLACE_MODE,
                                MFVideoInterlace_Progressive.0 as u32,
                            );
                            match mft.SetOutputType(out_id, &cand, 0) {
                                Ok(()) => {
                                    out_ok = true;
                                    break;
                                }
                                Err(e) => {
                                    last_out_err = format!("0x{:08X}: {e}", e.code().0 as u32);
                                }
                            }
                        }
                    }
                }
                if !out_ok {
                    return Err(anyhow!(
                        "SetOutputType encoder rechazado ({})",
                        if last_out_err.is_empty() {
                            "sin perfil compatible"
                        } else {
                            &last_out_err
                        }
                    ));
                }
            }

            let mut input_ok = false;
            let direct_in: IMFMediaType = unsafe { MFCreateMediaType() }.map_err(|e| {
                anyhow!("MFCreateMediaType entrada 0x{:08X}: {e}", e.code().0 as u32)
            })?;
            unsafe {
                let _ = direct_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
                let _ = direct_in.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12);
                let _ = direct_in.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
                let _ = direct_in.SetUINT64(&MF_MT_FRAME_RATE, frame_rate);
                let _ = direct_in
                    .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
                let _ = direct_in.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1u64);
                if mft.SetInputType(in_id, &direct_in, 0).is_ok() {
                    input_ok = true;
                }
            }
            if !input_ok {
                for idx in 0..16 {
                    let Ok(cand) = (unsafe { mft.GetInputAvailableType(in_id, idx) }) else {
                        break;
                    };
                    if let Ok(sub) = unsafe { cand.GetGUID(&MF_MT_SUBTYPE) }
                        && sub == MFVideoFormat_NV12
                    {
                        unsafe {
                            let _ = cand.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
                            let _ = cand.SetUINT64(&MF_MT_FRAME_RATE, frame_rate);
                            if mft.SetInputType(in_id, &cand, 0).is_ok() {
                                input_ok = true;
                                break;
                            }
                        }
                    }
                }
            }
            if !input_ok {
                return Err(anyhow!("El codificador MF no aceptó entrada NV12"));
            }

            let codec_api = mft.cast::<ICodecAPI>().ok();
            if let Some(ref capi) = codec_api {
                unsafe {
                    let _ = capi.SetValue(&CODECAPI_RATE_CONTROL_MODE, &VARIANT::from(0u32));
                    let _ = capi.SetValue(&CODECAPI_MEAN_BITRATE, &VARIANT::from(bps));
                    let _ = capi.SetValue(&CODECAPI_LOW_LATENCY, &VARIANT::from(true));
                    let _ = capi.SetValue(&CODECAPI_REALTIME, &VARIANT::from(true));
                    let gop = if is_hw {
                        fps.saturating_mul(5).max(60)
                    } else {
                        fps.saturating_mul(2).max(30)
                    };
                    let _ = capi.SetValue(&CODECAPI_GOP_SIZE, &VARIANT::from(gop));
                }
            }

            unsafe {
                let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
                let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
            }

            let info = unsafe { mft.GetOutputStreamInfo(out_id) }
                .map_err(|e| anyhow!("GetOutputStreamInfo encoder falló: {e}"))?;
            let provides_samples =
                (info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32)) != 0;

            Ok(Self {
                _guard: MfGuard {
                    com_inited: false,
                    mf_inited: false,
                },
                mft,
                event_gen,
                codec_api,
                in_id,
                out_id,
                provides_samples,
                out_buf_size: info.cbSize.max(131_072),
                async_need_input: 0,
                codec,
                width: w,
                height: h,
                fps,
                is_hw,
                d3d11_aware,
                nv12_scratch: Vec::new(),
                input_buf_cache: None,
            })
        }

        fn is_d3d11_aware(&self) -> bool {
            self.d3d11_aware
        }

        fn set_fps(&mut self, fps: u32) {
            self.fps = fps.clamp(5, 60);
        }

        fn update_bitrate(&self, bitrate_kbps: u32) {
            if let Some(ref capi) = self.codec_api {
                let bps = bitrate_kbps.saturating_mul(1000).max(200_000);
                let _ = unsafe { capi.SetValue(&CODECAPI_MEAN_BITRATE, &VARIANT::from(bps)) };
            }
        }

        fn encode(
            &mut self,
            bgra: &[u8],
            pts_100ns: i64,
            force_keyframe: bool,
        ) -> Result<Option<(Vec<u8>, bool)>> {
            bgra_to_nv12_into(bgra, self.width, self.height, &mut self.nv12_scratch);
            let dur = 10_000_000i64 / (self.fps.max(1) as i64);
            let sample = alloc_sample_from_bytes(
                &self.nv12_scratch,
                pts_100ns,
                dur,
                &mut self.input_buf_cache,
            )?;
            self.submit_sample(sample, force_keyframe)
        }

        fn encode_dxgi_texture(
            &mut self,
            nv12_tex: &ID3D11Texture2D,
            pts_100ns: i64,
            force_keyframe: bool,
        ) -> Result<Option<(Vec<u8>, bool)>> {
            let buf =
                unsafe { MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, nv12_tex, 0, false) }
                    .map_err(|e| anyhow!("MFCreateDXGISurfaceBuffer falló: {e}"))?;
            if let Ok(buf2d) = buf.cast::<IMF2DBuffer>()
                && let Ok(len) = unsafe { buf2d.GetContiguousLength() }
            {
                let _ = unsafe { buf.SetCurrentLength(len) };
            }
            let sample = unsafe { MFCreateSample() }
                .map_err(|e| anyhow!("MFCreateSample GPU falló: {e}"))?;
            let dur = 10_000_000i64 / (self.fps.max(1) as i64);
            unsafe {
                sample
                    .AddBuffer(&buf)
                    .map_err(|e| anyhow!("AddBuffer GPU falló: {e}"))?;
                let _ = sample.SetSampleTime(pts_100ns);
                let _ = sample.SetSampleDuration(dur);
            }
            self.submit_sample(sample, force_keyframe)
        }

        fn submit_sample(
            &mut self,
            sample: IMFSample,
            force_keyframe: bool,
        ) -> Result<Option<(Vec<u8>, bool)>> {
            if force_keyframe && let Some(ref capi) = self.codec_api {
                let _ = unsafe { capi.SetValue(&CODECAPI_FORCE_KEY_FRAME, &VARIANT::from(1u32)) };
            }
            let event_gen = self.event_gen.clone();
            if let Some(event_gen_ref) = event_gen {
                let mut pending_out: Option<IMFSample> = None;
                let mut guard_iters = 0usize;
                // Usar siempre MF_EVENT_FLAG_NO_WAIT (1) para evitar bloqueo permanente si un
                // driver HW asíncrono nunca emite METransformNeedInput.
                while self.async_need_input == 0 && guard_iters < 12 {
                    guard_iters += 1;
                    let ev: IMFMediaEvent = match unsafe {
                        event_gen_ref.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(1))
                    } {
                        Ok(ev) => ev,
                        Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                            if guard_iters <= 2 {
                                std::thread::sleep(std::time::Duration::from_millis(1));
                                continue;
                            }
                            break;
                        }
                        Err(e) => {
                            return Err(anyhow!("Error esperando METransformNeedInput: {e}"));
                        }
                    };
                    let et = unsafe { ev.GetType() }.unwrap_or(0);
                    if et == METransformNeedInput.0 as u32 {
                        self.async_need_input += 1;
                    } else if et == METransformHaveOutput.0 as u32
                        && let Ok(s) = pull_mft_output_sample(
                            &self.mft,
                            self.out_id,
                            self.provides_samples,
                            self.out_buf_size,
                        )
                    {
                        pending_out = Some(s);
                    }
                }
                if self.async_need_input == 0 {
                    if let Some(s) = pending_out {
                        let bytes = read_sample_bytes(&s)?;
                        let clean =
                            unsafe { s.GetUINT32(&MFSampleExtension_CleanPoint) }.unwrap_or(0) != 0
                                || is_encoded_keyframe(self.codec, &bytes);
                        return Ok(Some((bytes, clean)));
                    }
                    return Ok(None);
                }
                unsafe { self.mft.ProcessInput(self.in_id, &sample, 0) }
                    .map_err(|e| anyhow!("ProcessInput async encoder falló: {e}"))?;
                self.async_need_input -= 1;

                let mut out_sample: Option<IMFSample> = pending_out;
                for poll_i in 0..8 {
                    let ev = match unsafe {
                        event_gen_ref.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(1))
                    } {
                        Ok(ev) => ev,
                        Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                            if out_sample.is_none() && poll_i < 2 {
                                std::thread::sleep(std::time::Duration::from_millis(1));
                                continue;
                            }
                            break;
                        }
                        Err(e) => return Err(anyhow!("GetEvent salida encoder falló: {e}")),
                    };
                    let et = unsafe { ev.GetType() }.unwrap_or(0);
                    if et == METransformHaveOutput.0 as u32 {
                        if let Ok(s) = pull_mft_output_sample(
                            &self.mft,
                            self.out_id,
                            self.provides_samples,
                            self.out_buf_size,
                        ) {
                            out_sample = Some(s);
                        }
                    } else if et == METransformNeedInput.0 as u32 {
                        self.async_need_input += 1;
                    }
                }
                if let Some(s) = out_sample {
                    let bytes = read_sample_bytes(&s)?;
                    let clean = unsafe { s.GetUINT32(&MFSampleExtension_CleanPoint) }.unwrap_or(0)
                        != 0
                        || is_encoded_keyframe(self.codec, &bytes);
                    return Ok(Some((bytes, clean)));
                }
                Ok(None)
            } else {
                unsafe { self.mft.ProcessInput(self.in_id, &sample, 0) }
                    .map_err(|e| anyhow!("ProcessInput encoder falló: {e}"))?;
                match pull_mft_output_sample(
                    &self.mft,
                    self.out_id,
                    self.provides_samples,
                    self.out_buf_size,
                ) {
                    Ok(s) => {
                        let bytes = read_sample_bytes(&s)?;
                        let clean =
                            unsafe { s.GetUINT32(&MFSampleExtension_CleanPoint) }.unwrap_or(0) != 0
                                || is_encoded_keyframe(self.codec, &bytes);
                        Ok(Some((bytes, clean)))
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(None),
                    Err(e) => Err(anyhow!("ProcessOutput encoder falló: {e}")),
                }
            }
        }
    }

    impl Drop for MfVideoEncoder {
        fn drop(&mut self) {
            unsafe {
                let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum DecoderPixelFmt {
        Nv12,
        I420,
    }

    struct MfVideoDecoder {
        _guard: MfGuard,
        _dxgi_device: Option<ID3D11Device>,
        _dxgi_manager: Option<IMFDXGIDeviceManager>,
        mft: IMFTransform,
        event_gen: Option<IMFMediaEventGenerator>,
        in_id: u32,
        out_id: u32,
        provides_samples: bool,
        out_buf_size: u32,
        async_need_input: u32,
        width: u32,
        height: u32,
        stride: u32,
        pixel_fmt: DecoderPixelFmt,
        is_hw: bool,
        input_buf_cache: Option<(u32, IMFMediaBuffer)>,
    }

    impl MfVideoDecoder {
        fn new(codec: VideoCodec, prefer_hw: bool, w: u32, h: u32) -> Result<Self> {
            let guard = MfGuard::init();
            let in_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: codec_guid(codec),
            };
            let mut attempts: Vec<(bool, IMFActivate)> = Vec::new();
            if prefer_hw {
                let hw_flags = (MFT_ENUM_FLAG_HARDWARE.0
                    | MFT_ENUM_FLAG_SYNCMFT.0
                    | MFT_ENUM_FLAG_ASYNCMFT.0
                    | MFT_ENUM_FLAG_SORTANDFILTER.0) as u32;
                for act in
                    enum_mft_activates(MFT_CATEGORY_VIDEO_DECODER, hw_flags, Some(&in_info), None)
                {
                    attempts.push((true, act));
                }
            }
            let sw_flags = (MFT_ENUM_FLAG_SYNCMFT.0
                | MFT_ENUM_FLAG_LOCALMFT.0
                | MFT_ENUM_FLAG_ASYNCMFT.0
                | MFT_ENUM_FLAG_SORTANDFILTER.0) as u32;
            for act in
                enum_mft_activates(MFT_CATEGORY_VIDEO_DECODER, sw_flags, Some(&in_info), None)
            {
                attempts.push((false, act));
            }

            let probe_dxgi = if prefer_hw {
                create_probe_dxgi_manager()
            } else {
                None
            };
            let mut last_err = anyhow!("No se encontró decodificador MF para {:?}", codec);
            for (is_hw, act) in attempts {
                let name = mft_friendly_name(&act);
                let clsid = mft_clsid_string(&act);
                let key = mft_cache_key(false, codec, is_hw, &name, &clsid);
                if is_mft_blacklisted(&key) {
                    continue;
                }
                let dm_ref = if is_hw {
                    probe_dxgi.as_ref().map(|(_, dm)| dm)
                } else {
                    None
                };
                match Self::try_activate(&act, codec, is_hw, w, h, dm_ref) {
                    Ok(mut dec) => {
                        info!(
                            codec = %codec.label(),
                            mft = %name,
                            clsid = %clsid,
                            hw = is_hw,
                            has_dxgi_manager = dm_ref.is_some(),
                            width = dec.width,
                            height = dec.height,
                            "Decodificador Media Foundation inicializado"
                        );
                        if is_hw && let Some((ref dev, ref dm)) = probe_dxgi {
                            dec._dxgi_device = Some(dev.clone());
                            dec._dxgi_manager = Some(dm.clone());
                        }
                        dec._guard = guard;
                        return Ok(dec);
                    }
                    Err(e) => {
                        let reason = e.to_string();
                        warn!(
                            codec = %codec.label(),
                            mft = %name,
                            clsid = %clsid,
                            hw = is_hw,
                            width = w,
                            height = h,
                            error = %reason,
                            "Intento de decodificador Media Foundation falló"
                        );
                        mark_mft_failed(key, &reason);
                        last_err = e;
                    }
                }
            }
            Err(last_err)
        }

        fn try_activate(
            act: &IMFActivate,
            codec: VideoCodec,
            is_hw: bool,
            w: u32,
            h: u32,
            dxgi_manager: Option<&IMFDXGIDeviceManager>,
        ) -> Result<Self> {
            let act_async = unsafe { act.GetUINT32(&MF_TRANSFORM_ASYNC) }.unwrap_or(0) != 0;
            let (mft, _retried) = activate_mft_with_retry(act, act_async)
                .map_err(|e| anyhow!("ActivateObject decoder 0x{:08X}: {e}", e.code().0 as u32))?;
            let mft_attrs = unsafe { mft.GetAttributes() }.ok();
            let mft_async = mft_attrs
                .as_ref()
                .and_then(|a| unsafe { a.GetUINT32(&MF_TRANSFORM_ASYNC) }.ok())
                .unwrap_or(0)
                != 0;
            let is_async = act_async || mft_async;
            if let Some(ref attrs) = mft_attrs {
                if is_async {
                    let _ = unsafe { attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1) };
                }
                let _ = unsafe { attrs.SetUINT32(&MF_LOW_LATENCY, 1) };
                let supports_d3d11 =
                    unsafe { attrs.GetUINT32(&MF_SA_D3D11_AWARE) }.unwrap_or(0) != 0;
                if supports_d3d11 && let Some(dm) = dxgi_manager {
                    let _ = unsafe {
                        mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, dm.as_raw() as usize)
                    };
                }
            }
            let event_gen = if is_async {
                mft.cast::<IMFMediaEventGenerator>().ok()
            } else {
                None
            };
            let (in_id, out_id) = mft_stream_ids(&mft);

            let in_mt: IMFMediaType = unsafe { MFCreateMediaType() }.map_err(|e| {
                anyhow!(
                    "MFCreateMediaType in decoder 0x{:08X}: {e}",
                    e.code().0 as u32
                )
            })?;
            let frame_size = ((w as u64) << 32) | (h as u64);
            unsafe {
                in_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                in_mt.SetGUID(&MF_MT_SUBTYPE, &codec_guid(codec))?;
                let _ = in_mt.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
                mft.SetInputType(in_id, &in_mt, 0).map_err(|e| {
                    anyhow!("SetInputType decoder 0x{:08X}: {e}", e.code().0 as u32)
                })?;
            }

            let mut dec = Self {
                _guard: MfGuard {
                    com_inited: false,
                    mf_inited: false,
                },
                _dxgi_device: None,
                _dxgi_manager: None,
                mft,
                event_gen,
                in_id,
                out_id,
                provides_samples: false,
                out_buf_size: w * h * 2,
                async_need_input: 0,
                width: w,
                height: h,
                stride: w,
                pixel_fmt: DecoderPixelFmt::Nv12,
                is_hw,
                input_buf_cache: None,
            };
            dec.negotiate_yuv_output()?;
            unsafe {
                let _ = dec
                    .mft
                    .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
                let _ = dec
                    .mft
                    .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
            }
            Ok(dec)
        }

        fn negotiate_yuv_output(&mut self) -> Result<()> {
            for target_fmt in [
                (MFVideoFormat_NV12, DecoderPixelFmt::Nv12),
                (MF_SUBTYPE_IYUV, DecoderPixelFmt::I420),
                (MF_SUBTYPE_I420, DecoderPixelFmt::I420),
            ] {
                for idx in 0..32 {
                    let Ok(mt) = (unsafe { self.mft.GetOutputAvailableType(self.out_id, idx) })
                    else {
                        break;
                    };
                    if let Ok(sub) = unsafe { mt.GetGUID(&MF_MT_SUBTYPE) }
                        && sub == target_fmt.0
                        && unsafe { self.mft.SetOutputType(self.out_id, &mt, 0) }.is_ok()
                    {
                        self.pixel_fmt = target_fmt.1;
                        if let Ok(fs) = unsafe { mt.GetUINT64(&MF_MT_FRAME_SIZE) } {
                            let nw = (fs >> 32) as u32;
                            let nh = (fs & 0xFFFF_FFFF) as u32;
                            if nw > 0 && nh > 0 {
                                self.width = nw;
                                self.height = nh;
                            }
                        }
                        self.stride = unsafe { mt.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
                            .ok()
                            .map(|v| (v as i32).unsigned_abs())
                            .filter(|&s| s >= self.width)
                            .unwrap_or(self.width);
                        let info =
                            unsafe { self.mft.GetOutputStreamInfo(self.out_id) }.map_err(|e| {
                                anyhow!(
                                    "GetOutputStreamInfo decoder 0x{:08X}: {e}",
                                    e.code().0 as u32
                                )
                            })?;
                        self.provides_samples =
                            (info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32)) != 0;
                        self.out_buf_size = info.cbSize.max(self.stride * self.height * 2);
                        return Ok(());
                    }
                }
            }
            Err(anyhow!(
                "El decodificador MF no ofreció salida NV12 ni I420"
            ))
        }

        fn convert_plane_to_rgba(&self, slice: &[u8], stride: usize) -> Result<Vec<u8>> {
            match self.pixel_fmt {
                DecoderPixelFmt::Nv12 => nv12_to_rgba(slice, stride, self.width, self.height),
                DecoderPixelFmt::I420 => i420_to_rgba(slice, stride, self.width, self.height),
            }
        }

        fn sample_to_rgba(&self, sample: &IMFSample) -> Result<(u32, u32, Vec<u8>)> {
            let buf = unsafe { sample.ConvertToContiguousBuffer() }.map_err(|e| {
                anyhow!(
                    "ConvertToContiguousBuffer decoder 0x{:08X}: {e}",
                    e.code().0 as u32
                )
            })?;
            if let Ok(buf2d) = buf.cast::<IMF2DBuffer>() {
                let mut ptr: *mut u8 = std::ptr::null_mut();
                let mut pitch: i32 = 0;
                if unsafe { buf2d.Lock2D(&mut ptr, &mut pitch) }.is_ok() && !ptr.is_null() {
                    let st = pitch.unsigned_abs() as usize;
                    let total_rows = self.height as usize + (self.height as usize).div_ceil(2);
                    let slice = unsafe { std::slice::from_raw_parts(ptr, st * total_rows) };
                    let res = self.convert_plane_to_rgba(slice, st);
                    unsafe {
                        let _ = buf2d.Unlock2D();
                    }
                    return res.map(|rgba| (self.width, self.height, rgba));
                }
            }
            let mut ptr: *mut u8 = std::ptr::null_mut();
            let mut len: u32 = 0;
            unsafe { buf.Lock(&mut ptr, None, Some(&mut len)) }
                .map_err(|e| anyhow!("Lock buffer decoder 0x{:08X}: {e}", e.code().0 as u32))?;
            let slice = if ptr.is_null() {
                &[][..]
            } else {
                unsafe { std::slice::from_raw_parts(ptr, len as usize) }
            };
            let res = self.convert_plane_to_rgba(slice, self.stride as usize);
            unsafe {
                let _ = buf.Unlock();
            }
            res.map(|rgba| (self.width, self.height, rgba))
        }

        fn decode(
            &mut self,
            payload: &[u8],
            pts_100ns: i64,
            is_keyframe: bool,
        ) -> Result<Option<(u32, u32, Vec<u8>)>> {
            let sample = alloc_sample_from_bytes(
                payload,
                pts_100ns,
                166_666,
                &mut self.input_buf_cache,
            )?;
            let event_gen = self.event_gen.clone();
            if let Some(event_gen_ref) = event_gen {
                let mut latest: Option<(u32, u32, Vec<u8>)> = None;
                // Los MFT asíncronos (HW) emiten METransformNeedInput justo tras
                // StartOfStream en un hilo interno de MF: esperar brevemente (más en
                // keyframes) para nunca descartar el IDR.
                let wait_budget_ms = if is_keyframe { 100u64 } else { 8u64 };
                let wait_start = Instant::now();
                let mut iters = 0usize;
                while self.async_need_input == 0 && iters < 120 {
                    iters += 1;
                    let ev = match unsafe {
                        event_gen_ref.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(1))
                    } {
                        Ok(ev) => ev,
                        Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                            if wait_start.elapsed().as_millis() as u64 >= wait_budget_ms {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(1));
                            continue;
                        }
                        Err(e) => {
                            return Err(anyhow!(
                                "Error esperando entrada decoder 0x{:08X}: {e}",
                                e.code().0 as u32
                            ));
                        }
                    };
                    let et = unsafe { ev.GetType() }.unwrap_or(0);
                    if et == METransformNeedInput.0 as u32 {
                        self.async_need_input += 1;
                    } else if et == METransformHaveOutput.0 as u32
                        && let Some(s) = self.pull_with_stream_change()?
                    {
                        latest = Some(self.sample_to_rgba(&s)?);
                    }
                }
                if self.async_need_input == 0 {
                    return Ok(latest);
                }
                unsafe { self.mft.ProcessInput(self.in_id, &sample, 0) }.map_err(|e| {
                    anyhow!(
                        "ProcessInput async decoder 0x{:08X}: {e}",
                        e.code().0 as u32
                    )
                })?;
                self.async_need_input -= 1;

                let out_wait_ms = if is_keyframe { 16u64 } else { 2u64 };
                let out_start = Instant::now();
                for _ in 0..48 {
                    let ev = match unsafe {
                        event_gen_ref.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(1))
                    } {
                        Ok(ev) => ev,
                        Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                            if latest.is_none()
                                && (out_start.elapsed().as_millis() as u64) < out_wait_ms
                            {
                                std::thread::sleep(std::time::Duration::from_millis(1));
                                continue;
                            }
                            break;
                        }
                        Err(e) => {
                            return Err(anyhow!(
                                "GetEvent salida decoder 0x{:08X}: {e}",
                                e.code().0 as u32
                            ));
                        }
                    };
                    let et = unsafe { ev.GetType() }.unwrap_or(0);
                    if et == METransformHaveOutput.0 as u32 {
                        if let Some(s) = self.pull_with_stream_change()? {
                            latest = Some(self.sample_to_rgba(&s)?);
                        }
                    } else if et == METransformNeedInput.0 as u32 {
                        self.async_need_input += 1;
                    }
                }
                Ok(latest)
            } else {
                unsafe { self.mft.ProcessInput(self.in_id, &sample, 0) }.map_err(|e| {
                    anyhow!("ProcessInput decoder 0x{:08X}: {e}", e.code().0 as u32)
                })?;
                let mut latest: Option<(u32, u32, Vec<u8>)> = None;
                while let Some(s) = self.pull_with_stream_change()? {
                    latest = Some(self.sample_to_rgba(&s)?);
                }
                Ok(latest)
            }
        }

        fn pull_with_stream_change(&mut self) -> Result<Option<IMFSample>> {
            for _ in 0..4 {
                match pull_mft_output_sample(
                    &self.mft,
                    self.out_id,
                    self.provides_samples,
                    self.out_buf_size,
                ) {
                    Ok(s) => return Ok(Some(s)),
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        self.negotiate_yuv_output()?;
                    }
                    Err(e) => {
                        return Err(anyhow!(
                            "ProcessOutput decoder 0x{:08X}: {e}",
                            e.code().0 as u32
                        ));
                    }
                }
            }
            Ok(None)
        }
    }

    impl Drop for MfVideoDecoder {
        fn drop(&mut self) {
            unsafe {
                let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            }
        }
    }

    /// Pipeline completo Windows de captura DXGI + codificación Media Foundation.
    pub struct RemoteCapturePipeline {
        source: RemoteSourceInfo,
        dxgi: Option<DxgiCaptureSession>,
        use_gdi_fallback: bool,
        gpu_zero_copy_failed: bool,
        last_empty_was_busy: bool,
        gdi_notice_sent: bool,
        gdi_reason: String,
        encoder: Option<MfVideoEncoder>,
        negotiated: NegotiatedCodec,
        active_codec: VideoCodec,
        active_prefer_hw: bool,
        stall_tracker: EncoderStallTracker,
        pending_codec_switch: Option<(NegotiatedCodec, String)>,
        last_error: String,
        cur_w: u32,
        cur_h: u32,
        cur_fps: u32,
        cur_kbps: u32,
        bgra_scratch: Vec<u8>,
        last_frame: Option<(u32, u32, Vec<u8>, bool)>,
    }

    impl RemoteCapturePipeline {
        pub fn new(
            source: RemoteSourceInfo,
            mut negotiated: NegotiatedCodec,
            initial_quality: RemoteQuality,
        ) -> Self {
            // Al iniciar una nueva sesión, limpiar bloqueos temporales de MFT para
            // permitir reintentar Quick Sync / codificación HW si el driver se recuperó.
            reset_mft_negative_cache();
            // Ajustar resolución inicial directamente al origen antes de crear MfVideoEncoder
            // para evitar inicializar a 1920x1080 y reinicializar inmediatamente a p. ej. 1366x768.
            let (init_w, init_h, init_fps, init_kbps) =
                initial_quality.profile_limits_for_source(&negotiated, source.width, source.height);
            negotiated.target_width = init_w;
            negotiated.target_height = init_h;
            negotiated.target_fps = init_fps;
            negotiated.bitrate_kbps = init_kbps;

            let mut gdi_reason = String::new();
            let mut started_minimized = false;
            let dxgi = match DxgiCaptureSession::open(&source) {
                Ok(s) => {
                    info!(
                        source = %source.name,
                        w = source.width,
                        h = source.height,
                        target_w = init_w,
                        target_h = init_h,
                        target_fps = init_fps,
                        has_dxgi_manager = s.dxgi_manager().is_some(),
                        "Captura DXGI Desktop Duplication iniciada"
                    );
                    Some(s)
                }
                Err(e) if is_window_minimized_err(&e) => {
                    started_minimized = true;
                    None
                }
                Err(e) => {
                    gdi_reason = e.to_string();
                    warn!(
                        source = %source.name,
                        error = %e,
                        "DXGI no disponible; usando captura compatible GDI"
                    );
                    None
                }
            };
            let use_gdi_fallback = dxgi.is_none() && !started_minimized;
            let already_sw_h264 = negotiated.codec == VideoCodec::H264 && !negotiated.encode_hw;
            let mut stall_tracker = EncoderStallTracker::new(Instant::now(), already_sw_h264);
            let mut active_codec = negotiated.codec;
            let mut active_prefer_hw = negotiated.encode_hw;
            let mut pending_codec_switch = None;
            let mut last_error = gdi_reason.clone();
            let mut cur_w = negotiated.target_width;
            let mut cur_h = negotiated.target_height;
            let mut cur_fps = negotiated.target_fps;
            let mut cur_kbps = negotiated.bitrate_kbps;
            let dm = dxgi.as_ref().and_then(|s| s.dxgi_manager());
            let encoder = match MfVideoEncoder::new(
                active_codec,
                active_prefer_hw,
                cur_w,
                cur_h,
                cur_fps,
                cur_kbps,
                dm,
            ) {
                Ok(enc) => {
                    if active_prefer_hw && !enc.is_hw {
                        warn!(
                            codec = %active_codec.label(),
                            "Codificador HW no disponible; usando software honestamente (encode_hw=false)"
                        );
                        active_prefer_hw = false;
                        negotiated.encode_hw = false;
                        let notice = format!(
                            "{} HW no disponible; usando codificador por software.",
                            active_codec.label()
                        );
                        let mut sw_neg = negotiated.clone();
                        sw_neg.fallback_notice = Some(notice.clone());
                        pending_codec_switch = Some((sw_neg, notice));
                        stall_tracker.force_software_h264(
                            "Codificador HW no disponible; usando software".to_string(),
                            Instant::now(),
                        );
                    }
                    Some(enc)
                }
                Err(e) => {
                    let (orig_codec, orig_hw) = (active_codec, active_prefer_hw);
                    last_error = e.to_string();
                    warn!(
                        codec = %orig_codec.label(),
                        hw = orig_hw,
                        error = %e,
                        "Fallo inicializando codificador negociado; probando H.264 por software"
                    );
                    stall_tracker.force_software_h264(last_error.clone(), Instant::now());
                    active_codec = VideoCodec::H264;
                    active_prefer_hw = false;
                    let (sw_w, sw_h, sw_fps, sw_kbps) =
                        sw_fallback_limits(source.width, source.height);
                    cur_w = sw_w;
                    cur_h = sw_h;
                    cur_fps = sw_fps;
                    cur_kbps = sw_kbps;
                    let mut sw_neg = negotiated.clone();
                    sw_neg.codec = VideoCodec::H264;
                    sw_neg.encode_hw = false;
                    sw_neg.decode_hw = false;
                    sw_neg.target_width = sw_w;
                    sw_neg.target_height = sw_h;
                    sw_neg.target_fps = sw_fps;
                    sw_neg.bitrate_kbps = sw_kbps;
                    negotiated = sw_neg.clone();
                    let notice = format!(
                        "No se pudo iniciar {} ({}: {}); cambiando a H.264 por software.",
                        orig_codec.label(),
                        if orig_hw { "HW" } else { "SW" },
                        last_error
                    );
                    sw_neg.fallback_notice = Some(notice.clone());
                    pending_codec_switch = Some((sw_neg, notice));
                    MfVideoEncoder::new(VideoCodec::H264, false, sw_w, sw_h, sw_fps, sw_kbps, None)
                        .ok()
                }
            };
            Self {
                source,
                dxgi,
                use_gdi_fallback,
                gpu_zero_copy_failed: false,
                last_empty_was_busy: false,
                gdi_notice_sent: false,
                gdi_reason,
                encoder,
                active_codec,
                active_prefer_hw,
                stall_tracker,
                pending_codec_switch,
                last_error,
                cur_w,
                cur_h,
                cur_fps,
                cur_kbps,
                negotiated,
                bgra_scratch: Vec::new(),
                last_frame: None,
            }
        }

        pub fn capture_backend_label(&self) -> &'static str {
            if self.use_gdi_fallback {
                "GDI"
            } else if !self.gpu_zero_copy_failed
                && self.encoder.as_ref().is_some_and(|e| e.is_d3d11_aware())
                && self
                    .dxgi
                    .as_ref()
                    .is_some_and(|s| s.dxgi_manager().is_some())
            {
                "DXGI-GPU"
            } else {
                "DXGI-CPU"
            }
        }

        pub fn last_empty_was_busy(&self) -> bool {
            self.last_empty_was_busy
        }

        pub fn active_codec(&self) -> VideoCodec {
            self.active_codec
        }

        pub fn active_encode_hw(&self) -> bool {
            self.encoder.as_ref().is_some_and(|e| e.is_hw)
        }

        pub fn last_error(&self) -> &str {
            &self.last_error
        }

        pub fn take_gdi_fallback_notice(&mut self) -> Option<String> {
            if self.use_gdi_fallback && !self.gdi_notice_sent {
                self.gdi_notice_sent = true;
                if self.gdi_reason.is_empty() {
                    Some(
                        "Captura en modo compatible GDI (DXGI Desktop Duplication no disponible)."
                            .to_string(),
                    )
                } else {
                    Some(format!(
                        "Captura en modo compatible GDI ({}).",
                        self.gdi_reason
                    ))
                }
            } else {
                None
            }
        }

        pub fn take_codec_switch_notice(&mut self) -> Option<(NegotiatedCodec, String)> {
            self.pending_codec_switch.take()
        }

        pub fn force_software_h264(&mut self, reason: &str) {
            if self
                .stall_tracker
                .force_software_h264(reason.to_string(), Instant::now())
                || self.active_codec != VideoCodec::H264
                || self.active_prefer_hw
            {
                self.apply_switch_to_sw_h264(reason);
            }
        }

        fn apply_switch_to_sw_h264(&mut self, reason: &str) {
            warn!(
                from_codec = %self.active_codec.label(),
                from_hw = self.active_prefer_hw,
                reason,
                "Cambiando codificador remoto a H.264 por software sin cortar sesión"
            );
            self.active_codec = VideoCodec::H264;
            self.active_prefer_hw = false;
            self.encoder = None;
            self.last_error = reason.to_string();
            let (sw_w, sw_h, sw_fps, sw_kbps) =
                sw_fallback_limits(self.source.width, self.source.height);
            self.cur_w = sw_w;
            self.cur_h = sw_h;
            self.cur_fps = sw_fps;
            self.cur_kbps = sw_kbps;
            let mut sw_neg = self.negotiated.clone();
            sw_neg.codec = VideoCodec::H264;
            sw_neg.encode_hw = false;
            sw_neg.decode_hw = false;
            sw_neg.target_width = sw_w;
            sw_neg.target_height = sw_h;
            sw_neg.target_fps = sw_fps;
            sw_neg.bitrate_kbps = sw_kbps;
            self.negotiated = sw_neg.clone();
            let notice =
                format!("Cambiando a H.264 por software para recuperar la imagen ({reason}).");
            sw_neg.fallback_notice = Some(notice.clone());
            self.pending_codec_switch = Some((sw_neg, notice));
        }

        /// Devuelve `true` si el codificador tuvo que recrearse por cambio de resolución.
        pub fn reconfigure_quality(&mut self, max_w: u32, max_h: u32, fps: u32, kbps: u32) -> bool {
            if self.cur_kbps != kbps {
                self.cur_kbps = kbps;
                if let Some(ref enc) = self.encoder {
                    enc.update_bitrate(kbps);
                }
            }
            if self.cur_fps != fps {
                self.cur_fps = fps;
                if let Some(ref mut enc) = self.encoder {
                    enc.set_fps(fps);
                }
            }
            if self.cur_w != max_w || self.cur_h != max_h {
                self.cur_w = max_w;
                self.cur_h = max_h;
                return self.encoder.take().is_some();
            }
            false
        }

        pub fn capture_and_encode(
            &mut self,
            pts_100ns: i64,
            force_keyframe: bool,
        ) -> Result<Option<(EncodedRemoteFrame, bool)>> {
            self.last_empty_was_busy = false;
            let want_gpu = !self.gpu_zero_copy_failed
                && self.stall_tracker.stage() != EncoderStage::RawCompatible
                && self.encoder.as_ref().is_some_and(|e| e.is_d3d11_aware());
            let dxgi_res = if !self.use_gdi_fallback {
                if self.dxgi.is_none() {
                    match DxgiCaptureSession::open(&self.source) {
                        Ok(s) => self.dxgi = Some(s),
                        Err(e) if is_window_minimized_err(&e) => {
                            return Err(e);
                        }
                        Err(e) => {
                            self.gdi_reason = e.to_string();
                            self.last_error = self.gdi_reason.clone();
                            self.use_gdi_fallback = true;
                        }
                    }
                }
                if let Some(ref mut session) = self.dxgi {
                    match session.acquire_frame(
                        &self.source,
                        self.cur_w,
                        self.cur_h,
                        self.cur_fps,
                        want_gpu,
                        &mut self.bgra_scratch,
                    ) {
                        Ok(r) => r,
                        Err(e) if e.to_string().contains("GPU_CONVERT_FAILED") => {
                            self.gpu_zero_copy_failed = true;
                            self.encoder = None;
                            return Ok(None);
                        }
                        Err(e) if e.to_string().contains("DXGI_FORMAT_UNSUPPORTED") => {
                            let reason = format!(
                                "Monitor con formato HDR o 10 bits ({e}); captura compatible GDI."
                            );
                            warn!(error = %e, "Monitor HDR/10-bit detectado; pasando a GDI");
                            self.dxgi = None;
                            self.gdi_reason = reason.clone();
                            self.last_error = reason;
                            self.use_gdi_fallback = true;
                            let (w, h, bgra, black) =
                                capture_gdi_fallback(&self.source, self.cur_w, self.cur_h)?;
                            self.bgra_scratch = bgra;
                            DxgiFrameResult::CpuBgra {
                                width: w,
                                height: h,
                                all_black: black,
                            }
                        }
                        Err(e) if e.to_string().contains("DXGI_ACCESS_LOST") => {
                            self.dxgi = None;
                            self.encoder = None;
                            std::thread::sleep(std::time::Duration::from_millis(80));
                            if let Ok(mut fresh) = DxgiCaptureSession::open(&self.source) {
                                let res = fresh.acquire_frame(
                                    &self.source,
                                    self.cur_w,
                                    self.cur_h,
                                    self.cur_fps,
                                    false,
                                    &mut self.bgra_scratch,
                                )?;
                                self.dxgi = Some(fresh);
                                res
                            } else {
                                self.gdi_reason = "Acceso DXGI perdido; usando GDI.".to_string();
                                self.last_error = self.gdi_reason.clone();
                                self.use_gdi_fallback = true;
                                return Ok(None);
                            }
                        }
                        Err(e) => return Err(e),
                    }
                } else {
                    let (w, h, bgra, black) =
                        capture_gdi_fallback(&self.source, self.cur_w, self.cur_h)?;
                    self.bgra_scratch = bgra;
                    DxgiFrameResult::CpuBgra {
                        width: w,
                        height: h,
                        all_black: black,
                    }
                }
            } else {
                let (w, h, bgra, black) =
                    capture_gdi_fallback(&self.source, self.cur_w, self.cur_h)?;
                self.bgra_scratch = bgra;
                DxgiFrameResult::CpuBgra {
                    width: w,
                    height: h,
                    all_black: black,
                }
            };

            let (w, h, all_black, is_gpu_frame) = match dxgi_res {
                DxgiFrameResult::GpuNv12 { width, height } => {
                    self.last_frame = Some((width, height, Vec::new(), false));
                    (width, height, false, true)
                }
                DxgiFrameResult::CpuBgra {
                    width,
                    height,
                    all_black,
                } => {
                    self.last_frame = Some((width, height, Vec::new(), all_black));
                    (width, height, all_black, false)
                }
                DxgiFrameResult::Unchanged => {
                    if should_capture_static_first_frame(self.last_frame.is_some()) {
                        let (w, h, bgra, black) =
                            capture_gdi_fallback(&self.source, self.cur_w, self.cur_h)?;
                        self.bgra_scratch = bgra;
                        self.last_frame = Some((w, h, Vec::new(), black));
                        (w, h, black, false)
                    } else if force_keyframe
                        && let Some((lw, lh, _, lblack)) = self.last_frame.as_ref()
                        && self.bgra_scratch.len() == (*lw as usize) * (*lh as usize) * 4
                    {
                        (*lw, *lh, *lblack, false)
                    } else if force_keyframe
                        && !self.gpu_zero_copy_failed
                        && self
                            .dxgi
                            .as_ref()
                            .and_then(|s| s.current_gpu_nv12())
                            .is_some()
                        && let Some((lw, lh, _, _)) = self.last_frame.as_ref()
                    {
                        (*lw, *lh, false, true)
                    } else {
                        return Ok(None);
                    }
                }
            };

            if self.stall_tracker.stage() != EncoderStage::RawCompatible
                && self
                    .encoder
                    .as_ref()
                    .is_none_or(|e| e.width != w || e.height != h)
            {
                let dm = if self.gpu_zero_copy_failed {
                    None
                } else {
                    self.dxgi.as_ref().and_then(|s| s.dxgi_manager())
                };
                match MfVideoEncoder::new(
                    self.active_codec,
                    self.active_prefer_hw,
                    w,
                    h,
                    self.cur_fps,
                    self.cur_kbps,
                    dm,
                ) {
                    Ok(enc) => {
                        if self.active_prefer_hw && !enc.is_hw {
                            self.active_prefer_hw = false;
                            self.negotiated.encode_hw = false;
                            let notice = format!(
                                "{} HW no disponible; usando codificador por software.",
                                self.active_codec.label()
                            );
                            let mut sw_neg = self.negotiated.clone();
                            sw_neg.fallback_notice = Some(notice.clone());
                            self.pending_codec_switch = Some((sw_neg, notice));
                            warn!(
                                codec = %self.active_codec.label(),
                                "Reinicio de codificador cayó a software; actualizado encode_hw=false"
                            );
                        }
                        self.encoder = Some(enc);
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        self.last_error = msg.clone();
                        match self.stall_tracker.escalate(Instant::now()) {
                            EncoderFallbackAction::SwitchToSoftwareH264 => {
                                self.apply_switch_to_sw_h264(&msg);
                                self.encoder = MfVideoEncoder::new(
                                    VideoCodec::H264,
                                    false,
                                    w,
                                    h,
                                    self.cur_fps,
                                    self.cur_kbps,
                                    None,
                                )
                                .ok();
                            }
                            EncoderFallbackAction::SwitchToRawCompatible
                            | EncoderFallbackAction::None => {
                                warn!(error = %msg, "Pasando a respaldo compatible RGB565+RLE");
                                self.encoder = None;
                            }
                        }
                    }
                }
            }

            if self.stall_tracker.stage() != EncoderStage::RawCompatible
                && let Some(ref mut enc) = self.encoder
            {
                let enc_res = if is_gpu_frame
                    && enc.is_d3d11_aware()
                    && let Some(nv12_tex) = self.dxgi.as_ref().and_then(|s| s.current_gpu_nv12())
                {
                    match enc.encode_dxgi_texture(nv12_tex, pts_100ns, force_keyframe) {
                        Ok(r) => Ok(r),
                        Err(e) => {
                            warn!(
                                error = %e,
                                "Codificación GPU zero-copy falló; cambiando a ruta CPU"
                            );
                            self.gpu_zero_copy_failed = true;
                            Err(e)
                        }
                    }
                } else {
                    enc.encode(&self.bgra_scratch, pts_100ns, force_keyframe)
                };
                match enc_res {
                    Ok(Some((bytes, is_kf))) => {
                        self.stall_tracker.record_emitted();
                        let mut flags = 0u8;
                        if is_kf || force_keyframe {
                            flags |= REMOTE_FLAG_KEYFRAME;
                        }
                        if !enc.is_hw {
                            flags |= REMOTE_FLAG_SW_FALLBACK;
                        }
                        return Ok(Some((
                            EncodedRemoteFrame {
                                width: w,
                                height: h,
                                flags,
                                payload: bytes,
                                used_raw_fallback: false,
                            },
                            all_black,
                        )));
                    }
                    Ok(None) => {
                        self.last_empty_was_busy = true;
                        match self.stall_tracker.record_empty_tick(Instant::now()) {
                            EncoderFallbackAction::SwitchToSoftwareH264 => {
                                let reason = self.stall_tracker.last_error.clone();
                                self.apply_switch_to_sw_h264(&reason);
                            }
                            EncoderFallbackAction::SwitchToRawCompatible => {
                                warn!(
                                    "Codificador H.264 SW no emitió frames; pasando a RGB565+RLE"
                                );
                                self.last_error = self.stall_tracker.last_error.clone();
                                self.encoder = None;
                            }
                            EncoderFallbackAction::None => return Ok(None),
                        }
                        if self.stall_tracker.stage() != EncoderStage::RawCompatible {
                            return Ok(None);
                        }
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        self.last_error = msg.clone();
                        if self.gpu_zero_copy_failed && is_gpu_frame {
                            self.encoder = None;
                            return Ok(None);
                        }
                        warn!(
                            codec = %self.active_codec.label(),
                            hw = enc.is_hw,
                            error = %msg,
                            "Error codificando frame remoto"
                        );
                        match self.stall_tracker.record_error(&msg, Instant::now()) {
                            EncoderFallbackAction::SwitchToSoftwareH264 => {
                                self.apply_switch_to_sw_h264(&msg);
                                return Ok(None);
                            }
                            EncoderFallbackAction::SwitchToRawCompatible => {
                                warn!("Pasando a respaldo compatible RGB565+RLE tras errores SW");
                                self.encoder = None;
                            }
                            EncoderFallbackAction::None => return Ok(None),
                        }
                    }
                }
            }

            // Respaldo extremo: BGRA -> RGBA y RGB565+RLE solo si ningún MFT funciona.
            let mut rgba = self.bgra_scratch.clone();
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            let payload = encode_remote_frame_rgb565_rle(w, h, &rgba)?;
            Ok(Some((
                EncodedRemoteFrame {
                    width: w,
                    height: h,
                    flags: REMOTE_FLAG_KEYFRAME
                        | REMOTE_FLAG_SW_FALLBACK
                        | REMOTE_FLAG_RAW_FALLBACK,
                    payload,
                    used_raw_fallback: true,
                },
                all_black,
            )))
        }
    }

    /// Decodificador stateful del visor (Media Foundation HW/SW con respaldo RGB565+RLE).
    pub struct RemoteDecoderPipeline {
        codec: VideoCodec,
        prefer_hw: bool,
        decoder: Option<MfVideoDecoder>,
        pts_counter: i64,
        last_dec_hw: bool,
        dec_w: u32,
        dec_h: u32,
        consecutive_none: u32,
        last_error: String,
    }

    impl RemoteDecoderPipeline {
        pub fn new(codec: VideoCodec, prefer_hw: bool, width: u32, height: u32) -> Self {
            let w = width.max(160);
            let h = height.max(120);
            let (decoder, init_err) = match MfVideoDecoder::new(codec, prefer_hw, w, h) {
                Ok(d) => (Some(d), String::new()),
                Err(e) => {
                    warn!(
                        codec = %codec.label(),
                        prefer_hw,
                        width = w,
                        height = h,
                        error = %e,
                        "Fallo inicializando decodificador remoto"
                    );
                    (None, e.to_string())
                }
            };
            let last_dec_hw = decoder.as_ref().is_some_and(|d| d.is_hw);
            Self {
                codec,
                prefer_hw,
                decoder,
                pts_counter: 0,
                last_dec_hw,
                dec_w: w,
                dec_h: h,
                consecutive_none: 0,
                last_error: init_err,
            }
        }

        pub fn is_hw(&self) -> bool {
            self.last_dec_hw
        }

        pub fn last_error(&self) -> &str {
            &self.last_error
        }

        pub fn decode(
            &mut self,
            codec: VideoCodec,
            flags: u8,
            width: u32,
            height: u32,
            payload: &[u8],
        ) -> Result<Option<(u32, u32, Vec<u8>)>> {
            if (flags & REMOTE_FLAG_RAW_FALLBACK) != 0 {
                self.last_dec_hw = false;
                self.last_error.clear();
                return decode_remote_frame_rgb565_rle(payload).map(Some);
            }
            let is_kf = (flags & REMOTE_FLAG_KEYFRAME) != 0;
            let req_w = width.max(160);
            let req_h = height.max(120);
            let dim_changed = self.dec_w != req_w || self.dec_h != req_h;
            if self.codec != codec || (dim_changed && (is_kf || self.decoder.is_none())) {
                info!(
                    old_codec = %self.codec.label(),
                    new_codec = %codec.label(),
                    old_res = %format!("{}x{}", self.dec_w, self.dec_h),
                    new_res = %format!("{req_w}x{req_h}"),
                    "Reiniciando decodificador remoto para códec/resolución entrante"
                );
                self.codec = codec;
                self.dec_w = req_w;
                self.dec_h = req_h;
                self.decoder = None;
                self.consecutive_none = 0;
            }
            if self.decoder.is_none() {
                match MfVideoDecoder::new(self.codec, self.prefer_hw, self.dec_w, self.dec_h) {
                    Ok(d) => {
                        self.last_dec_hw = d.is_hw;
                        self.decoder = Some(d);
                        self.last_error.clear();
                    }
                    Err(e) => {
                        self.last_error = e.to_string();
                        if self.prefer_hw {
                            self.prefer_hw = false;
                            if let Ok(d) =
                                MfVideoDecoder::new(self.codec, false, self.dec_w, self.dec_h)
                            {
                                self.last_dec_hw = d.is_hw;
                                self.decoder = Some(d);
                                self.last_error.clear();
                            }
                        }
                    }
                }
            }
            let Some(ref mut dec) = self.decoder else {
                self.last_dec_hw = false;
                let msg = if self.last_error.is_empty() {
                    "No se pudo inicializar el decodificador Media Foundation.".to_string()
                } else {
                    self.last_error.clone()
                };
                return Err(anyhow!(msg));
            };
            self.pts_counter = self.pts_counter.saturating_add(166_666);
            match dec.decode(payload, self.pts_counter, is_kf) {
                Ok(Some(frame)) => {
                    self.consecutive_none = 0;
                    self.last_error.clear();
                    Ok(Some(frame))
                }
                Ok(None) => {
                    self.consecutive_none = self.consecutive_none.saturating_add(1);
                    if self.prefer_hw && dec.is_hw && self.consecutive_none >= 12 {
                        warn!(
                            codec = %self.codec.label(),
                            consecutive_none = self.consecutive_none,
                            "Decodificador HW sin salida tras 12 frames; bajando a SW"
                        );
                        self.prefer_hw = false;
                        self.decoder = None;
                        self.last_dec_hw = false;
                        self.consecutive_none = 0;
                        self.last_error = "Decodificador HW sin salida; cambiando a SW".to_string();
                    }
                    Ok(None)
                }
                Err(e) => {
                    let msg = e.to_string();
                    warn!(
                        codec = %self.codec.label(),
                        hw = dec.is_hw,
                        error = %msg,
                        "Error decodificando frame remoto; reiniciando decodificador"
                    );
                    if self.prefer_hw && dec.is_hw {
                        self.prefer_hw = false;
                    }
                    self.last_error = msg;
                    self.decoder = None;
                    self.last_dec_hw = false;
                    Err(e)
                }
            }
        }
    }

    // SAFETY: Cada sesión DXGI y pipeline Media Foundation se usa en un único hilo dedicado o
    // bajo `Mutex`, y `MfGuard` inicializa COM en modo multihilo (`COINIT_MULTITHREADED`).
    unsafe impl Send for DxgiCaptureSession {}
    // SAFETY: Mft encoder usado exclusivamente desde el hilo propietario o protegido por `Mutex`.
    unsafe impl Send for MfVideoEncoder {}
    // SAFETY: Mft decoder usado exclusivamente bajo `Mutex` con COM MTA inicializado.
    unsafe impl Send for MfVideoDecoder {}
    // SAFETY: Pipeline de captura movible al hilo dedicado de captura remota.
    unsafe impl Send for RemoteCapturePipeline {}
    // SAFETY: Pipeline decodificador protegido por `Arc<Mutex<Option<RemoteDecoderPipeline>>>`.
    unsafe impl Send for RemoteDecoderPipeline {}
}

#[cfg(not(windows))]
mod impl_os {
    use super::*;

    pub fn enumerate_monitors() -> Vec<RemoteSourceInfo> {
        vec![RemoteSourceInfo {
            id: "mon:0".to_string(),
            name: "Monitor 1 (Principal) · 1280x720".to_string(),
            width: 1280,
            height: 720,
            is_primary: true,
            kind: RemoteSourceKind::Monitor,
            dpi_scale_pct: 100,
            origin_x: 0,
            origin_y: 0,
        }]
    }

    pub fn enumerate_windows() -> Vec<RemoteSourceInfo> {
        Vec::new()
    }

    pub fn detect_local_codec_caps(
        manual_override: CodecPreference,
        accel_pref: AccelPreference,
    ) -> CodecCaps {
        CodecCaps {
            av1: CodecCapEntry::default(),
            hevc: CodecCapEntry::default(),
            h264: CodecCapEntry {
                hw_enc: false,
                hw_dec: false,
                sw_enc: true,
                sw_dec: true,
                max_width: 1280,
                max_height: 720,
                max_fps: 20,
            },
            adapter_name: "Modo compatible (no Windows)".to_string(),
            hdr_active: false,
            manual_override,
            accel_pref,
        }
    }

    pub struct RemoteCapturePipeline {
        cur_w: u32,
        cur_h: u32,
        active_codec: VideoCodec,
        last_error: String,
    }

    impl RemoteCapturePipeline {
        pub fn new(
            _source: RemoteSourceInfo,
            negotiated: NegotiatedCodec,
            initial_quality: RemoteQuality,
        ) -> Self {
            let (w, h, _, _) = initial_quality.profile_limits_for_source(
                &negotiated,
                negotiated.target_width,
                negotiated.target_height,
            );
            Self {
                cur_w: w,
                cur_h: h,
                active_codec: negotiated.codec,
                last_error: String::new(),
            }
        }

        pub fn capture_backend_label(&self) -> &'static str {
            "Compat"
        }

        pub fn active_codec(&self) -> VideoCodec {
            self.active_codec
        }

        pub fn active_encode_hw(&self) -> bool {
            false
        }

        pub fn last_empty_was_busy(&self) -> bool {
            false
        }

        pub fn last_error(&self) -> &str {
            &self.last_error
        }

        pub fn take_gdi_fallback_notice(&mut self) -> Option<String> {
            None
        }

        pub fn take_codec_switch_notice(&mut self) -> Option<(NegotiatedCodec, String)> {
            None
        }

        pub fn force_software_h264(&mut self, reason: &str) {
            self.active_codec = VideoCodec::H264;
            self.last_error = reason.to_string();
        }

        pub fn reconfigure_quality(
            &mut self,
            max_w: u32,
            max_h: u32,
            _fps: u32,
            _kbps: u32,
        ) -> bool {
            let changed = self.cur_w != max_w || self.cur_h != max_h;
            self.cur_w = max_w;
            self.cur_h = max_h;
            changed
        }

        pub fn capture_and_encode(
            &mut self,
            _pts_100ns: i64,
            _force_keyframe: bool,
        ) -> Result<Option<(EncodedRemoteFrame, bool)>> {
            let (w, h) = fit_dimensions(640, 360, self.cur_w, self.cur_h);
            let rgba = vec![40u8; (w as usize) * (h as usize) * 4];
            let payload = encode_remote_frame_rgb565_rle(w, h, &rgba)?;
            Ok(Some((
                EncodedRemoteFrame {
                    width: w,
                    height: h,
                    flags: REMOTE_FLAG_KEYFRAME
                        | REMOTE_FLAG_SW_FALLBACK
                        | REMOTE_FLAG_RAW_FALLBACK,
                    payload,
                    used_raw_fallback: true,
                },
                false,
            )))
        }
    }

    pub struct RemoteDecoderPipeline;

    impl RemoteDecoderPipeline {
        pub fn new(_codec: VideoCodec, _prefer_hw: bool, _width: u32, _height: u32) -> Self {
            Self
        }

        pub fn is_hw(&self) -> bool {
            false
        }

        pub fn last_error(&self) -> &str {
            ""
        }

        pub fn decode(
            &mut self,
            _codec: VideoCodec,
            flags: u8,
            _width: u32,
            _height: u32,
            payload: &[u8],
        ) -> Result<Option<(u32, u32, Vec<u8>)>> {
            if (flags & REMOTE_FLAG_RAW_FALLBACK) != 0 {
                decode_remote_frame_rgb565_rle(payload).map(Some)
            } else {
                Err(anyhow!(
                    "Decodificación Media Foundation solo disponible en Windows"
                ))
            }
        }
    }
    pub fn sample_remote_cursor(_source: &RemoteSourceInfo) -> (u16, u16, bool, RemoteCursorShape) {
        (0, 0, false, RemoteCursorShape::Arrow)
    }

    pub fn reset_mft_negative_cache() {}
}

pub use impl_os::{
    RemoteCapturePipeline, RemoteDecoderPipeline, detect_local_codec_caps, enumerate_monitors,
    enumerate_windows, reset_mft_negative_cache, sample_remote_cursor,
};

pub(crate) const MFT_NEGATIVE_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(180);

/// Caché negativa temporal de MFT para evitar bloquear Quick Sync para siempre tras un fallo.
#[derive(Debug, Default)]
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) struct MftNegativeCache {
    entries: std::collections::HashMap<String, Instant>,
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
impl MftNegativeCache {
    pub(crate) fn is_blocked(&mut self, key: &str, now: Instant) -> bool {
        let Some(&failed_at) = self.entries.get(key) else {
            return false;
        };
        if now.duration_since(failed_at) >= MFT_NEGATIVE_CACHE_TTL {
            self.entries.remove(key);
            return false;
        }
        true
    }

    pub(crate) fn mark_failed(&mut self, key: String, now: Instant) -> bool {
        let already_active = self
            .entries
            .get(&key)
            .is_some_and(|&failed_at| now.duration_since(failed_at) < MFT_NEGATIVE_CACHE_TTL);
        self.entries.insert(key, now);
        !already_active
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Determina si algún rectángulo sucio DXGI `(left, top, right, bottom)` interseca el recorte
/// `(cx, cy, cw, ch)` de la ventana o región compartida.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn rects_intersect_crop(
    rects: &[(i32, i32, i32, i32)],
    crop: (u32, u32, u32, u32),
) -> bool {
    let (cx, cy, cw, ch) = crop;
    let c_left = cx as i64;
    let c_top = cy as i64;
    let c_right = c_left.saturating_add(cw as i64);
    let c_bottom = c_top.saturating_add(ch as i64);
    if c_right <= c_left || c_bottom <= c_top {
        return false;
    }
    rects.iter().any(|&(left, top, right, bottom)| {
        let l = left as i64;
        let t = top as i64;
        let r = right as i64;
        let b = bottom as i64;
        r > l && b > t && l < c_right && r > c_left && t < c_bottom && b > c_top
    })
}

/// Avanza el índice del pool circular de texturas NV12 de forma segura.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn next_nv12_pool_index(current: usize, pool_len: usize) -> usize {
    if pool_len == 0 {
        0
    } else {
        (current + 1) % pool_len
    }
}

/// Indica si ante un `Unchanged` de DXGI se debe forzar una captura GDI para garantizar
/// el primer frame visible en una pantalla completamente quieta.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn should_capture_static_first_frame(has_last_frame: bool) -> bool {
    !has_last_frame
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb565_rle_roundtrips_and_rejects_corrupt_frames() {
        let w = 4u32;
        let h = 2u32;
        let mut rgba = Vec::new();
        for _ in 0..4 {
            rgba.extend_from_slice(&[248, 0, 0, 255]);
        }
        for _ in 0..4 {
            rgba.extend_from_slice(&[0, 252, 248, 255]);
        }
        let enc = encode_remote_frame_rgb565_rle(w, h, &rgba).expect("encode ok");
        let (dw, dh, dec) = decode_remote_frame_rgb565_rle(&enc).expect("decode ok");
        assert_eq!((dw, dh), (w, h));
        assert_eq!(dec.len(), rgba.len());
        assert_eq!(dec[0], 255);
        assert_eq!(dec[1], 0);
        assert!(decode_remote_frame_rgb565_rle(&[0, 1]).is_err());
        assert!(decode_remote_frame_rgb565_rle(&[0, 0, 0, 0]).is_err());
    }

    #[test]
    fn bgra_nv12_rgba_roundtrip_and_crop_scale() {
        let w = 8u32;
        let h = 4u32;
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        for px in bgra.as_chunks_mut::<4>().0 {
            px[0] = 200; // B
            px[1] = 120; // G
            px[2] = 60; // R
            px[3] = 255;
        }
        let mut nv12 = Vec::new();
        bgra_to_nv12_into(&bgra, w, h, &mut nv12);
        assert_eq!(nv12.len(), (w * h * 3 / 2) as usize);
        let rgba = nv12_to_rgba(&nv12, w as usize, w, h).expect("nv12->rgba ok");
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        assert!((rgba[0] as i32 - 60).abs() <= 16);
        assert!((rgba[1] as i32 - 120).abs() <= 16);
        assert!((rgba[2] as i32 - 200).abs() <= 16);

        let mut scaled = Vec::new();
        let all_black = bgra_crop_scale_into(
            &bgra,
            (w * 4) as usize,
            (w, h),
            (0, 0, w, h),
            (4, 2),
            &mut scaled,
        );
        assert!(!all_black);
        assert_eq!(scaled.len(), 4 * 2 * 4);
    }

    #[test]
    fn i420_to_rgba_converts_planar_yuv_accurately() {
        let w = 4u32;
        let h = 2u32;
        let y_plane = vec![81u8; (w * h) as usize];
        let u_plane = vec![90u8; 2];
        let v_plane = vec![240u8; 2];
        let mut i420 = Vec::new();
        i420.extend_from_slice(&y_plane);
        i420.extend_from_slice(&u_plane);
        i420.extend_from_slice(&v_plane);
        let rgba = i420_to_rgba(&i420, w as usize, w, h).expect("i420->rgba ok");
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        assert!(rgba[0] > 200);
        assert!(rgba[1] < 40);
        assert!(rgba[2] < 40);
    }

    #[test]
    fn dxgi_dirty_rects_intersect_crop_accurately() {
        let crop = (100, 100, 400, 300);
        assert!(!rects_intersect_crop(&[], crop));
        assert!(!rects_intersect_crop(&[(0, 0, 100, 100)], crop));
        assert!(!rects_intersect_crop(&[(500, 100, 700, 400)], crop));
        assert!(!rects_intersect_crop(&[(150, 150, 150, 200)], crop));
        assert!(rects_intersect_crop(&[(50, 50, 150, 150)], crop));
        assert!(rects_intersect_crop(&[(200, 200, 300, 250)], crop));
        assert!(rects_intersect_crop(&[(0, 0, 1920, 1080)], crop));
        assert!(!rects_intersect_crop(
            &[(0, 0, 1920, 1080)],
            (10, 10, 0, 100)
        ));
    }

    #[test]
    fn nv12_pool_rotation_and_static_first_frame_guarantee() {
        assert_eq!(next_nv12_pool_index(0, 3), 1);
        assert_eq!(next_nv12_pool_index(1, 3), 2);
        assert_eq!(next_nv12_pool_index(2, 3), 0);
        assert_eq!(next_nv12_pool_index(0, 0), 0);
        assert!(should_capture_static_first_frame(false));
        assert!(!should_capture_static_first_frame(true));
    }

    #[test]
    fn rgb565_rle_handles_odd_dimensions_and_rejects_overflow_run() {
        let w = 3u32;
        let h = 5u32;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for i in 0..(w * h) {
            let v = ((i * 17) % 255) as u8;
            rgba.extend_from_slice(&[v, 255 - v, v / 2, 255]);
        }
        let enc = encode_remote_frame_rgb565_rle(w, h, &rgba).expect("odd encode ok");
        let (dw, dh, dec) = decode_remote_frame_rgb565_rle(&enc).expect("odd decode ok");
        assert_eq!((dw, dh), (w, h));
        assert_eq!(dec.len(), (w * h * 4) as usize);

        // Run que excede el número de píxeles restantes debe rechazarse explícitamente.
        let mut forged = Vec::new();
        forged.extend_from_slice(&2u16.to_be_bytes());
        forged.extend_from_slice(&2u16.to_be_bytes());
        forged.extend_from_slice(&10u16.to_be_bytes());
        forged.extend_from_slice(&0xFFFFu16.to_le_bytes());
        assert!(decode_remote_frame_rgb565_rle(&forged).is_err());
    }

    #[test]
    fn mft_negative_cache_expires_and_resets_cleanly() {
        let mut cache = MftNegativeCache::default();
        let t0 = Instant::now();
        let key = "enc|H264|hw|Intel QuickSync".to_string();
        assert!(!cache.is_blocked(&key, t0));
        assert!(cache.mark_failed(key.clone(), t0));
        assert!(cache.is_blocked(&key, t0 + std::time::Duration::from_secs(30)));
        assert!(!cache.mark_failed(key.clone(), t0 + std::time::Duration::from_secs(30)));
        assert!(!cache.is_blocked(
            &key,
            t0 + MFT_NEGATIVE_CACHE_TTL + std::time::Duration::from_secs(1)
        ));

        // Reinicio manual por nueva sesión limpia incluso entradas vigentes.
        let t1 = t0 + MFT_NEGATIVE_CACHE_TTL + std::time::Duration::from_secs(5);
        assert!(cache.mark_failed(key.clone(), t1));
        assert!(cache.is_blocked(&key, t1));
        cache.clear();
        assert!(!cache.is_blocked(&key, t1));
    }
}
