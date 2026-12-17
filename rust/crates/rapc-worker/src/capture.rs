use anyhow::{Context, Result};
use rapc_protocol::DisplayInfo;

#[cfg(windows)]
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
#[cfg(windows)]
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
    D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
#[cfg(windows)]
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    DXGI_OUTDUPL_POINTER_SHAPE_INFO, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR,
    DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME,
    IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
#[cfg(windows)]
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
#[cfg(windows)]
use windows::core::Interface;

#[cfg(windows)]
pub fn enable_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[cfg(not(windows))]
pub fn enable_dpi_awareness() {}

/// Fallback desktop capturer using Win32 GDI BitBlt -> BGRA when DXGI Desktop Duplication
/// returns E_ACCESSDENIED (e.g. non-SYSTEM foreground run during lock/UAC or certain virtual displays).
#[cfg(windows)]
pub struct GdiCapturer {
    left: i32,
    top: i32,
    width: u16,
    height: u16,
}

#[cfg(windows)]
impl GdiCapturer {
    pub fn new(display: &DisplayInfo) -> Self {
        Self {
            left: display.left,
            top: display.top,
            width: display.width.max(16),
            height: display.height.max(16),
        }
    }

    pub fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    pub fn capture_frame(&self) -> Result<CaptureOutcome> {
        let w = self.width as i32;
        let h = self.height as i32;
        let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];

        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return Err(anyhow::anyhow!("GetDC(NULL) failed"));
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bmp = CreateCompatibleBitmap(screen_dc, w, h);
            let old = SelectObject(mem_dc, bmp);

            let blit_ok = BitBlt(mem_dc, 0, 0, w, h, screen_dc, self.left, self.top, SRCCOPY);
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down BGRA
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let lines = if blit_ok.is_ok() {
                GetDIBits(
                    mem_dc,
                    bmp,
                    0,
                    h as u32,
                    Some(bgra.as_mut_ptr() as *mut _),
                    &mut bmi,
                    DIB_RGB_COLORS,
                )
            } else {
                0
            };

            SelectObject(mem_dc, old);
            let _ = DeleteObject(bmp);
            let _ = DeleteDC(mem_dc);
            ReleaseDC(None, screen_dc);

            if lines == 0 {
                return Err(anyhow::anyhow!("GDI BitBlt/GetDIBits captured 0 scanlines"));
            }
        }

        Ok(CaptureOutcome::Frame {
            width: self.width,
            height: self.height,
            bgra,
        })
    }
}

/// Unified screen capturer: prefers hardware DXGI Desktop Duplication, falls back cleanly to GDI BitBlt.
#[cfg(windows)]
pub enum ScreenCapturer {
    Dxgi(DxgiCapturer),
    Gdi(GdiCapturer),
}

#[cfg(windows)]
impl ScreenCapturer {
    pub fn open(display_index: u32, display_fallback: &DisplayInfo) -> Self {
        enable_dpi_awareness();
        match DxgiCapturer::new(display_index) {
            Ok(dxgi) => {
                tracing::info!("Using hardware DXGI Desktop Duplication capture");
                Self::Dxgi(dxgi)
            }
            Err(e) => {
                tracing::warn!("DXGI Desktop Duplication unavailable ({e:#}); falling back to GDI BitBlt capture");
                Self::Gdi(GdiCapturer::new(display_fallback))
            }
        }
    }

    pub fn backend_name(&self) -> &'static str {
        match self {
            Self::Dxgi(_) => "DXGI Desktop Duplication",
            Self::Gdi(_) => "GDI BitBlt (fallback)",
        }
    }

    pub fn dimensions(&self) -> (u16, u16) {
        match self {
            Self::Dxgi(c) => c.dimensions(),
            Self::Gdi(c) => c.dimensions(),
        }
    }

    pub fn last_frame_with_cursor(&self) -> Option<Vec<u8>> {
        match self {
            Self::Dxgi(c) => c.last_frame_with_cursor(),
            Self::Gdi(c) => match c.capture_frame() {
                Ok(CaptureOutcome::Frame { bgra, .. }) => Some(bgra),
                _ => None,
            },
        }
    }

    pub fn capture_frame(&mut self, timeout_ms: u32) -> Result<CaptureOutcome> {
        match self {
            Self::Dxgi(c) => c.capture_frame(timeout_ms),
            Self::Gdi(c) => c.capture_frame(),
        }
    }

    pub fn recycle_buffer(&mut self, buf: Vec<u8>) {
        if let Self::Dxgi(c) = self {
            c.recycle_buffer(buf);
        }
    }
}

