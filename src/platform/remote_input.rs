//! Motor de entrada remota (Fase 2B): inyección Win32 con `SendInput` + `KEYEVENTF_SCANCODE`,
//! normalización física DPI/multi-monitor (`SM_*VIRTUALSCREEN`), recorte estricto en modo ventana,
//! bloqueo ante escritorio seguro UAC / ventana elevada (`OpenInputDesktop` + `TokenElevation`),
//! filtro de atajos críticos, freno de emergencia `Ctrl+Alt+Shift+L` y liberación automática de
//! teclas retenidas. Implementación propia bajo licencia MIT.

use crate::core::remote::{
    RemoteElevationReason, RemoteInputEvent, RemoteMouseButton, RemoteSourceInfo, RemoteSourceKind,
};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Límite generoso de eventos por segundo para uso humano fluido bloqueando ráfagas anómalas.
pub const INPUT_MAX_EVENTS_PER_SEC: usize = 600;

/// Si hay teclas o botones retenidos y no llegan eventos en 3 s, se liberan automáticamente.
pub const INPUT_WATCHDOG_TIMEOUT: Duration = Duration::from_secs(3);

pub const VK_SHIFT_CODE: u16 = 0x10;
pub const VK_CONTROL_CODE: u16 = 0x11;
pub const VK_MENU_CODE: u16 = 0x12;
pub const VK_END_CODE: u16 = 0x23;
pub const VK_DELETE_CODE: u16 = 0x2E;
pub const VK_L_CODE: u16 = 0x4C;
pub const VK_LWIN_CODE: u16 = 0x5B;
pub const VK_RWIN_CODE: u16 = 0x5C;
pub const VK_LSHIFT_CODE: u16 = 0xA0;
pub const VK_RSHIFT_CODE: u16 = 0xA1;
pub const VK_LCONTROL_CODE: u16 = 0xA2;
pub const VK_RCONTROL_CODE: u16 = 0xA3;
pub const VK_LMENU_CODE: u16 = 0xA4;
pub const VK_RMENU_CODE: u16 = 0xA5;

/// Rectángulo físico completo del escritorio virtual de Windows (`SM_*VIRTUALSCREEN`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualDesktopRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Rectángulo físico en píxeles reales de una fuente compartida (monitor o ventana).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourcePhysicalRect {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
}

impl SourcePhysicalRect {
    pub fn from_source(src: &RemoteSourceInfo) -> Self {
        Self {
            origin_x: src.origin_x,
            origin_y: src.origin_y,
            width: src.width,
            height: src.height,
        }
    }
}

/// Convierte coordenadas normalizadas `0..=65535` al píxel físico exacto dentro de la fuente.
pub fn map_norm_to_physical_px(x_norm: u16, y_norm: u16, source: SourcePhysicalRect) -> (i32, i32) {
    let max_x = source.width.saturating_sub(1) as i64;
    let max_y = source.height.saturating_sub(1) as i64;
    let dx = (x_norm as i64 * max_x + 32_767) / 65_535;
    let dy = (y_norm as i64 * max_y + 32_767) / 65_535;
    (
        source.origin_x.saturating_add(dx as i32),
        source.origin_y.saturating_add(dy as i32),
    )
}

/// Convierte coordenadas normalizadas `0..=65535` al espacio absoluto `0..=65535` del
/// escritorio virtual multi-monitor de Windows (`MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK`).
pub fn map_norm_to_virtual_desktop(
    x_norm: u16,
    y_norm: u16,
    source: SourcePhysicalRect,
    desktop: VirtualDesktopRect,
) -> Option<(i32, i32)> {
    if source.width == 0 || source.height == 0 || desktop.width <= 1 || desktop.height <= 1 {
        return None;
    }
    let (px, py) = map_norm_to_physical_px(x_norm, y_norm, source);
    let span_x = (desktop.width as i64) - 1;
    let span_y = (desktop.height as i64) - 1;
    let rel_x = ((px as i64) - (desktop.x as i64)).clamp(0, span_x);
    let rel_y = ((py as i64) - (desktop.y as i64)).clamp(0, span_y);
    let abs_x = ((rel_x * 65_535) + (span_x / 2)) / span_x;
    let abs_y = ((rel_y * 65_535) + (span_y / 2)) / span_y;
    Some((abs_x.clamp(0, 65_535) as i32, abs_y.clamp(0, 65_535) as i32))
}

/// Extrae el identificador numérico de ventana (`"win:<isize>"`).
pub fn parse_window_hwnd_id(source_id: &str) -> Option<isize> {
    let raw = source_id.strip_prefix("win:")?;
    raw.parse::<isize>().ok().filter(|v| *v != 0)
}

/// Devuelve `true` si el nombre de escritorio activo no es el escritorio interactivo `"Default"`.
pub fn is_desktop_name_secure(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return true;
    }
    !trimmed.eq_ignore_ascii_case("Default")
}

/// Decisión de seguridad sobre una pulsación de teclado antes de enviarla al sistema operativo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutGuardAction {
    Allow,
    BlockCritical,
    EmergencyBrake,
}

fn is_ctrl_vk(vk: u16) -> bool {
    matches!(vk, VK_CONTROL_CODE | VK_LCONTROL_CODE | VK_RCONTROL_CODE)
}

fn is_alt_vk(vk: u16) -> bool {
    matches!(vk, VK_MENU_CODE | VK_LMENU_CODE | VK_RMENU_CODE)
}

fn is_shift_vk(vk: u16) -> bool {
    matches!(vk, VK_SHIFT_CODE | VK_LSHIFT_CODE | VK_RSHIFT_CODE)
}

fn is_win_vk(vk: u16) -> bool {
    matches!(vk, VK_LWIN_CODE | VK_RWIN_CODE)
}

