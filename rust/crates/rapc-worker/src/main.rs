mod capture;
mod desktop;
mod encoder;
mod input;
mod panic_hotkey;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Parser;
use rapc_protocol::{
    DisplayInfo, IPC_TAG_JSON, IPC_TAG_VIDEO_FRAME, InputEvent, MAX_IPC_FRAME_BYTES,
    VIDEO_FLAG_KEYFRAME, VideoFrameHeader, WorkerIpcCommand, WorkerIpcEvent, read_raw_frame,
    write_raw_frame,
};
use tokio::net::windows::named_pipe::ClientOptions;
use tokio::sync::mpsc;

use crate::capture::{
    CaptureOutcome, Nv12Converter, ScreenCapturer, enable_dpi_awareness, enumerate_displays,
    fit_even_dimensions,
};
use crate::desktop::switch_to_input_desktop;
use crate::encoder::MfH264Encoder;
use crate::input::{InputInjector, get_clipboard_text, set_clipboard_text};

#[derive(Parser, Debug)]
#[command(name = "rapc-worker", about = "RA-PC Active-Session Capture & Input Worker")]
struct Cli {
    /// Named pipe path created by rapc-agent
    #[arg(long)]
    pipe: Option<String>,

    /// Run a local DXGI + Media Foundation H.264 NVENC benchmark self-test and exit
    #[arg(long)]
    self_test: bool,
}

#[derive(Debug, Clone)]
struct CaptureConfig {
    display_index: u32,
    max_width: u16,
    max_height: u16,
    target_fps: u8,
    bitrate_kbps: u32,
    dry_run: bool,
}

enum CaptureControl {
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
    Input(InputEvent),
    SetClipboard(String),
    GetClipboard,
    Shutdown,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    if cli.self_test {
        return run_self_test();
    }

    let pipe_name = cli
        .pipe
        .context("--pipe <path> is required when running as a worker")?;
    let ipc_token = std::env::var("RAPC_IPC_TOKEN")
        .context("RAPC_IPC_TOKEN environment variable missing")?;

