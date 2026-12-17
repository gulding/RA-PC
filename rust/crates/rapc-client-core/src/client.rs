use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::pin::Pin;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicU32, AtomicU64, Ordering},
};
use std::task::{Context as TaskContext, Poll};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use bytes::Bytes;
use rapc_protocol::{
    ControlMessage, InputEvent, MAX_CONTROL_FRAME_BYTES, MAX_VIDEO_FRAME_BYTES, MouseButton,
    MouseMoveDatagram, PROTOCOL_VERSION, PairRequest, PairResponse, QUIC_ALPN, RpcCommand,
    VideoCodec, VideoFrameHeader, build_pinned_quic_client_config, build_rpc_challenge_payload,
    build_session_challenge_payload, generate_random_hex, now_unix_millis, now_unix_seconds,
    read_json_frame, write_json_frame,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::sync::{Notify, OnceCell, mpsc};

static GLOBAL_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static SHARED_IROH_EP: OnceCell<iroh::Endpoint> = OnceCell::const_new();

pub fn shared_runtime() -> &'static tokio::runtime::Runtime {
    GLOBAL_RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .enable_all()
            .build()
            .expect("Failed to create RA-PC Tokio runtime")
    })
}

async fn shared_iroh_endpoint() -> Result<iroh::Endpoint> {
    let ep = SHARED_IROH_EP
        .get_or_try_init(|| async {
            iroh::Endpoint::builder(iroh::endpoint::presets::N0)
                .bind()
                .await
                .map_err(|e| anyhow::anyhow!("Iroh P2P client init failed: {e}"))
        })
        .await?;
    Ok(ep.clone())
}

// ---------------------------------------------------------------------------
// Unified Client Transport (Direct Pinned QUIC + Built-In Iroh P2P QUIC)
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum ClientConn {
    Direct(quinn::Connection, String),
    Iroh(iroh::endpoint::Connection),
}

enum ClientSend {
    Direct(quinn::SendStream),
    Iroh(iroh::endpoint::SendStream),
}

enum ClientRecv {
    Direct(quinn::RecvStream),
    Iroh(iroh::endpoint::RecvStream),
}

