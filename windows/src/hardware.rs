//! Shared Media Foundation setup for the interactive PC check and screen capture.
//! Only worker threads touch MFTs. No screen access, files or network in the check.
use crate::video::Video;
use capture_studio::{
    check::{check, prepare_outputs, Hardware, Report},
    codec::Codec,
    outputs::Group,
    pacing::StreamMode,
    studio::{Quality, Studio},
};
use windows::{
    core::{Interface, Result, GUID, VARIANT},
    Win32::{
        Foundation::*,
        Graphics::{Direct3D::D3D_DRIVER_TYPE_UNKNOWN, Direct3D11::*, Dxgi::*},
        Media::MediaFoundation::*,
        System::{Com::CoTaskMemFree, SystemInformation::*, WinRT::*},
    },
};

pub struct Media;
impl Media {
    pub fn start() -> Result<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                RoUninitialize();
                return Err(e);
            }
        }
        Ok(Self)
    }
}
impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            RoUninitialize();
        }
    }
}
fn machine() -> Hardware {
    let mut ram = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let mut bytes = 0;
    let mut cores = 0;
    unsafe {
        let _ = GlobalMemoryStatusEx(&mut ram);
        let _ = GetLogicalProcessorInformation(None, &mut bytes);
        if bytes > 0 && bytes < 1024 * 1024 {
            let count =
                bytes as usize / std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
            let mut list = vec![SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default(); count];
            if GetLogicalProcessorInformation(Some(list.as_mut_ptr()), &mut bytes).is_ok() {
                cores = list
                    .iter()
                    .filter(|v| v.Relationship == RelationProcessorCore)
                    .count();
            }
        }
    }
    Hardware {
        ram_mb: ram.ullTotalPhys >> 20,
        cores: cores.max(1),
        ..Default::default()
    }
}

unsafe fn string(attr: &IMFActivate, key: &GUID) -> String {
    let mut buf = [0u16; 256];
    let mut len = 0;
    if attr.GetString(key, &mut buf, Some(&mut len)).is_err() {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())])
}

pub(crate) fn subtype(codec: Codec) -> GUID {
    match codec {
        Codec::H264 => MFVideoFormat_H264,
        Codec::Hevc => MFVideoFormat_HEVC,
        Codec::Av1 => MFVideoFormat_AV1,
    }
}

unsafe fn encoders(codec: Codec) -> Result<Vec<IMFActivate>> {
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: subtype(codec),
    };
    let mut list = std::ptr::null_mut();
    let mut count = 0;
    MFTEnumEx(
        MFT_CATEGORY_VIDEO_ENCODER,
        MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
        None,
        Some(&output),
        &mut list,
        &mut count,
    )?;
    let mut out = Vec::new();
    if !list.is_null() {
        for i in 0..count {
            if let Some(item) = list.add(i as usize).read() {
                out.push(item);
            }
        }
        CoTaskMemFree(Some(list.cast()));
    }
    Ok(out)
}

unsafe fn matches_card(item: &IMFActivate, desc: &DXGI_ADAPTER_DESC1) -> bool {
    let mut luid = [0u8; 8];
    if item
        .GetBlob(&MFT_ENUM_ADAPTER_LUID, &mut luid, None)
        .is_ok()
    {
        return luid[..4] == desc.AdapterLuid.LowPart.to_le_bytes()
            && luid[4..] == desc.AdapterLuid.HighPart.to_le_bytes();
    }
    let vendor = string(item, &MFT_ENUM_HARDWARE_VENDOR_ID_Attribute);
    vendor.is_empty() || vendor.eq_ignore_ascii_case(&format!("VEN_{:04X}", desc.VendorId))
}