/// Clasificación canónica de teclas críticas/modificadoras para impedir suplantación
/// entre `scancode`, `extended` y `virtual_key` (PS/2 Set 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyRole {
    Ctrl,
    Alt,
    Shift,
    Win,
    KeyL,
    Delete,
    End,
    Other,
}

fn role_from_vk(vk: u16) -> KeyRole {
    if is_ctrl_vk(vk) {
        KeyRole::Ctrl
    } else if is_alt_vk(vk) {
        KeyRole::Alt
    } else if is_shift_vk(vk) {
        KeyRole::Shift
    } else if is_win_vk(vk) {
        KeyRole::Win
    } else if vk == VK_L_CODE {
        KeyRole::KeyL
    } else if vk == VK_DELETE_CODE {
        KeyRole::Delete
    } else if vk == VK_END_CODE {
        KeyRole::End
    } else {
        KeyRole::Other
    }
}

fn role_from_scancode(scancode: u16, extended: bool) -> KeyRole {
    match (scancode, extended) {
        (0x1D, _) => KeyRole::Ctrl,
        (0x38, _) => KeyRole::Alt,
        (0x2A, false) | (0x36, false) => KeyRole::Shift,
        (0x5B, true) | (0x5C, true) => KeyRole::Win,
        (0x26, false) => KeyRole::KeyL,
        (0x53, true) => KeyRole::Delete,
        (0x4F, true) => KeyRole::End,
        _ => KeyRole::Other,
    }
}

/// Valida coherencia entre `scancode`, `extended` y `virtual_key` para evitar
/// evadir filtros de atajos críticos con paquetes falseados.
pub fn validate_key_coherence(scancode: u16, virtual_key: u16, extended: bool) -> bool {
    if scancode == 0 {
        return false;
    }
    let sc_role = role_from_scancode(scancode, extended);
    let vk_role = role_from_vk(virtual_key);
    // Cualquier discrepancia en teclas modificadoras o críticas se rechaza de plano.
    if sc_role != vk_role {
        return false;
    }
    // Bloquear flags `extended` incoherentes en teclas críticas conocidas.
    match (virtual_key, scancode, extended) {
        (VK_L_CODE, 0x26, false)
        | (VK_DELETE_CODE, 0x53, true)
        | (VK_END_CODE, 0x4F, true)
        | (VK_LWIN_CODE, 0x5B, true)
        | (VK_RWIN_CODE, 0x5C, true)
        | (VK_LCONTROL_CODE, 0x1D, false)
        | (VK_RCONTROL_CODE, 0x1D, true)
        | (VK_CONTROL_CODE, 0x1D, _)
        | (VK_LMENU_CODE, 0x38, false)
        | (VK_RMENU_CODE, 0x38, true)
        | (VK_MENU_CODE, 0x38, _)
        | (VK_LSHIFT_CODE, 0x2A, false)
        | (VK_RSHIFT_CODE, 0x36, false)
        | (VK_SHIFT_CODE, 0x2A | 0x36, false) => true,
        (
            VK_L_CODE | VK_DELETE_CODE | VK_END_CODE | VK_LWIN_CODE | VK_RWIN_CODE
            | VK_LCONTROL_CODE | VK_RCONTROL_CODE | VK_CONTROL_CODE | VK_LMENU_CODE | VK_RMENU_CODE
            | VK_MENU_CODE | VK_LSHIFT_CODE | VK_RSHIFT_CODE | VK_SHIFT_CODE,
            _,
            _,
        ) => false,
        _ => true,
    }
}

/// Registra todas las teclas y botones inyectados para evitar teclas pegadas y detectar atajos.
#[derive(Debug, Default)]
pub struct PressedInputTracker {
    pressed_keys: Vec<(u16, u16, bool)>,
    pressed_buttons: Vec<RemoteMouseButton>,
}

impl PressedInputTracker {
    pub fn has_pressed(&self) -> bool {
        !self.pressed_keys.is_empty() || !self.pressed_buttons.is_empty()
    }

    fn has_role(&self, target: KeyRole) -> bool {
        self.pressed_keys.iter().any(|(sc, vk, ext)| {
            role_from_vk(*vk) == target || role_from_scancode(*sc, *ext) == target
        })
    }

    pub fn is_ctrl_down(&self) -> bool {
        self.has_role(KeyRole::Ctrl)
    }

    pub fn is_alt_down(&self) -> bool {
        self.has_role(KeyRole::Alt)
    }

    pub fn is_shift_down(&self) -> bool {
        self.has_role(KeyRole::Shift)
    }

    pub fn is_win_down(&self) -> bool {
        self.has_role(KeyRole::Win)
    }

    pub fn is_key_l_down(&self) -> bool {
        self.has_role(KeyRole::KeyL)
    }

    pub fn is_delete_down(&self) -> bool {
        self.has_role(KeyRole::Delete)
    }

    pub fn is_end_down(&self) -> bool {
        self.has_role(KeyRole::End)
    }