impl AsyncWrite for ClientSend {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            ClientSend::Direct(s) => tokio::io::AsyncWrite::poll_write(Pin::new(s), cx, buf),
            ClientSend::Iroh(s) => tokio::io::AsyncWrite::poll_write(Pin::new(s), cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            ClientSend::Direct(s) => Pin::new(s).poll_flush(cx),
            ClientSend::Iroh(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            ClientSend::Direct(s) => Pin::new(s).poll_shutdown(cx),
            ClientSend::Iroh(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

impl AsyncRead for ClientRecv {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            ClientRecv::Direct(r) => Pin::new(r).poll_read(cx, buf),
            ClientRecv::Iroh(r) => Pin::new(r).poll_read(cx, buf),
        }
    }
}

impl ClientConn {
    async fn open_bi(&self) -> Result<(ClientSend, ClientRecv)> {
        match self {
            ClientConn::Direct(c, _) => {
                let (s, r) = c.open_bi().await?;
                Ok((ClientSend::Direct(s), ClientRecv::Direct(r)))
            }
            ClientConn::Iroh(c) => {
                let (s, r) = c.open_bi().await?;
                Ok((ClientSend::Iroh(s), ClientRecv::Iroh(r)))
            }
        }
    }

    async fn open_uni(&self) -> Result<ClientSend> {
        match self {
            ClientConn::Direct(c, _) => Ok(ClientSend::Direct(c.open_uni().await?)),
            ClientConn::Iroh(c) => Ok(ClientSend::Iroh(c.open_uni().await?)),
        }
    }

    async fn accept_uni(&self) -> Result<ClientRecv> {
        match self {
            ClientConn::Direct(c, _) => Ok(ClientRecv::Direct(c.accept_uni().await?)),
            ClientConn::Iroh(c) => Ok(ClientRecv::Iroh(c.accept_uni().await?)),
        }
    }

    fn send_datagram(&self, data: Bytes) {
        match self {
            ClientConn::Direct(c, _) => {
                let _ = c.send_datagram(data);
            }
            ClientConn::Iroh(c) => {
                let _ = c.send_datagram(data);
            }
        }
    }

    fn live_route_and_rtt(&self) -> (String, u32) {
        match self {
            ClientConn::Direct(c, label) => (label.clone(), c.rtt().as_millis() as u32),
            ClientConn::Iroh(c) => {
                let paths = c.paths();
                let selected = paths.iter().find(|p| p.is_selected());
                let label = match selected {
                    Some(ref p) if p.is_ip() => "P2P Direct".to_string(),
                    Some(ref p) if p.is_relay() => "P2P Relay (E2E)".to_string(),
                    _ => "P2P Anywhere".to_string(),
                };
                let rtt = selected.map(|p| p.rtt().as_millis() as u32).unwrap_or(0);
                (label, rtt)
            }
        }
    }

    fn close(&self, reason: &str) {
        match self {
            ClientConn::Direct(c, _) => c.close(0u32.into(), reason.as_bytes()),
            ClientConn::Iroh(c) => c.close(0u32.into(), reason.as_bytes()),
        }
    }
}

// ---------------------------------------------------------------------------
// Public Session API
// ---------------------------------------------------------------------------

pub trait SessionCallbacks: Send + Sync + 'static {
    fn sign_challenge(&self, canonical_payload: &[u8]) -> Option<String>;

    #[allow(clippy::too_many_arguments)]
    fn on_connected(
        &self,
        route: &str,
        session_id: &str,
        width: u16,
        height: u16,
        fps: u8,
        bitrate_kbps: u32,
        encoder_name: &str,
        displays_json: &str,
        active_display: u32,
    );

    fn on_video_frame(
        &self,
        frame_id: u64,
        pts_us: u64,
        width: u16,
        height: u16,
        is_keyframe: bool,
        nal_bytes: &[u8],
    );

    fn on_stream_config(
        &self,
        width: u16,
        height: u16,
        fps: u8,
        bitrate_kbps: u32,
        active_display: u32,
        encoder_name: &str,
    );

    fn on_clipboard(&self, text: &str);
    fn on_stats(&self, route: &str, rtt_ms: u32, fps: u32, kbps: u32);
    fn on_disconnected(&self, reason: &str);
}

#[derive(Debug, Clone)]
pub struct ConnectParams {
    pub lan_host: Option<String>,
    pub wan_host: Option<String>,
    pub iroh_id: Option<String>,
    pub quic_port: u16,
    pub cert_fingerprint_hex: String,
    pub device_id: String,
    pub max_width: u16,
    pub max_height: u16,
    pub target_fps: u8,
    pub bitrate_kbps: u32,
    pub view_only: bool,
}

enum ClientCommand {
    Control(ControlMessage),
    Input(InputEvent),
    MouseMove { relative: bool, x: f32, y: f32 },
    Disconnect,
}

pub struct RapcSessionHandle {
    cmd_tx: mpsc::Sender<ClientCommand>,
    stop_notify: Arc<Notify>,
}

impl RapcSessionHandle {
    pub fn connect(
        params: ConnectParams,
        callbacks: Arc<dyn SessionCallbacks>,
    ) -> Arc<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<ClientCommand>(256);
        let stop_notify = Arc::new(Notify::new());
        let handle = Arc::new(Self {
            cmd_tx,
            stop_notify: Arc::clone(&stop_notify),
        });

        let rt = shared_runtime();
        rt.spawn(async move {
            let reason = match run_session(params, Arc::clone(&callbacks), cmd_rx, stop_notify).await
            {
                Ok(r) => r,
                Err(e) => format!("{e:#}"),
            };
            callbacks.on_disconnected(&reason);
        });

        handle
    }

    pub fn send_mouse_move(&self, relative: bool, x: f32, y: f32) {
        let _ = self.cmd_tx.try_send(ClientCommand::MouseMove { relative, x, y });
    }

    pub fn send_mouse_button(&self, button: MouseButton, down: bool) {
        let _ = self
            .cmd_tx
            .try_send(ClientCommand::Input(InputEvent::MouseButton { button, down }));
    }

    pub fn send_mouse_wheel(&self, dx: i32, dy: i32) {
        let _ = self
            .cmd_tx
            .try_send(ClientCommand::Input(InputEvent::MouseWheel { dx, dy }));
    }

    pub fn send_key(&self, vk: u16, down: bool) {
        let _ = self
            .cmd_tx
            .try_send(ClientCommand::Input(InputEvent::Key { vk, down }));
    }

    pub fn send_unicode(&self, text: String) {
        let _ = self
            .cmd_tx
            .try_send(ClientCommand::Input(InputEvent::UnicodeText { text }));
    }

    pub fn send_sas(&self) {
        let _ = self
            .cmd_tx
            .try_send(ClientCommand::Input(InputEvent::SendSas));
    }

    pub fn request_keyframe(&self) {
        let _ = self
            .cmd_tx
            .try_send(ClientCommand::Control(ControlMessage::RequestKeyframe));
    }

