use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;
pub const APP_ID: &str = "rapc";
pub const DEFAULT_HTTPS_PORT: u16 = 51830;
pub const DEFAULT_QUIC_PORT: u16 = 51832;
pub const MDNS_SERVICE_TYPE: &str = "_rapc._tcp.local.";
pub const QUIC_ALPN: &[u8] = b"rapc-v1";

pub const HEADER_DEVICE_ID: &str = "x-rapc-device-id";
pub const HEADER_TIMESTAMP: &str = "x-rapc-timestamp";
pub const HEADER_NONCE: &str = "x-rapc-nonce";
pub const HEADER_SIGNATURE: &str = "x-rapc-signature";
pub const HEADER_LOCAL_ADMIN: &str = "x-rapc-local-admin";

pub const MAX_CONTROL_FRAME_BYTES: usize = 64 * 1024;
pub const MAX_IPC_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_VIDEO_FRAME_BYTES: usize = 8 * 1024 * 1024;
pub const VIDEO_FRAME_MAGIC: u8 = 0x56; // 'V'
pub const VIDEO_FLAG_KEYFRAME: u8 = 0x01;
pub const VIDEO_FLAG_CODEC_CONFIG: u8 = 0x02;

// ---------------------------------------------------------------------------
// Power Control & Pairing HTTP Models
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerAction {
    Shutdown,
    ForceShutdown,
    Restart,
    RestartUefi,
    Sleep,
    Hibernate,
    Lock,
    CancelShutdown,
}