    // Retry briefly while rapc-agent finishes listening on the pipe
    let mut client = None;
    for _ in 0..30 {
        match ClientOptions::new().open(&pipe_name) {
            Ok(c) => {
                client = Some(c);
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    let client = client.with_context(|| format!("Failed to open IPC pipe {pipe_name}"))?;
    let (mut pipe_rx, mut pipe_tx) = tokio::io::split(client);

    // Authenticate immediately with the per-launch 256-bit IPC token
    send_ipc_cmd(&mut pipe_tx, &WorkerIpcCommand::Auth { token_hex: ipc_token }).await?;

    // Wait for initial StartCapture command
    let start_cfg = loop {
        let raw = read_raw_frame(&mut pipe_rx, MAX_IPC_FRAME_BYTES).await?;
        if raw.first().copied() != Some(IPC_TAG_JSON) {
            continue;
        }
        let cmd: WorkerIpcCommand = serde_json::from_slice(&raw[1..])?;
        match cmd {
            WorkerIpcCommand::StartCapture {
                display_index,
                max_width,
                max_height,
                target_fps,
                bitrate_kbps,
                dry_run,
            } => {
                break CaptureConfig {
                    display_index,
                    max_width,
                    max_height,
                    target_fps,
                    bitrate_kbps,
                    dry_run,
                };
            }
            WorkerIpcCommand::Shutdown => return Ok(()),
            _ => {}
        }
    };

    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(32);
    let (ctrl_tx, ctrl_rx) = std::sync::mpsc::channel::<CaptureControl>();
    let (panic_tx, mut panic_rx) = mpsc::unbounded_channel::<()>();
    let running = Arc::new(AtomicBool::new(true));

    panic_hotkey::spawn_panic_hotkey_listener(panic_tx);

    // Spawn dedicated OS thread for COM / DXGI / Media Foundation / SendInput
    let running_worker = running.clone();
    let out_tx_worker = out_tx.clone();
    let worker_handle = std::thread::spawn(move || {
        run_capture_and_input_thread(start_cfg, ctrl_rx, out_tx_worker, running_worker);
    });

    // Forward outgoing IPC events & video frames to rapc-agent
    let writer_task = tokio::spawn(async move {
        while let Some(payload) = out_rx.recv().await {
            if write_raw_frame(&mut pipe_tx, &payload, MAX_IPC_FRAME_BYTES)
                .await
                .is_err()
            {
                break;
            }
        }
    });

    // Forward panic hotkey events
    let out_tx_panic = out_tx.clone();
    let ctrl_tx_panic = ctrl_tx.clone();
    let running_panic = running.clone();
    let panic_task = tokio::spawn(async move {
        if panic_rx.recv().await.is_some() {
            let _ = send_event_channel(&out_tx_panic, &WorkerIpcEvent::PanicKillTriggered);
            let _ = ctrl_tx_panic.send(CaptureControl::Shutdown);
            running_panic.store(false, Ordering::SeqCst);
        }
    });

    // Read commands from rapc-agent until shutdown or disconnect
    while running.load(Ordering::SeqCst) {
        let raw = match read_raw_frame(&mut pipe_rx, MAX_IPC_FRAME_BYTES).await {
            Ok(r) => r,
            Err(_) => break,
        };
        if raw.first().copied() != Some(IPC_TAG_JSON) {
            continue;
        }
        let cmd: WorkerIpcCommand = match serde_json::from_slice(&raw[1..]) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("Invalid IPC command JSON: {e}");
                continue;
            }
        };
        match cmd {
            WorkerIpcCommand::UpdateQuality {
                max_width,
                max_height,
                target_fps,
                bitrate_kbps,
            } => {
                let _ = ctrl_tx.send(CaptureControl::UpdateQuality {
                    max_width,
                    max_height,
                    target_fps,
                    bitrate_kbps,
                });
            }
            WorkerIpcCommand::SelectDisplay { display_index } => {
                let _ = ctrl_tx.send(CaptureControl::SelectDisplay { display_index });
            }
            WorkerIpcCommand::RequestKeyframe => {
                let _ = ctrl_tx.send(CaptureControl::RequestKeyframe);
            }
            WorkerIpcCommand::Input { event } => {
                let _ = ctrl_tx.send(CaptureControl::Input(event));
            }
            WorkerIpcCommand::SetClipboard { text } => {
                let _ = ctrl_tx.send(CaptureControl::SetClipboard(text));
            }
            WorkerIpcCommand::GetClipboard => {
                let _ = ctrl_tx.send(CaptureControl::GetClipboard);
            }
            WorkerIpcCommand::Shutdown => {
                let _ = ctrl_tx.send(CaptureControl::Shutdown);
                break;
            }
            _ => {}
        }
    }

    running.store(false, Ordering::SeqCst);
    let _ = ctrl_tx.send(CaptureControl::Shutdown);
    let _ = worker_handle.join();
    panic_task.abort();
    drop(out_tx);
    let _ = writer_task.await;
    Ok(())
}

async fn send_ipc_cmd<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    cmd: &WorkerIpcCommand,
) -> Result<()> {
    let mut payload = Vec::with_capacity(128);
    payload.push(IPC_TAG_JSON);
    serde_json::to_writer(&mut payload, cmd)?;
    write_raw_frame(writer, &payload, MAX_IPC_FRAME_BYTES).await?;
    Ok(())
}

fn send_event_channel(tx: &mpsc::Sender<Vec<u8>>, evt: &WorkerIpcEvent) -> bool {
    let mut payload = Vec::with_capacity(256);
    payload.push(IPC_TAG_JSON);
    if serde_json::to_writer(&mut payload, evt).is_err() {
        return false;
    }
    tx.blocking_send(payload).is_ok()
}

