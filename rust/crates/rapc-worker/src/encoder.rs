use anyhow::{Context, Result};
use std::sync::Once;

#[cfg(windows)]
use windows::Win32::Foundation::E_NOTIMPL;
#[cfg(windows)]
use windows::Win32::Media::MediaFoundation::{
    ICodecAPI, IMFActivate, IMFMediaEventGenerator, IMFMediaType, IMFSample, IMFTransform,
    METransformHaveOutput, METransformNeedInput, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_E_TRANSFORM_STREAM_CHANGE, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO,
    MF_MT_SUBTYPE, MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFSTARTUP_NOSOCKET, MFStartup,
    MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_ASYNCMFT, MFT_ENUM_FLAG_HARDWARE,
    MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT, MFT_FRIENDLY_NAME_Attribute,
    MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MFTEnumEx, MFVideoFormat_H264,
    MFVideoFormat_NV12, MFVideoInterlace_Progressive,
};
#[cfg(windows)]
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
#[cfg(windows)]
use windows::core::{GUID, Interface, VARIANT};

// Well-known Windows Media Foundation ICodecAPI GUIDs (codecapi.h)
#[cfg(windows)]
const CODECAPI_AV_LOW_LATENCY_MODE: GUID =
    GUID::from_u128(0x9c27891a_ed7a_40e1_88e8_b22727a024ee);
#[cfg(windows)]
const CODECAPI_AV_ENC_COMMON_RATE_CONTROL_MODE: GUID =
    GUID::from_u128(0x1c0608e9_370c_4710_8a58_cb6181c42423);
#[cfg(windows)]
const CODECAPI_AV_ENC_COMMON_MEAN_BITRATE: GUID =
    GUID::from_u128(0xf7222374_2144_4815_b550_a37f8e12ee52);
#[cfg(windows)]
const CODECAPI_AV_ENC_MPV_DEFAULT_B_PICTURE_COUNT: GUID =
    GUID::from_u128(0x8d390aac_dc5c_4200_b57f_814d04babab2);
#[cfg(windows)]
const CODECAPI_AV_ENC_MPV_GOP_SIZE: GUID =
    GUID::from_u128(0x95f31b26_95a4_41aa_9303_246a7fc6eef1);
#[cfg(windows)]
const CODECAPI_AV_ENC_VIDEO_FORCE_KEY_FRAME: GUID =
    GUID::from_u128(0x398c1b98_8353_475a_9ef2_8f265d260345);

const E_AVENC_COMMON_RATE_CONTROL_CBR: u32 = 0;
const E_AVENC_H264_PROFILE_MAIN: u32 = 77;
const E_AVENC_H264_PROFILE_BASE: u32 = 66;

static MF_INIT: Once = Once::new();

pub struct EncodedH264Frame {
    pub data: Vec<u8>,
    pub is_keyframe: bool,
}

#[cfg(windows)]
fn ensure_mf_started() {
    MF_INIT.call_once(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);
    });
}

#[cfg(windows)]
fn pack_u64(high: u32, low: u32) -> u64 {
    ((high as u64) << 32) | (low as u64)
}

#[cfg(windows)]
pub struct MfH264Encoder {
    transform: IMFTransform,
    event_gen: Option<IMFMediaEventGenerator>,
    codec_api: Option<ICodecAPI>,
    is_async: bool,
    provides_samples: bool,
    out_buf_size: u32,
    width: u16,
    height: u16,
    fps: u8,
    bitrate_kbps: u32,
    encoder_name: String,
    cached_sps_pps: Vec<u8>,
    frame_counter: u64,
}

