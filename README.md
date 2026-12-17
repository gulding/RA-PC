# RA-PC — Secure Rust Remote Desktop & Anywhere PC Control

Standalone, security-hardened Phone-to-PC remote desktop and power control app built with **Rust** (Windows Service + GPU Capture/NVENC Worker + Shared Android QUIC/P2P Core) and **Kotlin + Jetpack Compose** (Android hardware `MediaCodec` viewer + Biometric/Keystore security).

> **Current Status:**
> - **Completed & Verified:** Windows `SYSTEM` Service (`RAPCAgent`), active-session DXGI Desktop Duplication + Media Foundation Hardware H.264 (`NVENC`) capture/encode worker (up to **120 FPS @ 1080p**), built-in pure-Rust **`iroh 1.7.0` Post-Quantum P2P QUIC** server & Android `arm64-v8a`/`x86_64` native core, **direct 4G/5G QR Pairing over Iroh P2P** (120s single-use window), **Smart Auto quality** (Wi-Fi → 1080p@90fps Best, 4G/5G → 720p@60fps Adaptive AIMD, plus manual Ultra 120fps), low-overhead PC optimizations (4 MiB UDP buffers, BBR congestion pacing, persistent NV12 pool, idle DXGI sleep), **DaisyUI v5 Dock & Thumb UI** with live **7-theme switcher** (`night`, `dim`, `dracula`, `business`, `forest`, `synthwave`, `nord`), and **In-App Full-Sensor Auto-Rotation** (Portrait Split-Trackpad + right-edge scroll strip ↔ Immersive Fullscreen Landscape).

---

## Security Architecture

- **Built-In Free Access From Anywhere (No VPN, No VPS, Zero Open Ports):** Embeds pure-Rust **`iroh` P2P QUIC** with **Post-Quantum hybrid TLS 1.3 (X25519 + ML-KEM-768)**, cryptographic Ed25519 `EndpointId` pinning, automatic UDP hole-punching, and zero-knowledge end-to-end encrypted relay fallback. Automatically uses Home Wi-Fi (LAN) when local and switches to P2P Anywhere on 4G/5G (optional manual WAN / Tailscale IP is also supported).
- **Single Audited Rust Transport Core:** Both the Windows host and Android client share `rapc-protocol` + `quinn`/`iroh`/`rustls` (compiled into `librapc_client_core.so` for `arm64-v8a` & `x86_64`), eliminating cross-language protocol drift.
- **Hardware-Backed Identity & Biometric Gate:** ECDSA P-256 private keys are generated inside **Android Keystore (TEE / StrongBox)** and never leave hardware. Starting a remote desktop session or sensitive power action prompts **Biometric / Device PIN** (`BiometricPrompt`) before signing a fresh 32-byte mutual challenge bound to the PC's pinned leaf TLS SHA-256 fingerprint.
- **Locked-Down Pairing & Replay Defense:** Pairing is off by default and opens only for **120 seconds (single-use 128-bit QR token)** when you run `rapc-agent pair` (works over both LAN HTTPS and built-in Iroh P2P). Enforces ±30s clock skew checks, a 60-second rolling nonce cache, and exponential per-peer brute-force lockout after 5 failures.
- **Windows Session Isolation (Lock Screen & UAC):** `rapc-agent` runs in Session 0 (`SYSTEM`), owning all keys (`%ProgramData%\RA-PC`, NTFS-locked to `SYSTEM`/`Administrators`), and spawns `rapc-worker` inside the active console session over an ACL-hardened Named Pipe authenticated with a per-launch 256-bit token — enabling Lock Screen unlock, UAC prompts, and `Ctrl+Alt+Del` (`SendSAS`).
- **Host Guardrails:**
  - Automatically releases all held keys/mouse buttons on disconnect or 10-minute idle timeout (opt-in `--auto-lock` flag available; manual **Lock** always available in-app).
  - **Local Panic Kill Switch:** Press **`Ctrl+Alt+Pause`** physically on the PC anytime to terminate an active remote session.
  - Single active session limit, View-Only safety toggle, explicit opt-in Clipboard Push/Pull, instant device revocation (`rapc-agent devices revoke <id>`), append-only JSONL audit log (`audit.jsonl`), and zero remote shell/command execution endpoints.

See [docs/protocol.md](docs/protocol.md) for the complete wire protocol and security specification.

---

## Repository Layout