    /// Comprueba atajos críticos y freno de emergencia independientemente del orden de pulsación.
    pub fn check_shortcut_guard_sc(
        &self,
        scancode: u16,
        virtual_key: u16,
        extended: bool,
        pressed: bool,
    ) -> ShortcutGuardAction {
        if !pressed {
            return ShortcutGuardAction::Allow;
        }
        if !validate_key_coherence(scancode, virtual_key, extended) {
            return ShortcutGuardAction::BlockCritical;
        }
        let role = role_from_vk(virtual_key);
        let ctrl = self.is_ctrl_down() || role == KeyRole::Ctrl;
        let alt = self.is_alt_down() || role == KeyRole::Alt;
        let shift = self.is_shift_down() || role == KeyRole::Shift;
        let win = self.is_win_down() || role == KeyRole::Win;
        let key_l = self.is_key_l_down() || role == KeyRole::KeyL;
        let del = self.is_delete_down() || role == KeyRole::Delete;
        let end = self.is_end_down() || role == KeyRole::End;

        // Freno de emergencia: Ctrl+Alt+Shift+L o Ctrl+Alt+Fin (en cualquier orden).
        if ctrl && alt && ((shift && key_l) || end) {
            return ShortcutGuardAction::EmergencyBrake;
        }
        // Bloquear combinaciones críticas de sesión: Win+L y Ctrl+Alt+Supr (en cualquier orden).
        if win && key_l {
            return ShortcutGuardAction::BlockCritical;
        }
        if ctrl && alt && del {
            return ShortcutGuardAction::BlockCritical;
        }
        ShortcutGuardAction::Allow
    }

    #[cfg(test)]
    pub fn check_shortcut_guard(&self, virtual_key: u16, pressed: bool) -> ShortcutGuardAction {
        let (sc, ext) = match virtual_key {
            VK_L_CODE => (0x26, false),
            VK_DELETE_CODE => (0x53, true),
            VK_END_CODE => (0x4F, true),
            VK_LWIN_CODE => (0x5B, true),
            VK_RWIN_CODE => (0x5C, true),
            VK_LCONTROL_CODE => (0x1D, false),
            VK_RCONTROL_CODE => (0x1D, true),
            VK_LMENU_CODE => (0x38, false),
            VK_RMENU_CODE => (0x38, true),
            VK_LSHIFT_CODE => (0x2A, false),
            VK_RSHIFT_CODE => (0x36, false),
            _ => (0x1E, false),
        };
        self.check_shortcut_guard_sc(sc, virtual_key, ext, pressed)
    }

    pub fn record_key(&mut self, scancode: u16, virtual_key: u16, extended: bool, pressed: bool) {
        let entry = (scancode, virtual_key, extended);
        if pressed {
            if !self.pressed_keys.contains(&entry) {
                self.pressed_keys.push(entry);
            }
        } else {
            self.pressed_keys.retain(|k| *k != entry);
        }
    }

    pub fn record_button(&mut self, button: RemoteMouseButton, pressed: bool) {
        if pressed {
            if !self.pressed_buttons.contains(&button) {
                self.pressed_buttons.push(button);
            }
        } else {
            self.pressed_buttons.retain(|b| *b != button);
        }
    }

    /// Extrae todos los eventos `UP` necesarios en orden inverso para dejar el equipo limpio.
    pub fn drain_release_events(&mut self) -> Vec<RemoteInputEvent> {
        let mut out = Vec::with_capacity(self.pressed_keys.len() + self.pressed_buttons.len());
        for (scancode, virtual_key, extended) in self.pressed_keys.drain(..).rev() {
            out.push(RemoteInputEvent::Key {
                scancode,
                virtual_key,
                extended,
                pressed: false,
            });
        }
        for button in self.pressed_buttons.drain(..).rev() {
            out.push(RemoteInputEvent::MouseButton {
                button,
                pressed: false,
                x_norm: 0,
                y_norm: 0,
            });
        }
        out
    }
}

/// Limitador deslizante de 1 segundo para bloquear ráfagas anómalas de entrada remota.
#[derive(Debug)]
pub struct InputRateLimiter {
    max_per_sec: usize,
    timestamps: VecDeque<Instant>,
}

impl Default for InputRateLimiter {
    fn default() -> Self {
        Self::new(INPUT_MAX_EVENTS_PER_SEC)
    }
}

impl InputRateLimiter {
    pub fn new(max_per_sec: usize) -> Self {
        Self {
            max_per_sec: max_per_sec.max(1),
            timestamps: VecDeque::new(),
        }
    }