    pub fn set_quality(&self, max_width: u16, max_height: u16, target_fps: u8, bitrate_kbps: u32) {
        let _ = self
            .cmd_tx
            .try_send(ClientCommand::Control(ControlMessage::SetQuality {
                max_width,
                max_height,
                target_fps,
                bitrate_kbps,
            }));
    }

    pub fn select_display(&self, display_index: u32) {
        let _ = self
            .cmd_tx
            .try_send(ClientCommand::Control(ControlMessage::SelectDisplay {
                display_index,
            }));
    }

    pub fn set_view_only(&self, view_only: bool) {
        let _ = self
            .cmd_tx
            .try_send(ClientCommand::Control(ControlMessage::SetViewOnly {
                view_only,
            }));
    }

    pub fn send_clipboard(&self, text: String) {
        let _ = self
            .cmd_tx
            .try_send(ClientCommand::Control(ControlMessage::ClipboardSet { text }));
    }

    pub fn pull_clipboard(&self) {
        let _ = self
            .cmd_tx
            .try_send(ClientCommand::Control(ControlMessage::ClipboardGet));
    }

    pub fn disconnect(&self) {
        let _ = self.cmd_tx.try_send(ClientCommand::Disconnect);
        self.stop_notify.notify_waiters();
    }
}

// ---------------------------------------------------------------------------
// Authenticated P2P RPC (Status / Power / Kick from Anywhere Without Tailscale)
// ---------------------------------------------------------------------------

pub fn execute_iroh_rpc_blocking<F>(
    iroh_id: &str,
    cert_fp_hex: &str,
    device_id: &str,
    rpc: RpcCommand,
    signer: F,
) -> Result<(String, ControlMessage)>
where
    F: FnOnce(&[u8]) -> Option<String> + Send + 'static,
{
    let iroh_id = iroh_id.trim().to_string();
    let cert_fp = cert_fp_hex.trim().to_string();
    let dev_id = device_id.trim().to_string();

    shared_runtime().block_on(async move {
        let target_id: iroh::EndpointId = iroh_id
            .parse()
            .map_err(|e| anyhow::anyhow!("Invalid Iroh EndpointId: {e}"))?;
        let ep = shared_iroh_endpoint().await?;
        let iroh_conn = tokio::time::timeout(
            Duration::from_secs(10),
            ep.connect(target_id, QUIC_ALPN),
        )
        .await
        .context("Timed out connecting over Iroh P2P")?
        .map_err(|e| anyhow::anyhow!("Iroh P2P connect failed: {e}"))?;

        let conn = ClientConn::Iroh(iroh_conn);
        let (route_label, _) = conn.live_route_and_rtt();
        let (mut send, mut recv) = conn.open_bi().await?;
        let client_nonce_hex = generate_random_hex(32);

        let rpc_tag = match &rpc {
            RpcCommand::Status => "status".to_string(),
            RpcCommand::Kick => "kick".to_string(),
            RpcCommand::Power(p) => format!("power:{}:{}", p.action.as_str(), p.delay_seconds),
        };

        write_json_frame(
            &mut send,
            &ControlMessage::RpcRequest {
                protocol_version: PROTOCOL_VERSION,
                device_id: dev_id.clone(),
                client_nonce_hex: client_nonce_hex.clone(),
                timestamp_unix: now_unix_seconds(),
                rpc,
            },
            MAX_CONTROL_FRAME_BYTES,
        )
        .await?;

        let challenge: ControlMessage = tokio::time::timeout(
            Duration::from_secs(8),
            read_json_frame(&mut recv, MAX_CONTROL_FRAME_BYTES),
        )
        .await??;

        let (server_nonce_hex, server_ts) = match challenge {
            ControlMessage::RpcChallenge {
                server_nonce_hex,
                server_timestamp_unix,
            } => (server_nonce_hex, server_timestamp_unix),
            ControlMessage::Error { code, message } => {
                conn.close("rpc_error");
                return Err(anyhow::anyhow!("{code}: {message}"));
            }
            other => {
                conn.close("bad_rpc");
                return Err(anyhow::anyhow!("Unexpected RPC challenge: {other:?}"));
            }
        };

        let canonical = build_rpc_challenge_payload(
            &dev_id,
            &server_nonce_hex,
            &client_nonce_hex,
            server_ts,
            &cert_fp,
            &rpc_tag,
        );
        let sig_b64 = tokio::task::spawn_blocking(move || signer(&canonical))
            .await
            .context("RPC signer panicked")?
            .ok_or_else(|| anyhow::anyhow!("Hardware signing cancelled"))?;

        write_json_frame(
            &mut send,
            &ControlMessage::RpcAuth {
                signature_der_b64: sig_b64,
            },
            MAX_CONTROL_FRAME_BYTES,
        )
        .await?;

        let resp: ControlMessage = tokio::time::timeout(
            Duration::from_secs(8),
            read_json_frame(&mut recv, MAX_CONTROL_FRAME_BYTES),
        )
        .await??;

        conn.close("rpc_complete");
        match resp {
            ControlMessage::Error { code, message } => Err(anyhow::anyhow!("{code}: {message}")),
            ok_msg => Ok((route_label, ok_msg)),
        }
    })
}