```text
RA-PC/
├── rust/
│   ├── Cargo.toml
│   └── crates/
│       ├── rapc-protocol/      # Shared models, ECDSA P-256 auth, Pinned TLS 1.3 QUIC, framing, WoL
│       ├── rapc-worker/        # Windows active-session worker: DXGI + GDI fallback, MF Hardware H.264 (NVENC) + SW fallback, SendInput/SendSAS, Ctrl+Alt+Pause hotkey
│       ├── rapc-agent/         # Windows Service (RAPCAgent) + CLI: HTTPS pairing/power API (TCP 51830), Direct QUIC (UDP 51832), Built-In Iroh P2P, Named Pipe supervisor, audit log
│       └── rapc-client-core/   # Shared Rust QUIC + Iroh P2P client compiled to Android .so (JNI)
├── android-app/                # Native Kotlin + Jetpack Compose Material 3 app (com.rapc.app)
│   └── app/src/main/kotlin/com/rapc/app/
│       ├── crypto/             # Android Keystore ECDSA P-256, Pinned TLS 1.3, BiometricHelper
│       ├── nativecore/         # JNI bridge into librapc_client_core.so
│       ├── network/            # HTTPS pairing + LAN/WAN/Iroh P2P RPC failover, WoL sender
│       ├── remote/             # Hardware MediaCodec SurfaceView decoder, Trackpad/Touch gestures, PC Special Keys bar
│       └── ui/                 # Dashboard, QR scanner, PC settings, Security & Setup Guide
├── docs/protocol.md            # Wire format, QUIC/Iroh handshake, and security spec
└── build-all.ps1               # End-to-end Windows + Android build script
```

---

## Building From Source

### Prerequisites
- **Rust** (`rustup`, stable toolchain + Android targets `aarch64-linux-android`, `x86_64-linux-android`) and **`cargo-ndk`**
- **Java 17/21 LTS**, **Android SDK**, and **Android NDK** (`ANDROID_NDK_HOME`)
- Configure `android-app/local.properties` with `sdk.dir=<path-to-android-sdk>` (gitignored)

### One-Command Build (Windows PowerShell)
```powershell
.\build-all.ps1
```

Or build each component individually:
```powershell
# 1. Rust tests & Windows release binaries
cd rust
cargo test --workspace
cargo build --release -p rapc-agent -p rapc-worker

# 2. Cross-compile shared Rust Android client core
cargo ndk -t arm64-v8a -t x86_64 -P 26 -o ..\android-app\app\src\main\jniLibs build --release -p rapc-client-core

# 3. Android unit tests & APK
cd ..\android-app
.\gradlew.bat testDebugUnitTest assembleDebug
```

Build outputs:
- `rust/target/release/rapc-agent.exe`
- `rust/target/release/rapc-worker.exe`
- `android-app/app/build/outputs/apk/debug/app-debug.apk`

---

## Quick Start & CLI Reference

### Test in Foreground
```powershell
.\rust\target\release\rapc-agent.exe run --pair-on-start
```
*(Add `--dry-run` to stream a synthetic pattern without injecting input, or `--auto-lock` to lock Windows automatically on disconnect.)*

### Install as an Auto-Start Windows Service (Lock Screen, UAC & `Ctrl+Alt+Del`)
Run in **PowerShell as Administrator**:
```powershell
.\rust\target\release\rapc-agent.exe install
.\rust\target\release\rapc-agent.exe pair
```
This registers `RAPCAgent` as an Automatic `SYSTEM` Windows Service, restricts `%ProgramData%\RA-PC` NTFS ACLs to `SYSTEM` + `Administrators`, and creates Private-profile Windows Firewall rules for TCP `51830` and UDP `51832`.

### Useful Commands
```powershell
.\rust\target\release\rapc-worker.exe --self-test         # Benchmark DXGI + Hardware NVENC H.264
.\rust\target\release\rapc-agent.exe pair                 # Open a 120s single-use QR pairing window (LAN + P2P)
.\rust\target\release\rapc-agent.exe devices list         # List paired Android devices
.\rust\target\release\rapc-agent.exe devices revoke <id>  # Immediately revoke & disconnect a phone
.\rust\target\release\rapc-agent.exe kick                 # Immediately disconnect active remote session
.\rust\target\release\rapc-agent.exe uninstall            # Remove Windows Service & firewall rules
```

### Independent Side-by-Side Compatibility
RA-PC uses dedicated ports (`TCP 51830` / `UDP 51832`), mDNS service (`_rapc._tcp.local.`), Windows Service (`RAPCAgent`), data directory (`%ProgramData%\RA-PC`), and Android package (`com.rapc.app`), so it runs side-by-side with [PCON](https://github.com/gulding/PCON) with zero conflicts.