fn send_video_channel(
    tx: &mpsc::Sender<Vec<u8>>,
    header: VideoFrameHeader,
    nal_bytes: &[u8],
) -> bool {
    let mut payload = Vec::with_capacity(1 + VideoFrameHeader::BYTE_LEN + nal_bytes.len());
    payload.push(IPC_TAG_VIDEO_FRAME);
    payload.extend_from_slice(&header.encode());
    payload.extend_from_slice(nal_bytes);
    // Use try_send for non-keyframes so backpressure never blocks input handling!
    if header.is_keyframe() {
        tx.blocking_send(payload).is_ok()
    } else {
        tx.try_send(payload).is_ok()
    }
}

#[cfg(windows)]
struct HighResTimerGuard;

#[cfg(windows)]
impl HighResTimerGuard {
    fn acquire() -> Self {
        unsafe {
            let _ = windows::Win32::Media::timeBeginPeriod(1);
        }
        Self
    }
}

#[cfg(windows)]
impl Drop for HighResTimerGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Media::timeEndPeriod(1);
        }
    }
}

fn run_capture_and_input_thread(
    mut cfg: CaptureConfig,
    ctrl_rx: std::sync::mpsc::Receiver<CaptureControl>,
    out_tx: mpsc::Sender<Vec<u8>>,
    running: Arc<AtomicBool>,
) {
    #[cfg(windows)]
    let _timer_guard = HighResTimerGuard::acquire();
    enable_dpi_awareness();
    let _ = switch_to_input_desktop();
    let mut displays: Vec<DisplayInfo> = enumerate_displays();
    if displays.is_empty() {
        displays.push(DisplayInfo {
            index: 0,
            name: "Primary".into(),
            width: 1920,
            height: 1080,
            left: 0,
            top: 0,
            primary: true,
        });
    }
    if (cfg.display_index as usize) >= displays.len() {
        cfg.display_index = 0;
    }

    let mut capturer = if cfg.dry_run {
        None
    } else {
        Some(ScreenCapturer::open(
            cfg.display_index,
            &displays[cfg.display_index as usize],
        ))
    };

    let (src_w, src_h) = capturer
        .as_ref()
        .map(|c| c.dimensions())
        .unwrap_or_else(|| {
            let d = &displays[cfg.display_index as usize];
            (d.width, d.height)
        });
    let (mut enc_w, mut enc_h) = fit_even_dimensions(src_w, src_h, cfg.max_width, cfg.max_height);

    let mut encoder = match MfH264Encoder::new(enc_w, enc_h, cfg.target_fps, cfg.bitrate_kbps) {
        Ok(e) => e,
        Err(e) => {
            let _ = send_event_channel(
                &out_tx,
                &WorkerIpcEvent::Error {
                    message: format!("H.264 encoder initialization failed: {e:#}"),
                },
            );
            return;
        }
    };

    let _ = send_event_channel(
        &out_tx,
        &WorkerIpcEvent::Ready {
            displays: displays.clone(),
            active_display: cfg.display_index,
            encoder_name: encoder.encoder_name().to_string(),
            width: enc_w,
            height: enc_h,
        },
    );

    let mut injector = InputInjector::new(cfg.dry_run);
    let nv12_conv = Nv12Converter::new(3);
    let mut nv12_buf = Vec::new();
    let mut frame_id = 0u64;
    let mut force_keyframe = true;
    let start_instant = Instant::now();
    let mut last_desktop_check = Instant::now();
    let mut last_present = Instant::now();
    let mut next_frame_due = Instant::now();

    while running.load(Ordering::SeqCst) {
        // Drain all pending input & control commands with minimal latency
        while let Ok(ctrl) = ctrl_rx.try_recv() {
            match ctrl {
                CaptureControl::Input(ev) => {
                    let active_disp = displays.get(cfg.display_index as usize);
                    injector.inject(&ev, active_disp);
                }
                CaptureControl::RequestKeyframe => {
                    force_keyframe = true;
                }
                CaptureControl::UpdateQuality {
                    max_width,
                    max_height,
                    target_fps,
                    bitrate_kbps,
                } => {
                    cfg.max_width = max_width;
                    cfg.max_height = max_height;
                    cfg.target_fps = target_fps.clamp(5, 120);
                    cfg.bitrate_kbps = bitrate_kbps.clamp(300, 50_000);

                    let (cur_sw, cur_sh) = capturer
                        .as_ref()
                        .map(|c| c.dimensions())
                        .unwrap_or((src_w, src_h));
                    let (nw, nh) = fit_even_dimensions(cur_sw, cur_sh, cfg.max_width, cfg.max_height);
                    if nw != enc_w || nh != enc_h || cfg.target_fps != encoder.fps() {
                        if let Ok(new_enc) =
                            MfH264Encoder::new(nw, nh, cfg.target_fps, cfg.bitrate_kbps)
                        {
                            encoder = new_enc;
                            enc_w = nw;
                            enc_h = nh;
                            force_keyframe = true;
                            let _ = send_event_channel(
                                &out_tx,
                                &WorkerIpcEvent::ConfigChanged {
                                    displays: displays.clone(),
                                    active_display: cfg.display_index,
                                    encoder_name: encoder.encoder_name().to_string(),
                                    width: enc_w,
                                    height: enc_h,
                                },
                            );
                        }
                    } else {
                        encoder.update_bitrate(cfg.bitrate_kbps);
                    }
                }
                CaptureControl::SelectDisplay { display_index } => {
                    displays = enumerate_displays();
                    if (display_index as usize) < displays.len() {
                        cfg.display_index = display_index;
                        if !cfg.dry_run {
                            capturer = Some(ScreenCapturer::open(
                                cfg.display_index,
                                &displays[cfg.display_index as usize],
                            ));
                        }
                        if let Some(d) = displays.get(cfg.display_index as usize) {
                            let (nw, nh) = fit_even_dimensions(
                                d.width,
                                d.height,
                                cfg.max_width,
                                cfg.max_height,
                            );
                            if let Ok(new_enc) =
                                MfH264Encoder::new(nw, nh, cfg.target_fps, cfg.bitrate_kbps)
                            {
                                encoder = new_enc;
                                enc_w = nw;
                                enc_h = nh;
                                force_keyframe = true;
                                let _ = send_event_channel(
                                    &out_tx,
                                    &WorkerIpcEvent::ConfigChanged {
                                        displays: displays.clone(),
                                        active_display: cfg.display_index,
                                        encoder_name: encoder.encoder_name().to_string(),
                                        width: enc_w,
                                        height: enc_h,
                                    },
                                );
                            }
                        }
                    }
                }
                CaptureControl::SetClipboard(text) => {
                    if !cfg.dry_run {
                        let _ = set_clipboard_text(&text);
                    }
                }
                CaptureControl::GetClipboard => {
                    let text = if cfg.dry_run {
                        "RA-PC dry-run clipboard".to_string()
                    } else {
                        get_clipboard_text().unwrap_or_default()
                    };
                    let _ = send_event_channel(&out_tx, &WorkerIpcEvent::ClipboardData { text });
                }
                CaptureControl::Shutdown => {
                    injector.release_all();
                    running.store(false, Ordering::SeqCst);
                    return;
                }
            }
        }

        // Periodically check for Lock Screen / UAC desktop switches
        if !cfg.dry_run && last_desktop_check.elapsed() >= Duration::from_millis(500) {
            last_desktop_check = Instant::now();
            if matches!(switch_to_input_desktop(), Ok(true)) {
                capturer = Some(ScreenCapturer::open(
                    cfg.display_index,
                    &displays[cfg.display_index as usize],
                ));
                force_keyframe = true;
            }
        }

        // Microsecond-accurate frame pacing + low-CPU kernel sleep when desktop is static
        let frame_interval = Duration::from_micros((1_000_000u64 / cfg.target_fps.max(1) as u64).max(4_000));
        let now = Instant::now();
        let desktop_idle = last_present.elapsed() > Duration::from_millis(350);
        let wait_ms = if now < next_frame_due {
            let rem = next_frame_due - now;
            if rem > Duration::from_millis(2) {
                std::thread::sleep(rem - Duration::from_millis(1));
                continue;
            }
            1u32
        } else if desktop_idle && !force_keyframe {
            // Zero-CPU kernel sleep inside DXGI until a pixel or mouse cursor actually changes
            33u32
        } else {
            (frame_interval.as_millis() as u32).clamp(4, 16)
        };
        next_frame_due = Instant::now() + frame_interval;

        // Acquire BGRA frame (real DXGI or synthetic dry-run test pattern)
        let bgra_opt: Option<(u16, u16, Vec<u8>)> = if cfg.dry_run {
            Some(generate_dry_run_frame(enc_w, enc_h, frame_id))
        } else {
            if capturer.is_none() {
                let _ = switch_to_input_desktop();
                capturer = Some(ScreenCapturer::open(
                    cfg.display_index,
                    &displays[cfg.display_index as usize],
                ));
                force_keyframe = true;
            }
            if let Some(cap) = capturer.as_mut() {
                match cap.capture_frame(wait_ms) {
                    Ok(CaptureOutcome::Frame {
                        width,
                        height,
                        bgra,
                    }) => Some((width, height, bgra)),
                    Ok(CaptureOutcome::Timeout) => {
                        if force_keyframe {
                            let (cw, ch) = cap.dimensions();
                            cap.last_frame_with_cursor().map(|b| (cw, ch, b))
                        } else {
                            None
                        }
                    }
                    Ok(CaptureOutcome::AccessLost) => {
                        tracing::info!("DXGI access lost (desktop/mode change); reacquiring");
                        let _ = switch_to_input_desktop();
                        capturer = Some(ScreenCapturer::open(
                            cfg.display_index,
                            &displays[cfg.display_index as usize],
                        ));
                        force_keyframe = true;
                        None
                    }
                    Err(e) => {
                        tracing::warn!("DXGI capture error: {e:#}");
                        capturer = None;
                        std::thread::sleep(Duration::from_millis(100));
                        None
                    }
                }
            } else {
                std::thread::sleep(Duration::from_millis(100));
                None
            }
        };

        let Some((fw, fh, bgra)) = bgra_opt else {
            continue;
        };
        last_present = Instant::now();

        // Recreate encoder if monitor resolution changed dynamically
        let (target_w, target_h) = fit_even_dimensions(fw, fh, cfg.max_width, cfg.max_height);
        if target_w != enc_w || target_h != enc_h {
            if let Ok(new_enc) =
                MfH264Encoder::new(target_w, target_h, cfg.target_fps, cfg.bitrate_kbps)
            {
                encoder = new_enc;
                enc_w = target_w;
                enc_h = target_h;
                force_keyframe = true;
                let _ = send_event_channel(
                    &out_tx,
                    &WorkerIpcEvent::ConfigChanged {
                        displays: displays.clone(),
                        active_display: cfg.display_index,
                        encoder_name: encoder.encoder_name().to_string(),
                        width: enc_w,
                        height: enc_h,
                    },
                );
            }
        }

        nv12_conv.convert(
            &bgra,
            fw as usize,
            fh as usize,
            enc_w as usize,
            enc_h as usize,
            &mut nv12_buf,
        );
        if let Some(cap) = capturer.as_mut() {
            cap.recycle_buffer(bgra);
        }

        let pts_us = start_instant.elapsed().as_micros() as u64;
        match encoder.encode_nv12(&nv12_buf, pts_us, force_keyframe) {
            Ok(Some(encoded)) => {
                frame_id += 1;
                if encoded.is_keyframe {
                    force_keyframe = false;
                }
                let hdr = VideoFrameHeader {
                    frame_id,
                    pts_us,
                    width: enc_w,
                    height: enc_h,
                    flags: if encoded.is_keyframe {
                        VIDEO_FLAG_KEYFRAME
                    } else {
                        0
                    },
                    payload_len: encoded.data.len() as u32,
                };
                if !send_video_channel(&out_tx, hdr, &encoded.data) && hdr.is_keyframe() {
                    break;
                }
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!("H.264 encode frame error: {e:#}");
            }
        }
    }

    injector.release_all();
}