pub struct Card {
    pub device: ID3D11Device,
    pub manager: IMFDXGIDeviceManager,
    desc: DXGI_ADAPTER_DESC1,
    pub name: String,
}
impl Card {
    unsafe fn open(
        adapter: &IDXGIAdapter1,
        desc: DXGI_ADAPTER_DESC1,
        name: String,
    ) -> Result<Self> {
        let mut dev = None;
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            None,
        )?;
        let device = dev.ok_or(E_FAIL)?;
        let _: ID3D11VideoDevice = device.cast()?;
        let _ = device
            .GetImmediateContext()?
            .cast::<ID3D11Multithread>()
            .or_else(|_| device.cast::<ID3D11Multithread>())?
            .SetMultithreadProtected(true);
        let mut token = 0;
        let mut mgr = None;
        MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
        let manager = mgr.ok_or(E_FAIL)?;
        manager.ResetDevice(&device, token)?;
        Ok(Self {
            device,
            manager,
            desc,
            name,
        })
    }
    pub fn available() -> Result<Vec<Self>> {
        unsafe {
            let factory = CreateDXGIFactory1::<IDXGIFactory1>()?;
            // A card can provide multiple transforms. Keep a single D3D11
            // device per adapter, including adapters without an AVC transform.
            let mut candidates = Vec::new();
            for codec in [Codec::H264, Codec::Hevc, Codec::Av1] {
                if let Ok(mut list) = encoders(codec) {
                    candidates.append(&mut list);
                }
            }
            let mut cards = Vec::new();
            for index in 0..32 {
                let Ok(adapter) = factory.EnumAdapters1(index) else {
                    break;
                };
                let Ok(desc) = adapter.GetDesc1() else {
                    continue;
                };
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    continue;
                }
                if candidates.iter().any(|item| matches_card(item, &desc)) {
                    let len = desc
                        .Description
                        .iter()
                        .position(|&v| v == 0)
                        .unwrap_or(desc.Description.len());
                    let name = String::from_utf16_lossy(&desc.Description[..len]);
                    if let Ok(card) = Self::open(&adapter, desc, name) {
                        cards.push(card);
                    }
                }
            }
            cards.sort_by_key(|card| {
                std::cmp::Reverse((
                    card.desc.DedicatedVideoMemory >= 1 << 30,
                    card.desc.VendorId == 0x10de,
                    card.desc.DedicatedVideoMemory,
                ))
            });
            Ok(cards)
        }
    }
    fn hardware(&self) -> Hardware {
        Hardware {
            gpu: self.name.clone(),
            vram_mb: self.desc.DedicatedVideoMemory >> 20,
            encoder: "Media Foundation".into(),
            ..machine()
        }
    }

    pub fn start(&self, groups: &[Group]) -> Result<Vec<Encoder>> {
        groups.iter().map(|g| self.start_group(g)).collect()
    }

    pub fn start_group(&self, group: &Group) -> Result<Encoder> {
        // Fresh activation objects are essential. Re-activating the same IMFActivate
        // would hand back the same transform for two different output formats.
        let tier = self.hardware().tier();
        unsafe {
            for item in encoders(group.codec)? {
                if matches_card(&item, &self.desc) {
                    if let Ok(enc) = Encoder::open(item, &self.manager, group, tier) {
                        return Ok(enc);
                    }
                }
            }
        }
        Err(E_FAIL.into())
    }

    fn supports(&self, groups: &[Group]) -> bool {
        prepare_outputs(
            [self],
            |card| card.start(groups).ok(),
            |card, i, enc| {
                Video::new(
                    &card.device,
                    enc,
                    &groups[i],
                    Default::default(),
                    Default::default(),
                )
            },
        )
        .is_ok_and(|(_, mut videos)| videos.iter_mut().all(Video::check_frame))
    }
}

pub struct Encoder {
    activation: IMFActivate,
    pub mft: IMFTransform,
    pub input: u32,
    pub output: u32,
    pub api: ICodecAPI,
    pub rate: capture_studio::media::EncoderRate,
    pub tier: usize,
    quality: Option<QualityControl>,
}

/// Optional, live-modifiable driver preference. Ask once after startup so a
/// rejected hint can never prevent format negotiation or encoder activation.
struct QualityControl {
    original: u32,
    range: [u32; 3],
    attempted: u32,
}

impl QualityControl {
    unsafe fn probe(api: &ICodecAPI) -> Option<Self> {
        let key = &CODECAPI_AVEncCommonQualityVsSpeed;
        if api.IsModifiable(key) != S_OK {
            return None;
        }
        let original = u32::try_from(&api.GetValue(key).ok()?).ok()?;
        let [mut min, mut max, mut step] = std::array::from_fn(|_| VARIANT::default());
        let range = if api
            .GetParameterRange(key, &mut min, &mut max, &mut step)
            .is_ok()
        {
            [
                u32::try_from(&min).ok()?,
                u32::try_from(&max).ok()?,
                u32::try_from(&step).ok()?,
            ]
        } else {
            [0, 100, 1]
        };
        Some(Self {
            original,
            range,
            attempted: original,
        })
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.activation.ShutdownObject();
        }
    }
}
pub unsafe fn video_type(q: Quality, format: GUID) -> Result<IMFMediaType> {
    let ty = MFCreateMediaType()?;
    ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    ty.SetGUID(&MF_MT_SUBTYPE, &format)?;
    ty.SetUINT64(
        &MF_MT_FRAME_SIZE,
        ((q.width as u64) << 32) | q.height as u64,
    )?;
    ty.SetUINT64(&MF_MT_FRAME_RATE, ((q.fps as u64) << 32) | 1)?;
    ty.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
    ty.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    ty.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
    ty.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
    ty.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
    ty.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
    if format != MFVideoFormat_NV12 {
        ty.SetUINT32(&MF_MT_AVG_BITRATE, q.bitrate)?;
    } else {
        ty.SetUINT32(&MF_MT_DEFAULT_STRIDE, q.width)?;
    }
    Ok(ty)
}
impl Encoder {
    pub fn set_quality(&mut self, mode: StreamMode) {
        let Some(control) = &mut self.quality else {
            return;
        };
        let value = mode.quality_hint(control.original, control.range);
        if value != control.attempted {
            control.attempted = value;
            unsafe {
                let _ = self
                    .api
                    .SetValue(&CODECAPI_AVEncCommonQualityVsSpeed, &value.into());
            }
        }
    }

