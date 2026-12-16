# RA-PC Wire Protocol & Security Specification (v1)

## 1. Overview

**RA-PC** is a standalone, security-first Phone-to-PC remote desktop and power control system:
- **HTTPS Control / Pairing / Power API:** TCP `51830` (TLS 1.3 via `rustls`, certificate-pinned)
- **QUIC Remote Desktop Streaming & Input:** UDP `51832` (QUIC over UDP via `quinn`, ALPN `rapc-v1`, TLS 1.3 PFS + pinned leaf cert)
- **LAN Discovery:** mDNS `_rapc._tcp.local.`
- **WAN Connectivity (From Anywhere — Free & Zero Open Ports):** Built-in pure-Rust **`iroh` P2P QUIC** (Post-Quantum ML-KEM-768 + Ed25519 `EndpointId` TLS 1.3, automatic UDP hole-punching + E2E encrypted relay fallback) powering both live remote desktop streaming AND authenticated Status/Power/Kick RPCs without Tailscale or a VPS. Optional manual WAN/Tailscale IP failover is also supported.

---

## 2. Cryptographic Identity & Pairing

1. **Host Identity (Windows PC):**
   - On first run, `rapc-agent` generates a self-signed ECDSA P-256 TLS certificate stored in `%ProgramData%\RA-PC` (NTFS ACLs locked to `SYSTEM` and `Administrators`).
   - Its 64-hex-character SHA-256 DER fingerprint (`fp`) is embedded in the pairing QR code.
2. **In-Person Pairing Window:**
   - Disabled by default. Running `rapc-agent pair` opens a **60-second, single-use** pairing window with a random 128-bit pairing token (`tok`).
   - QR JSON schema:
     ```json
     {
       "v": 1,
       "app": "rapc",
       "name": "MY-PC",
       "host": "192.168.1.50",
       "wan": "100.64.0.10",
       "port": 51830,
       "qport": 51832,
       "mac": "AA:BB:CC:DD:EE:FF",
       "bcast": "192.168.1.255",
       "fp": "<64-hex-sha256-leaf-cert-fingerprint>",
       "tok": "<32-hex-one-time-token>"
     }
     ```
3. **Client Identity (Android Phone):**
   - Android generates an ECDSA P-256 keypair inside **Android Keystore (TEE / StrongBox)** — the private key never leaves hardware and never enters Rust/app RAM.
   - Remote desktop sessions use a **Biometric-gated Keystore key** (`setUserAuthenticationRequired` / `BiometricPrompt`).
   - During `POST /api/v1/pair`, the phone registers its X.509 SPKI DER public key (`public_key_spki_b64`) and receives a `device_id` UUID.

---

## 3. HTTPS Control & Power Authentication (`TCP 51830`)

Every authenticated HTTP request carries:
- `X-Rapc-Device-Id`
- `X-Rapc-Timestamp` (UTC Unix seconds, ±30s window)
- `X-Rapc-Nonce` (UUID v4, 60s rolling deduplication)
- `X-Rapc-Signature` (Base64 ASN.1 DER `SHA256withECDSA` over canonical payload)

Canonical payload:
```text
{METHOD_UPPER}\n{PATH_AND_QUERY}\n{TIMESTAMP}\n{NONCE}\n{BODY_SHA256_LOWER_HEX}
```

Endpoints:
- `GET /api/v1/ping` (unauthenticated minimal liveness check)
- `POST /api/v1/pair` (one-time 60s QR token)
- `GET /api/v1/status` (authenticated: PC status, uptime, active remote session info, pending power timer)
- `POST /api/v1/power` (authenticated: `shutdown`, `force_shutdown`, `restart`, `restart_uefi`, `sleep`, `hibernate`, `lock`, `cancel_shutdown`)
- `POST /api/v1/session/kick` (authenticated or local admin: terminate active remote desktop session immediately)
- `GET /api/v1/devices` & `DELETE /api/v1/devices/{id}` (device management & instant revocation)

---

## 4. QUIC Remote Desktop Protocol (`UDP 51832`, ALPN `rapc-v1`)