/// Performs initial QR pairing directly over Built-In Iroh P2P (Post-Quantum TLS 1.3),
/// so pairing works even when the phone is on 4G/5G or isolated Wi-Fi.
pub fn execute_iroh_pair_blocking(
    iroh_id: &str,
    request: PairRequest,
) -> Result<(String, PairResponse)> {
    let iroh_id = iroh_id.trim().to_string();
    shared_runtime().block_on(async move {
        let target_id: iroh::EndpointId = iroh_id
            .parse()
            .map_err(|e| anyhow::anyhow!("Invalid Iroh EndpointId: {e}"))?;
        let ep = shared_iroh_endpoint().await?;
        let iroh_conn = tokio::time::timeout(
            Duration::from_secs(12),
            ep.connect(target_id, QUIC_ALPN),
        )
        .await
        .context("Timed out connecting to PC over Iroh P2P for pairing")?
        .map_err(|e| anyhow::anyhow!("Iroh P2P pair connect failed: {e}"))?;

        let conn = ClientConn::Iroh(iroh_conn);
        let (route_label, _) = conn.live_route_and_rtt();
        let (mut send, mut recv) = conn.open_bi().await?;

        write_json_frame(
            &mut send,
            &ControlMessage::PairP2pRequest {
                protocol_version: PROTOCOL_VERSION,
                request,
            },
            MAX_CONTROL_FRAME_BYTES,
        )
        .await?;

        let resp: ControlMessage = tokio::time::timeout(
            Duration::from_secs(10),
            read_json_frame(&mut recv, MAX_CONTROL_FRAME_BYTES),
        )
        .await??;

        conn.close("pair_complete");
        match resp {
            ControlMessage::PairP2pResponse { response } => Ok((route_label, response)),
            ControlMessage::Error { code, message } => Err(anyhow::anyhow!("{code}: {message}")),
            other => Err(anyhow::anyhow!("Unexpected P2P pair reply: {other:?}")),
        }
    })
}

// ---------------------------------------------------------------------------
// 3-Tier Smart Failover: LAN Direct -> Optional WAN IP -> Built-In Iroh P2P
// ---------------------------------------------------------------------------

fn resolve_host(host: &str, port: u16) -> Result<SocketAddr> {
    let trimmed = host.trim();
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, port));
    }
    let mut iter = (trimmed, port)
        .to_socket_addrs()
        .with_context(|| format!("DNS lookup failed for {trimmed}"))?;
    iter.next()
        .with_context(|| format!("No IP address resolved for {trimmed}"))
}

async fn dial_with_failover(
    direct_endpoint: &quinn::Endpoint,
    params: &ConnectParams,
) -> Result<ClientConn> {
    let has_fallback = params
        .wan_host
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some()
        || params
            .iroh_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_some();

    let mut last_err = anyhow::anyhow!("No LAN, WAN, or P2P endpoint configured");

    // 1. Home Wi-Fi LAN Direct QUIC (fastest, works even if internet is down)
    if let Some(lan) = params
        .lan_host
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let timeout = if has_fallback {
            Duration::from_millis(1200)
        } else {
            Duration::from_secs(5)
        };
        if let Ok(addr) = resolve_host(lan, params.quic_port) {
            if let Ok(connecting) = direct_endpoint.connect(addr, "rapc-host") {
                match tokio::time::timeout(timeout, connecting).await {
                    Ok(Ok(conn)) => return Ok(ClientConn::Direct(conn, "LAN".to_string())),
                    Ok(Err(e)) => last_err = anyhow::anyhow!("LAN TLS/QUIC failed: {e}"),
                    Err(_) => last_err = anyhow::anyhow!("LAN timed out ({lan})"),
                }
            }
        }
    }

    // 2. Optional manual WAN / Tailscale IP
    if let Some(wan) = params
        .wan_host
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Ok(addr) = resolve_host(wan, params.quic_port) {
            if let Ok(connecting) = direct_endpoint.connect(addr, "rapc-host") {
                match tokio::time::timeout(Duration::from_secs(4), connecting).await {
                    Ok(Ok(conn)) => return Ok(ClientConn::Direct(conn, "WAN".to_string())),
                    Ok(Err(e)) => last_err = anyhow::anyhow!("WAN TLS/QUIC failed: {e}"),
                    Err(_) => last_err = anyhow::anyhow!("WAN timed out ({wan})"),
                }
            }
        }
    }

    // 3. Built-In Free Pure-Rust Iroh P2P (Automatic UDP hole-punching + E2E encrypted relay)
    if let Some(iroh_str) = params
        .iroh_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let target_id: iroh::EndpointId = iroh_str
            .parse()
            .map_err(|e| anyhow::anyhow!("Invalid Iroh P2P ID: {e}"))?;
        let ep = shared_iroh_endpoint().await?;
        match tokio::time::timeout(Duration::from_secs(12), ep.connect(target_id, QUIC_ALPN)).await
        {
            Ok(Ok(conn)) => return Ok(ClientConn::Iroh(conn)),
            Ok(Err(e)) => last_err = anyhow::anyhow!("Iroh P2P connect failed: {e}"),
            Err(_) => last_err = anyhow::anyhow!("Iroh P2P connect timed out (is PC online?)"),
        }
    }

    Err(last_err)
}