    pub fn allow(&mut self, count: usize, now: Instant) -> bool {
        let cutoff = now.checked_sub(Duration::from_secs(1));
        while let Some(front) = self.timestamps.front() {
            if let Some(c) = cutoff
                && *front < c
            {
                self.timestamps.pop_front();
            } else {
                break;
            }
        }
        if self.timestamps.len().saturating_add(count) > self.max_per_sec {
            return false;
        }
        for _ in 0..count {
            self.timestamps.push_back(now);
        }
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputInjectOutcome {
    Injected(usize),
    BlockedElevation(RemoteElevationReason),
    EmergencyBrakeTriggered,
    IgnoredOutOfScope,
    RateLimited,
    RejectedNoConsent,
}

/// Orquestador seguro de entrada remota: exige permiso explícito, vigila UAC/elevación y
/// garantiza la liberación de teclas retenidas en cualquier interrupción.
#[derive(Debug, Default)]
pub struct RemoteInputInjector {
    tracker: PressedInputTracker,
    rate_limiter: InputRateLimiter,
    last_elevation_reason: Option<RemoteElevationReason>,
    last_input_at: Option<Instant>,
    brake_latched: bool,
}

impl RemoteInputInjector {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn has_pressed_inputs(&self) -> bool {
        self.tracker.has_pressed()
    }

    pub fn last_elevation_reason(&self) -> Option<RemoteElevationReason> {
        self.last_elevation_reason
    }

    pub fn clear_elevation_state(&mut self) {
        self.last_elevation_reason = None;
        self.last_input_at = None;
    }

    /// Devuelve `true` si el freno de emergencia quedó enclavado hasta una revocación/reinicio explícito.
    pub fn is_brake_latched(&self) -> bool {
        self.brake_latched
    }

    /// Restablece el enclavamiento del freno de emergencia únicamente tras revocar o conceder nuevo permiso.
    pub fn reset_emergency_brake(&mut self) {
        self.brake_latched = false;
    }

    /// Libera inmediatamente todas las teclas y botones de ratón inyectados que sigan pulsados.
    pub fn release_all_pressed(&mut self) {
        let releases = self.tracker.drain_release_events();
        if !releases.is_empty() {
            win_input::inject_release_events(&releases);
        }
        self.last_input_at = None;
    }

    /// Comprueba si el escritorio seguro UAC o una ventana elevada impiden inyectar entrada.
    /// Devuelve `Some(Some(reason))` al entrar en bloqueo y `Some(None)` al recuperarse.
    pub fn poll_elevation_state(&mut self) -> Option<Option<RemoteElevationReason>> {
        let current = win_input::detect_elevation_block();
        if current != self.last_elevation_reason {
            if current.is_some() {
                self.release_all_pressed();
            }
            self.last_elevation_reason = current;
            Some(current)
        } else {
            None
        }
    }

    /// Watchdog: si quedaron teclas/botones pulsados sin actividad durante 3 s, los libera.
    pub fn poll_watchdog(&mut self, now: Instant) -> bool {
        if self.tracker.has_pressed()
            && let Some(last) = self.last_input_at
            && now.duration_since(last) >= INPUT_WATCHDOG_TIMEOUT
        {
            self.release_all_pressed();
            return true;
        }
        false
    }

    /// Aplica un lote de eventos ya validado por la máquina de estados de la Fase 2A.
    pub fn apply_authorized_batch(
        &mut self,
        source: &RemoteSourceInfo,
        allow_input: bool,
        events: &[RemoteInputEvent],
        now: Instant,
    ) -> InputInjectOutcome {
        if !allow_input {
            self.release_all_pressed();
            return InputInjectOutcome::RejectedNoConsent;
        }
        if self.brake_latched {
            self.release_all_pressed();
            return InputInjectOutcome::EmergencyBrakeTriggered;
        }
        if let Some(reason) = win_input::detect_elevation_block() {
            self.release_all_pressed();
            self.last_elevation_reason = Some(reason);
            return InputInjectOutcome::BlockedElevation(reason);
        }
        if !self.rate_limiter.allow(events.len(), now) {
            return InputInjectOutcome::RateLimited;
        }
        win_input::ensure_per_monitor_dpi_v2();
        let desktop = win_input::get_virtual_desktop_rect();
        let window_hwnd = if source.kind == RemoteSourceKind::Window {
            match parse_window_hwnd_id(&source.id) {
                Some(h) => Some(h),
                None => {
                    self.release_all_pressed();
                    return InputInjectOutcome::IgnoredOutOfScope;
                }
            }
        } else {
            None
        };
        let mut effective_rect = if let Some(hwnd_raw) = window_hwnd {
            match win_input::get_live_window_rect_if_foreground(hwnd_raw) {
                Some(r) => r,
                None => {
                    self.release_all_pressed();
                    return InputInjectOutcome::IgnoredOutOfScope;
                }
            }
        } else {
            SourcePhysicalRect::from_source(source)
        };

        let mut injected = 0usize;
        for ev in events {
            // Re-verificar UAC/escritorio seguro y foco de ventana dentro del lote antes de cada evento.
            if let Some(reason) = win_input::detect_elevation_block() {
                self.release_all_pressed();
                self.last_elevation_reason = Some(reason);
                return InputInjectOutcome::BlockedElevation(reason);
            }
            if let Some(hwnd_raw) = window_hwnd {
                match win_input::get_live_window_rect_if_foreground(hwnd_raw) {
                    Some(r) => effective_rect = r,
                    None => {
                        self.release_all_pressed();
                        return InputInjectOutcome::IgnoredOutOfScope;
                    }
                }
            }

            match *ev {
                RemoteInputEvent::ReleaseAll => {
                    self.release_all_pressed();
                }
                RemoteInputEvent::Key {
                    scancode,
                    virtual_key,
                    extended,
                    pressed,
                } => match self.tracker.check_shortcut_guard_sc(
                    scancode,
                    virtual_key,
                    extended,
                    pressed,
                ) {
                    ShortcutGuardAction::EmergencyBrake => {
                        self.brake_latched = true;
                        self.release_all_pressed();
                        return InputInjectOutcome::EmergencyBrakeTriggered;
                    }
                    ShortcutGuardAction::BlockCritical => {
                        continue;
                    }
                    ShortcutGuardAction::Allow => {
                        let ok =
                            win_input::send_key_scancode(scancode, virtual_key, extended, pressed);
                        if !ok {
                            self.release_all_pressed();
                            let reason = RemoteElevationReason::ElevatedForegroundWindow;
                            self.last_elevation_reason = Some(reason);
                            return InputInjectOutcome::BlockedElevation(reason);
                        }
                        self.tracker
                            .record_key(scancode, virtual_key, extended, pressed);
                        injected += 1;
                    }
                },
                RemoteInputEvent::MouseMove { x_norm, y_norm } => {
                    let Some((abs_x, abs_y)) =
                        map_norm_to_virtual_desktop(x_norm, y_norm, effective_rect, desktop)
                    else {
                        continue;
                    };
                    if !win_input::send_mouse_move(abs_x, abs_y) {
                        self.release_all_pressed();
                        let reason = RemoteElevationReason::ElevatedForegroundWindow;
                        self.last_elevation_reason = Some(reason);
                        return InputInjectOutcome::BlockedElevation(reason);
                    }
                    injected += 1;
                }
                RemoteInputEvent::MouseButton {
                    button,
                    pressed,
                    x_norm,
                    y_norm,
                } => {
                    let Some((abs_x, abs_y)) =
                        map_norm_to_virtual_desktop(x_norm, y_norm, effective_rect, desktop)
                    else {
                        continue;
                    };
                    if !win_input::send_mouse_button(button, pressed, abs_x, abs_y) {
                        self.release_all_pressed();
                        let reason = RemoteElevationReason::ElevatedForegroundWindow;
                        self.last_elevation_reason = Some(reason);
                        return InputInjectOutcome::BlockedElevation(reason);
                    }
                    self.tracker.record_button(button, pressed);
                    injected += 1;
                }
                RemoteInputEvent::MouseWheel { delta_x, delta_y } => {
                    if !win_input::send_mouse_wheel(delta_x, delta_y) {
                        self.release_all_pressed();
                        let reason = RemoteElevationReason::ElevatedForegroundWindow;
                        self.last_elevation_reason = Some(reason);
                        return InputInjectOutcome::BlockedElevation(reason);
                    }
                    injected += 1;
                }
            }
        }
        self.last_elevation_reason = None;
        self.last_input_at = Some(now);
        InputInjectOutcome::Injected(injected)
    }
}

#[cfg(all(windows, not(test)))]
mod win_input {
    use super::*;
    use std::ffi::OsString;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStringExt;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT};
    use windows::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC,
        MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
        MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
        MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetSystemMetrics, GetWindowRect, GetWindowThreadProcessId,
        SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };
    use windows::core::{s, w};

