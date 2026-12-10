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

    Ok(ProfilePaths {
        mode,
        profile_name: safe_profile,
        profile_dir,
        config_path,
        logs_dir,
        downloads_dir,
    })
}

pub fn default_windows_nickname() -> String {
    env::var("USERNAME")
        .or_else(|_| env::var("USER"))
        .or_else(|_| env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "LanEcoUser".to_string())
}

pub fn save_clipboard_image_to_temp(profile_dir: &Path) -> Result<PathBuf> {
    let mut clipboard =
        arboard::Clipboard::new().context("No se pudo acceder al portapapeles de Windows")?;
    let img = clipboard
        .get_image()
        .context("No hay ninguna captura/imagen en el portapapeles")?;

    let w = img.width as u32;
    let h = img.height as u32;
    let row_bytes = (w * 3).div_ceil(4) * 4;
    let pixel_data_size = row_bytes * h;
    let file_size = 54 + pixel_data_size;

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

    let src = img.bytes.as_ref();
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

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let out_path = profile_dir.join(format!("captura_{ts}.bmp"));
    fs::write(&out_path, bmp)?;
    Ok(out_path)
}

pub fn copy_text_to_clipboard(text: &str) -> Result<()> {
    let mut clipboard =
        arboard::Clipboard::new().context("No se pudo acceder al portapapeles de Windows")?;
    clipboard
        .set_text(text.to_string())
        .context("No se pudo copiar texto al portapapeles")
}

#[derive(Debug, Clone)]
pub enum WinSystemEvent {
    HotkeyToggleWindow,
    PowerResumed,
    FilesDropped(Vec<PathBuf>),
}