#[cfg(windows)]
impl MfH264Encoder {
    pub fn new(width: u16, height: u16, fps: u8, bitrate_kbps: u32) -> Result<Self> {
        ensure_mf_started();
        let w = (width & !1).max(16);
        let h = (height & !1).max(16);
        let fps = fps.clamp(5, 120);
        let bitrate_kbps = bitrate_kbps.clamp(300, 50_000);

        // Try Hardware H.264 MFT first (RTX 3060 NVENC / AMD AMF / Intel QSV), then built-in Windows SW H.264 MFT
        let passes = [
            (
                "hardware",
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
            ),
            (
                "software",
                MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
            ),
        ];

        let mut last_err = anyhow::anyhow!("No Media Foundation H.264 encoder MFT found");
        for (tier, flags) in passes {
            match Self::try_init_tier(flags, w, h, fps, bitrate_kbps) {
                Ok(enc) => {
                    tracing::info!(
                        "Initialized {} H.264 encoder: '{}' ({}x{} @ {}fps, {} kbps, async={})",
                        tier,
                        enc.encoder_name,
                        w,
                        h,
                        fps,
                        bitrate_kbps,
                        enc.is_async
                    );
                    return Ok(enc);
                }
                Err(e) => {
                    tracing::warn!("H.264 MFT tier '{tier}' init failed: {e:#}");
                    last_err = e;
                }
            }
        }
        Err(last_err)
    }