    const MOUSE_XBUTTON1: u32 = 0x0001;
    const MOUSE_XBUTTON2: u32 = 0x0002;
    const DESKTOP_READOBJECTS: u32 = 0x0001;
    const UOI_NAME: i32 = 2;
    const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;

    pub fn ensure_per_monitor_dpi_v2() {
        type SetThreadDpiAwarenessContextFn = unsafe extern "system" fn(isize) -> isize;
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

    pub fn get_virtual_desktop_rect() -> VirtualDesktopRect {
        ensure_per_monitor_dpi_v2();
        unsafe {
            VirtualDesktopRect {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            }
        }
    }

    pub fn get_live_window_rect_if_foreground(hwnd_raw: isize) -> Option<SourcePhysicalRect> {
        ensure_per_monitor_dpi_v2();
        let target = HWND(hwnd_raw as *mut std::ffi::c_void);
        let fg = unsafe { GetForegroundWindow() };
        if fg != target {
            return None;
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(target, &mut rect) }.is_err() {
            return None;
        }
        let w = (rect.right - rect.left).max(0) as u32;
        let h = (rect.bottom - rect.top).max(0) as u32;
        if w == 0 || h == 0 {
            return None;
        }
        Some(SourcePhysicalRect {
            origin_x: rect.left,
            origin_y: rect.top,
            width: w,
            height: h,
        })
    }

    fn is_secure_desktop_active() -> bool {
        type OpenInputDesktopFn = unsafe extern "system" fn(u32, i32, u32) -> isize;
        type CloseDesktopFn = unsafe extern "system" fn(isize) -> i32;
        type GetUserObjectInformationWFn =
            unsafe extern "system" fn(isize, i32, *mut u16, u32, *mut u32) -> i32;
        struct DeskFns {
            open: OpenInputDesktopFn,
            close: CloseDesktopFn,
            info: GetUserObjectInformationWFn,
        }
        static FNS: OnceLock<Option<DeskFns>> = OnceLock::new();
        let Some(fns) =
            FNS.get_or_init(|| unsafe {
                let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
                let open_p = GetProcAddress(user32, s!("OpenInputDesktop"))?;
                let close_p = GetProcAddress(user32, s!("CloseDesktop"))?;
                let info_p = GetProcAddress(user32, s!("GetUserObjectInformationW"))?;
                Some(DeskFns {
                    open: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        OpenInputDesktopFn,
                    >(open_p),
                    close: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        CloseDesktopFn,
                    >(close_p),
                    info: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        GetUserObjectInformationWFn,
                    >(info_p),
                })
            })
        else {
            return false;
        };
        unsafe {
            let hdesk = (fns.open)(0, 0, DESKTOP_READOBJECTS);
            if hdesk == 0 {
                // Escritorio seguro UAC / Winlogon o acceso denegado al escritorio de entrada.
                return true;
            }
            let mut buf = [0u16; 128];
            let mut needed = 0u32;
            let ok = (fns.info)(
                hdesk,
                UOI_NAME,
                buf.as_mut_ptr(),
                (buf.len() * size_of::<u16>()) as u32,
                &mut needed,
            );
            let _ = (fns.close)(hdesk);
            if ok == 0 {
                return true;
            }
            let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
            let name = OsString::from_wide(&buf[..len])
                .to_string_lossy()
                .to_string();
            is_desktop_name_secure(&name)
        }
    }

    fn is_foreground_process_elevated() -> bool {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() {
                return false;
            }
            let mut pid = 0u32;
            let _ = GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid == 0 {
                return false;
            }
            let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                // Si Windows niega acceso por nivel de integridad superior, asumimos elevación.
                return true;
            };
            let mut token = HANDLE::default();
            let tok_res = OpenProcessToken(proc_handle, TOKEN_QUERY, &mut token);
            let elevated = if tok_res.is_ok() {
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
            } else {
                true
            };
            let _ = CloseHandle(proc_handle);
            elevated
        }
    }

    pub fn detect_elevation_block() -> Option<RemoteElevationReason> {
        if is_secure_desktop_active() {
            return Some(RemoteElevationReason::UacSecureDesktop);
        }
        if is_foreground_process_elevated() {
            return Some(RemoteElevationReason::ElevatedForegroundWindow);
        }
        None
    }

    pub fn send_mouse_move(abs_x: i32, abs_y: i32) -> bool {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: abs_x,
                    dy: abs_y,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe { SendInput(&[input], size_of::<INPUT>() as i32) == 1 }
    }

    fn mouse_button_flags(button: RemoteMouseButton, pressed: bool) -> (MOUSE_EVENT_FLAGS, u32) {
        match (button, pressed) {
            (RemoteMouseButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
            (RemoteMouseButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
            (RemoteMouseButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (RemoteMouseButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
            (RemoteMouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (RemoteMouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
            (RemoteMouseButton::X1, true) => (MOUSEEVENTF_XDOWN, MOUSE_XBUTTON1),
            (RemoteMouseButton::X1, false) => (MOUSEEVENTF_XUP, MOUSE_XBUTTON1),
            (RemoteMouseButton::X2, true) => (MOUSEEVENTF_XDOWN, MOUSE_XBUTTON2),
            (RemoteMouseButton::X2, false) => (MOUSEEVENTF_XUP, MOUSE_XBUTTON2),
        }
    }

    pub fn send_mouse_button(
        button: RemoteMouseButton,
        pressed: bool,
        abs_x: i32,
        abs_y: i32,
    ) -> bool {
        let (btn_flag, mouse_data) = mouse_button_flags(button, pressed);
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: abs_x,
                    dy: abs_y,
                    mouseData: mouse_data,
                    dwFlags: MOUSEEVENTF_MOVE
                        | MOUSEEVENTF_ABSOLUTE
                        | MOUSEEVENTF_VIRTUALDESK
                        | btn_flag,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe { SendInput(&[input], size_of::<INPUT>() as i32) == 1 }
    }

    pub fn send_mouse_wheel(delta_x: i16, delta_y: i16) -> bool {
        let mut inputs = Vec::with_capacity(2);
        if delta_y != 0 {
            inputs.push(INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: (delta_y as i32) as u32,
                        dwFlags: MOUSEEVENTF_WHEEL,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        if delta_x != 0 {
            inputs.push(INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: (delta_x as i32) as u32,
                        dwFlags: MOUSEEVENTF_HWHEEL,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        if inputs.is_empty() {
            return true;
        }
        unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) == inputs.len() as u32 }
    }

    pub fn send_key_scancode(
        scancode: u16,
        virtual_key: u16,
        extended: bool,
        pressed: bool,
    ) -> bool {
        let resolved_scan = if scancode != 0 {
            scancode
        } else {
            unsafe { MapVirtualKeyW(virtual_key as u32, MAPVK_VK_TO_VSC) as u16 }
        };
        let mut flags: KEYBD_EVENT_FLAGS = if resolved_scan != 0 {
            KEYEVENTF_SCANCODE
        } else {
            Default::default()
        };
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !pressed {
            flags |= KEYEVENTF_KEYUP;
        }
        let wvk = if resolved_scan != 0 {
            VIRTUAL_KEY(0)
        } else {
            VIRTUAL_KEY(virtual_key)
        };
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: wvk,
                    wScan: resolved_scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe { SendInput(&[input], size_of::<INPUT>() as i32) == 1 }
    }

    pub fn inject_release_events(events: &[RemoteInputEvent]) {
        for ev in events {
            match *ev {
                RemoteInputEvent::Key {
                    scancode,
                    virtual_key,
                    extended,
                    pressed: false,
                } => {
                    let _ = send_key_scancode(scancode, virtual_key, extended, false);
                }
                RemoteInputEvent::MouseButton {
                    button,
                    pressed: false,
                    ..
                } => {
                    let (btn_flag, mouse_data) = mouse_button_flags(button, false);
                    let input = INPUT {
                        r#type: INPUT_MOUSE,
                        Anonymous: INPUT_0 {
                            mi: MOUSEINPUT {
                                dx: 0,
                                dy: 0,
                                mouseData: mouse_data,
                                dwFlags: btn_flag,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    };
                    unsafe {
                        let _ = SendInput(&[input], size_of::<INPUT>() as i32);
                    }
                }
                _ => {}
            }
        }
    }
}

// En plataformas no Windows y en tests unitarios evitamos depender de la ventana activa real
// (p. ej. runners elevados en CI) e impedimos inyectar pulsaciones reales con SendInput.
#[cfg(any(not(windows), test))]
mod win_input {
    use super::*;

    pub fn ensure_per_monitor_dpi_v2() {}

    pub fn get_virtual_desktop_rect() -> VirtualDesktopRect {
        VirtualDesktopRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }
    }

    pub fn get_live_window_rect_if_foreground(_hwnd_raw: isize) -> Option<SourcePhysicalRect> {
        None
    }

    pub fn detect_elevation_block() -> Option<RemoteElevationReason> {
        None
    }

    pub fn send_mouse_move(_abs_x: i32, _abs_y: i32) -> bool {
        true
    }

    pub fn send_mouse_button(
        _button: RemoteMouseButton,
        _pressed: bool,
        _abs_x: i32,
        _abs_y: i32,
    ) -> bool {
        true
    }

    pub fn send_mouse_wheel(_delta_x: i16, _delta_y: i16) -> bool {
        true
    }

    pub fn send_key_scancode(
        _scancode: u16,
        _virtual_key: u16,
        _extended: bool,
        _pressed: bool,
    ) -> bool {
        true
    }

    pub fn inject_release_events(_events: &[RemoteInputEvent]) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::remote::norm_f32_to_u16;

    #[test]
    fn maps_single_and_negative_multimonitor_mixed_dpi_coordinates() {
        let single_src = SourcePhysicalRect {
            origin_x: 0,
            origin_y: 0,
            width: 1920,
            height: 1080,
        };
        let single_desk = VirtualDesktopRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        assert_eq!(
            map_norm_to_virtual_desktop(0, 0, single_src, single_desk),
            Some((0, 0))
        );
        assert_eq!(
            map_norm_to_virtual_desktop(65_535, 65_535, single_src, single_desk),
            Some((65_535, 65_535))
        );

        // Monitor secundario a la izquierda (-1920..0 @ 150% DPI físico) + principal (0..2560 @ 100%).
        let left_src = SourcePhysicalRect {
            origin_x: -1920,
            origin_y: 0,
            width: 1920,
            height: 1080,
        };
        let dual_desk = VirtualDesktopRect {
            x: -1920,
            y: 0,
            width: 4480,
            height: 1440,
        };
        let (lx0, ly0) = map_norm_to_virtual_desktop(0, 0, left_src, dual_desk).unwrap();
        assert_eq!((lx0, ly0), (0, 0));
        let (lx_end, ly_end) =
            map_norm_to_virtual_desktop(65_535, 65_535, left_src, dual_desk).unwrap();
        assert!(lx_end > 27_000 && lx_end < 29_000);
        assert!(ly_end > 48_000 && ly_end < 50_000);

        let right_src = SourcePhysicalRect {
            origin_x: 0,
            origin_y: 0,
            width: 2560,
            height: 1440,
        };
        let (rx0, _) = map_norm_to_virtual_desktop(0, 0, right_src, dual_desk).unwrap();
        let (rx_end, ry_end) =
            map_norm_to_virtual_desktop(65_535, 65_535, right_src, dual_desk).unwrap();
        assert!(rx0 > lx_end);
        assert_eq!((rx_end, ry_end), (65_535, 65_535));
        assert_eq!(
            map_norm_to_physical_px(norm_f32_to_u16(0.5), norm_f32_to_u16(0.5), left_src),
            (-960, 540)
        );
    }

    #[test]
    fn rejects_invalid_desktop_rects_and_detects_secure_desktop_names() {
        let src = SourcePhysicalRect {
            origin_x: 0,
            origin_y: 0,
            width: 1280,
            height: 720,
        };
        let bad = VirtualDesktopRect {
            x: 0,
            y: 0,
            width: 0,
            height: 720,
        };
        assert_eq!(map_norm_to_virtual_desktop(100, 100, src, bad), None);
        assert!(!is_desktop_name_secure("Default"));
        assert!(!is_desktop_name_secure("default"));
        assert!(is_desktop_name_secure("Winlogon"));
        assert!(is_desktop_name_secure(""));
        assert_eq!(parse_window_hwnd_id("win:12345"), Some(12345));
        assert_eq!(parse_window_hwnd_id("mon:0"), None);
    }

    #[test]
    fn pressed_input_tracker_blocks_critical_shortcuts_detects_brake_and_releases_all() {
        let mut tracker = PressedInputTracker::default();
        tracker.record_key(0x5B, VK_LWIN_CODE, true, true);
        assert_eq!(
            tracker.check_shortcut_guard(VK_L_CODE, true),
            ShortcutGuardAction::BlockCritical
        );
        tracker.record_key(0x5B, VK_LWIN_CODE, true, false);

        tracker.record_key(0x1D, VK_LCONTROL_CODE, false, true);
        tracker.record_key(0x38, VK_LMENU_CODE, false, true);
        assert_eq!(
            tracker.check_shortcut_guard(VK_DELETE_CODE, true),
            ShortcutGuardAction::BlockCritical
        );
        assert_eq!(
            tracker.check_shortcut_guard(VK_END_CODE, true),
            ShortcutGuardAction::EmergencyBrake
        );
        tracker.record_key(0x2A, VK_LSHIFT_CODE, false, true);
        assert_eq!(
            tracker.check_shortcut_guard(VK_L_CODE, true),
            ShortcutGuardAction::EmergencyBrake
        );
        tracker.record_button(RemoteMouseButton::Left, true);
        assert!(tracker.has_pressed());

        let releases = tracker.drain_release_events();
        assert!(!tracker.has_pressed());
        assert_eq!(releases.len(), 4);
        assert!(matches!(
            releases.last(),
            Some(RemoteInputEvent::MouseButton {
                button: RemoteMouseButton::Left,
                pressed: false,
                ..
            })
        ));
    }

    #[test]
    fn rate_limiter_and_injector_enforce_consent_and_emergency_brake() {
        let t0 = Instant::now();
        let mut limiter = InputRateLimiter::new(3);
        assert!(limiter.allow(2, t0));
        assert!(limiter.allow(1, t0 + Duration::from_millis(100)));
        assert!(!limiter.allow(1, t0 + Duration::from_millis(200)));
        assert!(limiter.allow(2, t0 + Duration::from_millis(1100)));

        let src = RemoteSourceInfo {
            id: "mon:0".to_string(),
            name: "Monitor 1".to_string(),
            width: 1920,
            height: 1080,
            is_primary: true,
            kind: RemoteSourceKind::Monitor,
            dpi_scale_pct: 100,
            origin_x: 0,
            origin_y: 0,
        };
        let mut inj = RemoteInputInjector::new();
        assert_eq!(
            inj.apply_authorized_batch(
                &src,
                false,
                &[RemoteInputEvent::MouseMove {
                    x_norm: 100,
                    y_norm: 100,
                }],
                t0
            ),
            InputInjectOutcome::RejectedNoConsent
        );

        let brake_seq = [
            RemoteInputEvent::Key {
                scancode: 0x1D,
                virtual_key: VK_LCONTROL_CODE,
                extended: false,
                pressed: true,
            },
            RemoteInputEvent::Key {
                scancode: 0x38,
                virtual_key: VK_LMENU_CODE,
                extended: false,
                pressed: true,
            },
            RemoteInputEvent::Key {
                scancode: 0x2A,
                virtual_key: VK_LSHIFT_CODE,
                extended: false,
                pressed: true,
            },
            RemoteInputEvent::Key {
                scancode: 0x26,
                virtual_key: VK_L_CODE,
                extended: false,
                pressed: true,
            },
        ];
        assert_eq!(
            inj.apply_authorized_batch(&src, true, &brake_seq, t0),
            InputInjectOutcome::EmergencyBrakeTriggered
        );
        assert!(inj.is_brake_latched());
        assert!(!inj.has_pressed_inputs());

        // El freno permanece enclavado hasta un reinicio explícito.
        assert_eq!(
            inj.apply_authorized_batch(
                &src,
                true,
                &[RemoteInputEvent::Key {
                    scancode: 0x2A,
                    virtual_key: VK_LSHIFT_CODE,
                    extended: false,
                    pressed: true,
                }],
                t0
            ),
            InputInjectOutcome::EmergencyBrakeTriggered
        );
        inj.reset_emergency_brake();
        assert!(!inj.is_brake_latched());

        // Watchdog suelta teclas retenidas tras 3 s sin actividad.
        assert_eq!(
            inj.apply_authorized_batch(
                &src,
                true,
                &[RemoteInputEvent::Key {
                    scancode: 0x2A,
                    virtual_key: VK_LSHIFT_CODE,
                    extended: false,
                    pressed: true,
                }],
                t0
            ),
            InputInjectOutcome::Injected(1)
        );
        assert!(inj.has_pressed_inputs());
        assert!(!inj.poll_watchdog(t0 + Duration::from_secs(2)));
        assert!(inj.poll_watchdog(t0 + Duration::from_secs(3)));
        assert!(!inj.has_pressed_inputs());
    }

    #[test]
    fn blocks_spoofed_and_reverse_order_win_l_and_ctrl_alt_del() {
        let mut tracker = PressedInputTracker::default();

        // Win+L en orden inverso: L primero, Win después.
        tracker.record_key(0x26, VK_L_CODE, false, true);
        assert_eq!(
            tracker.check_shortcut_guard_sc(0x5B, VK_LWIN_CODE, true, true),
            ShortcutGuardAction::BlockCritical
        );
        tracker.record_key(0x26, VK_L_CODE, false, false);

        // Ctrl+Alt+Supr en orden inverso: Supr primero, Ctrl, luego Alt.
        tracker.record_key(0x53, VK_DELETE_CODE, true, true);
        tracker.record_key(0x1D, VK_LCONTROL_CODE, false, true);
        assert_eq!(
            tracker.check_shortcut_guard_sc(0x38, VK_LMENU_CODE, false, true),
            ShortcutGuardAction::BlockCritical
        );
        tracker.record_key(0x53, VK_DELETE_CODE, true, false);
        tracker.record_key(0x1D, VK_LCONTROL_CODE, false, false);

        // Freno en orden inverso: L primero, Ctrl+Alt+Shift después.
        tracker.record_key(0x26, VK_L_CODE, false, true);
        tracker.record_key(0x1D, VK_LCONTROL_CODE, false, true);
        tracker.record_key(0x38, VK_LMENU_CODE, false, true);
        assert_eq!(
            tracker.check_shortcut_guard_sc(0x2A, VK_LSHIFT_CODE, false, true),
            ShortcutGuardAction::EmergencyBrake
        );
        let _ = tracker.drain_release_events();

        // Paquetes falseados (scancode/VK/extended incoherentes): Win+L y Ctrl+Alt+Supr.
        assert!(!validate_key_coherence(0, VK_L_CODE, false));
        assert!(!validate_key_coherence(0x5B, 0x41, true)); // scancode LWin disfrazado de 'A'
        assert!(!validate_key_coherence(0x26, 0x41, false)); // scancode 'L' disfrazado de 'A'
        assert!(!validate_key_coherence(0x53, 0x41, true)); // scancode Delete disfrazado de 'A'
        assert!(!validate_key_coherence(0x53, VK_DELETE_CODE, false)); // Delete sin extended
        assert!(!validate_key_coherence(0x5B, VK_LWIN_CODE, false)); // LWin sin extended
        assert!(validate_key_coherence(0x5B, VK_LWIN_CODE, true));
        assert!(validate_key_coherence(0x53, VK_DELETE_CODE, true));
        assert!(validate_key_coherence(0x26, VK_L_CODE, false));

        // Intentar inyectar Win+L falseado en un lote debe resultar bloqueado (0 inyectados).
        let src = RemoteSourceInfo {
            id: "mon:0".to_string(),
            name: "Monitor 1".to_string(),
            width: 1920,
            height: 1080,
            is_primary: true,
            kind: RemoteSourceKind::Monitor,
            dpi_scale_pct: 100,
            origin_x: 0,
            origin_y: 0,
        };
        let mut inj = RemoteInputInjector::new();
        let spoofed_win_l = [
            RemoteInputEvent::Key {
                scancode: 0x5B,
                virtual_key: 0x41,
                extended: true,
                pressed: true,
            },
            RemoteInputEvent::Key {
                scancode: 0x26,
                virtual_key: 0x42,
                extended: false,
                pressed: true,
            },
        ];
        assert_eq!(
            inj.apply_authorized_batch(&src, true, &spoofed_win_l, Instant::now()),
            InputInjectOutcome::Injected(0)
        );
        let spoofed_cad = [
            RemoteInputEvent::Key {
                scancode: 0x1D,
                virtual_key: 0x41,
                extended: false,
                pressed: true,
            },
            RemoteInputEvent::Key {
                scancode: 0x38,
                virtual_key: 0x42,
                extended: false,
                pressed: true,
            },
            RemoteInputEvent::Key {
                scancode: 0x53,
                virtual_key: 0x43,
                extended: true,
                pressed: true,
            },
        ];
        assert_eq!(
            inj.apply_authorized_batch(&src, true, &spoofed_cad, Instant::now()),
            InputInjectOutcome::Injected(0)
        );
    }
}