#[cfg(windows)]
mod win32_impl {
    use super::WinSystemEvent;
    use anyhow::{Context, Result, anyhow};
    use std::mem::size_of;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::mpsc::Sender;
    use tauri_winrt_notification::Toast;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, HMODULE, HWND,
        LPARAM, LRESULT, RECT, WPARAM,
    };
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_SZ, REG_VALUE_TYPE,
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetLastInputInfo, HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS,
        KEYBDINPUT, KEYEVENTF_KEYUP, LASTINPUTINFO, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
        RegisterHotKey, SendInput, UnregisterHotKey, VIRTUAL_KEY, VK_LWIN, VK_OEM_PERIOD,
    };
    use windows::Win32::UI::Shell::{
        DragAcceptFiles, DragFinish, DragQueryFileW, HDROP,
        SetCurrentProcessExplicitAppUserModelID, ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, CreateWindowExW, DefWindowProcW, DispatchMessageW, FLASHW_TIMERNOFG,
        FLASHW_TRAY, FLASHWINFO, FindWindowW, FlashWindowEx, GWLP_WNDPROC, GetMessageW,
        GetWindowRect, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, RegisterClassExW,
        SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOSIZE,
        SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW, TranslateMessage,
        WM_DROPFILES, WM_HOTKEY, WM_POWERBROADCAST, WNDCLASSEXW, WNDPROC, WS_OVERLAPPEDWINDOW,
    };
    use windows::core::{HSTRING, PCWSTR, PWSTR, s, w};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const FIREWALL_RULE_NAME: &str = "LanEco P2P";
    const LANECO_AUMID: &str = "LanEco.Desktop";
    const TOAST_ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

    static AUMID_SET: OnceLock<()> = OnceLock::new();
    static WIN_EVENT_TX: OnceLock<Sender<WinSystemEvent>> = OnceLock::new();
    static PREV_MAIN_WNDPROC: AtomicIsize = AtomicIsize::new(0);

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

    pub fn acquire_profile_mutex(profile: &str) -> Result<SingleInstanceGuard> {
        let mutex_name = format!("Local\\LanEco_{profile}");
        let wide_name = HSTRING::from(&mutex_name);

        // SAFETY: wide_name permanece vivo durante CreateMutexW.
        let handle = unsafe { CreateMutexW(None, false, &wide_name) }
            .with_context(|| format!("No se pudo crear el Mutex de perfil {mutex_name}"))?;

        // SAFETY: Lectura inmediata tras CreateMutexW en el mismo hilo.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            let _ = unsafe { CloseHandle(handle) };
            return Err(anyhow!(
                "Ya existe una instancia activa de LanEco para el perfil '{profile}'."
            ));
        }

        Ok(SingleInstanceGuard { handle })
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

    pub fn is_windows_reduced_motion() -> bool {
        let mut client_anim_enabled: i32 = 1;
        // SAFETY: Puntero válido a BOOL (i32) inicializado para consultar SPI_GETCLIENTAREAANIMATION.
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
            return Err(anyhow!("No se pudo abrir clave Run de HKCU: {:?}", status));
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
            // SAFETY: Slice de bytes alineado al tamaño exacto de la cadena UTF-16 terminada en nulo.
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

    pub fn register_windows_toast_identity(app_name: &str) {
        AUMID_SET.get_or_init(|| {
            // SAFETY: Literal UTF-16 constante y válido para el AppUserModelId del proceso.
            unsafe {
                let _ = SetCurrentProcessExplicitAppUserModelID(w!("LanEco.Desktop"));
            }
        });

        let clean_name = app_name.trim();
        let display_name = if clean_name.is_empty() {
            "LanEco"
        } else {
            clean_name
        };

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
        if prev_raw != 0 {
            let prev: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(prev_raw) };
            unsafe { CallWindowProcW(prev, hwnd, msg, wparam, lparam) }
        } else {
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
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

    fn parse_hotkey(spec: &str) -> (HOT_KEY_MODIFIERS, u32) {
        let mut mods = MOD_NOREPEAT;
        let mut vk: u32 = 0x56;
        for token in spec.split('+') {
            let t = token.trim().to_ascii_uppercase();
            match t.as_str() {
                "CTRL" | "CONTROL" => mods |= MOD_CONTROL,
                "ALT" => mods |= MOD_ALT,
                "SHIFT" => mods |= MOD_SHIFT,
                single if single.len() == 1 => {
                    if let Some(b) = single.as_bytes().first() {
                        vk = u32::from(*b);
                    }
                }
                _ => {}
            }
        }
        (mods, vk)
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
                    let _ = tx.send(WinSystemEvent::HotkeyToggleWindow);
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

                    let (mods, vk) = parse_hotkey(&hotkey_spec);
                    let _ = RegisterHotKey(Some(hwnd), 1, mods, vk);

                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }

                    let _ = UnregisterHotKey(Some(hwnd), 1);
                }
            });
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
        // SAFETY: Array de eventos INPUT válidos en pila para abrir el selector nativo Win+. de Windows.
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
                                    let err = exec_mci(
                                        func,
                                        "open new Type waveaudio Alias laneco_rec",
                                    );
                                    if err != 0 {
                                        return Err(anyhow!(
                                            "No se pudo abrir el micrófono (MCI #{err})"
                                        ));
                                    }
                                    let fmt_ok = exec_mci(
                                        func,
                                        "set laneco_rec time format ms bitspersample 16 channels 1 samplespersec 16000",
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
}

#[cfg(not(windows))]
mod win32_impl {
    use super::WinSystemEvent;
    use anyhow::Result;
    use std::sync::mpsc::Sender;

    pub struct SingleInstanceGuard;
    pub fn attach_or_alloc_console() {}
    pub fn acquire_profile_mutex(_profile: &str) -> Result<SingleInstanceGuard> {
        Ok(SingleInstanceGuard)
    }
    pub fn idle_seconds() -> u64 {
        0
    }
    pub fn is_windows_dark_mode() -> bool {
        false
    }
    pub fn is_windows_reduced_motion() -> bool {
        false
    }
    pub fn set_windows_startup(_e: bool, _p: &str, _m: bool) -> Result<()> {
        Ok(())
    }
    pub fn is_firewall_rule_present() -> bool {
        true
    }
    pub fn request_firewall_rule_uac() -> Result<()> {
        Ok(())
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
}

pub use win32_impl::{
    acquire_profile_mutex, attach_or_alloc_console, cancel_voice_recording,
    enable_drag_drop_by_title, flash_taskbar_by_title, idle_seconds, is_firewall_rule_present,
    is_windows_dark_mode, is_windows_reduced_motion, open_external_url, open_local_file,
    open_native_emoji_picker, register_windows_toast_identity, request_firewall_rule_uac,
    reveal_in_explorer, set_windows_startup, shake_window_by_title, show_toast_notification,
    start_system_event_listener, start_voice_recording, stop_and_save_voice_recording,
};