    fn try_init_tier(
        flags: windows::Win32::Media::MediaFoundation::MFT_ENUM_FLAG,
        width: u16,
        height: u16,
        fps: u8,
        bitrate_kbps: u32,
    ) -> Result<Self> {
        let out_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_H264,
        };
        let in_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_NV12,
        };

        let mut activates_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;

        unsafe {
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                flags,
                Some(&in_info),
                Some(&out_info),
                &mut activates_ptr,
                &mut count,
            )
            .context("MFTEnumEx failed")?;
        }

        if count == 0 || activates_ptr.is_null() {
            return Err(anyhow::anyhow!("MFTEnumEx returned 0 matching H.264 encoders"));
        }

        let mut last_err = anyhow::anyhow!("All enumerated H.264 MFTs failed initialization");

        for i in 0..count as usize {
            let act_opt = unsafe { (*activates_ptr.add(i)).take() };
            if let Some(act) = act_opt {
                let name = Self::read_friendly_name(&act);
                match Self::activate_and_configure(&act, &name, width, height, fps, bitrate_kbps) {
                    Ok(enc) => {
                        unsafe {
                            for j in (i + 1)..count as usize {
                                let _ = (*activates_ptr.add(j)).take();
                            }
                            CoTaskMemFree(Some(activates_ptr as *const _));
                        }
                        return Ok(enc);
                    }
                    Err(e) => {
                        tracing::debug!("Skipping MFT '{name}': {e:#}");
                        last_err = e;
                    }
                }
            }
        }

        unsafe {
            CoTaskMemFree(Some(activates_ptr as *const _));
        }
        Err(last_err)
    }

    fn read_friendly_name(act: &IMFActivate) -> String {
        unsafe {
            let mut len = 0u32;
            if act
                .GetStringLength(&MFT_FRIENDLY_NAME_Attribute)
                .map(|l| len = l)
                .is_ok()
                && len > 0
            {
                let mut buf = vec![0u16; (len + 1) as usize];
                if act
                    .GetString(&MFT_FRIENDLY_NAME_Attribute, &mut buf, None)
                    .is_ok()
                {
                    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    return String::from_utf16_lossy(&buf[..end]);
                }
            }
        }
        "Media Foundation H.264 MFT".to_string()
    }

    fn activate_and_configure(
        act: &IMFActivate,
        name: &str,
        width: u16,
        height: u16,
        fps: u8,
        bitrate_kbps: u32,
    ) -> Result<Self> {
        let transform: IMFTransform = unsafe { act.ActivateObject() }
            .with_context(|| format!("ActivateObject failed for {name}"))?;

        let mut is_async = false;
        if let Ok(attrs) = unsafe { transform.GetAttributes() } {
            if unsafe { attrs.GetUINT32(&MF_TRANSFORM_ASYNC) }.unwrap_or(0) != 0 {
                unsafe {
                    attrs
                        .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                        .context("Failed to unlock Async MFT")?;
                }
                is_async = true;
            }
        }

        // Configure output type (H.264) BEFORE input type (NV12), as required by Media Foundation
        let out_type: IMFMediaType = unsafe { MFCreateMediaType()? };
        unsafe {
            out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_kbps * 1000)?;
            out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width as u32, height as u32))?;
            out_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps as u32, 1))?;
            out_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))?;
            let _ = out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, E_AVENC_H264_PROFILE_MAIN);

            if transform.SetOutputType(0, &out_type, 0).is_err() {
                let _ = out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, E_AVENC_H264_PROFILE_BASE);
                transform
                    .SetOutputType(0, &out_type, 0)
                    .context("SetOutputType(H.264) failed")?;
            }
        }

        // Configure input type (NV12)
        let in_type: IMFMediaType = unsafe { MFCreateMediaType()? };
        unsafe {
            in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width as u32, height as u32))?;
            in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps as u32, 1))?;
            in_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))?;
            transform
                .SetInputType(0, &in_type, 0)
                .context("SetInputType(NV12) failed")?;
        }

        // Configure low-latency ICodecAPI settings (best-effort; some MFTs ignore individual keys)
        let codec_api: Option<ICodecAPI> = transform.cast().ok();
        if let Some(api) = &codec_api {
            unsafe {
                let _ = api.SetValue(&CODECAPI_AV_LOW_LATENCY_MODE, &VARIANT::from(true));
                let _ = api.SetValue(
                    &CODECAPI_AV_ENC_COMMON_RATE_CONTROL_MODE,
                    &VARIANT::from(E_AVENC_COMMON_RATE_CONTROL_CBR),
                );
                let _ = api.SetValue(
                    &CODECAPI_AV_ENC_COMMON_MEAN_BITRATE,
                    &VARIANT::from(bitrate_kbps * 1000),
                );
                let _ = api.SetValue(
                    &CODECAPI_AV_ENC_MPV_DEFAULT_B_PICTURE_COUNT,
                    &VARIANT::from(0u32),
                );
                let _ = api.SetValue(
                    &CODECAPI_AV_ENC_MPV_GOP_SIZE,
                    &VARIANT::from((fps as u32) * 2),
                );
            }
        }

        let stream_info = unsafe { transform.GetOutputStreamInfo(0)? };
        let provides_samples =
            (stream_info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32)) != 0;
        let out_buf_size = stream_info.cbSize.max(512 * 1024);

        let event_gen = if is_async {
            Some(
                transform
                    .cast::<IMFMediaEventGenerator>()
                    .context("Async MFT missing IMFMediaEventGenerator")?,
            )
        } else {
            None
        };

        unsafe {
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        }

        Ok(Self {
            transform,
            event_gen,
            codec_api,
            is_async,
            provides_samples,
            out_buf_size,
            width,
            height,
            fps,
            bitrate_kbps,
            encoder_name: name.to_string(),
            cached_sps_pps: Vec::new(),
            frame_counter: 0,
        })
    }

    pub fn encoder_name(&self) -> &str {
        &self.encoder_name
    }

    pub fn fps(&self) -> u8 {
        self.fps
    }

    pub fn update_bitrate(&mut self, bitrate_kbps: u32) {
        let clamped = bitrate_kbps.clamp(300, 50_000);
        if clamped == self.bitrate_kbps {
            return;
        }
        self.bitrate_kbps = clamped;
        if let Some(api) = &self.codec_api {
            unsafe {
                let _ = api.SetValue(
                    &CODECAPI_AV_ENC_COMMON_MEAN_BITRATE,
                    &VARIANT::from(clamped * 1000),
                );
            }
        }
    }

    fn force_keyframe_now(&self) {
        if let Some(api) = &self.codec_api {
            unsafe {
                let _ = api.SetValue(&CODECAPI_AV_ENC_VIDEO_FORCE_KEY_FRAME, &VARIANT::from(1u32));
            }
        }
    }

    fn make_input_sample(&self, nv12: &[u8], pts_us: u64) -> Result<IMFSample> {
        unsafe {
            let sample = MFCreateSample()?;
            let buffer = MFCreateMemoryBuffer(nv12.len() as u32)?;
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), ptr, nv12.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(nv12.len() as u32)?;
            sample.AddBuffer(&buffer)?;
            // MF timestamps are in 100-nanosecond units
            let hns_pts = (pts_us * 10) as i64;
            let hns_dur = (10_000_000i64) / (self.fps.max(1) as i64);
            sample.SetSampleTime(hns_pts)?;
            sample.SetSampleDuration(hns_dur)?;
            Ok(sample)
        }
    }

    fn read_output_sample(&mut self) -> Result<Option<Vec<u8>>> {
        unsafe {
            let prealloc = if self.provides_samples {
                None
            } else {
                let sample = MFCreateSample()?;
                let buf = MFCreateMemoryBuffer(self.out_buf_size)?;
                sample.AddBuffer(&buf)?;
                Some(sample)
            };

            let mut out_data = MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: std::mem::ManuallyDrop::new(prealloc),
                dwStatus: 0,
                pEvents: std::mem::ManuallyDrop::new(None),
            };
            let mut status = 0u32;

            let res = self.transform.ProcessOutput(0, std::slice::from_mut(&mut out_data), &mut status);
            let sample_opt = std::mem::ManuallyDrop::into_inner(out_data.pSample);
            let _events = std::mem::ManuallyDrop::into_inner(out_data.pEvents);

            match res {
                Ok(()) => {
                    if let Some(sample) = sample_opt {
                        let contig = sample.ConvertToContiguousBuffer()?;
                        let mut ptr = std::ptr::null_mut();
                        let mut cur_len = 0u32;
                        contig.Lock(&mut ptr, None, Some(&mut cur_len))?;
                        let bytes = std::slice::from_raw_parts(ptr, cur_len as usize).to_vec();
                        contig.Unlock()?;
                        return Ok(Some(bytes));
                    }
                    Ok(None)
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(None),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    // Re-select first offered output type and retry
                    if let Ok(new_type) = self.transform.GetOutputAvailableType(0, 0) {
                        let _ = self.transform.SetOutputType(0, &new_type, 0);
                    }
                    Ok(None)
                }
                Err(e) => Err(anyhow::anyhow!("MFT ProcessOutput failed: {e:?}")),
            }
        }
    }

    pub fn encode_nv12(
        &mut self,
        nv12: &[u8],
        pts_us: u64,
        force_keyframe: bool,
    ) -> Result<Option<EncodedH264Frame>> {
        let expected_len = (self.width as usize) * (self.height as usize) * 3 / 2;
        if nv12.len() < expected_len {
            return Err(anyhow::anyhow!(
                "NV12 buffer too small: got {}, expected {}",
                nv12.len(),
                expected_len
            ));
        }

        if force_keyframe || self.frame_counter == 0 {
            self.force_keyframe_now();
        }
        self.frame_counter += 1;

        let sample = self.make_input_sample(&nv12[..expected_len], pts_us)?;
        let mut produced: Option<Vec<u8>> = None;

        if self.is_async {
            let ev_gen = self
                .event_gen
                .clone()
                .context("Async MFT event generator missing")?;
            let mut input_sent = false;

            // Pump MFT events until input accepted & output produced (bounded iterations)
            for _ in 0..16 {
                let evt = unsafe {
                    ev_gen.GetEvent(
                        windows::Win32::Media::MediaFoundation::MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0),
                    )?
                };
                let evt_type = unsafe { evt.GetType()? };

                if evt_type == METransformNeedInput.0 as u32 {
                    if !input_sent {
                        unsafe {
                            self.transform.ProcessInput(0, &sample, 0)?;
                        }
                        input_sent = true;
                    } else if produced.is_some() {
                        break;
                    }
                } else if evt_type == METransformHaveOutput.0 as u32 {
                    if let Some(bytes) = self.read_output_sample()? {
                        if !bytes.is_empty() {
                            produced = Some(bytes);
                        }
                    }
                    if input_sent && produced.is_some() {
                        break;
                    }
                }
            }
        } else {
            // Synchronous MFT (e.g. Microsoft built-in SW H.264 MFT)
            unsafe {
                let res = self.transform.ProcessInput(0, &sample, 0);
                if let Err(e) = res {
                    if e.code() != E_NOTIMPL {
                        // Drain any buffered output first, then retry input
                        let _ = self.read_output_sample();
                        self.transform.ProcessInput(0, &sample, 0)?;
                    }
                }
            }
            for _ in 0..8 {
                match self.read_output_sample()? {
                    Some(bytes) if !bytes.is_empty() => {
                        produced = Some(bytes);
                        break;
                    }
                    _ => break,
                }
            }
        }

        Ok(produced.map(|raw| self.normalize_annex_b(raw)))
    }

    /// Extracts and caches SPS/PPS NAL units and ensures every IDR keyframe carries SPS+PPS prefix
    /// so Android MediaCodec can start decoding immediately or recover cleanly after packet loss.
    fn normalize_annex_b(&mut self, raw: Vec<u8>) -> EncodedH264Frame {
        let nals = split_annex_b_nals(&raw);
        let mut has_sps = false;
        let mut has_pps = false;
        let mut has_idr = false;
        let mut sps_pps_buf = Vec::new();

        for nal in &nals {
            if nal.is_empty() {
                continue;
            }
            let nal_type = nal[0] & 0x1F;
            match nal_type {
                7 => {
                    has_sps = true;
                    sps_pps_buf.extend_from_slice(&[0, 0, 0, 1]);
                    sps_pps_buf.extend_from_slice(nal);
                }
                8 => {
                    has_pps = true;
                    sps_pps_buf.extend_from_slice(&[0, 0, 0, 1]);
                    sps_pps_buf.extend_from_slice(nal);
                }
                5 => {
                    has_idr = true;
                }
                _ => {}
            }
        }

        if has_sps && has_pps {
            self.cached_sps_pps = sps_pps_buf;
        }

        let data = if has_idr && (!has_sps || !has_pps) && !self.cached_sps_pps.is_empty() {
            let mut combined = Vec::with_capacity(self.cached_sps_pps.len() + raw.len());
            combined.extend_from_slice(&self.cached_sps_pps);
            combined.extend_from_slice(&raw);
            combined
        } else {
            raw
        };

        EncodedH264Frame {
            data,
            is_keyframe: has_idr,
        }
    }
}

