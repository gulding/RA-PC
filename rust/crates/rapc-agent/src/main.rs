mod config;
mod http_server;
mod mdns;
mod netinfo;
mod power;
mod quic_server;
mod security;
mod service;
mod worker_supervisor;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use qrcode::QrCode;
use qrcode::render::unicode;
use rapc_protocol::{
    APP_ID, DEFAULT_HTTPS_PORT, DEFAULT_QUIC_PORT, HEADER_LOCAL_ADMIN, PROTOCOL_VERSION,
    PairedDevicePublic, PairingQrPayload,
};
use tokio::sync::Notify;

use crate::config::{
    AgentConfig, DeviceStore, load_or_create_iroh_secret_key, load_or_create_local_admin_token,
    load_or_create_tls_identity,
};
use crate::http_server::{HttpAppState, run_https_server};
use crate::mdns::MdnsAdvertiser;
use crate::netinfo::detect_network_summary;
use crate::power::PowerController;
use crate::quic_server::{run_iroh_server, run_quic_server};
use crate::security::SecurityState;

#[derive(Parser, Debug)]
#[command(name = "rapc-agent", about = "RA-PC Secure Remote Access Windows Host Agent")]
struct Cli {
    /// Override runtime data directory
    #[arg(long)]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Run RA-PC interactively in the foreground (great for testing & pairing)
    Run {
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        pair_on_start: bool,
        /// Optional: automatically lock Windows whenever a remote session disconnects
        #[arg(long)]
        auto_lock: bool,
        #[arg(long, default_value_t = 600)]
        idle_timeout_secs: u64,
        #[arg(long, default_value_t = DEFAULT_HTTPS_PORT)]
        https_port: u16,
        #[arg(long, default_value_t = DEFAULT_QUIC_PORT)]
        quic_port: u16,
    },
    /// Open a 60-second single-use QR pairing window on the running agent
    Pair {
        #[arg(long, default_value_t = DEFAULT_HTTPS_PORT)]
        https_port: u16,
    },
    /// Manage paired Android devices
    Devices {
        #[command(subcommand)]
        action: DeviceCommands,
    },
    /// Immediately disconnect any active remote desktop session
    Kick {
        #[arg(long, default_value_t = DEFAULT_HTTPS_PORT)]
        https_port: u16,
    },
    /// Install & start RA-PC as an automatic Windows Service (run as Administrator)
    Install {
        #[arg(long, default_value_t = DEFAULT_HTTPS_PORT)]
        https_port: u16,
        #[arg(long, default_value_t = DEFAULT_QUIC_PORT)]
        quic_port: u16,
    },
    /// Stop and remove the RA-PC Windows Service (run as Administrator)
    Uninstall,
    /// Internal entrypoint invoked by Windows Service Control Manager
    Service,
}

#[derive(Subcommand, Debug)]
enum DeviceCommands {
    List {
        #[arg(long, default_value_t = DEFAULT_HTTPS_PORT)]
        https_port: u16,
    },
    Revoke {
        device_id: String,
        #[arg(long, default_value_t = DEFAULT_HTTPS_PORT)]
        https_port: u16,
    },
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Service => {
            #[cfg(windows)]
            {
                service::run_windows_service()
            }
            #[cfg(not(windows))]
            {
                Err(anyhow::anyhow!("Windows Service mode is only supported on Windows"))
            }
        }
        Commands::Install {
            https_port,
            quic_port,
        } => {
            #[cfg(windows)]
            {
                service::install_service(https_port, quic_port)
            }
            #[cfg(not(windows))]
            {
                let _ = (https_port, quic_port);
                Err(anyhow::anyhow!("Windows Service install is only supported on Windows"))
            }
        }
        Commands::Uninstall => {
            #[cfg(windows)]
            {
                service::uninstall_service()
            }
            #[cfg(not(windows))]
            {
                Err(anyhow::anyhow!("Windows Service uninstall is only supported on Windows"))
            }
        }
        other => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()?;
            rt.block_on(run_cli_async(cli.data_dir, other))
        }
    }
}

async fn run_cli_async(data_dir: Option<PathBuf>, cmd: Commands) -> Result<()> {
    match cmd {
        Commands::Run {
            dry_run,
            pair_on_start,
            auto_lock,
            idle_timeout_secs,
            https_port,
            quic_port,
        } => {
            let cfg = AgentConfig::new(
                data_dir,
                Some(https_port),
                Some(quic_port),
                dry_run,
                auto_lock,
                idle_timeout_secs,
                false,
            );
            let shutdown = Arc::new(Notify::new());
            let shutdown_ctrlc = Arc::clone(&shutdown);
            tokio::spawn(async move {
                let _ = tokio::signal::ctrl_c().await;
                tracing::info!("Ctrl+C received — shutting down RA-PC agent");
                shutdown_ctrlc.notify_waiters();
            });
            run_agent_servers(cfg, pair_on_start, shutdown).await
        }
        Commands::Pair { https_port } => cli_open_pairing(data_dir, https_port).await,
        Commands::Devices { action } => match action {
            DeviceCommands::List { https_port } => cli_list_devices(data_dir, https_port).await,
            DeviceCommands::Revoke {
                device_id,
                https_port,
            } => cli_revoke_device(data_dir, &device_id, https_port).await,
        },
        Commands::Kick { https_port } => cli_kick_session(data_dir, https_port).await,
        Commands::Install { .. } | Commands::Uninstall | Commands::Service => unreachable!(),
    }
}