async fn run_session(
    params: ConnectParams,
    callbacks: Arc<dyn SessionCallbacks>,
    mut cmd_rx: mpsc::Receiver<ClientCommand>,
    stop_notify: Arc<Notify>,
) -> Result<String> {
    let client_cfg = build_pinned_quic_client_config(&params.cert_fingerprint_hex)?;
    let bind_addr: SocketAddr = "0.0.0.0:0".parse()?;
    let mut direct_endpoint = quinn::Endpoint::client(bind_addr)?;
    direct_endpoint.set_default_client_config(client_cfg);

    let conn = dial_with_failover(&direct_endpoint, &params).await?;
    let (initial_route, _) = conn.live_route_and_rtt();

    // Open BiDi Stream 0 for Control + Mutual Hardware ECDSA Challenge-Response
    let (mut ctrl_send, mut ctrl_recv) = conn.open_bi().await?;
    let client_nonce_hex = generate_random_hex(32);

    write_json_frame(
        &mut ctrl_send,
        &ControlMessage::ClientHello {
            protocol_version: PROTOCOL_VERSION,
            device_id: params.device_id.clone(),
            client_nonce_hex: client_nonce_hex.clone(),
            timestamp_unix: now_unix_seconds(),
            codec: VideoCodec::H264,
            max_width: params.max_width,
            max_height: params.max_height,
            target_fps: params.target_fps,
            bitrate_kbps: params.bitrate_kbps,
            view_only: params.view_only,
        },
        MAX_CONTROL_FRAME_BYTES,
    )
    .await?;

    let challenge: ControlMessage = tokio::time::timeout(
        Duration::from_secs(10),
        read_json_frame(&mut ctrl_recv, MAX_CONTROL_FRAME_BYTES),
    )
    .await??;

    let (session_id, server_nonce_hex, server_ts) = match challenge {
        ControlMessage::ServerChallenge {
            session_id,
            server_nonce_hex,
            server_timestamp_unix,
            ..
        } => (session_id, server_nonce_hex, server_timestamp_unix),
        ControlMessage::Error { code, message } => {
            conn.close("rejected");
            return Err(anyhow::anyhow!("Server rejected hello ({code}): {message}"));
        }
        other => {
            conn.close("bad_protocol");
            return Err(anyhow::anyhow!("Unexpected handshake message: {other:?}"));
        }
    };

    let canonical = build_session_challenge_payload(
        &params.device_id,
        &session_id,
        &server_nonce_hex,
        &client_nonce_hex,
        server_ts,
        &params.cert_fingerprint_hex,
    );
    let cb_sign = Arc::clone(&callbacks);
    let sig_b64 = tokio::task::spawn_blocking(move || cb_sign.sign_challenge(&canonical))
        .await
        .context("Signer task panicked")?
        .ok_or_else(|| anyhow::anyhow!("Biometric / hardware key signing cancelled"))?;

    write_json_frame(
        &mut ctrl_send,
        &ControlMessage::ClientAuth {
            signature_der_b64: sig_b64,
        },
        MAX_CONTROL_FRAME_BYTES,
    )
    .await?;

    let auth_resp: ControlMessage = tokio::time::timeout(
        Duration::from_secs(15),
        read_json_frame(&mut ctrl_recv, MAX_CONTROL_FRAME_BYTES),
    )
    .await??;

    match auth_resp {
        ControlMessage::ServerAuthOk {
            session_id: sid,
            width,
            height,
            fps,
            bitrate_kbps,
            encoder_name,
            displays,
            active_display,
        } => {
            let displays_json = serde_json::to_string(&displays).unwrap_or_else(|_| "[]".into());
            callbacks.on_connected(
                &initial_route,
                &sid,
                width,
                height,
                fps,
                bitrate_kbps,
                &encoder_name,
                &displays_json,
                active_display,
            );
        }
        ControlMessage::Error { code, message } => {
            conn.close("auth_failed");
            return Err(anyhow::anyhow!("Authentication failed ({code}): {message}"));
        }
        other => {
            conn.close("bad_protocol");
            return Err(anyhow::anyhow!("Unexpected auth response: {other:?}"));
        }
    }

    let mut input_send = conn.open_uni().await?;

    let frames_in_window = Arc::new(AtomicU32::new(0));
    let bytes_in_window = Arc::new(AtomicU64::new(0));
    let highest_frame_id = Arc::new(AtomicU64::new(0));
    let task_stop = Arc::new(Notify::new());

    let conn_vid = conn.clone();
    let cb_vid = Arc::clone(&callbacks);
    let frames_vid = Arc::clone(&frames_in_window);
    let bytes_vid = Arc::clone(&bytes_in_window);
    let highest_vid = Arc::clone(&highest_frame_id);
    let stop_vid = Arc::clone(&task_stop);

    let video_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = stop_vid.notified() => break,
                res = conn_vid.accept_uni() => {
                    let Ok(mut stream) = res else { break; };
                    let cb = Arc::clone(&cb_vid);
                    let fc = Arc::clone(&frames_vid);
                    let bc = Arc::clone(&bytes_vid);
                    let hf = Arc::clone(&highest_vid);
                    tokio::spawn(async move {
                        let mut hdr_buf = [0u8; VideoFrameHeader::BYTE_LEN];
                        if stream.read_exact(&mut hdr_buf).await.is_err() {
                            return;
                        }
                        let Some(hdr) = VideoFrameHeader::decode(&hdr_buf) else {
                            return;
                        };
                        let len = hdr.payload_len as usize;
                        if len == 0 || len > MAX_VIDEO_FRAME_BYTES {
                            return;
                        }
                        let mut nal = vec![0u8; len];
                        if stream.read_exact(&mut nal).await.is_err() {
                            return;
                        }
                        let prev = hf.fetch_max(hdr.frame_id, Ordering::Relaxed);
                        if !hdr.is_keyframe() && hdr.frame_id < prev {
                            return;
                        }
                        fc.fetch_add(1, Ordering::Relaxed);
                        bc.fetch_add(len as u64, Ordering::Relaxed);
                        cb.on_video_frame(
                            hdr.frame_id,
                            hdr.pts_us,
                            hdr.width,
                            hdr.height,
                            hdr.is_keyframe(),
                            &nal,
                        );
                    });
                }
            }
        }
    });

    let mut stats_tick = tokio::time::interval(Duration::from_secs(1));
    let mut last_stats_time = Instant::now();
    let mut mouse_seq = 1u32;
    let mut disconnect_reason = "disconnected".to_string();

    loop {
        tokio::select! {
            _ = stop_notify.notified() => {
                disconnect_reason = "user_disconnected".to_string();
                let _ = write_json_frame(
                    &mut ctrl_send,
                    &ControlMessage::Disconnect { reason: disconnect_reason.clone() },
                    MAX_CONTROL_FRAME_BYTES,
                ).await;
                break;
            }
            cmd_opt = cmd_rx.recv() => {
                let Some(cmd) = cmd_opt else { break; };
                match cmd {
                    ClientCommand::Control(msg) => {
                        if write_json_frame(&mut ctrl_send, &msg, MAX_CONTROL_FRAME_BYTES).await.is_err() {
                            break;
                        }
                    }
                    ClientCommand::Input(ev) => {
                        if write_json_frame(&mut input_send, &ev, MAX_CONTROL_FRAME_BYTES).await.is_err() {
                            break;
                        }
                    }
                    ClientCommand::MouseMove { relative, x, y } => {
                        let dg = MouseMoveDatagram {
                            relative,
                            seq: mouse_seq,
                            x,
                            y,
                        };
                        mouse_seq = mouse_seq.wrapping_add(1);
                        conn.send_datagram(Bytes::copy_from_slice(&dg.encode()));
                    }
                    ClientCommand::Disconnect => {
                        disconnect_reason = "user_disconnected".to_string();
                        let _ = write_json_frame(
                            &mut ctrl_send,
                            &ControlMessage::Disconnect { reason: disconnect_reason.clone() },
                            MAX_CONTROL_FRAME_BYTES,
                        ).await;
                        break;
                    }
                }
            }
            ctrl_res = read_json_frame::<_, ControlMessage>(&mut ctrl_recv, MAX_CONTROL_FRAME_BYTES) => {
                match ctrl_res {
                    Ok(ControlMessage::StreamConfigChanged {
                        width,
                        height,
                        fps,
                        bitrate_kbps,
                        active_display,
                        encoder_name,
                    }) => {
                        callbacks.on_stream_config(
                            width,
                            height,
                            fps,
                            bitrate_kbps,
                            active_display,
                            &encoder_name,
                        );
                    }
                    Ok(ControlMessage::ClipboardData { text }) => {
                        callbacks.on_clipboard(&text);
                    }
                    Ok(ControlMessage::Pong { .. }) => {}
                    Ok(ControlMessage::Disconnect { reason }) => {
                        disconnect_reason = reason;
                        break;
                    }
                    Ok(ControlMessage::Error { code, message }) => {
                        disconnect_reason = format!("{code}: {message}");
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => {
                        disconnect_reason = "connection_lost".to_string();
                        break;
                    }
                }
            }
            _ = stats_tick.tick() => {
                let elapsed = last_stats_time.elapsed().as_secs_f64().max(0.1);
                last_stats_time = Instant::now();
                let frames = frames_in_window.swap(0, Ordering::Relaxed);
                let bytes = bytes_in_window.swap(0, Ordering::Relaxed);
                let fps = (frames as f64 / elapsed).round() as u32;
                let kbps = ((bytes as f64 * 8.0) / (elapsed * 1000.0)).round() as u32;
                let (live_route, rtt_ms) = conn.live_route_and_rtt();
                callbacks.on_stats(&live_route, rtt_ms, fps, kbps);

                let _ = write_json_frame(
                    &mut ctrl_send,
                    &ControlMessage::Ping { client_time_ms: now_unix_millis() },
                    MAX_CONTROL_FRAME_BYTES,
                ).await;
            }
        }
    }

    task_stop.notify_waiters();
    video_task.abort();
    conn.close(&disconnect_reason);
    Ok(disconnect_reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use p256::ecdsa::SigningKey;
    use p256::pkcs8::EncodePublicKey;
    use rapc_protocol::{
        build_quic_server_config, generate_self_signed_cert, sign_ecdsa_p256, verify_ecdsa_p256,
    };
    use std::sync::Mutex;

    struct TestCallbacks {
        sk: SigningKey,
        connected: Arc<Mutex<Option<String>>>,
        disconnected: Arc<Mutex<Option<String>>>,
        notify: Arc<Notify>,
    }

    impl SessionCallbacks for TestCallbacks {
        fn sign_challenge(&self, canonical_payload: &[u8]) -> Option<String> {
            Some(sign_ecdsa_p256(&self.sk, canonical_payload))
        }
        fn on_connected(
            &self,
            route: &str,
            session_id: &str,
            _w: u16,
            _h: u16,
            _fps: u8,
            _br: u32,
            _enc: &str,
            _disp: &str,
            _active: u32,
        ) {
            *self.connected.lock().unwrap() = Some(format!("{route}:{session_id}"));
            self.notify.notify_waiters();
        }
        fn on_video_frame(&self, _: u64, _: u64, _: u16, _: u16, _: bool, _: &[u8]) {}
        fn on_stream_config(&self, _: u16, _: u16, _: u8, _: u32, _: u32, _: &str) {}
        fn on_clipboard(&self, _: &str) {}
        fn on_stats(&self, _: &str, _: u32, _: u32, _: u32) {}
        fn on_disconnected(&self, reason: &str) {
            *self.disconnected.lock().unwrap() = Some(reason.to_string());
            self.notify.notify_waiters();
        }
    }

    #[tokio::test]
    async fn quic_pinned_tls_and_forged_cert_rejection() {
        let (cert_pem, key_pem, real_fp) = generate_self_signed_cert("TEST-HOST").unwrap();
        let (_bad_cert, _bad_key, wrong_fp) = generate_self_signed_cert("EVIL-MITM").unwrap();

        let srv_cfg = build_quic_server_config(&cert_pem, &key_pem).unwrap();
        let srv_ep = quinn::Endpoint::server(srv_cfg, "127.0.0.1:0".parse().unwrap()).unwrap();
        let port = srv_ep.local_addr().unwrap().port();

        let sk = SigningKey::random(&mut rand::rngs::OsRng);
        let spki_b64 = base64::engine::general_purpose::STANDARD
            .encode(sk.verifying_key().to_public_key_der().unwrap().as_bytes());

        let fp_srv = real_fp.clone();
        let srv_task = tokio::spawn(async move {
            while let Some(inc) = srv_ep.accept().await {
                if let Ok(conn) = inc.await {
                    if let Ok((mut s, mut r)) = conn.accept_bi().await {
                        let hello: ControlMessage =
                            read_json_frame(&mut r, MAX_CONTROL_FRAME_BYTES).await.unwrap();
                        if let ControlMessage::ClientHello {
                            device_id,
                            client_nonce_hex,
                            ..
                        } = hello
                        {
                            let sn = generate_random_hex(16);
                            let ts = now_unix_seconds();
                            write_json_frame(
                                &mut s,
                                &ControlMessage::ServerChallenge {
                                    session_id: "sess-test".into(),
                                    server_nonce_hex: sn.clone(),
                                    server_timestamp_unix: ts,
                                    pc_name: "TEST".into(),
                                    displays: vec![],
                                    active_display: 0,
                                },
                                MAX_CONTROL_FRAME_BYTES,
                            )
                            .await
                            .unwrap();

                            let auth: ControlMessage =
                                read_json_frame(&mut r, MAX_CONTROL_FRAME_BYTES).await.unwrap();
                            if let ControlMessage::ClientAuth { signature_der_b64 } = auth {
                                let payload = build_session_challenge_payload(
                                    &device_id,
                                    "sess-test",
                                    &sn,
                                    &client_nonce_hex,
                                    ts,
                                    &fp_srv,
                                );
                                verify_ecdsa_p256(&spki_b64, &payload, &signature_der_b64).unwrap();
                                write_json_frame(
                                    &mut s,
                                    &ControlMessage::ServerAuthOk {
                                        session_id: "sess-test".into(),
                                        width: 1280,
                                        height: 720,
                                        fps: 30,
                                        bitrate_kbps: 4000,
                                        encoder_name: "TestEnc".into(),
                                        displays: vec![],
                                        active_display: 0,
                                    },
                                    MAX_CONTROL_FRAME_BYTES,
                                )
                                .await
                                .unwrap();
                                tokio::time::sleep(Duration::from_millis(200)).await;
                                break;
                            }
                        }
                    }
                }
            }
        });

        let bad_cb = Arc::new(TestCallbacks {
            sk: sk.clone(),
            connected: Arc::new(Mutex::new(None)),
            disconnected: Arc::new(Mutex::new(None)),
            notify: Arc::new(Notify::new()),
        });
        let _h_bad = RapcSessionHandle::connect(
            ConnectParams {
                lan_host: Some("127.0.0.1".into()),
                wan_host: None,
                iroh_id: None,
                quic_port: port,
                cert_fingerprint_hex: wrong_fp,
                device_id: "dev-1".into(),
                max_width: 1280,
                max_height: 720,
                target_fps: 30,
                bitrate_kbps: 4000,
                view_only: false,
            },
            bad_cb.clone(),
        );
        tokio::time::timeout(Duration::from_secs(5), bad_cb.notify.notified())
            .await
            .unwrap();
        assert!(bad_cb.connected.lock().unwrap().is_none());
        assert!(bad_cb.disconnected.lock().unwrap().is_some());

        let good_cb = Arc::new(TestCallbacks {
            sk,
            connected: Arc::new(Mutex::new(None)),
            disconnected: Arc::new(Mutex::new(None)),
            notify: Arc::new(Notify::new()),
        });
        let h_good = RapcSessionHandle::connect(
            ConnectParams {
                lan_host: Some("127.0.0.1".into()),
                wan_host: None,
                iroh_id: None,
                quic_port: port,
                cert_fingerprint_hex: real_fp,
                device_id: "dev-1".into(),
                max_width: 1280,
                max_height: 720,
                target_fps: 30,
                bitrate_kbps: 4000,
                view_only: false,
            },
            good_cb.clone(),
        );
        tokio::time::timeout(Duration::from_secs(5), good_cb.notify.notified())
            .await
            .unwrap();
        assert_eq!(
            good_cb.connected.lock().unwrap().as_deref(),
            Some("LAN:sess-test")
        );
        h_good.disconnect();
        let _ = tokio::time::timeout(Duration::from_secs(2), srv_task).await;
    }
}