#[cfg(windows)]
impl Drop for MfH264Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }
}

pub fn split_annex_b_nals(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            if data[i + 2] == 1 {
                starts.push((i, i + 3));
                i += 3;
                continue;
            } else if i + 4 <= data.len() && data[i + 2] == 0 && data[i + 3] == 1 {
                starts.push((i, i + 4));
                i += 4;
                continue;
            }
        }
        i += 1;
    }

    let mut nals = Vec::with_capacity(starts.len());
    for idx in 0..starts.len() {
        let body_start = starts[idx].1;
        let body_end = if idx + 1 < starts.len() {
            starts[idx + 1].0
        } else {
            data.len()
        };
        if body_start < body_end {
            nals.push(&data[body_start..body_end]);
        }
    }
    nals
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn mf_h264_encoder_emits_valid_sps_pps_and_idr() {
        let w = 640u16;
        let h = 360u16;
        let mut enc = MfH264Encoder::new(w, h, 30, 1500).expect("MF H.264 init");
        println!("Selected H.264 encoder: {}", enc.encoder_name());

        // Synthetic NV12 gradient frame
        let mut nv12 = vec![128u8; (w as usize) * (h as usize) * 3 / 2];
        for y in 0..h as usize {
            for x in 0..w as usize {
                nv12[y * (w as usize) + x] = ((x + y) % 220 + 16) as u8;
            }
        }

        let mut got_idr = false;
        let mut total_bytes = 0usize;
        for i in 0..10u64 {
            if let Some(frame) = enc.encode_nv12(&nv12, i * 33_333, i == 0).unwrap() {
                total_bytes += frame.data.len();
                let nals = split_annex_b_nals(&frame.data);
                assert!(!nals.is_empty(), "Encoded frame must contain Annex-B NALs");
                if frame.is_keyframe {
                    got_idr = true;
                    break;
                }
            }
        }
        assert!(got_idr, "Encoder must produce an IDR keyframe");
        assert!(total_bytes > 100, "Encoded output should be non-trivial");
    }
}
