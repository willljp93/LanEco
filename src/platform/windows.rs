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

#[derive(Debug, Clone, Copy)]
pub enum WinSystemEvent {
    HotkeyToggleWindow,
    PowerResumed,
}

#[cfg(windows)]
mod win32_impl {
    use super::WinSystemEvent;
    use anyhow::{Context, Result, anyhow};
    use std::mem::size_of;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::sync::OnceLock;
    use std::sync::mpsc::Sender;
    use tauri_winrt_notification::Toast;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, HWND, LPARAM,
        LRESULT, WPARAM,
    };
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
        RegOpenKeyExW, RegSetValueExW,
    };
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetLastInputInfo, HOT_KEY_MODIFIERS, LASTINPUTINFO, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, FLASHW_TIMERNOFG, FLASHW_TRAY,
        FLASHWINFO, FindWindowW, FlashWindowEx, GetMessageW, MSG, PBT_APMRESUMEAUTOMATIC,
        PBT_APMRESUMESUSPEND, RegisterClassExW, SW_HIDE, TranslateMessage, WM_HOTKEY,
        WM_POWERBROADCAST, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const FIREWALL_RULE_NAME: &str = "LanEco P2P";

    static WIN_EVENT_TX: OnceLock<Sender<WinSystemEvent>> = OnceLock::new();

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
            let byte_slice = unsafe {
                std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2)
            };
            let err =
                unsafe { RegSetValueExW(hkey, &value_name, Some(0), REG_SZ, Some(byte_slice)) };
            if err == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(anyhow!("Error escribiendo valor Run en registro: {:?}", err))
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
        let hinst = unsafe {
            ShellExecuteW(
                None,
                w!("runas"),
                w!("netsh.exe"),
                &params_w,
                None,
                SW_HIDE,
            )
        };

        if (hinst.0 as isize) <= 32 {
            return Err(anyhow!(
                "El usuario canceló o falló la elevación UAC del Firewall"
            ));
        }
        Ok(())
    }

    pub fn show_toast_notification(title: &str, body: &str) {
        let _ = Toast::new(Toast::POWERSHELL_APP_ID)
            .title(title)
            .text1(body)
            .show();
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
    pub fn set_windows_startup(_e: bool, _p: &str, _m: bool) -> Result<()> {
        Ok(())
    }
    pub fn is_firewall_rule_present() -> bool {
        true
    }
    pub fn request_firewall_rule_uac() -> Result<()> {
        Ok(())
    }
    pub fn show_toast_notification(_title: &str, _body: &str) {}
    pub fn flash_taskbar_by_title(_title: &str) {}
    pub fn start_system_event_listener(_hotkey_spec: String, _tx: Sender<WinSystemEvent>) {}
}

pub use win32_impl::{
    acquire_profile_mutex, attach_or_alloc_console, flash_taskbar_by_title, idle_seconds,
    is_firewall_rule_present, request_firewall_rule_uac, set_windows_startup,
    show_toast_notification, start_system_event_listener,
};
