#[cfg(windows)]
use std::ffi::OsString;
#[cfg(windows)]
use std::path::Path;
#[cfg(windows)]
use std::process::Command;
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use std::time::Duration;

#[cfg(windows)]
use anyhow::{Context, Result};
#[cfg(windows)]
use tokio::sync::Notify;
#[cfg(windows)]
use windows_service::service::{
    ServiceAccess, ServiceControl, ServiceControlAccept, ServiceErrorControl, ServiceExitCode,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
#[cfg(windows)]
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
#[cfg(windows)]
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
#[cfg(windows)]
use windows_service::{define_windows_service, service_dispatcher};

pub const SERVICE_NAME: &str = "RAPCAgent";
pub const SERVICE_DISPLAY_NAME: &str = "RA-PC Secure Remote Access Agent";

#[cfg(windows)]
define_windows_service!(ffi_service_main, service_main);

#[cfg(windows)]
pub fn run_windows_service() -> Result<()> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main)
        .context("Failed to start Windows service dispatcher (run via SCM or use `rapc-agent run`)")
}

#[cfg(windows)]
fn service_main(_args: Vec<OsString>) {
    if let Err(e) = run_service_inner() {
        tracing::error!("RAPCAgent Windows Service exited with error: {e:#}");
    }
}

#[cfg(windows)]
fn run_service_inner() -> Result<()> {
    let shutdown_notify = Arc::new(Notify::new());
    let shutdown_for_handler = Arc::clone(&shutdown_notify);

    let status_handle =
        service_control_handler::register(SERVICE_NAME, move |control_event| match control_event {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                shutdown_for_handler.notify_waiters();
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        })?;

    status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Running,
        controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    })?;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let cfg = crate::config::AgentConfig::new(None, None, None, false, false, 600, true);
    let run_res = rt.block_on(crate::run_agent_servers(cfg, false, shutdown_notify));

    status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Stopped,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: if run_res.is_ok() {
            ServiceExitCode::Win32(0)
        } else {
            ServiceExitCode::Win32(1)
        },
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    })?;

    run_res
}

#[cfg(windows)]
pub fn install_service(https_port: u16, quic_port: u16) -> Result<()> {
    let exe_path = std::env::current_exe().context("Cannot locate rapc-agent.exe")?;
    let data_dir = crate::config::AgentConfig::default_data_dir(true);
    std::fs::create_dir_all(&data_dir)?;
    harden_data_dir_acls(&data_dir);
    configure_firewall_rules(https_port, quic_port);

    let manager =
        ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CREATE_SERVICE)
            .context("Open Service Control Manager failed — run PowerShell as Administrator")?;

    let info = ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from(SERVICE_DISPLAY_NAME),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: exe_path,
        launch_arguments: vec![OsString::from("service")],
        dependencies: vec![],
        account_name: None, // LocalSystem (SYSTEM) — required for Lock Screen / UAC session worker
        account_password: None,
    };

    let service = match manager.create_service(
        &info,
        ServiceAccess::CHANGE_CONFIG | ServiceAccess::START,
    ) {
        Ok(s) => s,
        Err(_) => {
            let mgr_open = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
            mgr_open.open_service(
                SERVICE_NAME,
                ServiceAccess::CHANGE_CONFIG | ServiceAccess::START,
            )?
        }
    };

    let _ = service.set_description(
        "RA-PC secure remote desktop and power control agent (Pinned TLS 1.3 QUIC + Hardware ECDSA Auth)",
    );
    let _ = service.start(&[] as &[&str]);
    println!(
        "Installed and started Windows Service '{SERVICE_NAME}' (data: {}, TCP {https_port}, UDP {quic_port}).",
        data_dir.display()
    );
    Ok(())
}

#[cfg(windows)]
pub fn uninstall_service() -> Result<()> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .context("Open SCM failed — run PowerShell as Administrator")?;
    let service = manager.open_service(
        SERVICE_NAME,
        ServiceAccess::STOP | ServiceAccess::DELETE | ServiceAccess::QUERY_STATUS,
    )?;
    let _ = service.stop();
    std::thread::sleep(Duration::from_secs(1));
    service.delete()?;

    let _ = Command::new("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", "name=RA-PC HTTPS Control"])
        .status();
    let _ = Command::new("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", "name=RA-PC QUIC Remote"])
        .status();
    println!("Uninstalled Windows Service '{SERVICE_NAME}' and removed firewall rules.");
    Ok(())
}

#[cfg(windows)]
fn harden_data_dir_acls(dir: &Path) {
    // Lock %ProgramData%\RA-PC strictly to SYSTEM and Administrators
    let path_str = dir.to_string_lossy();
    let _ = Command::new("icacls")
        .args([
            path_str.as_ref(),
            "/inheritance:r",
            "/grant:r",
            "SYSTEM:(OI)(CI)F",
            "/grant:r",
            "Administrators:(OI)(CI)F",
        ])
        .status();
}

#[cfg(windows)]
fn configure_firewall_rules(https_port: u16, quic_port: u16) {
    // Strictly Private profile ONLY (never exposed on Public Wi-Fi; Tailscale adapter uses Private/Tailscale)
    let _ = Command::new("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", "name=RA-PC HTTPS Control"])
        .status();
    let _ = Command::new("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", "name=RA-PC QUIC Remote"])
        .status();

    let _ = Command::new("netsh")
        .args([
            "advfirewall",
            "firewall",
            "add",
            "rule",
            "name=RA-PC HTTPS Control",
            "dir=in",
            "action=allow",
            "protocol=TCP",
            &format!("localport={https_port}"),
            "profile=private",
        ])
        .status();

    let _ = Command::new("netsh")
        .args([
            "advfirewall",
            "firewall",
            "add",
            "rule",
            "name=RA-PC QUIC Remote",
            "dir=in",
            "action=allow",
            "protocol=UDP",
            &format!("localport={quic_port}"),
            "profile=private",
        ])
        .status();
}
