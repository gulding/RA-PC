use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use rapc_protocol::{
    IPC_TAG_JSON, IPC_TAG_VIDEO_FRAME, MAX_IPC_FRAME_BYTES, VideoFrameHeader, WorkerIpcCommand,
    WorkerIpcEvent, constant_time_eq, generate_random_hex, read_raw_frame, write_raw_frame,
};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::mpsc;

pub enum WorkerMessage {
    Event(WorkerIpcEvent),
    VideoFrame {
        header: VideoFrameHeader,
        nal_bytes: Vec<u8>,
    },
}

pub struct WorkerSession {
    cmd_tx: mpsc::Sender<WorkerIpcCommand>,
    pub msg_rx: mpsc::Receiver<WorkerMessage>,
    child_pid: Option<u32>,
    _reader_task: tokio::task::JoinHandle<()>,
    _writer_task: tokio::task::JoinHandle<()>,
}

impl WorkerSession {
    /// Spawns `rapc-worker.exe` (inside the active console session when running as a Windows Service,
    /// or in the current session in dev foreground mode) and performs 256-bit authenticated Named Pipe IPC.
    pub async fn spawn(as_service: bool) -> Result<Self> {
        let pipe_name = format!(r"\\.\pipe\rapc-worker-{}", generate_random_hex(16));
        let ipc_token = generate_random_hex(32);

        let server = create_secured_pipe_server(&pipe_name, as_service)?;
        let worker_exe = locate_worker_exe()?;

        let child_pid = if as_service {
            Some(spawn_worker_in_active_session(&worker_exe, &pipe_name, &ipc_token)?)
        } else {
            let child = std::process::Command::new(&worker_exe)
                .args(["--pipe", &pipe_name])
                .env("RAPC_IPC_TOKEN", &ipc_token)
                .spawn()
                .with_context(|| format!("Failed to spawn {}", worker_exe.display()))?;
            Some(child.id())
        };

        // Wait up to 8 seconds for the worker to connect & authenticate
        tokio::time::timeout(Duration::from_secs(8), server.connect())
            .await
            .context("Timed out waiting for rapc-worker pipe connection")??;

        let (mut pipe_rx, mut pipe_tx) = tokio::io::split(server);

        // Verify 256-bit IPC auth token before allowing any messages
        let auth_raw = tokio::time::timeout(
            Duration::from_secs(5),
            read_raw_frame(&mut pipe_rx, MAX_IPC_FRAME_BYTES),
        )
        .await
        .context("Timed out waiting for rapc-worker IPC auth")??;

        if auth_raw.first().copied() != Some(IPC_TAG_JSON) {
            return Err(anyhow::anyhow!("Invalid IPC auth frame tag"));
        }
        let auth_cmd: WorkerIpcCommand = serde_json::from_slice(&auth_raw[1..])?;
        match auth_cmd {
            WorkerIpcCommand::Auth { token_hex }
                if constant_time_eq(token_hex.as_bytes(), ipc_token.as_bytes()) => {}
            _ => {
                return Err(anyhow::anyhow!(
                    "IPC authentication failed — rejected unauthorized pipe client"
                ));
            }
        }

        let (cmd_tx, mut cmd_rx) = mpsc::channel::<WorkerIpcCommand>(128);
        let (msg_tx, msg_rx) = mpsc::channel::<WorkerMessage>(64);

        let writer_task = tokio::spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                let mut payload = Vec::with_capacity(256);
                payload.push(IPC_TAG_JSON);
                if serde_json::to_writer(&mut payload, &cmd).is_err() {
                    continue;
                }
                if write_raw_frame(&mut pipe_tx, &payload, MAX_IPC_FRAME_BYTES)
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });

        let reader_task = tokio::spawn(async move {
            loop {
                let raw = match read_raw_frame(&mut pipe_rx, MAX_IPC_FRAME_BYTES).await {
                    Ok(r) => r,
                    Err(_) => break,
                };
                match raw.first().copied() {
                    Some(IPC_TAG_JSON) => {
                        if let Ok(evt) = serde_json::from_slice::<WorkerIpcEvent>(&raw[1..]) {
                            if msg_tx.send(WorkerMessage::Event(evt)).await.is_err() {
                                break;
                            }
                        }
                    }
                    Some(IPC_TAG_VIDEO_FRAME) => {
                        if raw.len() >= 1 + VideoFrameHeader::BYTE_LEN {
                            if let Some(hdr) =
                                VideoFrameHeader::decode(&raw[1..1 + VideoFrameHeader::BYTE_LEN])
                            {
                                let nal_start = 1 + VideoFrameHeader::BYTE_LEN;
                                let nal_end = nal_start + hdr.payload_len as usize;
                                if nal_end <= raw.len() {
                                    let nal_bytes = raw[nal_start..nal_end].to_vec();
                                    let msg = WorkerMessage::VideoFrame {
                                        header: hdr,
                                        nal_bytes,
                                    };
                                    if hdr.is_keyframe() {
                                        if msg_tx.send(msg).await.is_err() {
                                            break;
                                        }
                                    } else {
                                        let _ = msg_tx.try_send(msg);
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        });

        Ok(Self {
            cmd_tx,
            msg_rx,
            child_pid,
            _reader_task: reader_task,
            _writer_task: writer_task,
        })
    }

    pub async fn send(&self, cmd: WorkerIpcCommand) -> Result<()> {
        self.cmd_tx
            .send(cmd)
            .await
            .map_err(|_| anyhow::anyhow!("Worker command channel closed"))
    }

    pub fn try_send(&self, cmd: WorkerIpcCommand) {
        let _ = self.cmd_tx.try_send(cmd);
    }

    pub async fn shutdown(self) {
        let _ = self.cmd_tx.send(WorkerIpcCommand::Shutdown).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        if let Some(pid) = self.child_pid {
            terminate_pid_if_alive(pid);
        }
    }
}

fn locate_worker_exe() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("Cannot resolve current_exe")?;
    let dir = exe.parent().context("current_exe has no parent")?;
    let direct = dir.join("rapc-worker.exe");
    if direct.exists() {
        return Ok(direct);
    }
    // Cargo test runs binaries inside target/debug/deps/
    if let Some(parent) = dir.parent() {
        let fallback = parent.join("rapc-worker.exe");
        if fallback.exists() {
            return Ok(fallback);
        }
    }
    Err(anyhow::anyhow!(
        "rapc-worker.exe not found next to {} — build the full workspace first",
        exe.display()
    ))
}

#[cfg(windows)]
fn create_secured_pipe_server(pipe_name: &str, system_only: bool) -> Result<NamedPipeServer> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::core::PCWSTR;

    // SDDL: SYSTEM + Administrators full access in service mode; Owner + SYSTEM + Admins in dev mode
    let sddl = if system_only {
        "D:(A;;GA;;;SY)(A;;GA;;;BA)"
    } else {
        "D:(A;;GA;;;OW)(A;;GA;;;SY)(A;;GA;;;BA)"
    };
    let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
    let mut sd = PSECURITY_DESCRIPTOR::default();

    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(wide.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .context("ConvertStringSecurityDescriptorToSecurityDescriptorW failed")?;

        let mut sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };

        let res = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .in_buffer_size(256 * 1024)
            .out_buffer_size(1024 * 1024)
            .create_with_security_attributes_raw(pipe_name, &mut sa as *mut _ as *mut _);

        let _ = LocalFree(windows::Win32::Foundation::HLOCAL(sd.0));
        res.with_context(|| format!("Failed creating secured Named Pipe {pipe_name}"))
    }
}

/// Spawns `rapc-worker.exe` inside the active Windows console session (Lock Screen / Desktop / UAC)
/// by duplicating our SYSTEM token and assigning it to `WTSGetActiveConsoleSessionId()`.
#[cfg(windows)]
fn spawn_worker_in_active_session(
    worker_exe: &PathBuf,
    pipe_name: &str,
    ipc_token: &str,
) -> Result<u32> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        DuplicateTokenEx, SecurityIdentification, SetTokenInformation, TOKEN_ALL_ACCESS,
        TokenPrimary, TokenSessionId,
    };
    use windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
    use windows::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, GetCurrentProcess,
        OpenProcessToken, PROCESS_INFORMATION, STARTUPINFOW,
    };
    use windows::core::{PCWSTR, PWSTR};

    unsafe {
        let session_id = WTSGetActiveConsoleSessionId();
        if session_id == 0xFFFF_FFFF {
            return Err(anyhow::anyhow!("No active console session available"));
        }

        let mut cur_token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut cur_token)?;

        let mut dup_token = HANDLE::default();
        let dup_res = DuplicateTokenEx(
            cur_token,
            TOKEN_ALL_ACCESS,
            None,
            SecurityIdentification,
            TokenPrimary,
            &mut dup_token,
        );
        let _ = CloseHandle(cur_token);
        dup_res.context("DuplicateTokenEx failed")?;

        let set_res = SetTokenInformation(
            dup_token,
            TokenSessionId,
            &session_id as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        if let Err(e) = set_res {
            let _ = CloseHandle(dup_token);
            return Err(anyhow::anyhow!("SetTokenInformation(TokenSessionId) failed: {e}"));
        }

        // Build UTF-16 environment block inheriting current env + RAPC_IPC_TOKEN
        let mut env_block: Vec<u16> = Vec::new();
        for (k, v) in std::env::vars() {
            if k.eq_ignore_ascii_case("RAPC_IPC_TOKEN") {
                continue;
            }
            let entry = format!("{k}={v}");
            env_block.extend(entry.encode_utf16());
            env_block.push(0);
        }
        let tok_entry = format!("RAPC_IPC_TOKEN={ipc_token}");
        env_block.extend(tok_entry.encode_utf16());
        env_block.push(0);
        env_block.push(0);

        let mut desktop_wide: Vec<u16> = "winsta0\\default"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let cmdline = format!("\"{}\" --pipe \"{}\"", worker_exe.display(), pipe_name);
        let mut cmdline_wide: Vec<u16> =
            cmdline.encode_utf16().chain(std::iter::once(0)).collect();

        let si = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop_wide.as_mut_ptr()),
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();

        let res = CreateProcessAsUserW(
            dup_token,
            PCWSTR::null(),
            PWSTR(cmdline_wide.as_mut_ptr()),
            None,
            None,
            false,
            CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
            Some(env_block.as_ptr() as *const _),
            PCWSTR::null(),
            &si,
            &mut pi,
        );
        let _ = CloseHandle(dup_token);
        res.context("CreateProcessAsUserW failed for rapc-worker")?;

        let pid = pi.dwProcessId;
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
        tracing::info!(
            "Spawned rapc-worker (pid={pid}) inside active console session {session_id}"
        );
        Ok(pid)
    }
}

#[cfg(windows)]
fn terminate_pid_if_alive(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 0);
            let _ = CloseHandle(h);
        }
    }
}

#[cfg(not(windows))]
fn terminate_pid_if_alive(_pid: u32) {}
