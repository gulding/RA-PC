use std::collections::HashSet;

use rapc_protocol::{DisplayInfo, InputEvent, MouseButton};

#[cfg(windows)]
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
#[cfg(windows)]
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
#[cfg(windows)]
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
#[cfg(windows)]
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE,
    MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
    MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

const CF_UNICODETEXT: u32 = 13;

#[derive(Default)]
pub struct InputInjector {
    pressed_keys: HashSet<u16>,
    pressed_buttons: u8,
    dry_run: bool,
}

impl InputInjector {
    pub fn new(dry_run: bool) -> Self {
        Self {
            pressed_keys: HashSet::new(),
            pressed_buttons: 0,
            dry_run,
        }
    }

    pub fn inject(&mut self, event: &InputEvent, active_display: Option<&DisplayInfo>) {
        if self.dry_run {
            tracing::debug!("[DRY-RUN] Input event: {event:?}");
            return;
        }
        #[cfg(windows)]
        match event {
            InputEvent::MouseMoveRel { dx, dy } => {
                let ix = dx.round().clamp(-4000.0, 4000.0) as i32;
                let iy = dy.round().clamp(-4000.0, 4000.0) as i32;
                if ix != 0 || iy != 0 {
                    send_mouse(ix, iy, 0, MOUSEEVENTF_MOVE);
                }
            }
            InputEvent::MouseMoveAbs { nx, ny } => {
                let cx = nx.clamp(0.0, 1.0);
                let cy = ny.clamp(0.0, 1.0);
                let (vx, vy, vw, vh) = unsafe {
                    (
                        GetSystemMetrics(SM_XVIRTUALSCREEN),
                        GetSystemMetrics(SM_YVIRTUALSCREEN),
                        GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                        GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
                    )
                };
                let (px, py) = if let Some(d) = active_display {
                    (
                        d.left as f32 + cx * (d.width.max(1) as f32 - 1.0),
                        d.top as f32 + cy * (d.height.max(1) as f32 - 1.0),
                    )
                } else {
                    (vx as f32 + cx * (vw as f32 - 1.0), vy as f32 + cy * (vh as f32 - 1.0))
                };
                let abs_x = (((px - vx as f32) * 65535.0) / (vw.max(2) as f32 - 1.0))
                    .round()
                    .clamp(0.0, 65535.0) as i32;
                let abs_y = (((py - vy as f32) * 65535.0) / (vh.max(2) as f32 - 1.0))
                    .round()
                    .clamp(0.0, 65535.0) as i32;
                send_mouse(
                    abs_x,
                    abs_y,
                    0,
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                );
            }
            InputEvent::MouseButton { button, down } => {
                let bit = button_bit(*button);
                if *down {
                    self.pressed_buttons |= bit;
                } else {
                    self.pressed_buttons &= !bit;
                }
                let (flags, data) = match (button, down) {
                    (MouseButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
                    (MouseButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
                    (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
                    (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
                    (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
                    (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
                    (MouseButton::X1, true) => (MOUSEEVENTF_XDOWN, 1),
                    (MouseButton::X1, false) => (MOUSEEVENTF_XUP, 1),
                    (MouseButton::X2, true) => (MOUSEEVENTF_XDOWN, 2),
                    (MouseButton::X2, false) => (MOUSEEVENTF_XUP, 2),
                };
                send_mouse(0, 0, data, flags);
            }
            InputEvent::MouseWheel { dx, dy } => {
                if *dy != 0 {
                    send_mouse(0, 0, (*dy).clamp(-2400, 2400) as u32, MOUSEEVENTF_WHEEL);
                }
                if *dx != 0 {
                    send_mouse(0, 0, (*dx).clamp(-2400, 2400) as u32, MOUSEEVENTF_HWHEEL);
                }
            }
            InputEvent::Key { vk, down } => {
                if *down {
                    self.pressed_keys.insert(*vk);
                } else {
                    self.pressed_keys.remove(vk);
                }
                send_vk(*vk, *down);
            }
            InputEvent::UnicodeText { text } => {
                // Limit single event size to avoid abuse
                for ch in text.encode_utf16().take(512) {
                    send_unicode_unit(ch);
                }
            }
            InputEvent::SendSas => {
                send_sas();
            }
            InputEvent::ReleaseAll => {
                self.release_all();
            }
        }
    }

    /// Safety guardrail: releases every currently held key and mouse button
    /// so disconnects, idle timeouts, or View-Only toggles never leave stuck keys.
    pub fn release_all(&mut self) {
        if self.dry_run {
            self.pressed_keys.clear();
            self.pressed_buttons = 0;
            return;
        }
        #[cfg(windows)]
        {
            let keys: Vec<u16> = self.pressed_keys.drain().collect();
            for vk in keys {
                send_vk(vk, false);
            }
            let buttons = [
                (MouseButton::Left, MOUSEEVENTF_LEFTUP, 0u32),
                (MouseButton::Right, MOUSEEVENTF_RIGHTUP, 0u32),
                (MouseButton::Middle, MOUSEEVENTF_MIDDLEUP, 0u32),
                (MouseButton::X1, MOUSEEVENTF_XUP, 1u32),
                (MouseButton::X2, MOUSEEVENTF_XUP, 2u32),
            ];
            for (btn, flags, data) in buttons {
                if (self.pressed_buttons & button_bit(btn)) != 0 {
                    send_mouse(0, 0, data, flags);
                }
            }
            self.pressed_buttons = 0;
        }
    }
}

impl Drop for InputInjector {
    fn drop(&mut self) {
        self.release_all();
    }
}

fn button_bit(btn: MouseButton) -> u8 {
    match btn {
        MouseButton::Left => 1 << 0,
        MouseButton::Right => 1 << 1,
        MouseButton::Middle => 1 << 2,
        MouseButton::X1 => 1 << 3,
        MouseButton::X2 => 1 << 4,
    }
}

#[cfg(windows)]
fn is_extended_vk(vk: u16) -> bool {
    matches!(
        vk,
        0x21..=0x28 // PageUp, PageDown, End, Home, Left, Up, Right, Down
        | 0x2D..=0x2E // Insert, Delete
        | 0x5B..=0x5D // LWin, RWin, Apps
        | 0x6F // Numpad Divide
        | 0xA3 // RControl
        | 0xA5 // RMenu (Right Alt)
    )
}

#[cfg(windows)]
fn send_mouse(dx: i32, dy: i32, mouse_data: u32, flags: MOUSE_EVENT_FLAGS) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: mouse_data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(windows)]
fn send_vk(vk: u16, down: bool) {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 };
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    if is_extended_vk(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(windows)]
fn send_unicode_unit(unit: u16) {
    let down = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let up = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        SendInput(&[down, up], std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(windows)]
fn send_sas() {
    use windows::core::{s, w};
    type SendSasFn = unsafe extern "system" fn(as_user: i32);
    unsafe {
        if let Ok(module) = LoadLibraryW(w!("sas.dll")) {
            if let Some(proc) = GetProcAddress(module, s!("SendSAS")) {
                let f: SendSasFn = std::mem::transmute(proc);
                f(0); // FALSE = called from privileged SYSTEM service/worker
                tracing::info!("Invoked SendSAS (Ctrl+Alt+Del)");
            }
        }
    }
}

#[cfg(windows)]
pub fn get_clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            let ptr = GlobalLock(HGLOBAL(handle.0)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 65_536 && *ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(HGLOBAL(handle.0));
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

#[cfg(windows)]
pub fn set_clipboard_text(text: &str) -> bool {
    let mut wide: Vec<u16> = text.encode_utf16().take(65_535).collect();
    wide.push(0);
    let byte_len = wide.len() * 2;
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let ok = (|| {
            if EmptyClipboard().is_err() {
                return false;
            }
            let hmem = match GlobalAlloc(GMEM_MOVEABLE, byte_len) {
                Ok(h) => h,
                Err(_) => return false,
            };
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                return false;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hmem);
            SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0)).is_ok()
        })();
        let _ = CloseClipboard();
        ok
    }
}