    unsafe fn open(
        activation: IMFActivate,
        manager: &IMFDXGIDeviceManager,
        group: &Group,
        tier: usize,
    ) -> Result<Self> {
        let q = group.quality;
        let stream = !group.slots.is_empty();
        let mft: IMFTransform = activation.ActivateObject()?;
        let api: ICodecAPI = match mft.cast() {
            Ok(api) => api,
            Err(e) => {
                let _ = activation.ShutdownObject();
                return Err(e);
            }
        };
        let mut enc = Self {
            activation,
            mft,
            api,
            rate: Default::default(),
            quality: None,
            tier,
            input: 0,
            output: 0,
        };
        let m = &enc.mft;
        let attr = m.GetAttributes()?;
        if attr.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
            attr.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
        }
        if attr.GetUINT32(&MF_SA_D3D11_AWARE).unwrap_or(0) == 0 {
            return Err(E_FAIL.into());
        }
        m.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;
        let (mut inputs, mut outputs) = ([0], [0]);
        if m.GetStreamIDs(&mut inputs, &mut outputs).is_ok() {
            enc.input = inputs[0];
            enc.output = outputs[0];
        }
        let api = &enc.api;
        let cbr = VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32);
        let before = api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &cbr);
        let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &true.into());
        let _ = api.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &0u32.into());
        let _ = api.SetValue(
            &CODECAPI_AVEncMPVGOPSize,
            &(q.fps * if stream { 2 } else { 4 }).into(),
        );
        // NV12 surfaces stay on the GPU. Ask for the 8-bit 4:2:0
        // profiles first. Some drivers choose the profile from the input.
        let profiles: &[Option<i32>] = match group.codec {
            Codec::H264 => &[
                Some(eAVEncH264VProfile_High.0),
                Some(eAVEncH264VProfile_Main.0),
                Some(eAVEncH264VProfile_Base.0),
            ],
            Codec::Hevc => &[Some(eAVEncH265VProfile_Main_420_8.0), None],
            Codec::Av1 => &[Some(eAVEncAV1VProfile_Main_420_8.0), None],
        };
        let mut selected = None;
        for &profile in profiles {
            let output = video_type(q, subtype(group.codec))?;
            if let Some(value) = profile {
                output.SetUINT32(&MF_MT_MPEG2_PROFILE, value as u32)?;
            }
            if m.SetOutputType(enc.output, &output, 0).is_ok() {
                selected = Some(profile);
                break;
            }
        }
        let profile = selected.ok_or(E_FAIL)?;
        // CABAC improves entropy coding at the same bit rate and doesn't add
        // any frame buffering. It is unavailable in the Baseline profile.
        if group.codec == Codec::H264 && profile != Some(eAVEncH264VProfile_Base.0) {
            let _ = api.SetValue(&CODECAPI_AVEncH264CABACEnable, &true.into());
        }
        let input = video_type(q, MFVideoFormat_NV12)?;
        m.SetInputType(enc.input, &input, 0)?;
        // Some MFTs only honour GOP settings after the format is committed.
        let _ = api.SetValue(
            &CODECAPI_AVEncMPVGOPSize,
            &(q.fps * if stream { 2 } else { 4 }).into(),
        );
        let _ = api.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &0u32.into());
        if before.is_err() {
            api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &cbr)?;
        }
        enc.rate.refused(0, q.bitrate, |rate| {
            api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &rate.into())
                .is_ok()
        });
        let _ = api.SetValue(&CODECAPI_AVEncCommonMaxBitRate, &q.bitrate.into());
        m.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        m.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        if tier != 0 {
            enc.quality = QualityControl::probe(api);
        }
        Ok(enc)
    }
}
pub fn probe(doc: &Studio) -> Report {
    let Ok(_media) = Media::start() else {
        return Report::unavailable("Windows Media Foundation is unavailable on this PC.");
    };
    let mut base = machine();
    if let Ok(desc) = unsafe {
        CreateDXGIFactory1::<IDXGIFactory1>()
            .and_then(|factory| factory.EnumAdapters1(0))
            .and_then(|a| a.GetDesc1())
    } {
        let len = desc
            .Description
            .iter()
            .position(|v| *v == 0)
            .unwrap_or(desc.Description.len());
        base.gpu = String::from_utf16_lossy(&desc.Description[..len]);
        base.vram_mb = desc.DedicatedVideoMemory >> 20;
    }
    let mut best = check(base, doc, |_| false);
    if let Ok(cards) = Card::available() {
        for card in cards {
            let mut r = check(card.hardware(), doc, |g| card.supports(g));
            if r.current_passed || r.suggestion.is_some() {
                r.hardware.encoder = format!("Hardware {}", Codec::labels(&doc.groups()));
            }
            if r.suggestion.is_some() {
                return r;
            }
            if best.hardware.encoder.is_empty() || r.current_passed {
                best = r;
            }
        }
    }
    let groups = doc.groups();
    if !best.current_passed && groups.iter().any(|g| g.codec != Codec::H264) {
        best.reason = format!(
            "No compatible {} setup. Try H.264 or update the graphics driver.",
            Codec::labels(&groups)
        );
    }
    best
}
