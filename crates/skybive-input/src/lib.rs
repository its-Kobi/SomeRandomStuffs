//! Desktop input backends. The stub is deterministic for tests; WindowsInput uses user32 SendInput.

use anyhow::Result;
use async_trait::async_trait;
use skybive_core::{Action, ActionExecutor};
use std::sync::{Arc, Mutex};

/// Deterministic test backend which records actions without touching the host computer.
#[derive(Clone, Default)]
pub struct StubInput {
    actions: Arc<Mutex<Vec<Action>>>,
}

impl StubInput {
    pub fn actions(&self) -> Vec<Action> {
        self.actions.lock().map(|actions| actions.clone()).unwrap_or_default()
    }
}

#[async_trait]
impl ActionExecutor for StubInput {
    async fn execute(&mut self, action: Action) -> Result<()> {
        self.actions.lock().map_err(|_| anyhow::anyhow!("Stub input action log was poisoned"))?.push(action);
        Ok(())
    }
}

/// Requests per-monitor-v2 DPI awareness before creating windows, so capture pixels and input
/// coordinates use the same physical-pixel space. An existing manifest policy may take precedence.
#[cfg(windows)]
pub fn enable_per_monitor_dpi_awareness() {
    let context = (-4isize) as *mut std::ffi::c_void;
    let _ = unsafe { set_process_dpi_awareness_context_native(context) };
}

#[cfg(not(windows))]
pub fn enable_per_monitor_dpi_awareness() {}

/// Windows desktop input. Instantiation is gated by the app's explicit per-session consent toggle.
#[cfg(windows)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsInput;

#[cfg(windows)]
impl WindowsInput {
    fn send(inputs: &[NativeInput]) -> Result<()> {
        if inputs.is_empty() { return Ok(()); }
        // SendInput copies each ABI-compatible INPUT value during the call.
        let sent = unsafe { send_input_native(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<NativeInput>() as i32) };
        if sent != inputs.len() as u32 {
            return Err(anyhow::anyhow!("Windows accepted only {sent} of {} input events", inputs.len()));
        }
        Ok(())
    }

    fn point(x: f32, y: f32) -> Result<(i32, i32)> {
        let left = unsafe { get_system_metrics_native(SM_XVIRTUALSCREEN) };
        let top = unsafe { get_system_metrics_native(SM_YVIRTUALSCREEN) };
        let virtual_width = unsafe { get_system_metrics_native(SM_CXVIRTUALSCREEN) };
        let virtual_height = unsafe { get_system_metrics_native(SM_CYVIRTUALSCREEN) };
        let primary_width = unsafe { get_system_metrics_native(SM_CXSCREEN) };
        let primary_height = unsafe { get_system_metrics_native(SM_CYSCREEN) };
        if virtual_width <= 0 || virtual_height <= 0 || primary_width <= 0 || primary_height <= 0 {
            return Err(anyhow::anyhow!("Could not determine primary and virtual desktop dimensions"));
        }
        let pixel_x = x.clamp(0.0, 1.0) * (primary_width - 1) as f32;
        let pixel_y = y.clamp(0.0, 1.0) * (primary_height - 1) as f32;
        let absolute_x = ((pixel_x - left as f32) / (virtual_width - 1).max(1) as f32 * 65535.0).round();
        let absolute_y = ((pixel_y - top as f32) / (virtual_height - 1).max(1) as f32 * 65535.0).round();
        Ok((absolute_x as i32, absolute_y as i32))
    }

    fn mouse(x: f32, y: f32, flags: u32, data: u32) -> Result<()> {
        let (dx, dy) = Self::point(x, y)?;
        Self::send(&[NativeInput::mouse(dx, dy, data, flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)])
    }

    fn click(x: f32, y: f32, button: skybive_core::MouseButton, count: u8) -> Result<()> {
        let (down, up) = match button {
            skybive_core::MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            skybive_core::MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            skybive_core::MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        };
        let (dx, dy) = Self::point(x, y)?;
        let mut inputs = vec![NativeInput::mouse(dx, dy, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)];
        for _ in 0..count {
            inputs.push(NativeInput::mouse(0, 0, 0, down));
            inputs.push(NativeInput::mouse(0, 0, 0, up));
        }
        Self::send(&inputs)
    }

    fn key_code(part: &str) -> Option<u16> {
        let name = part.trim().to_ascii_lowercase();
        Some(match name.as_str() {
            "ctrl" | "control" => 0x11, "alt" => 0x12, "shift" => 0x10,
            "win" | "windows" | "meta" => 0x5b,
            "enter" | "return" => 0x0d, "tab" => 0x09, "escape" | "esc" => 0x1b,
            "space" => 0x20, "backspace" => 0x08, "delete" | "del" => 0x2e,
            "home" => 0x24, "end" => 0x23, "pageup" => 0x21, "pagedown" => 0x22,
            "up" => 0x26, "down" => 0x28, "left" => 0x25, "right" => 0x27,
            "f1" => 0x70, "f2" => 0x71, "f3" => 0x72, "f4" => 0x73,
            "f5" => 0x74, "f6" => 0x75, "f7" => 0x76, "f8" => 0x77,
            "f9" => 0x78, "f10" => 0x79, "f11" => 0x7a, "f12" => 0x7b,
            value if value.len() == 1 && value.as_bytes()[0].is_ascii_alphanumeric() => value.to_ascii_uppercase().as_bytes()[0] as u16,
            _ => return None,
        })
    }