pub async fn run_agent_servers(
    cfg: AgentConfig,
    pair_on_start: bool,
    shutdown_notify: Arc<Notify>,
) -> Result<()> {
    let tls_id = load_or_create_tls_identity(&cfg.data_dir, &cfg.pc_name)?;
    let local_token = load_or_create_local_admin_token(&cfg.data_dir)?;
    let devices = DeviceStore::load(&cfg.data_dir)?;
    let net = detect_network_summary();

    // Start built-in zero-config Iroh P2P endpoint (free, zero open ports, Post-Quantum TLS 1.3)
    let iroh_endpoint = match load_or_create_iroh_secret_key(&cfg.data_dir) {
        Ok(sk) => {
            match iroh::Endpoint::builder(iroh::endpoint::presets::N0)
                .secret_key(sk)
                .alpns(vec![rapc_protocol::QUIC_ALPN.to_vec()])
                .bind()
                .await
            {
                Ok(ep) => Some(ep),
                Err(e) => {
                    tracing::warn!("Built-in Iroh P2P init failed (LAN still active): {e:#}");
                    None
                }
            }
        }
        Err(e) => {
            tracing::warn!("Iroh secret key load failed: {e:#}");
            None
        }
    };
    let iroh_id = iroh_endpoint.as_ref().map(|ep| ep.id().to_string());

    let sec = SecurityState::new(
        cfg.clone(),
        tls_id.fingerprint_hex.clone(),
        iroh_id.clone(),
        local_token,
        devices,
    );
    let power = PowerController::new();

    let _mdns = match MdnsAdvertiser::start(
        &cfg.pc_name,
        cfg.https_port,
        cfg.quic_port,
        &net.lan_ip,
        &net.mac_address,
    ) {
        Ok(m) => Some(m),
        Err(e) => {
            tracing::warn!("mDNS advertising disabled: {e:#}");
            None
        }
    };

    if pair_on_start {
        let tok = sec.open_pairing_window().await;
        let payload = PairingQrPayload {
            v: PROTOCOL_VERSION,
            app: APP_ID.to_string(),
            name: cfg.pc_name.clone(),
            host: net.lan_ip.clone(),
            wan: net.tailscale_ip.clone(),
            iroh: iroh_id.clone(),
            port: cfg.https_port,
            qport: cfg.quic_port,
            mac: net.mac_address.clone(),
            bcast: net.broadcast_ip.clone(),
            fp: tls_id.fingerprint_hex.clone(),
            tok,
        };
        print_pairing_qr(&payload)?;
    }

    let http_handle = axum_server::Handle::new();
    let http_handle_stop = http_handle.clone();
    let shutdown_for_http = Arc::clone(&shutdown_notify);
    tokio::spawn(async move {
        shutdown_for_http.notified().await;
        http_handle_stop.graceful_shutdown(Some(std::time::Duration::from_secs(2)));
    });

    let http_state = HttpAppState {
        sec: Arc::clone(&sec),
        power: Arc::clone(&power),
    };

    let cert_path = tls_id.cert_path.clone();
    let key_path = tls_id.key_path.clone();
    let https_port = cfg.https_port;
    let quic_port = cfg.quic_port;
    let cert_pem = tls_id.cert_pem;
    let key_pem = tls_id.key_pem;

    let http_fut = run_https_server(http_state, &cert_path, &key_path, https_port, http_handle);
    let quic_fut = run_quic_server(
        Arc::clone(&sec),
        Arc::clone(&power),
        cert_pem,
        key_pem,
        quic_port,
        Arc::clone(&shutdown_notify),
    );
    let iroh_fut = async move {
        if let Some(ep) = iroh_endpoint {
            run_iroh_server(sec, power, ep, shutdown_notify).await
        } else {
            shutdown_notify.notified().await;
            Ok(())
        }
    };

    tokio::try_join!(http_fut, quic_fut, iroh_fut)?;
    Ok(())
}

fn find_active_data_dir(override_dir: Option<PathBuf>) -> PathBuf {
    if let Some(d) = override_dir {
        return d;
    }
    let service_dir = AgentConfig::default_data_dir(true);
    if service_dir.join("local_admin.token").exists() {
        return service_dir;
    }
    AgentConfig::default_data_dir(false)
}

fn build_loopback_client() -> Result<reqwest::Client> {
    rapc_protocol::ensure_rustls_provider();
    Ok(reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(std::time::Duration::from_secs(5))
        .build()?)
}

