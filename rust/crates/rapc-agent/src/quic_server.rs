use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use anyhow::Result;
use bytes::Bytes;
use socket2::{Domain, Protocol, Socket, Type};
use rapc_protocol::{
    ActiveSessionInfo, ControlMessage, InputEvent, MAX_CONTROL_FRAME_BYTES, MouseMoveDatagram,
    PROTOCOL_VERSION, PairRequest, PairResponse, RpcCommand, StatusResponse, VideoFrameHeader,
    WorkerIpcCommand, WorkerIpcEvent, build_quic_server_config, generate_random_hex,
    now_unix_millis, now_unix_seconds, read_json_frame, sha256_bytes, verify_timestamp_skew,
    write_json_frame,
};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::sync::Notify;
use uuid::Uuid;

use crate::netinfo::detect_network_summary;
use crate::power::{PowerController, lock_workstation_now, uptime_seconds};
use crate::security::{ActiveSessionSlot, SecurityState};
use crate::worker_supervisor::{WorkerMessage, WorkerSession};

// ---------------------------------------------------------------------------
// Unified Transport Abstraction: Direct QUIC (LAN/WAN) + Iroh P2P QUIC (Anywhere)
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum PeerConn {
    Direct(quinn::Connection),
    Iroh(iroh::endpoint::Connection),
}

enum PeerSend {
    Direct(quinn::SendStream),
    Iroh(iroh::endpoint::SendStream),
}

enum PeerRecv {
    Direct(quinn::RecvStream),
    Iroh(iroh::endpoint::RecvStream),
}

impl PeerSend {
    fn finish(&mut self) {
        match self {
            PeerSend::Direct(s) => {
                let _ = s.finish();
            }
            PeerSend::Iroh(s) => {
                let _ = s.finish();
            }
        }
    }
}

