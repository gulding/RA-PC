#[cfg(windows)]
pub fn switch_to_input_desktop() -> anyhow::Result<bool> {
    use std::ffi::c_void;
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS, GetThreadDesktop,
        GetUserObjectInformationW, HDESK, OpenInputDesktop, SetThreadDesktop, UOI_NAME,
    };
    use windows::Win32::System::Threading::GetCurrentThreadId;

    unsafe fn desktop_name(hdesk: HDESK) -> Option<String> {
        let mut buf = [0u16; 256];
        let mut needed = 0u32;
        let ok = unsafe {
            GetUserObjectInformationW(
                windows::Win32::Foundation::HANDLE(hdesk.0),
                UOI_NAME,
                Some(buf.as_mut_ptr() as *mut c_void),
                (buf.len() * 2) as u32,
                Some(&mut needed),
            )
        };
        if ok.is_ok() {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..len]))
        } else {
            None
        }
    }

    unsafe {
        let current = GetThreadDesktop(GetCurrentThreadId())?;
        let current_name = desktop_name(current);

        // GENERIC_ALL = 0x1000_0000; DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS | DESKTOP_SWITCHDESKTOP | etc.
        let input = OpenInputDesktop(
            DESKTOP_CONTROL_FLAGS(0),
            false,
            DESKTOP_ACCESS_FLAGS(0x000F_01FF),
        )?;
        let input_name = desktop_name(input);

        if current_name == input_name {
            let _ = CloseDesktop(input);
            return Ok(false);
        }

        let res = SetThreadDesktop(input);
        if res.is_err() {
            let _ = CloseDesktop(input);
            return Err(anyhow::anyhow!("SetThreadDesktop failed: {:?}", res.err()));
        }
        tracing::info!(
            "Switched worker thread desktop: {:?} -> {:?}",
            current_name,
            input_name
        );
        Ok(true)
    }
}

#[cfg(not(windows))]
pub fn switch_to_input_desktop() -> anyhow::Result<bool> {
    Ok(false)
}