async fn cli_open_pairing(data_dir: Option<PathBuf>, https_port: u16) -> Result<()> {
    let dir = find_active_data_dir(data_dir);
    let tok = std::fs::read_to_string(dir.join("local_admin.token"))
        .with_context(|| format!("No running agent token in {} — start rapc-agent first", dir.display()))?
        .trim()
        .to_string();

    let client = build_loopback_client()?;
    let resp = client
        .post(format!("https://127.0.0.1:{https_port}/api/v1/local/pair/open"))
        .header(HEADER_LOCAL_ADMIN, tok)
        .send()
        .await
        .context("Could not reach local rapc-agent (is it running?)")?;

    if !resp.status().is_success() {
        return Err(anyhow::anyhow!(
            "Failed to open pairing window: HTTP {} {}",
            resp.status(),
            resp.text().await.unwrap_or_default()
        ));
    }

    let payload: PairingQrPayload = resp.json().await?;
    print_pairing_qr(&payload)?;
    Ok(())
}

async fn cli_list_devices(data_dir: Option<PathBuf>, https_port: u16) -> Result<()> {
    let dir = find_active_data_dir(data_dir);
    let tok = std::fs::read_to_string(dir.join("local_admin.token"))
        .ok()
        .map(|s| s.trim().to_string());

    let devices: Vec<PairedDevicePublic> = if let Some(t) = tok {
        let client = build_loopback_client()?;
        match client
            .get(format!("https://127.0.0.1:{https_port}/api/v1/devices"))
            .header(HEADER_LOCAL_ADMIN, t)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r.json().await?,
            _ => DeviceStore::load(&dir)?
                .devices
                .iter()
                .map(|d| d.to_public())
                .collect(),
        }
    } else {
        DeviceStore::load(&dir)?
            .devices
            .iter()
            .map(|d| d.to_public())
            .collect()
    };

    if devices.is_empty() {
        println!("No paired Android devices.");
    } else {
        println!("Paired devices ({}):", devices.len());
        for d in devices {
            println!("  {}  |  {}  |  paired={}", d.device_id, d.device_name, d.paired_at_unix);
        }
    }
    Ok(())
}

async fn cli_revoke_device(
    data_dir: Option<PathBuf>,
    device_id: &str,
    https_port: u16,
) -> Result<()> {
    let dir = find_active_data_dir(data_dir);
    if let Ok(tok) = std::fs::read_to_string(dir.join("local_admin.token")) {
        let client = build_loopback_client()?;
        if let Ok(resp) = client
            .delete(format!(
                "https://127.0.0.1:{https_port}/api/v1/devices/{device_id}"
            ))
            .header(HEADER_LOCAL_ADMIN, tok.trim())
            .send()
            .await
        {
            if resp.status().is_success() {
                println!("Revoked device {device_id} (and terminated any active session).");
                return Ok(());
            }
        }
    }
    let mut store = DeviceStore::load(&dir)?;
    if store.revoke(device_id).is_some() {
        store.save(&dir)?;
        println!("Revoked device {device_id} offline.");
    } else {
        println!("Device {device_id} not found.");
    }
    Ok(())
}

async fn cli_kick_session(data_dir: Option<PathBuf>, https_port: u16) -> Result<()> {
    let dir = find_active_data_dir(data_dir);
    let tok = std::fs::read_to_string(dir.join("local_admin.token"))?
        .trim()
        .to_string();
    let client = build_loopback_client()?;
    let resp = client
        .post(format!("https://127.0.0.1:{https_port}/api/v1/session/kick"))
        .header(HEADER_LOCAL_ADMIN, tok)
        .send()
        .await?;
    println!("Kick response: {}", resp.text().await?);
    Ok(())
}

fn print_pairing_qr(payload: &PairingQrPayload) -> Result<()> {
    let json = serde_json::to_string(payload)?;
    let code = QrCode::new(json.as_bytes())?;
    let rendered = code
        .render::<unicode::Dense1x2>()
        .dark_color(unicode::Dense1x2::Light)
        .light_color(unicode::Dense1x2::Dark)
        .quiet_zone(true)
        .build();

    println!("\n============================================================");
    println!("  RA-PC PAIRING QR CODE (valid for 120 seconds, single-use)");
    println!("  Host: {}  LAN: {}:{}  QUIC: {}", payload.name, payload.host, payload.port, payload.qport);
    if let Some(iroh) = &payload.iroh {
        let short = if iroh.len() > 20 {
            format!("{}...{}", &iroh[..10], &iroh[iroh.len() - 8..])
        } else {
            iroh.clone()
        };
        println!("  Built-In P2P (Anywhere, No VPN Needed): {short}");
    }
    if let Some(wan) = &payload.wan {
        println!("  Optional WAN IP: {wan}");
    }
    println!("  Cert Fingerprint: {}...{}", &payload.fp[..12], &payload.fp[52..]);
    println!("============================================================\n");
    println!("{rendered}\n");
    Ok(())
}