    fn shortcut(combo: &str) -> Result<()> {
        let parts: Vec<_> = combo.split('+').map(str::trim).collect();
        if parts.is_empty() || parts.len() > 5 { return Err(anyhow::anyhow!("Unsupported keyboard shortcut")); }
        let keys: Vec<u16> = parts.iter().map(|part| Self::key_code(part).ok_or_else(|| anyhow::anyhow!("Unsupported key in shortcut"))).collect::<Result<_>>()?;
        let mut inputs = Vec::with_capacity(keys.len() * 2);
        for key in &keys { inputs.push(NativeInput::key(*key, 0)); }
        for key in keys.iter().rev() { inputs.push(NativeInput::key(*key, KEYEVENTF_KEYUP)); }
        Self::send(&inputs)
    }

    fn open_app(name: &str) -> Result<()> {
        let executable = match name.trim().to_ascii_lowercase().as_str() {
            "notepad" => "notepad.exe",
            "calculator" => "calc.exe",
            "paint" => "mspaint.exe",
            "file explorer" => "explorer.exe",
            _ => return Err(anyhow::anyhow!("Only Notepad, Calculator, Paint, and File Explorer can be launched")),
        };
        let mut directory = vec![0u16; 260];
        let length = unsafe { get_system_directory_w_native(directory.as_mut_ptr(), directory.len() as u32) } as usize;
        if length == 0 || length >= directory.len() {
            return Err(anyhow::anyhow!("Could not determine the Windows system directory"));
        }
        let executable_path = format!(r"{}\{executable}", String::from_utf16_lossy(&directory[..length]));
        let path_wide: Vec<u16> = executable_path.encode_utf16().chain(std::iter::once(0)).collect();
        let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let result = unsafe { shell_execute_w_native(std::ptr::null_mut(), operation.as_ptr(), path_wide.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
        if result as isize <= 32 { return Err(anyhow::anyhow!("Windows could not launch the selected built-in app")); }
        Ok(())
    }

    fn focus_window(title: &str) -> Result<()> {
        let wide_title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let window = unsafe { find_window_w_native(std::ptr::null(), wide_title.as_ptr()) };
        if window.is_null() { return Err(anyhow::anyhow!("No visible window has that exact title")); }
        unsafe { show_window_native(window, SW_RESTORE); }
        if unsafe { set_foreground_window_native(window) } == 0 {
            return Err(anyhow::anyhow!("Windows denied foreground focus for that window"));
        }
        Ok(())
    }

    fn text(text: &str) -> Result<()> {
        let units: Vec<u16> = text.encode_utf16().collect();
        if units.len() > 16_000 { return Err(anyhow::anyhow!("Text input exceeds safe limit")); }
        let mut inputs = Vec::with_capacity(units.len() * 2);
        for unit in units {
            inputs.push(NativeInput::unicode(unit, 0));
            inputs.push(NativeInput::unicode(unit, KEYEVENTF_KEYUP));
        }
        Self::send(&inputs)
    }
}

#[cfg(windows)]
#[async_trait]
impl ActionExecutor for WindowsInput {
    async fn execute(&mut self, action: Action) -> Result<()> {
        action.validate()?;
        use skybive_core::Action::*;
        match action {
            MoveCursor { x, y } => Self::mouse(x, y, MOUSEEVENTF_MOVE, 0),
            Click { x, y, button, count } => Self::click(x, y, button, count),
            Drag { x1, y1, x2, y2 } => {
                let (sx, sy) = Self::point(x1, y1)?;
                let (ex, ey) = Self::point(x2, y2)?;
                Self::send(&[
                    NativeInput::mouse(sx, sy, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK),
                    NativeInput::mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
                    NativeInput::mouse(ex, ey, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK),
                    NativeInput::mouse(0, 0, 0, MOUSEEVENTF_LEFTUP),
                ])
            }
            Scroll { dx, dy } => {
                let mut inputs = Vec::new();
                if dy != 0.0 { inputs.push(NativeInput::mouse(0, 0, (dy * 120.0).round() as i32 as u32, MOUSEEVENTF_WHEEL)); }
                if dx != 0.0 { inputs.push(NativeInput::mouse(0, 0, (dx * 120.0).round() as i32 as u32, MOUSEEVENTF_HWHEEL)); }
                Self::send(&inputs)
            }
            TypeText { text } => Self::text(&text),
            Key { combo } => Self::shortcut(&combo),
            OpenApp { name } => Self::open_app(&name),
            FocusWindow { title } => Self::focus_window(&title),
            Wait { ms } => { tokio::time::sleep(std::time::Duration::from_millis(ms)).await; Ok(()) }
            Done { .. } => Ok(()),
            ScreenshotCrop { .. } | AskUser { .. } => Err(anyhow::anyhow!("This action is not supported by the Windows input backend yet")),
        }
    }
}

#[cfg(windows)]
#[derive(Clone, Copy)]
#[repr(C)]
struct NativeMouseInput { dx: i32, dy: i32, mouse_data: u32, flags: u32, time: u32, extra: usize }
#[cfg(windows)]
#[derive(Clone, Copy)]
#[repr(C)]
struct NativeKeyInput { vk: u16, scan: u16, flags: u32, time: u32, extra: usize }
#[cfg(windows)]
#[repr(C)]
union NativeInputData { mouse: NativeMouseInput, keyboard: NativeKeyInput }
#[cfg(windows)]
#[repr(C)]
struct NativeInput { kind: u32, data: NativeInputData }
#[cfg(windows)]
impl NativeInput {
    fn mouse(dx: i32, dy: i32, mouse_data: u32, flags: u32) -> Self {
        Self { kind: 0, data: NativeInputData { mouse: NativeMouseInput { dx, dy, mouse_data, flags, time: 0, extra: 0 } } }
    }
    fn key(vk: u16, flags: u32) -> Self {
        Self { kind: 1, data: NativeInputData { keyboard: NativeKeyInput { vk, scan: 0, flags, time: 0, extra: 0 } } }
    }
    fn unicode(scan: u16, flags: u32) -> Self {
        Self { kind: 1, data: NativeInputData { keyboard: NativeKeyInput { vk: 0, scan, flags: flags | KEYEVENTF_UNICODE, time: 0, extra: 0 } } }
    }
}

#[cfg(windows)]
const SM_CXSCREEN: i32 = 0;
#[cfg(windows)]
const SM_CYSCREEN: i32 = 1;
#[cfg(windows)]
const SM_XVIRTUALSCREEN: i32 = 76;
#[cfg(windows)]
const SM_YVIRTUALSCREEN: i32 = 77;
#[cfg(windows)]
const SM_CXVIRTUALSCREEN: i32 = 78;
#[cfg(windows)]
const SM_CYVIRTUALSCREEN: i32 = 79;
#[cfg(windows)]
const MOUSEEVENTF_MOVE: u32 = 0x0001;
#[cfg(windows)]
const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
#[cfg(windows)]
const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
#[cfg(windows)]
const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
#[cfg(windows)]
const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
#[cfg(windows)]
const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
#[cfg(windows)]
const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
#[cfg(windows)]
const MOUSEEVENTF_WHEEL: u32 = 0x0800;
#[cfg(windows)]
const MOUSEEVENTF_HWHEEL: u32 = 0x1000;
#[cfg(windows)]
const MOUSEEVENTF_ABSOLUTE: u32 = 0x8000;
#[cfg(windows)]
const MOUSEEVENTF_VIRTUALDESK: u32 = 0x4000;
#[cfg(windows)]
const SW_SHOWNORMAL: i32 = 1;
#[cfg(windows)]
const SW_RESTORE: i32 = 9;
#[cfg(windows)]
const KEYEVENTF_KEYUP: u32 = 0x0002;
#[cfg(windows)]
const KEYEVENTF_UNICODE: u32 = 0x0004;

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    #[link_name = "SendInput"]
    fn send_input_native(count: u32, inputs: *const NativeInput, size: i32) -> u32;
    #[link_name = "GetSystemMetrics"]
    fn get_system_metrics_native(index: i32) -> i32;
    #[link_name = "SetProcessDpiAwarenessContext"]
    fn set_process_dpi_awareness_context_native(context: *mut std::ffi::c_void) -> i32;
    #[link_name = "FindWindowW"]
    fn find_window_w_native(class_name: *const u16, window_name: *const u16) -> *mut std::ffi::c_void;
    #[link_name = "ShowWindow"]
    fn show_window_native(window: *mut std::ffi::c_void, command: i32) -> i32;
    #[link_name = "SetForegroundWindow"]
    fn set_foreground_window_native(window: *mut std::ffi::c_void) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    #[link_name = "GetSystemDirectoryW"]
    fn get_system_directory_w_native(buffer: *mut u16, size: u32) -> u32;
}

#[cfg(windows)]
#[link(name = "shell32")]
unsafe extern "system" {
    #[link_name = "ShellExecuteW"]
    fn shell_execute_w_native(window: *mut std::ffi::c_void, operation: *const u16, file: *const u16, parameters: *const u16, directory: *const u16, show_command: i32) -> *mut std::ffi::c_void;
}