impl PowerAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            PowerAction::Shutdown => "shutdown",
            PowerAction::ForceShutdown => "force_shutdown",
            PowerAction::Restart => "restart",
            PowerAction::RestartUefi => "restart_uefi",
            PowerAction::Sleep => "sleep",
            PowerAction::Hibernate => "hibernate",
            PowerAction::Lock => "lock",
            PowerAction::CancelShutdown => "cancel_shutdown",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerCapabilities {
    pub sleep: bool,
    pub hibernate: bool,
    pub uefi_restart: bool,
    pub remote_desktop: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingResponse {
    pub ok: bool,
    pub app: String,
    pub version: u32,
    pub quic_port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairingQrPayload {
    pub v: u32,
    pub app: String,
    pub name: String,
    pub host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wan: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iroh: Option<String>,
    pub port: u16,
    pub qport: u16,
    pub mac: String,
    pub bcast: String,
    pub fp: String,
    pub tok: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairRequest {
    pub pairing_token: String,
    pub device_name: String,
    pub public_key_spki_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairResponse {
    pub device_id: String,
    pub pc_name: String,
    pub mac: String,
    pub broadcast: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wan_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iroh_id: Option<String>,
    pub quic_port: u16,
    pub capabilities: PowerCapabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingActionInfo {
    pub action: PowerAction,
    pub execute_at_unix: i64,
    pub remaining_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveSessionInfo {
    pub session_id: String,
    pub device_id: String,
    pub device_name: String,
    pub peer_addr: String,
    pub started_at_unix: i64,
    pub view_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusResponse {
    pub pc_name: String,
    pub uptime_seconds: u64,
    pub version: String,
    pub quic_port: u16,
    pub dry_run: bool,
    pub capabilities: PowerCapabilities,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_action: Option<PendingActionInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_session: Option<ActiveSessionInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerRequest {
    pub action: PowerAction,
    #[serde(default)]
    pub delay_seconds: u64,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerResponse {
    pub ok: bool,
    pub action: PowerAction,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub execute_at_unix: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairedDevicePublic {
    pub device_id: String,
    pub device_name: String,
    pub paired_at_unix: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen_unix: Option<i64>,
}

// ---------------------------------------------------------------------------
// Remote Desktop QUIC Control, Video, and Input Models
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DisplayInfo {
    pub index: u32,
    pub name: String,
    pub width: u16,
    pub height: u16,
    pub left: i32,
    pub top: i32,
    pub primary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    H264,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMessage {
    /// Step 1: Client initiates remote desktop handshake on QUIC BiDi Stream 0
    ClientHello {
        protocol_version: u32,
        device_id: String,
        client_nonce_hex: String,
        timestamp_unix: i64,
        codec: VideoCodec,
        max_width: u16,
        max_height: u16,
        target_fps: u8,
        bitrate_kbps: u32,
        view_only: bool,
    },
    /// Step 2: Server issues ephemeral challenge + available displays
    ServerChallenge {
        session_id: String,
        server_nonce_hex: String,
        server_timestamp_unix: i64,
        pc_name: String,
        displays: Vec<DisplayInfo>,
        active_display: u32,
    },
    /// Step 3: Client signs challenge with hardware-backed Android Keystore P-256 key
    ClientAuth {
        signature_der_b64: String,
    },
    /// Step 4: Server confirms authenticated remote session
    ServerAuthOk {
        session_id: String,
        width: u16,
        height: u16,
        fps: u8,
        bitrate_kbps: u32,
        encoder_name: String,
        displays: Vec<DisplayInfo>,
        active_display: u32,
    },
    /// Handshake or runtime error
    Error {
        code: String,
        message: String,
    },
    /// Client requests immediate IDR keyframe (on decoder loss or surface attach)
    RequestKeyframe,
    /// Client updates target stream quality (Auto/Crisp/Data Saver)
    SetQuality {
        max_width: u16,
        max_height: u16,
        target_fps: u8,
        bitrate_kbps: u32,
    },
    /// Client switches active monitor
    SelectDisplay {
        display_index: u32,
    },
    /// Client toggles View-Only safety mode
    SetViewOnly {
        view_only: bool,
    },
    /// Server notifies client that stream parameters changed
    StreamConfigChanged {
        width: u16,
        height: u16,
        fps: u8,
        bitrate_kbps: u32,
        active_display: u32,
        encoder_name: String,
    },
    /// Explicit opt-in clipboard push (Phone -> PC)
    ClipboardSet {
        text: String,
    },
    /// Explicit opt-in clipboard pull request (Phone -> PC)
    ClipboardGet,
    /// Explicit opt-in clipboard response (PC -> Phone)
    ClipboardData {
        text: String,
    },
    /// RTT probe
    Ping {
        client_time_ms: u64,
    },
    Pong {
        client_time_ms: u64,
        server_time_ms: u64,
    },
    /// Graceful disconnect
    Disconnect {
        reason: String,
    },
    /// Lightweight authenticated RPC over QUIC / Iroh P2P (Status, Power, Kick from anywhere)
    RpcRequest {
        protocol_version: u32,
        device_id: String,
        client_nonce_hex: String,
        timestamp_unix: i64,
        rpc: RpcCommand,
    },
    RpcChallenge {
        server_nonce_hex: String,
        server_timestamp_unix: i64,
    },
    RpcAuth {
        signature_der_b64: String,
    },
    RpcStatusResponse {
        status: StatusResponse,
    },
    RpcPowerResponse {
        power: PowerResponse,
    },
    RpcKickResponse {
        kicked: bool,
    },
    /// First-time QR pairing directly over built-in Iroh P2P (works even on 4G/5G)
    PairP2pRequest {
        protocol_version: u32,
        request: PairRequest,
    },
    PairP2pResponse {
        response: PairResponse,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "rpc", rename_all = "snake_case")]
pub enum RpcCommand {
    Status,
    Power(PowerRequest),
    Kick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputEvent {
    MouseMoveRel { dx: f32, dy: f32 },
    /// Normalized coordinates in [0.0, 1.0] on the active display
    MouseMoveAbs { nx: f32, ny: f32 },
    MouseButton { button: MouseButton, down: bool },
    MouseWheel { dx: i32, dy: i32 },
    /// Windows Virtual-Key code (VK_*)
    Key { vk: u16, down: bool },
    /// Unicode text string typed via KEYEVENTF_UNICODE
    UnicodeText { text: String },
    /// Secure Attention Sequence (Ctrl+Alt+Del)
    SendSas,
    /// Force release of all held keys and mouse buttons
    ReleaseAll,
}

/// 13-byte unreliable QUIC datagram for high-frequency mouse movement
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouseMoveDatagram {
    pub relative: bool,
    pub seq: u32,
    pub x: f32,
    pub y: f32,
}

impl MouseMoveDatagram {
    pub const BYTE_LEN: usize = 13;

    pub fn encode(&self) -> [u8; Self::BYTE_LEN] {
        let mut buf = [0u8; Self::BYTE_LEN];
        buf[0] = if self.relative { 0x01 } else { 0x02 };
        buf[1..5].copy_from_slice(&self.seq.to_be_bytes());
        buf[5..9].copy_from_slice(&self.x.to_be_bytes());
        buf[9..13].copy_from_slice(&self.y.to_be_bytes());
        buf
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() != Self::BYTE_LEN {
            return None;
        }
        let relative = match data[0] {
            0x01 => true,
            0x02 => false,
            _ => return None,
        };
        let seq = u32::from_be_bytes(data[1..5].try_into().ok()?);
        let x = f32::from_be_bytes(data[5..9].try_into().ok()?);
        let y = f32::from_be_bytes(data[9..13].try_into().ok()?);
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        Some(Self { relative, seq, x, y })
    }
}

/// 26-byte binary header preceding raw Annex-B H.264 NAL units on video UniDi streams
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoFrameHeader {
    pub frame_id: u64,
    pub pts_us: u64,
    pub width: u16,
    pub height: u16,
    pub flags: u8,
    pub payload_len: u32,
}

impl VideoFrameHeader {
    pub const BYTE_LEN: usize = 26;

    pub fn is_keyframe(&self) -> bool {
        (self.flags & VIDEO_FLAG_KEYFRAME) != 0
    }

    pub fn encode(&self) -> [u8; Self::BYTE_LEN] {
        let mut buf = [0u8; Self::BYTE_LEN];
        buf[0] = VIDEO_FRAME_MAGIC;
        buf[1..9].copy_from_slice(&self.frame_id.to_be_bytes());
        buf[9..17].copy_from_slice(&self.pts_us.to_be_bytes());
        buf[17..19].copy_from_slice(&self.width.to_be_bytes());
        buf[19..21].copy_from_slice(&self.height.to_be_bytes());
        buf[21] = self.flags;
        buf[22..26].copy_from_slice(&self.payload_len.to_be_bytes());
        buf
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() != Self::BYTE_LEN || data[0] != VIDEO_FRAME_MAGIC {
            return None;
        }
        let frame_id = u64::from_be_bytes(data[1..9].try_into().ok()?);
        let pts_us = u64::from_be_bytes(data[9..17].try_into().ok()?);
        let width = u16::from_be_bytes(data[17..19].try_into().ok()?);
        let height = u16::from_be_bytes(data[19..21].try_into().ok()?);
        let flags = data[21];
        let payload_len = u32::from_be_bytes(data[22..26].try_into().ok()?);
        if (payload_len as usize) > MAX_VIDEO_FRAME_BYTES {
            return None;
        }
        Some(Self {
            frame_id,
            pts_us,
            width,
            height,
            flags,
            payload_len,
        })
    }
}

// ---------------------------------------------------------------------------
// Authenticated Named Pipe IPC (rapc-agent <-> rapc-worker)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum WorkerIpcCommand {
    /// Authenticate pipe connection with per-launch 256-bit token
    Auth { token_hex: String },
    StartCapture {
        display_index: u32,
        max_width: u16,
        max_height: u16,
        target_fps: u8,
        bitrate_kbps: u32,
        dry_run: bool,
    },
    UpdateQuality {
        max_width: u16,
        max_height: u16,
        target_fps: u8,
        bitrate_kbps: u32,
    },
    SelectDisplay {
        display_index: u32,
    },
    RequestKeyframe,
    Input {
        event: InputEvent,
    },
    SetClipboard {
        text: String,
    },
    GetClipboard,
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "evt", rename_all = "snake_case")]
pub enum WorkerIpcEvent {
    Ready {
        displays: Vec<DisplayInfo>,
        active_display: u32,
        encoder_name: String,
        width: u16,
        height: u16,
    },
    ConfigChanged {
        displays: Vec<DisplayInfo>,
        active_display: u32,
        encoder_name: String,
        width: u16,
        height: u16,
    },
    ClipboardData {
        text: String,
    },
    /// User pressed Ctrl+Alt+Pause panic kill switch locally on the PC
    PanicKillTriggered,
    Error {
        message: String,
    },
}

/// Tag byte on raw IPC pipe messages so video frames avoid Base64/JSON overhead
pub const IPC_TAG_JSON: u8 = 0x01;
pub const IPC_TAG_VIDEO_FRAME: u8 = 0x02;