pub enum CaptureOutcome {
    Frame {
        width: u16,
        height: u16,
        bgra: Vec<u8>,
    },
    Timeout,
    AccessLost,
}

#[derive(Default)]
struct PointerState {
    visible: bool,
    x: i32,
    y: i32,
    shape_type: u32,
    width: u32,
    height: u32,
    pitch: u32,
    shape_bytes: Vec<u8>,
}

impl PointerState {
    fn composite_onto_bgra(&self, dst: &mut [u8], frame_w: usize, frame_h: usize) {
        if !self.visible || self.shape_bytes.is_empty() || self.width == 0 || self.height == 0 {
            return;
        }
        let pw = self.width as i32;
        let ph = if self.shape_type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32 {
            (self.height / 2) as i32
        } else {
            self.height as i32
        };

        for row in 0..ph {
            let dy = self.y + row;
            if dy < 0 || dy >= frame_h as i32 {
                continue;
            }
            for col in 0..pw {
                let dx = self.x + col;
                if dx < 0 || dx >= frame_w as i32 {
                    continue;
                }
                let dst_idx = ((dy as usize) * frame_w + (dx as usize)) * 4;
                if dst_idx + 3 >= dst.len() {
                    continue;
                }

                if self.shape_type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR.0 as u32 {
                    let src_idx = (row as usize) * (self.pitch as usize) + (col as usize) * 4;
                    if src_idx + 3 >= self.shape_bytes.len() {
                        continue;
                    }
                    let sb = self.shape_bytes[src_idx] as u32;
                    let sg = self.shape_bytes[src_idx + 1] as u32;
                    let sr = self.shape_bytes[src_idx + 2] as u32;
                    let sa = self.shape_bytes[src_idx + 3] as u32;
                    if sa == 0 {
                        continue;
                    }
                    let inv = 255 - sa;
                    dst[dst_idx] = ((sb * sa + dst[dst_idx] as u32 * inv) / 255) as u8;
                    dst[dst_idx + 1] = ((sg * sa + dst[dst_idx + 1] as u32 * inv) / 255) as u8;
                    dst[dst_idx + 2] = ((sr * sa + dst[dst_idx + 2] as u32 * inv) / 255) as u8;
                } else if self.shape_type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 as u32 {
                    let src_idx = (row as usize) * (self.pitch as usize) + (col as usize) * 4;
                    if src_idx + 3 >= self.shape_bytes.len() {
                        continue;
                    }
                    let mask = self.shape_bytes[src_idx + 3];
                    if mask == 0 {
                        dst[dst_idx] = self.shape_bytes[src_idx];
                        dst[dst_idx + 1] = self.shape_bytes[src_idx + 1];
                        dst[dst_idx + 2] = self.shape_bytes[src_idx + 2];
                    } else {
                        dst[dst_idx] ^= self.shape_bytes[src_idx];
                        dst[dst_idx + 1] ^= self.shape_bytes[src_idx + 1];
                        dst[dst_idx + 2] ^= self.shape_bytes[src_idx + 2];
                    }
                } else if self.shape_type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32 {
                    let byte_col = (col / 8) as usize;
                    let bit = 7 - (col % 8);
                    let and_idx = (row as usize) * (self.pitch as usize) + byte_col;
                    let xor_idx = ((row + ph) as usize) * (self.pitch as usize) + byte_col;
                    if xor_idx >= self.shape_bytes.len() {
                        continue;
                    }
                    let and_bit = (self.shape_bytes[and_idx] >> bit) & 1;
                    let xor_bit = (self.shape_bytes[xor_idx] >> bit) & 1;
                    match (and_bit, xor_bit) {
                        (0, 0) => {
                            dst[dst_idx] = 0;
                            dst[dst_idx + 1] = 0;
                            dst[dst_idx + 2] = 0;
                        }
                        (0, 1) => {
                            dst[dst_idx] = 255;
                            dst[dst_idx + 1] = 255;
                            dst[dst_idx + 2] = 255;
                        }
                        (1, 1) => {
                            dst[dst_idx] ^= 255;
                            dst[dst_idx + 1] ^= 255;
                            dst[dst_idx + 2] ^= 255;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
pub fn enumerate_displays() -> Vec<DisplayInfo> {
    let mut displays = Vec::new();
    let factory: IDXGIFactory1 = match unsafe { CreateDXGIFactory1() } {
        Ok(f) => f,
        Err(_) => return displays,
    };

    let mut global_idx = 0u32;
    let mut adapter_idx = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(adapter_idx) } {
        adapter_idx += 1;
        let mut output_idx = 0u32;
        while let Ok(output) = unsafe { adapter.EnumOutputs(output_idx) } {
            output_idx += 1;
            if let Ok(desc) = unsafe { output.GetDesc() } {
                if !desc.AttachedToDesktop.as_bool() {
                    continue;
                }
                let r = desc.DesktopCoordinates;
                let w = (r.right - r.left).max(0) as u16;
                let h = (r.bottom - r.top).max(0) as u16;
                if w == 0 || h == 0 {
                    continue;
                }
                let raw_name = desc.DeviceName;
                let end = raw_name.iter().position(|&c| c == 0).unwrap_or(raw_name.len());
                let name = String::from_utf16_lossy(&raw_name[..end]);
                displays.push(DisplayInfo {
                    index: global_idx,
                    name,
                    width: w,
                    height: h,
                    left: r.left,
                    top: r.top,
                    primary: r.left == 0 && r.top == 0,
                });
                global_idx += 1;
            }
        }
    }
    displays
}

#[cfg(windows)]
pub struct DxgiCapturer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    staging: Option<ID3D11Texture2D>,
    width: u16,
    height: u16,
    last_bgra: Vec<u8>,
    scratch_bgra: Vec<u8>,
    pointer: PointerState,
}

#[cfg(windows)]
impl DxgiCapturer {
    pub fn new(display_index: u32) -> Result<Self> {
        let factory: IDXGIFactory1 =
            unsafe { CreateDXGIFactory1() }.context("CreateDXGIFactory1 failed")?;

        let mut target: Option<(IDXGIAdapter1, IDXGIOutput1, u16, u16)> = None;
        let mut current_idx = 0u32;
        let mut adapter_idx = 0u32;
        while let Ok(adapter) = unsafe { factory.EnumAdapters1(adapter_idx) } {
            adapter_idx += 1;
            let mut output_idx = 0u32;
            while let Ok(output) = unsafe { adapter.EnumOutputs(output_idx) } {
                output_idx += 1;
                if let Ok(desc) = unsafe { output.GetDesc() } {
                    if !desc.AttachedToDesktop.as_bool() {
                        continue;
                    }
                    let r = desc.DesktopCoordinates;
                    let w = (r.right - r.left).max(0) as u16;
                    let h = (r.bottom - r.top).max(0) as u16;
                    if w == 0 || h == 0 {
                        continue;
                    }
                    if current_idx == display_index {
                        let output1: IDXGIOutput1 = output.cast()?;
                        target = Some((adapter.clone(), output1, w, h));
                        break;
                    }
                    current_idx += 1;
                }
            }
            if target.is_some() {
                break;
            }
        }

        let (adapter, output1, width, height) = target
            .ok_or_else(|| anyhow::anyhow!("Display index {display_index} not found"))?;

        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let feature_levels = [D3D_FEATURE_LEVEL_11_0];
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;

        unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                None,
                flags,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .context("D3D11CreateDevice failed")?;
        }

        let device = device.context("D3D11CreateDevice returned null device")?;
        let context = context.context("D3D11CreateDevice returned null context")?;
        let duplication = unsafe { output1.DuplicateOutput(&device) }
            .context("IDXGIOutput1::DuplicateOutput failed")?;

        Ok(Self {
            device,
            context,
            duplication,
            staging: None,
            width,
            height,
            last_bgra: vec![0u8; (width as usize) * (height as usize) * 4],
            scratch_bgra: vec![0u8; (width as usize) * (height as usize) * 4],
            pointer: PointerState::default(),
        })
    }

    pub fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    pub fn last_frame_with_cursor(&self) -> Option<Vec<u8>> {
        if self.last_bgra.is_empty() {
            return None;
        }
        let mut copy = self.last_bgra.clone();
        self.pointer
            .composite_onto_bgra(&mut copy, self.width as usize, self.height as usize);
        Some(copy)
    }

    pub fn capture_frame(&mut self, timeout_ms: u32) -> Result<CaptureOutcome> {
        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;

        let acquire = unsafe {
            self.duplication
                .AcquireNextFrame(timeout_ms, &mut frame_info, &mut resource)
        };

        if let Err(err) = acquire {
            if err.code() == DXGI_ERROR_WAIT_TIMEOUT {
                return Ok(CaptureOutcome::Timeout);
            }
            if err.code() == DXGI_ERROR_ACCESS_LOST {
                return Ok(CaptureOutcome::AccessLost);
            }
            return Err(anyhow::anyhow!("AcquireNextFrame failed: {err:?}"));
        }

        // Update mouse pointer position & shape if reported
        if frame_info.LastMouseUpdateTime != 0 {
            self.pointer.visible = frame_info.PointerPosition.Visible.as_bool();
            self.pointer.x = frame_info.PointerPosition.Position.x;
            self.pointer.y = frame_info.PointerPosition.Position.y;
        }

        if frame_info.PointerShapeBufferSize > 0 {
            let mut shape_buf = vec![0u8; frame_info.PointerShapeBufferSize as usize];
            let mut required = 0u32;
            let mut shape_info = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
            let shape_res = unsafe {
                self.duplication.GetFramePointerShape(
                    shape_buf.len() as u32,
                    shape_buf.as_mut_ptr() as *mut _,
                    &mut required,
                    &mut shape_info,
                )
            };
            if shape_res.is_ok() {
                shape_buf.truncate(required as usize);
                self.pointer.shape_type = shape_info.Type;
                self.pointer.width = shape_info.Width;
                self.pointer.height = shape_info.Height;
                self.pointer.pitch = shape_info.Pitch;
                self.pointer.shape_bytes = shape_buf;
            }
        }

        let mut had_pixels = false;
        // Only perform GPU -> CPU staging copy when DWM actually accumulated a new desktop frame
        if frame_info.LastPresentTime != 0 && frame_info.AccumulatedFrames > 0 {
            if let Some(res) = resource {
                let tex: ID3D11Texture2D = res.cast()?;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                unsafe { tex.GetDesc(&mut desc) };

                self.width = desc.Width as u16;
                self.height = desc.Height as u16;

                let needs_staging = match &self.staging {
                    Some(st) => {
                        let mut sd = D3D11_TEXTURE2D_DESC::default();
                        unsafe { st.GetDesc(&mut sd) };
                        sd.Width != desc.Width || sd.Height != desc.Height
                    }
                    None => true,
                };

                if needs_staging {
                    let mut stage_desc = desc;
                    stage_desc.Usage = D3D11_USAGE_STAGING;
                    stage_desc.BindFlags = 0;
                    stage_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                    stage_desc.MiscFlags = 0;
                    let mut st = None;
                    unsafe {
                        self.device
                            .CreateTexture2D(&stage_desc, None, Some(&mut st))?;
                    }
                    self.staging = st;
                }

                if let Some(staging) = &self.staging {
                    unsafe {
                        self.context.CopyResource(staging, &tex);
                        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                        self.context
                            .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;

                        let w = self.width as usize;
                        let h = self.height as usize;
                        let row_bytes = w * 4;
                        let total_bytes = row_bytes * h;
                        if self.last_bgra.len() != total_bytes {
                            self.last_bgra.resize(total_bytes, 0);
                        }
                        let src_ptr = mapped.pData as *const u8;
                        let src_pitch = mapped.RowPitch as usize;

                        if src_pitch == row_bytes {
                            std::ptr::copy_nonoverlapping(
                                src_ptr,
                                self.last_bgra.as_mut_ptr(),
                                total_bytes,
                            );
                        } else {
                            for y in 0..h {
                                let src_slice = std::slice::from_raw_parts(
                                    src_ptr.add(y * src_pitch),
                                    row_bytes,
                                );
                                self.last_bgra[y * row_bytes..(y + 1) * row_bytes]
                                    .copy_from_slice(src_slice);
                            }
                        }
                        self.context.Unmap(staging, 0);
                        had_pixels = true;
                    }
                }
            }
        }

        let _ = unsafe { self.duplication.ReleaseFrame() };

        if !had_pixels && frame_info.LastMouseUpdateTime == 0 {
            return Ok(CaptureOutcome::Timeout);
        }

        // Reuse scratch buffer to avoid ~8.3 MB/frame heap allocations at 60-120fps
        if self.scratch_bgra.len() != self.last_bgra.len() {
            self.scratch_bgra.resize(self.last_bgra.len(), 0);
        }
        self.scratch_bgra.copy_from_slice(&self.last_bgra);
        self.pointer.composite_onto_bgra(
            &mut self.scratch_bgra,
            self.width as usize,
            self.height as usize,
        );
        Ok(CaptureOutcome::Frame {
            width: self.width,
            height: self.height,
            bgra: std::mem::take(&mut self.scratch_bgra),
        })
    }

    pub fn recycle_buffer(&mut self, buf: Vec<u8>) {
        if buf.capacity() >= self.scratch_bgra.capacity() {
            self.scratch_bgra = buf;
        }
    }
}

/// Computes target H.264-compatible even dimensions preserving aspect ratio
pub fn fit_even_dimensions(src_w: u16, src_h: u16, max_w: u16, max_h: u16) -> (u16, u16) {
    let sw = src_w.max(2) as f64;
    let sh = src_h.max(2) as f64;
    let mw = max_w.max(16) as f64;
    let mh = max_h.max(16) as f64;

    let scale = (mw / sw).min(mh / sh).min(1.0);
    let mut dw = ((sw * scale).round() as u16) & !1;
    let mut dh = ((sh * scale).round() as u16) & !1;
    dw = dw.max(16);
    dh = dh.max(16);
    (dw, dh)
}

/// Reusable persistent thread pool for ultra-low-overhead BGRA -> NV12 conversion.
/// Spawns helper threads once per session (zero Win32 thread creation syscalls per frame).
pub struct Nv12Converter {
    workers: Vec<std::thread::JoinHandle<()>>,
    shared: std::sync::Arc<Nv12PoolShared>,
}

struct Nv12Job {
    bgra_ptr: usize,
    y_ptr: usize,
    uv_ptr: usize,
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
    same_size: bool,
    x_step: usize,
    y_step: usize,
    bands: usize,
}

struct Nv12PoolState {
    generation: u64,
    shutdown: bool,
    pending_workers: usize,
    job: Option<Nv12Job>,
}

struct Nv12PoolShared {
    mutex: std::sync::Mutex<Nv12PoolState>,
    cv_start: std::sync::Condvar,
    cv_done: std::sync::Condvar,
}

impl Nv12Converter {
    pub fn new(extra_workers: usize) -> Self {
        let count = extra_workers.clamp(1, 4);
        let shared = std::sync::Arc::new(Nv12PoolShared {
            mutex: std::sync::Mutex::new(Nv12PoolState {
                generation: 0,
                shutdown: false,
                pending_workers: 0,
                job: None,
            }),
            cv_start: std::sync::Condvar::new(),
            cv_done: std::sync::Condvar::new(),
        });

        let mut workers = Vec::with_capacity(count);
        for worker_idx in 0..count {
            let s = std::sync::Arc::clone(&shared);
            workers.push(std::thread::spawn(move || {
                let mut seen_gen = 0u64;
                loop {
                    let job_params = {
                        let mut guard = s.mutex.lock().unwrap();
                        while !guard.shutdown && guard.generation == seen_gen {
                            guard = s.cv_start.wait(guard).unwrap();
                        }
                        if guard.shutdown {
                            return;
                        }
                        seen_gen = guard.generation;
                        guard.job.as_ref().map(|j| {
                            (
                                j.bgra_ptr,
                                j.y_ptr,
                                j.uv_ptr,
                                j.src_w,
                                j.src_h,
                                j.dst_w,
                                j.dst_h,
                                j.same_size,
                                j.x_step,
                                j.y_step,
                                j.bands,
                            )
                        })
                    };

                    if let Some((
                        bgra_ptr,
                        y_ptr,
                        uv_ptr,
                        src_w,
                        src_h,
                        dst_w,
                        dst_h,
                        same_size,
                        x_step,
                        y_step,
                        bands,
                    )) = job_params
                    {
                        let (start_dy, end_dy) = band_row_range(dst_h, bands, worker_idx + 1);
                        if start_dy < end_dy {
                            unsafe {
                                convert_nv12_rows(
                                    bgra_ptr as *const u8,
                                    y_ptr as *mut u8,
                                    uv_ptr as *mut u8,
                                    src_w,
                                    src_h,
                                    dst_w,
                                    start_dy,
                                    end_dy,
                                    same_size,
                                    x_step,
                                    y_step,
                                );
                            }
                        }
                    }

                    let mut guard = s.mutex.lock().unwrap();
                    guard.pending_workers = guard.pending_workers.saturating_sub(1);
                    if guard.pending_workers == 0 {
                        s.cv_done.notify_one();
                    }
                }
            }));
        }

        Self { workers, shared }
    }

    pub fn convert(
        &self,
        bgra: &[u8],
        src_w: usize,
        src_h: usize,
        dst_w: usize,
        dst_h: usize,
        out_nv12: &mut Vec<u8>,
    ) {
        let y_size = dst_w * dst_h;
        let uv_size = y_size / 2;
        if out_nv12.len() != y_size + uv_size {
            out_nv12.resize(y_size + uv_size, 0);
        }
        let same_size = src_w == dst_w && src_h == dst_h;
        let x_step = (src_w << 16) / dst_w.max(1);
        let y_step = (src_h << 16) / dst_h.max(1);

        let bgra_ptr = bgra.as_ptr() as usize;
        let y_ptr = out_nv12.as_mut_ptr() as usize;
        let uv_ptr = unsafe { out_nv12.as_mut_ptr().add(y_size) } as usize;

        if dst_h < 240 || dst_w * dst_h < 640 * 360 || self.workers.is_empty() {
            unsafe {
                convert_nv12_rows(
                    bgra_ptr as *const u8,
                    y_ptr as *mut u8,
                    uv_ptr as *mut u8,
                    src_w,
                    src_h,
                    dst_w,
                    0,
                    dst_h,
                    same_size,
                    x_step,
                    y_step,
                );
            }
            return;
        }

        let bands = self.workers.len() + 1;
        {
            let mut guard = self.shared.mutex.lock().unwrap();
            guard.job = Some(Nv12Job {
                bgra_ptr,
                y_ptr,
                uv_ptr,
                src_w,
                src_h,
                dst_w,
                dst_h,
                same_size,
                x_step,
                y_step,
                bands,
            });
            guard.pending_workers = self.workers.len();
            guard.generation = guard.generation.wrapping_add(1);
            self.shared.cv_start.notify_all();
        }

        // Calling thread handles band 0 concurrently while workers handle bands 1..bands
        let (start_dy, end_dy) = band_row_range(dst_h, bands, 0);
        if start_dy < end_dy {
            unsafe {
                convert_nv12_rows(
                    bgra_ptr as *const u8,
                    y_ptr as *mut u8,
                    uv_ptr as *mut u8,
                    src_w,
                    src_h,
                    dst_w,
                    start_dy,
                    end_dy,
                    same_size,
                    x_step,
                    y_step,
                );
            }
        }

        let mut guard = self.shared.mutex.lock().unwrap();
        while guard.pending_workers > 0 {
            guard = self.shared.cv_done.wait(guard).unwrap();
        }
        guard.job = None;
    }
}

impl Drop for Nv12Converter {
    fn drop(&mut self) {
        {
            let mut guard = self.shared.mutex.lock().unwrap();
            guard.shutdown = true;
            self.shared.cv_start.notify_all();
        }
        for h in self.workers.drain(..) {
            let _ = h.join();
        }
    }
}

fn band_row_range(dst_h: usize, bands: usize, idx: usize) -> (usize, usize) {
    let rows_per_band = ((dst_h / bands) & !1).max(2);
    let start = (idx * rows_per_band).min(dst_h);
    let end = if idx + 1 >= bands {
        dst_h
    } else {
        ((idx + 1) * rows_per_band).min(dst_h)
    };
    (start, end)
}

#[allow(clippy::too_many_arguments)]
unsafe fn convert_nv12_rows(
    bgra: *const u8,
    y_plane: *mut u8,
    uv_plane: *mut u8,
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    start_dy: usize,
    end_dy: usize,
    same_size: bool,
    x_step: usize,
    y_step: usize,
) {
    for dy in (start_dy..end_dy).step_by(2) {
        let sy0 = if same_size { dy } else { (dy * y_step) >> 16 }.min(src_h - 1);
        let sy1 = if same_size {
            (dy + 1).min(src_h - 1)
        } else {
            ((dy + 1) * y_step) >> 16
        }
        .min(src_h - 1);

        let src_row0 = unsafe { bgra.add(sy0 * src_w * 4) };
        let src_row1 = unsafe { bgra.add(sy1 * src_w * 4) };
        let y_top = unsafe { y_plane.add(dy * dst_w) };
        let y_bot = unsafe { y_plane.add((dy + 1) * dst_w) };
        let uv_row = unsafe { uv_plane.add((dy / 2) * dst_w) };

        if same_size {
            for dx in (0..dst_w).step_by(2) {
                let p0 = dx * 4;
                let p1 = p0 + 4;
                unsafe {
                    let (b00, g00, r00) = (*src_row0.add(p0) as i32, *src_row0.add(p0 + 1) as i32, *src_row0.add(p0 + 2) as i32);
                    let (b01, g01, r01) = (*src_row0.add(p1) as i32, *src_row0.add(p1 + 1) as i32, *src_row0.add(p1 + 2) as i32);
                    let (b10, g10, r10) = (*src_row1.add(p0) as i32, *src_row1.add(p0 + 1) as i32, *src_row1.add(p0 + 2) as i32);
                    let (b11, g11, r11) = (*src_row1.add(p1) as i32, *src_row1.add(p1 + 1) as i32, *src_row1.add(p1 + 2) as i32);

                    *y_top.add(dx) = (((66 * r00 + 129 * g00 + 25 * b00 + 128) >> 8) + 16) as u8;
                    *y_top.add(dx + 1) = (((66 * r01 + 129 * g01 + 25 * b01 + 128) >> 8) + 16) as u8;
                    *y_bot.add(dx) = (((66 * r10 + 129 * g10 + 25 * b10 + 128) >> 8) + 16) as u8;
                    *y_bot.add(dx + 1) = (((66 * r11 + 129 * g11 + 25 * b11 + 128) >> 8) + 16) as u8;

                    let r_avg = (r00 + r01 + r10 + r11) >> 2;
                    let g_avg = (g00 + g01 + g10 + g11) >> 2;
                    let b_avg = (b00 + b01 + b10 + b11) >> 2;

                    *uv_row.add(dx) = (((-38 * r_avg - 74 * g_avg + 112 * b_avg + 128) >> 8) + 128).clamp(0, 255) as u8;
                    *uv_row.add(dx + 1) = (((112 * r_avg - 94 * g_avg - 18 * b_avg + 128) >> 8) + 128).clamp(0, 255) as u8;
                }
            }
        } else {
            for dx in (0..dst_w).step_by(2) {
                let sx0 = ((dx * x_step) >> 16).min(src_w - 1) * 4;
                let sx1 = (((dx + 1) * x_step) >> 16).min(src_w - 1) * 4;
                unsafe {
                    let (b00, g00, r00) = (*src_row0.add(sx0) as i32, *src_row0.add(sx0 + 1) as i32, *src_row0.add(sx0 + 2) as i32);
                    let (b01, g01, r01) = (*src_row0.add(sx1) as i32, *src_row0.add(sx1 + 1) as i32, *src_row0.add(sx1 + 2) as i32);
                    let (b10, g10, r10) = (*src_row1.add(sx0) as i32, *src_row1.add(sx0 + 1) as i32, *src_row1.add(sx0 + 2) as i32);
                    let (b11, g11, r11) = (*src_row1.add(sx1) as i32, *src_row1.add(sx1 + 1) as i32, *src_row1.add(sx1 + 2) as i32);

                    *y_top.add(dx) = (((66 * r00 + 129 * g00 + 25 * b00 + 128) >> 8) + 16) as u8;
                    *y_top.add(dx + 1) = (((66 * r01 + 129 * g01 + 25 * b01 + 128) >> 8) + 16) as u8;
                    *y_bot.add(dx) = (((66 * r10 + 129 * g10 + 25 * b10 + 128) >> 8) + 16) as u8;
                    *y_bot.add(dx + 1) = (((66 * r11 + 129 * g11 + 25 * b11 + 128) >> 8) + 16) as u8;

                    let r_avg = (r00 + r01 + r10 + r11) >> 2;
                    let g_avg = (g00 + g01 + g10 + g11) >> 2;
                    let b_avg = (b00 + b01 + b10 + b11) >> 2;

                    *uv_row.add(dx) = (((-38 * r_avg - 74 * g_avg + 112 * b_avg + 128) >> 8) + 128).clamp(0, 255) as u8;
                    *uv_row.add(dx + 1) = (((112 * r_avg - 94 * g_avg - 18 * b_avg + 128) >> 8) + 128).clamp(0, 255) as u8;
                }
            }
        }
    }
}
