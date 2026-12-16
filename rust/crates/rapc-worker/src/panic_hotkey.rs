use tokio::sync::mpsc;

/// Registers the local panic kill-switch hotkey: Ctrl+Alt+Pause.
/// Pressing it physically on the PC immediately kills the active remote session.
#[cfg(windows)]
pub fn spawn_panic_hotkey_listener(tx: mpsc::UnboundedSender<()>) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, RegisterHotKey, UnregisterHotKey,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

    const HOTKEY_ID: i32 = 0x5241;
    const VK_PAUSE: u32 = 0x13;

    std::thread::spawn(move || unsafe {
        let mods: HOT_KEY_MODIFIERS = MOD_CONTROL | MOD_ALT;
        if RegisterHotKey(None, HOTKEY_ID, mods, VK_PAUSE).is_err() {
            tracing::warn!("Could not register Ctrl+Alt+Pause panic hotkey in this session");
            return;
        }
        tracing::info!("Local panic kill-switch active: press Ctrl+Alt+Pause to disconnect");
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID {
                tracing::warn!("Local panic kill-switch (Ctrl+Alt+Pause) pressed!");
                let _ = tx.send(());
            }
        }
        let _ = UnregisterHotKey(None, HOTKEY_ID);
    });
}

#[cfg(not(windows))]
pub fn spawn_panic_hotkey_listener(_tx: mpsc::UnboundedSender<()>) {}
