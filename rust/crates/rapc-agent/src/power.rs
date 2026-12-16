use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use rapc_protocol::{PendingActionInfo, PowerAction, PowerCapabilities, PowerResponse, now_unix_seconds};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

#[derive(Default)]
pub struct PowerController {
    pending: Mutex<Option<PendingTask>>,
}

struct PendingTask {
    action: PowerAction,
    execute_at_unix: i64,
    handle: JoinHandle<()>,
}

impl PowerController {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn capabilities(dry_run: bool) -> PowerCapabilities {
        PowerCapabilities {
            sleep: true,
            hibernate: true,
            uefi_restart: true,
            remote_desktop: true,
            dry_run,
        }
    }

    pub async fn pending_info(&self) -> Option<PendingActionInfo> {
        let guard = self.pending.lock().await;
        let now = now_unix_seconds();
        guard.as_ref().and_then(|p| {
            let rem = p.execute_at_unix - now;
            if rem > 0 {
                Some(PendingActionInfo {
                    action: p.action,
                    execute_at_unix: p.execute_at_unix,
                    remaining_seconds: rem as u64,
                })
            } else {
                None
            }
        })
    }

    pub async fn execute(
        self: &Arc<Self>,
        action: PowerAction,
        delay_seconds: u64,
        dry_run: bool,
    ) -> Result<PowerResponse> {
        if action == PowerAction::CancelShutdown {
            let mut guard = self.pending.lock().await;
            let had_pending = if let Some(prev) = guard.take() {
                prev.handle.abort();
                true
            } else {
                false
            };
            if !dry_run {
                let _ = abort_windows_shutdown();
            }
            return Ok(PowerResponse {
                ok: true,
                action,
                message: if had_pending {
                    "Scheduled power action cancelled".to_string()
                } else {
                    "No scheduled action was pending (AbortSystemShutdown invoked)".to_string()
                },
                execute_at_unix: None,
            });
        }

        // Cancel any previous scheduled power timer
        {
            let mut guard = self.pending.lock().await;
            if let Some(prev) = guard.take() {
                prev.handle.abort();
            }
        }

        // Always allow a tiny grace delay so HTTP response reaches the phone cleanly
        let effective_delay = if delay_seconds == 0 { 1 } else { delay_seconds };
        let execute_at = now_unix_seconds() + effective_delay as i64;
        let controller = Arc::clone(self);

        let handle = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(effective_delay)).await;
            {
                let mut guard = controller.pending.lock().await;
                *guard = None;
            }
            if dry_run {
                tracing::info!("[DRY-RUN] Would execute power action: {:?}", action);
                return;
            }
            if let Err(e) = perform_os_power_action(action) {
                tracing::error!("OS power action {:?} failed: {e:#}", action);
            }
        });

        if delay_seconds > 0 {
            let mut guard = self.pending.lock().await;
            *guard = Some(PendingTask {
                action,
                execute_at_unix: execute_at,
                handle,
            });
        }

        Ok(PowerResponse {
            ok: true,
            action,
            message: if dry_run {
                format!("[DRY-RUN] Scheduled {:?} in {}s", action, delay_seconds)
            } else if delay_seconds > 0 {
                format!("Scheduled {:?} in {} seconds", action, delay_seconds)
            } else {
                format!("Executing {:?}", action)
            },
            execute_at_unix: if delay_seconds > 0 {
                Some(execute_at)
            } else {
                None
            },
        })
    }
}

pub fn uptime_seconds() -> u64 {
    #[cfg(windows)]
    unsafe {
        windows::Win32::System::SystemInformation::GetTickCount64() / 1000
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn lock_workstation_now() -> Result<()> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::RemoteDesktop::{
            WTS_CURRENT_SERVER_HANDLE, WTSDisconnectSession, WTSGetActiveConsoleSessionId,
        };
        use windows::Win32::System::Shutdown::LockWorkStation;

        if LockWorkStation().is_ok() {
            return Ok(());
        }
        // Fallback when running inside Session 0 Windows Service: disconnect active console session (locks screen)
        let session_id = WTSGetActiveConsoleSessionId();
        if session_id != 0xFFFF_FFFF {
            WTSDisconnectSession(WTS_CURRENT_SERVER_HANDLE, session_id, false)?;
            return Ok(());
        }
        Err(anyhow::anyhow!("Failed to lock or disconnect active console session"))
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

#[cfg(windows)]
fn enable_shutdown_privilege() -> Result<()> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
        SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )?;
        let mut luid = LUID::default();
        let lookup = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid);
        if lookup.is_err() {
            let _ = CloseHandle(token);
            lookup?;
        }
        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let res = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None);
        let _ = CloseHandle(token);
        res?;
    }
    Ok(())
}

#[cfg(windows)]
fn abort_windows_shutdown() -> Result<()> {
    use windows::Win32::System::Shutdown::AbortSystemShutdownW;
    let _ = enable_shutdown_privilege();
    unsafe {
        AbortSystemShutdownW(None)?;
    }
    Ok(())
}

#[cfg(windows)]
fn perform_os_power_action(action: PowerAction) -> Result<()> {
    use windows::Win32::System::Power::SetSuspendState;
    use windows::Win32::System::Shutdown::{
        InitiateSystemShutdownExW, SHTDN_REASON_MAJOR_APPLICATION,
        SHTDN_REASON_MINOR_MAINTENANCE,
    };
    use windows::core::w;

    match action {
        PowerAction::Lock => lock_workstation_now(),
        PowerAction::Sleep => {
            let _ = enable_shutdown_privilege();
            unsafe {
                if !SetSuspendState(false, false, false).as_bool() {
                    return Err(anyhow::anyhow!("SetSuspendState(sleep) failed"));
                }
            }
            Ok(())
        }
        PowerAction::Hibernate => {
            let _ = enable_shutdown_privilege();
            unsafe {
                if !SetSuspendState(true, false, false).as_bool() {
                    return Err(anyhow::anyhow!("SetSuspendState(hibernate) failed"));
                }
            }
            Ok(())
        }
        PowerAction::Shutdown | PowerAction::ForceShutdown | PowerAction::Restart => {
            enable_shutdown_privilege()?;
            let force = matches!(action, PowerAction::ForceShutdown);
            let reboot = matches!(action, PowerAction::Restart);
            unsafe {
                InitiateSystemShutdownExW(
                    None,
                    w!("RA-PC initiated power action"),
                    0,
                    force,
                    reboot,
                    SHTDN_REASON_MAJOR_APPLICATION | SHTDN_REASON_MINOR_MAINTENANCE,
                )?;
            }
            Ok(())
        }
        PowerAction::RestartUefi => {
            // Static args only — zero user input, safe Win32 system binary invocation
            let status = std::process::Command::new("C:\\Windows\\System32\\shutdown.exe")
                .args(["/r", "/fw", "/t", "0"])
                .status()?;
            if !status.success() {
                return Err(anyhow::anyhow!("shutdown /r /fw exited with {status}"));
            }
            Ok(())
        }
        PowerAction::CancelShutdown => abort_windows_shutdown(),
    }
}

#[cfg(not(windows))]
fn abort_windows_shutdown() -> Result<()> {
    Ok(())
}

#[cfg(not(windows))]
fn perform_os_power_action(_action: PowerAction) -> Result<()> {
    Ok(())
}