impl AsyncWrite for PeerSend {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            PeerSend::Direct(s) => tokio::io::AsyncWrite::poll_write(Pin::new(s), cx, buf),
            PeerSend::Iroh(s) => tokio::io::AsyncWrite::poll_write(Pin::new(s), cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            PeerSend::Direct(s) => Pin::new(s).poll_flush(cx),
            PeerSend::Iroh(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            PeerSend::Direct(s) => Pin::new(s).poll_shutdown(cx),
            PeerSend::Iroh(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

impl AsyncRead for PeerRecv {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            PeerRecv::Direct(r) => Pin::new(r).poll_read(cx, buf),
            PeerRecv::Iroh(r) => Pin::new(r).poll_read(cx, buf),
        }
    }
}

impl PeerConn {
    fn peer_label(&self) -> String {
        match self {
            PeerConn::Direct(c) => c.remote_address().to_string(),
            PeerConn::Iroh(c) => {
                let id = c.remote_id().to_string();
                format!("iroh:{}..{}", &id[..8.min(id.len())], &id[id.len().saturating_sub(6)..])
            }
        }
    }

    fn rate_limit_key(&self) -> IpAddr {
        match self {
            PeerConn::Direct(c) => c.remote_address().ip(),
            PeerConn::Iroh(c) => {
                let h = sha256_bytes(c.remote_id().as_bytes());
                let mut octets = [0u8; 16];
                octets.copy_from_slice(&h[0..16]);
                IpAddr::V6(Ipv6Addr::from(octets))
            }
        }
    }

    async fn accept_bi(&self) -> Result<(PeerSend, PeerRecv)> {
        match self {
            PeerConn::Direct(c) => {
                let (s, r) = c.accept_bi().await?;
                Ok((PeerSend::Direct(s), PeerRecv::Direct(r)))
            }
            PeerConn::Iroh(c) => {
                let (s, r) = c.accept_bi().await?;
                Ok((PeerSend::Iroh(s), PeerRecv::Iroh(r)))
            }
        }
    }

    async fn accept_uni(&self) -> Result<PeerRecv> {
        match self {
            PeerConn::Direct(c) => Ok(PeerRecv::Direct(c.accept_uni().await?)),
            PeerConn::Iroh(c) => Ok(PeerRecv::Iroh(c.accept_uni().await?)),
        }
    }

    async fn open_uni(&self) -> Result<PeerSend> {
        match self {
            PeerConn::Direct(c) => Ok(PeerSend::Direct(c.open_uni().await?)),
            PeerConn::Iroh(c) => Ok(PeerSend::Iroh(c.open_uni().await?)),
        }
    }

    async fn read_datagram(&self) -> Result<Bytes> {
        match self {
            PeerConn::Direct(c) => Ok(c.read_datagram().await?),
            PeerConn::Iroh(c) => Ok(c.read_datagram().await?),
        }
    }

    fn close(&self, reason: &str) {
        match self {
            PeerConn::Direct(c) => c.close(0u32.into(), reason.as_bytes()),
            PeerConn::Iroh(c) => c.close(0u32.into(), reason.as_bytes()),
        }
    }

    fn stats_snapshot(&self) -> (u64, u64) {
        match self {
            PeerConn::Direct(c) => {
                let rtt = c.rtt().as_millis() as u64;
                let lost = c.stats().path.lost_packets;
                (rtt, lost)
            }
            PeerConn::Iroh(c) => {
                let paths = c.paths();
                let selected = paths.iter().find(|p| p.is_selected());
                let rtt = selected
                    .as_ref()
                    .map(|p| p.rtt().as_millis() as u64)
                    .unwrap_or(50);
                let lost = selected.map(|p| p.stats().lost_packets).unwrap_or(0);
                (rtt, lost)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Direct LAN/WAN QUIC Listener (UDP 51832)
// ---------------------------------------------------------------------------

pub async fn run_quic_server(
    sec: Arc<SecurityState>,
    power: Arc<PowerController>,
    cert_pem: String,
    key_pem: String,
    quic_port: u16,
    shutdown_notify: Arc<Notify>,
) -> Result<()> {
    let server_cfg = build_quic_server_config(&cert_pem, &key_pem)?;
    let bind_addr: SocketAddr = format!("0.0.0.0:{quic_port}").parse()?;

    // Configure 4 MiB OS UDP send/recv buffers so bursty 1080p IDR keyframes never drop in the Windows kernel
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    let _ = sock.set_send_buffer_size(4 * 1024 * 1024);
    let _ = sock.set_recv_buffer_size(4 * 1024 * 1024);
    sock.set_nonblocking(true)?;
    sock.bind(&bind_addr.into())?;
    let std_udp: std::net::UdpSocket = sock.into();

    let runtime = quinn::default_runtime()
        .ok_or_else(|| anyhow::anyhow!("No async runtime available for QUIC"))?;
    let endpoint = quinn::Endpoint::new(
        quinn::EndpointConfig::default(),
        Some(server_cfg),
        std_udp,
        runtime,
    )?;
    tracing::info!("RA-PC Direct QUIC listening on udp://{bind_addr} (4 MiB UDP buffers)");

    loop {
        tokio::select! {
            _ = shutdown_notify.notified() => {
                tracing::info!("Direct QUIC server shutting down");
                endpoint.close(0u32.into(), b"server_shutdown");
                break;
            }
            incoming = endpoint.accept() => {
                let Some(incoming) = incoming else { break; };
                let sec_clone = Arc::clone(&sec);
                let power_clone = Arc::clone(&power);
                tokio::spawn(async move {
                    let ip = incoming.remote_address().ip();
                    if sec_clone.rate_limiter.lock().await.is_banned(ip) {
                        incoming.refuse();
                        return;
                    }
                    match incoming.await {
                        Ok(conn) => {
                            if let Err(e) = handle_peer_connection(sec_clone, power_clone, PeerConn::Direct(conn)).await {
                                tracing::warn!("Direct QUIC connection ended: {e:#}");
                            }
                        }
                        Err(e) => tracing::debug!("Direct QUIC handshake error: {e}"),
                    }
                });
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Built-In Pure-Rust Iroh P2P Listener (Free, Zero Open Ports, Anywhere 4G/5G)
// ---------------------------------------------------------------------------

pub async fn run_iroh_server(
    sec: Arc<SecurityState>,
    power: Arc<PowerController>,
    endpoint: iroh::Endpoint,
    shutdown_notify: Arc<Notify>,
) -> Result<()> {
    tracing::info!(
        "RA-PC Built-In Iroh P2P listening (EndpointId={}, zero open ports, Post-Quantum TLS 1.3)",
        endpoint.id()
    );

    loop {
        tokio::select! {
            _ = shutdown_notify.notified() => {
                tracing::info!("Iroh P2P endpoint shutting down");
                endpoint.close().await;
                break;
            }
            incoming_opt = endpoint.accept() => {
                let Some(incoming) = incoming_opt else { break; };
                let sec_clone = Arc::clone(&sec);
                let power_clone = Arc::clone(&power);
                tokio::spawn(async move {
                    match incoming.await {
                        Ok(conn) => {
                            let peer = PeerConn::Iroh(conn);
                            if sec_clone.rate_limiter.lock().await.is_banned(peer.rate_limit_key()) {
                                peer.close("rate_limited");
                                return;
                            }
                            if let Err(e) = handle_peer_connection(sec_clone, power_clone, peer).await {
                                tracing::warn!("Iroh P2P connection ended: {e:#}");
                            }
                        }
                        Err(e) => tracing::debug!("Iroh incoming accept error: {e:#}"),
                    }
                });
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Unified Connection Handler (Handles Both Remote Desktop AND Authenticated RPC)
// ---------------------------------------------------------------------------

async fn handle_peer_connection(
    sec: Arc<SecurityState>,
    power: Arc<PowerController>,
    conn: PeerConn,
) -> Result<()> {
    let peer_str = conn.peer_label();
    let peer_ip = conn.rate_limit_key();
    tracing::info!("Authenticated QUIC transport opened from {peer_str}");

    let (mut ctrl_send, mut ctrl_recv) =
        tokio::time::timeout(Duration::from_secs(10), conn.accept_bi()).await??;

    let first_msg: ControlMessage = tokio::time::timeout(
        Duration::from_secs(10),
        read_json_frame(&mut ctrl_recv, MAX_CONTROL_FRAME_BYTES),
    )
    .await??;

    match first_msg {
        ControlMessage::PairP2pRequest {
            protocol_version,
            request,
        } => {
            handle_p2p_pairing(
                sec,
                conn,
                &mut ctrl_send,
                peer_ip,
                &peer_str,
                protocol_version,
                request,
            )
            .await
        }
        ControlMessage::RpcRequest {
            protocol_version,
            device_id,
            client_nonce_hex,
            timestamp_unix,
            rpc,
        } => {
            handle_authenticated_rpc(
                sec,
                power,
                conn,
                &mut ctrl_send,
                &mut ctrl_recv,
                peer_ip,
                &peer_str,
                protocol_version,
                device_id,
                client_nonce_hex,
                timestamp_unix,
                rpc,
            )
            .await
        }
        ControlMessage::ClientHello {
            protocol_version,
            device_id,
            client_nonce_hex,
            timestamp_unix,
            max_width,
            max_height,
            target_fps,
            bitrate_kbps,
            view_only,
            ..
        } => {
            handle_remote_desktop_session(
                sec,
                conn,
                ctrl_send,
                ctrl_recv,
                peer_ip,
                peer_str,
                protocol_version,
                device_id,
                client_nonce_hex,
                timestamp_unix,
                max_width,
                max_height,
                target_fps,
                bitrate_kbps,
                view_only,
            )
            .await
        }
        _ => {
            send_error(
                &mut ctrl_send,
                "bad_handshake",
                "Expected ClientHello, RpcRequest, or PairP2pRequest",
            )
            .await;
            Ok(())
        }
    }
}

async fn handle_p2p_pairing(
    sec: Arc<SecurityState>,
    conn: PeerConn,
    ctrl_send: &mut PeerSend,
    peer_ip: IpAddr,
    peer_str: &str,
    protocol_version: u32,
    req: PairRequest,
) -> Result<()> {
    if protocol_version != PROTOCOL_VERSION {
        send_error(ctrl_send, "version_mismatch", "Unsupported protocol version").await;
        return Ok(());
    }
    if sec.rate_limiter.lock().await.is_banned(peer_ip) {
        send_error(ctrl_send, "rate_limited", "Peer temporarily locked out").await;
        return Ok(());
    }
    if !sec.consume_pairing_token(&req.pairing_token).await {
        sec.record_auth_fail(peer_ip, None, "Invalid or expired P2P pairing token")
            .await;
        send_error(
            ctrl_send,
            "pair_rejected",
            "Pairing window closed or token invalid — run `rapc-agent pair` again",
        )
        .await;
        return Ok(());
    }

    let rec = match sec
        .register_device(req.device_name, req.public_key_spki_b64, peer_str)
        .await
    {
        Ok(r) => r,
        Err(e) => {
            send_error(ctrl_send, "bad_key", &e.to_string()).await;
            return Ok(());
        }
    };

    let net = detect_network_summary();
    let resp = PairResponse {
        device_id: rec.device_id,
        pc_name: sec.config.pc_name.clone(),
        mac: net.mac_address,
        broadcast: net.broadcast_ip,
        wan_host: net.tailscale_ip,
        iroh_id: sec.iroh_endpoint_id.clone(),
        quic_port: sec.config.quic_port,
        capabilities: PowerController::capabilities(sec.config.dry_run),
    };

    write_json_frame(
        ctrl_send,
        &ControlMessage::PairP2pResponse { response: resp },
        MAX_CONTROL_FRAME_BYTES,
    )
    .await?;
    ctrl_send.finish();
    tokio::time::sleep(Duration::from_millis(120)).await;
    conn.close("pair_done");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn handle_authenticated_rpc(
    sec: Arc<SecurityState>,
    power: Arc<PowerController>,
    conn: PeerConn,
    ctrl_send: &mut PeerSend,
    ctrl_recv: &mut PeerRecv,
    peer_ip: IpAddr,
    peer_str: &str,
    protocol_version: u32,
    device_id: String,
    client_nonce_hex: String,
    timestamp_unix: i64,
    rpc: RpcCommand,
) -> Result<()> {
    if protocol_version != PROTOCOL_VERSION {
        send_error(ctrl_send, "version_mismatch", "Unsupported protocol version").await;
        return Ok(());
    }
    if verify_timestamp_skew(timestamp_unix, now_unix_seconds()).is_err() {
        sec.record_auth_fail(peer_ip, Some(&device_id), "RPC timestamp skew")
            .await;
        send_error(ctrl_send, "clock_skew", "Clock outside ±30s window").await;
        return Ok(());
    }
    if client_nonce_hex.len() < 16 || client_nonce_hex.len() > 128 {
        send_error(ctrl_send, "bad_nonce", "Invalid client nonce").await;
        return Ok(());
    }
    {
        let store = sec.devices.lock().await;
        if store.find(&device_id).is_none() {
            drop(store);
            sec.record_auth_fail(peer_ip, Some(&device_id), "Unknown RPC device_id")
                .await;
            send_error(ctrl_send, "unauthorized", "Unknown or revoked device").await;
            return Ok(());
        }
    }

    let rpc_tag = match &rpc {
        RpcCommand::Status => "status".to_string(),
        RpcCommand::Kick => "kick".to_string(),
        RpcCommand::Power(p) => format!("power:{}:{}", p.action.as_str(), p.delay_seconds),
    };

    let server_nonce_hex = generate_random_hex(32);
    let server_ts = now_unix_seconds();

    write_json_frame(
        ctrl_send,
        &ControlMessage::RpcChallenge {
            server_nonce_hex: server_nonce_hex.clone(),
            server_timestamp_unix: server_ts,
        },
        MAX_CONTROL_FRAME_BYTES,
    )
    .await?;

    let auth_msg: ControlMessage = tokio::time::timeout(
        Duration::from_secs(15),
        read_json_frame(ctrl_recv, MAX_CONTROL_FRAME_BYTES),
    )
    .await??;

    let sig_b64 = match auth_msg {
        ControlMessage::RpcAuth { signature_der_b64 } => signature_der_b64,
        _ => {
            send_error(ctrl_send, "bad_handshake", "Expected RpcAuth").await;
            return Ok(());
        }
    };

    let dev = match sec
        .verify_rpc_challenge(
            peer_ip,
            &device_id,
            &server_nonce_hex,
            &client_nonce_hex,
            server_ts,
            &rpc_tag,
            &sig_b64,
        )
        .await
    {
        Ok(d) => d,
        Err(reason) => {
            send_error(ctrl_send, "auth_failed", &reason).await;
            return Ok(());
        }
    };

    let response = match rpc {
        RpcCommand::Status => ControlMessage::RpcStatusResponse {
            status: StatusResponse {
                pc_name: sec.config.pc_name.clone(),
                uptime_seconds: uptime_seconds(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                quic_port: sec.config.quic_port,
                dry_run: sec.config.dry_run,
                capabilities: PowerController::capabilities(sec.config.dry_run),
                pending_action: power.pending_info().await,
                active_session: sec.active_session_info().await,
            },
        },
        RpcCommand::Power(req) => {
            sec.audit.log(
                "power_action",
                Some(&dev.device_id),
                Some(peer_str),
                &format!("p2p-rpc action={} delay={}s", req.action.as_str(), req.delay_seconds),
            );
            let resp = power
                .execute(req.action, req.delay_seconds, sec.config.dry_run)
                .await?;
            ControlMessage::RpcPowerResponse { power: resp }
        }
        RpcCommand::Kick => {
            let kicked = sec
                .kick_active_session("Kicked via P2P RPC", &dev.device_id)
                .await;
            ControlMessage::RpcKickResponse { kicked }
        }
    };

    write_json_frame(ctrl_send, &response, MAX_CONTROL_FRAME_BYTES).await?;
    ctrl_send.finish();
    tokio::time::sleep(Duration::from_millis(100)).await;
    conn.close("rpc_done");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn handle_remote_desktop_session(
    sec: Arc<SecurityState>,
    conn: PeerConn,
    mut ctrl_send: PeerSend,
    mut ctrl_recv: PeerRecv,
    peer_ip: IpAddr,
    peer_str: String,
    protocol_version: u32,
    device_id: String,
    client_nonce_hex: String,
    client_ts: i64,
    max_width: u16,
    max_height: u16,
    target_fps: u8,
    bitrate_kbps: u32,
    initial_view_only: bool,
) -> Result<()> {
    if protocol_version != PROTOCOL_VERSION {
        send_error(&mut ctrl_send, "version_mismatch", "Unsupported protocol version").await;
        return Ok(());
    }
    let max_width = max_width.clamp(320, 3840);
    let max_height = max_height.clamp(240, 2160);
    let target_fps = target_fps.clamp(5, 120);
    let bitrate_kbps = bitrate_kbps.clamp(300, 50_000);

    if verify_timestamp_skew(client_ts, now_unix_seconds()).is_err() {
        sec.record_auth_fail(peer_ip, Some(&device_id), "QUIC hello timestamp skew")
            .await;
        send_error(&mut ctrl_send, "clock_skew", "Device clock outside ±30s window").await;
        return Ok(());
    }
    if client_nonce_hex.len() < 16 || client_nonce_hex.len() > 128 {
        sec.record_auth_fail(peer_ip, Some(&device_id), "Invalid QUIC client nonce")
            .await;
        send_error(&mut ctrl_send, "bad_nonce", "Invalid client nonce").await;
        return Ok(());
    }

    {
        let store = sec.devices.lock().await;
        if store.find(&device_id).is_none() {
            drop(store);
            sec.record_auth_fail(peer_ip, Some(&device_id), "Unknown QUIC device_id")
                .await;
            send_error(&mut ctrl_send, "unauthorized", "Unknown or revoked device").await;
            return Ok(());
        }
    }
    if sec.active_session.lock().await.is_some() {
        send_error(
            &mut ctrl_send,
            "session_busy",
            "Another remote session is already active on this PC",
        )
        .await;
        return Ok(());
    }

    // Send ServerChallenge
    let session_id = Uuid::new_v4().to_string();
    let server_nonce_hex = generate_random_hex(32);
    let server_ts = now_unix_seconds();

    write_json_frame(
        &mut ctrl_send,
        &ControlMessage::ServerChallenge {
            session_id: session_id.clone(),
            server_nonce_hex: server_nonce_hex.clone(),
            server_timestamp_unix: server_ts,
            pc_name: sec.config.pc_name.clone(),
            displays: Vec::new(),
            active_display: 0,
        },
        MAX_CONTROL_FRAME_BYTES,
    )
    .await?;

    let auth_msg: ControlMessage = tokio::time::timeout(
        Duration::from_secs(20),
        read_json_frame(&mut ctrl_recv, MAX_CONTROL_FRAME_BYTES),
    )
    .await??;

    let sig_b64 = match auth_msg {
        ControlMessage::ClientAuth { signature_der_b64 } => signature_der_b64,
        _ => {
            send_error(&mut ctrl_send, "bad_handshake", "Expected ClientAuth").await;
            return Ok(());
        }
    };

    let device = match sec
        .verify_session_challenge(
            peer_ip,
            &device_id,
            &session_id,
            &server_nonce_hex,
            &client_nonce_hex,
            server_ts,
            &sig_b64,
        )
        .await
    {
        Ok(d) => d,
        Err(reason) => {
            send_error(&mut ctrl_send, "auth_failed", &reason).await;
            return Ok(());
        }
    };

    let kill_notify = Arc::new(Notify::new());
    {
        let mut slot = sec.active_session.lock().await;
        if slot.is_some() {
            send_error(&mut ctrl_send, "session_busy", "Another session just connected").await;
            return Ok(());
        }
        *slot = Some(ActiveSessionSlot {
            info: ActiveSessionInfo {
                session_id: session_id.clone(),
                device_id: device.device_id.clone(),
                device_name: device.device_name.clone(),
                peer_addr: peer_str.clone(),
                started_at_unix: now_unix_seconds(),
                view_only: initial_view_only,
            },
            kill_notify: Arc::clone(&kill_notify),
        });
    }

    sec.audit.log(
        "session_started",
        Some(&device.device_id),
        Some(&peer_str),
        &format!(
            "Remote session {} started for '{}' (view_only={})",
            session_id, device.device_name, initial_view_only
        ),
    );
    tracing::info!(
        "Authenticated remote session {} for '{}' via {} (Ctrl+Alt+Pause to kill locally)",
        session_id,
        device.device_name,
        peer_str
    );

    let mut worker = match WorkerSession::spawn(sec.config.running_as_service).await {
        Ok(w) => w,
        Err(e) => {
            clear_session_slot(&sec, &session_id).await;
            send_error(&mut ctrl_send, "worker_failed", &format!("{e:#}")).await;
            return Err(e);
        }
    };

    worker
        .send(WorkerIpcCommand::StartCapture {
            display_index: 0,
            max_width,
            max_height,
            target_fps,
            bitrate_kbps,
            dry_run: sec.config.dry_run,
        })
        .await?;

    let (displays, active_display, encoder_name, width, height) = loop {
        match tokio::time::timeout(Duration::from_secs(10), worker.msg_rx.recv()).await {
            Ok(Some(WorkerMessage::Event(WorkerIpcEvent::Ready {
                displays,
                active_display,
                encoder_name,
                width,
                height,
            }))) => break (displays, active_display, encoder_name, width, height),
            Ok(Some(WorkerMessage::Event(WorkerIpcEvent::Error { message }))) => {
                worker.shutdown().await;
                clear_session_slot(&sec, &session_id).await;
                send_error(&mut ctrl_send, "encoder_error", &message).await;
                return Ok(());
            }
            Ok(Some(_)) => continue,
            _ => {
                worker.shutdown().await;
                clear_session_slot(&sec, &session_id).await;
                send_error(&mut ctrl_send, "worker_timeout", "Capture worker timed out").await;
                return Ok(());
            }
        }
    };

    write_json_frame(
        &mut ctrl_send,
        &ControlMessage::ServerAuthOk {
            session_id: session_id.clone(),
            width,
            height,
            fps: target_fps,
            bitrate_kbps,
            encoder_name,
            displays,
            active_display,
        },
        MAX_CONTROL_FRAME_BYTES,
    )
    .await?;

    let view_only = Arc::new(AtomicBool::new(initial_view_only));
    let ever_had_control = Arc::new(AtomicBool::new(!initial_view_only));
    let last_activity_secs = Arc::new(AtomicU64::new(now_unix_seconds().max(0) as u64));
    let session_done = Arc::new(Notify::new());
    let (ctrl_out_tx, mut ctrl_out_rx) = tokio::sync::mpsc::channel::<ControlMessage>(32);

    let ctrl_writer = tokio::spawn(async move {
        while let Some(msg) = ctrl_out_rx.recv().await {
            if write_json_frame(&mut ctrl_send, &msg, MAX_CONTROL_FRAME_BYTES)
                .await
                .is_err()
            {
                break;
            }
        }
    });

    let conn_in = conn.clone();
    let view_only_in = Arc::clone(&view_only);
    let last_act_in = Arc::clone(&last_activity_secs);
    let done_in = Arc::clone(&session_done);
    let (input_tx, mut input_rx) = tokio::sync::mpsc::channel::<InputEvent>(256);

    let input_stream_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = done_in.notified() => break,
                res = conn_in.accept_uni() => {
                    let Ok(mut stream) = res else { break; };
                    let vo = Arc::clone(&view_only_in);
                    let la = Arc::clone(&last_act_in);
                    let tx = input_tx.clone();
                    tokio::spawn(async move {
                        while let Ok(ev) = read_json_frame::<_, InputEvent>(&mut stream, MAX_CONTROL_FRAME_BYTES).await {
                            la.store(now_unix_seconds().max(0) as u64, Ordering::Relaxed);
                            if vo.load(Ordering::Relaxed) && !matches!(ev, InputEvent::ReleaseAll) {
                                continue;
                            }
                            if tx.send(ev).await.is_err() {
                                break;
                            }
                        }
                    });
                }
            }
        }
    });

    let conn_dg = conn.clone();
    let view_only_dg = Arc::clone(&view_only);
    let last_act_dg = Arc::clone(&last_activity_secs);
    let done_dg = Arc::clone(&session_done);
    let (dg_tx, mut dg_rx) = tokio::sync::mpsc::channel::<InputEvent>(128);

    let datagram_task = tokio::spawn(async move {
        let mut last_seq: Option<u32> = None;
        loop {
            tokio::select! {
                _ = done_dg.notified() => break,
                res = conn_dg.read_datagram() => {
                    let Ok(bytes) = res else { break; };
                    if view_only_dg.load(Ordering::Relaxed) {
                        continue;
                    }
                    if let Some(dg) = MouseMoveDatagram::decode(&bytes) {
                        if let Some(prev) = last_seq {
                            let diff = dg.seq.wrapping_sub(prev);
                            if diff == 0 || diff > 0x8000_0000 {
                                continue;
                            }
                        }
                        last_seq = Some(dg.seq);
                        last_act_dg.store(now_unix_seconds().max(0) as u64, Ordering::Relaxed);
                        let ev = if dg.relative {
                            InputEvent::MouseMoveRel { dx: dg.x, dy: dg.y }
                        } else {
                            InputEvent::MouseMoveAbs { nx: dg.x, ny: dg.y }
                        };
                        let _ = dg_tx.try_send(ev);
                    }
                }
            }
        }
    });

    let mut abr_tick = tokio::time::interval(Duration::from_secs(1));
    let mut ceiling_bitrate = bitrate_kbps;
    let mut current_bitrate = bitrate_kbps;
    let mut target_w = max_width;
    let mut target_h = max_height;
    let mut ceiling_fps = target_fps;
    let mut cur_fps = target_fps;
    let mut prev_lost_packets = 0u64;
    let mut clean_ticks = 0u32;
    let in_flight_video = Arc::new(AtomicU32::new(0));
    let mut drop_until_keyframe = false;
    let mut last_keyframe_req = Instant::now() - Duration::from_secs(5);
    let mut disconnect_reason = "client_disconnected".to_string();

    loop {
        tokio::select! {
            _ = kill_notify.notified() => {
                disconnect_reason = "killed_by_host".to_string();
                let _ = ctrl_out_tx.try_send(ControlMessage::Disconnect { reason: disconnect_reason.clone() });
                break;
            }
            Some(ev) = input_rx.recv() => {
                let _ = worker.send(WorkerIpcCommand::Input { event: ev }).await;
            }
            Some(ev) = dg_rx.recv() => {
                worker.try_send(WorkerIpcCommand::Input { event: ev });
            }
            ctrl_res = read_json_frame::<_, ControlMessage>(&mut ctrl_recv, MAX_CONTROL_FRAME_BYTES) => {
                let Ok(msg) = ctrl_res else { break; };
                last_activity_secs.store(now_unix_seconds().max(0) as u64, Ordering::Relaxed);
                match msg {
                    ControlMessage::RequestKeyframe => {
                        if last_keyframe_req.elapsed() >= Duration::from_millis(400) {
                            last_keyframe_req = Instant::now();
                            let _ = worker.send(WorkerIpcCommand::RequestKeyframe).await;
                        }
                    }
                    ControlMessage::SetQuality { max_width, max_height, target_fps, bitrate_kbps } => {
                        target_w = max_width.clamp(320, 3840);
                        target_h = max_height.clamp(240, 2160);
                        ceiling_fps = target_fps.clamp(5, 120);
                        cur_fps = ceiling_fps;
                        ceiling_bitrate = bitrate_kbps.clamp(300, 50_000);
                        current_bitrate = ceiling_bitrate;
                        clean_ticks = 0;
                        let _ = worker.send(WorkerIpcCommand::UpdateQuality {
                            max_width: target_w,
                            max_height: target_h,
                            target_fps: cur_fps,
                            bitrate_kbps: current_bitrate,
                        }).await;
                    }
                    ControlMessage::SelectDisplay { display_index } => {
                        let _ = worker.send(WorkerIpcCommand::SelectDisplay { display_index }).await;
                    }
                    ControlMessage::SetViewOnly { view_only: vo } => {
                        view_only.store(vo, Ordering::Relaxed);
                        if !vo {
                            ever_had_control.store(true, Ordering::Relaxed);
                        } else {
                            let _ = worker.send(WorkerIpcCommand::Input { event: InputEvent::ReleaseAll }).await;
                        }
                        if let Some(slot) = sec.active_session.lock().await.as_mut() {
                            slot.info.view_only = vo;
                        }
                    }
                    ControlMessage::ClipboardSet { text } => {
                        if sec.config.allow_clipboard && !view_only.load(Ordering::Relaxed) {
                            let _ = worker.send(WorkerIpcCommand::SetClipboard { text }).await;
                        }
                    }
                    ControlMessage::ClipboardGet => {
                        if sec.config.allow_clipboard {
                            let _ = worker.send(WorkerIpcCommand::GetClipboard).await;
                        }
                    }
                    ControlMessage::Ping { client_time_ms } => {
                        let _ = ctrl_out_tx.try_send(ControlMessage::Pong {
                            client_time_ms,
                            server_time_ms: now_unix_millis(),
                        });
                    }
                    ControlMessage::Disconnect { reason } => {
                        disconnect_reason = reason;
                        break;
                    }
                    _ => {}
                }
            }
            worker_msg = worker.msg_rx.recv() => {
                match worker_msg {
                    Some(WorkerMessage::VideoFrame { header, nal_bytes }) => {
                        if header.is_keyframe() {
                            drop_until_keyframe = false;
                            send_video_frame_peer(&conn, header, nal_bytes, &in_flight_video);
                        } else if drop_until_keyframe {
                            // Wait for the requested clean IDR keyframe so the decoder never sees a broken P-frame chain
                        } else if in_flight_video.load(Ordering::Relaxed) >= 6 {
                            drop_until_keyframe = true;
                            if last_keyframe_req.elapsed() >= Duration::from_millis(300) {
                                last_keyframe_req = Instant::now();
                                let _ = worker.try_send(WorkerIpcCommand::RequestKeyframe);
                            }
                        } else {
                            send_video_frame_peer(&conn, header, nal_bytes, &in_flight_video);
                        }
                    }
                    Some(WorkerMessage::Event(WorkerIpcEvent::ConfigChanged {
                        active_display,
                        encoder_name,
                        width,
                        height,
                        ..
                    })) => {
                        let _ = ctrl_out_tx.try_send(ControlMessage::StreamConfigChanged {
                            width,
                            height,
                            fps: cur_fps,
                            bitrate_kbps: current_bitrate,
                            active_display,
                            encoder_name,
                        });
                    }
                    Some(WorkerMessage::Event(WorkerIpcEvent::ClipboardData { text })) => {
                        let _ = ctrl_out_tx.try_send(ControlMessage::ClipboardData { text });
                    }
                    Some(WorkerMessage::Event(WorkerIpcEvent::PanicKillTriggered)) => {
                        disconnect_reason = "local_panic_hotkey".to_string();
                        sec.audit.log(
                            "panic_kill",
                            Some(&device.device_id),
                            Some(&peer_str),
                            "User triggered Ctrl+Alt+Pause panic kill switch on host PC",
                        );
                        let _ = ctrl_out_tx.try_send(ControlMessage::Disconnect {
                            reason: disconnect_reason.clone(),
                        });
                        break;
                    }
                    Some(WorkerMessage::Event(WorkerIpcEvent::Error { message })) => {
                        let _ = ctrl_out_tx.try_send(ControlMessage::Error {
                            code: "worker_error".into(),
                            message,
                        });
                    }
                    Some(WorkerMessage::Event(WorkerIpcEvent::Ready { .. })) => {}
                    None => {
                        disconnect_reason = "worker_exited".to_string();
                        break;
                    }
                }
            }
            _ = abr_tick.tick() => {
                let idle_limit = sec.config.idle_timeout_secs;
                if idle_limit > 0 {
                    let now_s = now_unix_seconds().max(0) as u64;
                    let last = last_activity_secs.load(Ordering::Relaxed);
                    if now_s.saturating_sub(last) >= idle_limit {
                        disconnect_reason = "idle_timeout".to_string();
                        let _ = ctrl_out_tx.try_send(ControlMessage::Disconnect {
                            reason: disconnect_reason.clone(),
                        });
                        break;
                    }
                }
                // Bidirectional AIMD Adaptive Bitrate (steps down fast on loss/RTT spikes, recovers smoothly)
                let (rtt_ms, total_lost) = conn.stats_snapshot();
                let lost_delta = total_lost.saturating_sub(prev_lost_packets);
                prev_lost_packets = total_lost;

                if rtt_ms > 150 || lost_delta >= 4 {
                    clean_ticks = 0;
                    let next_br = ((current_bitrate as f32) * 0.75).max(1000.0) as u32;
                    let next_fps = if rtt_ms > 200 {
                        cur_fps.min(30)
                    } else {
                        cur_fps.min(45)
                    };
                    if next_br != current_bitrate || next_fps != cur_fps {
                        current_bitrate = next_br;
                        cur_fps = next_fps;
                        let _ = worker.send(WorkerIpcCommand::UpdateQuality {
                            max_width: target_w,
                            max_height: target_h,
                            target_fps: cur_fps,
                            bitrate_kbps: current_bitrate,
                        }).await;
                    }
                } else if rtt_ms < 85 && lost_delta == 0 {
                    clean_ticks = clean_ticks.saturating_add(1);
                    if clean_ticks >= 4 && (current_bitrate < ceiling_bitrate || cur_fps < ceiling_fps) {
                        clean_ticks = 0;
                        current_bitrate = ((current_bitrate as f32) * 1.18)
                            .round()
                            .min(ceiling_bitrate as f32) as u32;
                        cur_fps = ceiling_fps;
                        let _ = worker.send(WorkerIpcCommand::UpdateQuality {
                            max_width: target_w,
                            max_height: target_h,
                            target_fps: cur_fps,
                            bitrate_kbps: current_bitrate,
                        }).await;
                    }
                } else {
                    clean_ticks = 0;
                }
            }
        }
    }

    session_done.notify_waiters();
    input_stream_task.abort();
    datagram_task.abort();
    drop(ctrl_out_tx);
    let _ = tokio::time::timeout(Duration::from_millis(300), ctrl_writer).await;

    let _ = worker
        .send(WorkerIpcCommand::Input {
            event: InputEvent::ReleaseAll,
        })
        .await;
    worker.shutdown().await;
    conn.close(&disconnect_reason);
    clear_session_slot(&sec, &session_id).await;

    sec.audit.log(
        "session_ended",
        Some(&device.device_id),
        Some(&peer_str),
        &format!("Session {} ended ({})", session_id, disconnect_reason),
    );
    tracing::info!(
        "Remote session {} ended for '{}' ({})",
        session_id,
        device.device_name,
        disconnect_reason
    );

    if sec.config.auto_lock_on_disconnect
        && !sec.config.dry_run
        && ever_had_control.load(Ordering::Relaxed)
    {
        if let Err(e) = lock_workstation_now() {
            tracing::warn!("Auto-lock on disconnect failed: {e:#}");
        } else {
            sec.audit.log(
                "auto_lock",
                Some(&device.device_id),
                Some(&peer_str),
                "Automatically locked Windows workstation on remote disconnect",
            );
        }
    }

    Ok(())
}

fn send_video_frame_peer(
    conn: &PeerConn,
    header: VideoFrameHeader,
    nal_bytes: Vec<u8>,
    in_flight: &Arc<AtomicU32>,
) {
    in_flight.fetch_add(1, Ordering::Relaxed);
    let conn = conn.clone();
    let counter = Arc::clone(in_flight);
    tokio::spawn(async move {
        if let Ok(mut send) = conn.open_uni().await {
            let hdr_bytes = header.encode();
            if send.write_all(&hdr_bytes).await.is_ok() && send.write_all(&nal_bytes).await.is_ok()
            {
                send.finish();
            }
        }
        counter.fetch_sub(1, Ordering::Relaxed);
    });
}

async fn send_error(send: &mut PeerSend, code: &str, message: &str) {
    let _ = write_json_frame(
        send,
        &ControlMessage::Error {
            code: code.to_string(),
            message: message.to_string(),
        },
        MAX_CONTROL_FRAME_BYTES,
    )
    .await;
}

async fn clear_session_slot(sec: &SecurityState, session_id: &str) {
    let mut slot = sec.active_session.lock().await;
    if slot
        .as_ref()
        .map(|s| s.info.session_id == session_id)
        .unwrap_or(false)
    {
        *slot = None;
    }
}