### 4.1 TLS 1.3 Certificate Pinning
The Rust client (`rapc-client-core`) uses a custom `rustls::client::danger::ServerCertVerifier` that:
1. Computes SHA-256 of the peer's DER leaf certificate and compares in constant time against the QR-pinned fingerprint.
2. Delegates TLS 1.3 signature verification to `rustls::crypto::verify_tls13_signature` (ring provider) — guaranteeing the server holds the matching private key and providing Perfect Forward Secrecy (ECDHE/X25519).

### 4.2 Mutual Challenge-Response Handshake (Bidirectional Stream 0)
All Stream 0 messages are length-prefixed JSON: `[u32 BE len (max 64 KiB)][UTF-8 JSON]`.
1. Client → Server: `ClientHello { protocol_version, device_id, client_nonce_hex, timestamp_unix, max_width, max_height, target_fps, bitrate_kbps, view_only }`
2. Server validates `device_id` (paired & not revoked), timestamp (±30s), rate limit, and single-session lock.
3. Server → Client: `ServerChallenge { session_id, server_nonce_hex, server_timestamp_unix, displays, active_display, pc_name }`
4. Client signs canonical UTF-8 payload inside **Android Keystore (Biometric-authenticated)**:
   ```text
   rapc-session-v1\n{device_id}\n{session_id}\n{server_nonce_hex}\n{client_nonce_hex}\n{server_timestamp_unix}\n{server_cert_sha256_lower_hex}
   ```
5. Client → Server: `ClientAuth { signature_der_b64 }`
6. Server verifies ECDSA P-256 signature (accepting both low-S and high-S DER from Android Keystore via S-normalization) and responds `ServerAuthOk { session_id, width, height, fps, bitrate_kbps, encoder_name, displays, active_display }`.

### 4.3 Multiplexed Streams & Datagrams
- **BiDi Stream 0 (Control):** Handshake, `RequestKeyframe`, `SetQuality`, `SelectDisplay`, `SetViewOnly`, `ClipboardSet` (explicit push), `ClipboardGet` / `ClipboardData` (explicit pull), `Ping` / `Pong`, `Disconnect`.
- **UniDi Stream 1 (Client → Server, Reliable Input):** `[u32 BE len][JSON InputEvent]` — mouse buttons, scroll wheel, virtual keys, Unicode text, `SendSAS` (`Ctrl+Alt+Del`), `ReleaseAll`. Reliable so key-up events are never dropped.
- **Unreliable QUIC Datagrams (Client → Server, Mouse Moves):**
  13 bytes: `[kind: u8 (1=Rel, 2=Abs)][seq: u32 BE][x: f32 BE][y: f32 BE]`. Server ignores out-of-order datagrams.
- **UniDi Streams (Server → Client, Video Frames):**
  One unidirectional stream per encoded Annex-B H.264 frame:
  26-byte header: `[magic: u8 = 0x56][frame_id: u64 BE][pts_us: u64 BE][width: u16 BE][height: u16 BE][flags: u8 (bit0=IDR)][payload_len: u32 BE]` followed by raw Annex-B H.264 NAL units (SPS/PPS prepended to every IDR keyframe).

---

## 5. Host Security Guardrails
- **Session Isolation:** `rapc-agent` runs in Session 0 (`SYSTEM`), owning all keys and policy; it spawns `rapc-worker` inside the active console session over a per-launch, ACL-locked Windows Named Pipe with a 256-bit IPC token.
- **Lock Screen & UAC Support:** `rapc-worker` dynamically switches thread desktop via `OpenInputDesktop` / `SetThreadDesktop` and triggers `Ctrl+Alt+Del` via `SendSAS(FALSE)`.
- **Disconnect & Idle Safety:** Abrupt disconnect or idle timeout releases all held keys/mouse buttons immediately and optionally locks Windows (`LockWorkStation` / `WTSDisconnectSession`).
- **Local Panic Kill Switch:** Pressing `Ctrl+Alt+Pause` on the PC immediately kills any active remote session.
- **Audit Log:** Append-only JSON Lines (`audit.jsonl`) recording pairings, revocations, auth failures, session starts/ends, and power commands.