fn generate_dry_run_frame(w: u16, h: u16, tick: u64) -> (u16, u16, Vec<u8>) {
    let wi = w as usize;
    let hi = h as usize;
    let mut bgra = vec![0u8; wi * hi * 4];
    let shift = ((tick * 4) % 256) as u8;
    for y in 0..hi {
        for x in 0..wi {
            let idx = (y * wi + x) * 4;
            bgra[idx] = ((x * 255 / wi.max(1)) as u8).wrapping_add(shift);
            bgra[idx + 1] = (y * 255 / hi.max(1)) as u8;
            bgra[idx + 2] = 40;
            bgra[idx + 3] = 255;
        }
    }
    (w, h, bgra)
}

fn run_self_test() -> Result<()> {
    enable_dpi_awareness();
    let _ = switch_to_input_desktop();
    let displays = enumerate_displays();
    println!("Detected displays ({}):", displays.len());
    for d in &displays {
        println!(
            "  [{}] {} — {}x{} at ({}, {}) primary={}",
            d.index, d.name, d.width, d.height, d.left, d.top, d.primary
        );
    }

    let primary = displays.first().cloned().unwrap_or(DisplayInfo {
        index: 0,
        name: "Primary".into(),
        width: 1920,
        height: 1080,
        left: 0,
        top: 0,
        primary: true,
    });
    let mut capturer = ScreenCapturer::open(0, &primary);
    let (w, h) = capturer.dimensions();
    let (ew, eh) = fit_even_dimensions(w, h, 1920, 1080);
    let mut encoder = MfH264Encoder::new(ew, eh, 120, 18000).context("MF H.264 init failed")?;
    println!(
        "Capture backend: {} | Encoder: '{}' ({}x{} -> {}x{} @ 120fps target)",
        capturer.backend_name(),
        encoder.encoder_name(),
        w,
        h,
        ew,
        eh
    );

    let nv12_conv = Nv12Converter::new(3);
    let mut nv12 = Vec::new();
    let mut encoded_frames = 0u32;
    let mut total_bytes = 0usize;
    let t0 = Instant::now();

    for i in 0..60u64 {
        let frame_bgra = match capturer.capture_frame(8)? {
            CaptureOutcome::Frame { bgra, .. } => bgra,
            CaptureOutcome::Timeout => capturer
                .last_frame_with_cursor()
                .unwrap_or_else(|| vec![128u8; (w as usize) * (h as usize) * 4]),
            CaptureOutcome::AccessLost => break,
        };
        nv12_conv.convert(
            &frame_bgra,
            w as usize,
            h as usize,
            ew as usize,
            eh as usize,
            &mut nv12,
        );
        capturer.recycle_buffer(frame_bgra);
        if let Some(enc) = encoder.encode_nv12(&nv12, i * 8_333, i == 0)? {
            encoded_frames += 1;
            total_bytes += enc.data.len();
        }
    }
    let elapsed = t0.elapsed();
    let ms_per_frame = elapsed.as_secs_f64() * 1000.0 / encoded_frames.max(1) as f64;
    let achieved_fps = 1000.0 / ms_per_frame.max(0.01);
    println!(
        "Self-test complete: {encoded_frames} H.264 frames ({total_bytes} bytes) in {:.1} ms ({:.2} ms/frame ≈ {:.1} FPS)",
        elapsed.as_secs_f64() * 1000.0,
        ms_per_frame,
        achieved_fps
    );
    Ok(())
}
