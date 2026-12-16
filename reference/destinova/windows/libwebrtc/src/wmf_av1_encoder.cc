// Destinova: AV1 encoding on the graphics card through Windows Media Foundation. See wmf_av1_encoder.h.
// The same as wmf_h264_encoder.cc (based on wmf_h265_encoder.cc from webrtc-sdk/libwebrtc, BSD-3-Clause) but for
// what the encoder is asked for and what comes out of it: AV1 units (OBUs) instead of H.264 ones.

#include "src/win/wmf_av1_encoder.h"

#include <codecapi.h>
#include <mftransform.h>
#include <wmcodecdsp.h>

#include "src/win/wmf_frame_headers.h"
#include "src/win/wmf_screen_gop.h"

#include <algorithm>
#include <cstdio>
#include <cstring>
#include <iterator>
#include <span>
#include <string>
#include <utility>

#include "api/transport/rtp/dependency_descriptor.h"
#include "api/video/encoded_image.h"
#include "api/video/i420_buffer.h"
#include "api/video/render_resolution.h"
#include "api/video/video_codec_type.h"
#include "api/video_codecs/scalability_mode.h"
#include "common_video/generic_frame_descriptor/generic_frame_info.h"
#include "modules/video_coding/codecs/interface/common_constants.h"
#include "modules/video_coding/include/video_codec_interface.h"
#include "modules/video_coding/include/video_error_codes.h"
#include "rtc_base/logging.h"
#include "rtc_base/string_utils.h"
#include "rtc_base/time_utils.h"
#include "third_party/libyuv/include/libyuv/convert_from.h"
#include "third_party/libyuv/include/libyuv/planar_functions.h"

#pragma comment(lib, "mfplat.lib")
#pragma comment(lib, "mfuuid.lib")
#pragma comment(lib, "mf.lib")

namespace webrtc {
namespace {

std::string HrStr(HRESULT hr) {
  char buf[16];
  std::snprintf(buf, sizeof(buf), "0x%08lX", static_cast<unsigned long>(hr));
  return std::string(buf);
}

constexpr size_t kMaxPendingFrameTimings = 64;
// NVIDIA's PCI vendor id, as Media Foundation reports it for a hardware encoder.
constexpr wchar_t kNvidiaVendor[] = L"VEN_10DE";

// Media Foundation's AV1 ("AV01"), written out: older Windows SDKs don't name it.
const GUID kMfVideoFormatAv1 = {0x31305641, 0x0000, 0x0010,
                                    {0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71}};
// MFSampleExtension_VideoEncodeQP: the quantizer the encoder used for a frame, when it says.
const GUID kSampleEncodeQp = {0xb2efe478, 0xf979, 0x4c66,
                                  {0xb9, 0x5e, 0xee, 0x2b, 0x82, 0xc8, 0x2f, 0x36}};

// The hardware AV1 encoders on this computer, NVIDIA's first. The caller releases them and frees the array.
HRESULT EnumHardwareEncoders(IMFActivate*** activate, UINT32* count) {
  MFT_REGISTER_TYPE_INFO output_type = {MFMediaType_Video, kMfVideoFormatAv1};
  HRESULT hr = MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER,
                         MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                         nullptr, &output_type, activate, count);
  if (FAILED(hr) || *count == 0) return FAILED(hr) ? hr : E_FAIL;
  for (UINT32 i = 1; i < *count; i++) {
    LPWSTR vendor = nullptr;
    UINT32 len = 0;
    if (SUCCEEDED((*activate)[i]->GetAllocatedString(
            MFT_ENUM_HARDWARE_VENDOR_ID_Attribute, &vendor, &len)) &&
        vendor) {
      bool nvidia = _wcsicmp(vendor, kNvidiaVendor) == 0;
      CoTaskMemFree(vendor);
      if (nvidia) {
        std::swap((*activate)[0], (*activate)[i]);
        break;
      }
    }
  }
  return S_OK;
}

std::string FriendlyName(IMFActivate* activate) {
  LPWSTR name = nullptr;
  UINT32 len = 0;
  std::string result = "hardware AV1 encoder";
  if (SUCCEEDED(activate->GetAllocatedString(MFT_FRIENDLY_NAME_Attribute,
                                             &name, &len)) &&
      name) {
    result = webrtc::ToUtf8(name, len);
    CoTaskMemFree(name);
  }
  return result;
}

void SetCodecValue(ICodecAPI* api, const GUID& key, UINT32 value) {
  VARIANT var;
  VariantInit(&var);
  var.vt = VT_UI4;
  var.ulVal = value;
  api->SetValue(&key, &var);
}

void SetCodecBool(ICodecAPI* api, const GUID& key, bool value) {
  VARIANT var;
  VariantInit(&var);
  var.vt = VT_BOOL;
  var.boolVal = value ? VARIANT_TRUE : VARIANT_FALSE;
  api->SetValue(&key, &var);
}

}  // namespace

WmfAv1Encoder::WmfAv1Encoder() = default;

WmfAv1Encoder::~WmfAv1Encoder() {
  Release();
}

bool WmfAv1Encoder::IsSupported(std::string* name) {
  HRESULT com_hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
  bool should_uninit_com = SUCCEEDED(com_hr);
  if (FAILED(MFStartup(MF_VERSION))) {
    if (should_uninit_com) CoUninitialize();
    return false;
  }
  IMFActivate** activate = nullptr;
  UINT32 count = 0;
  bool supported = SUCCEEDED(EnumHardwareEncoders(&activate, &count));
  if (supported && name) *name = FriendlyName(activate[0]);
  if (activate) {
    for (UINT32 i = 0; i < count; i++) activate[i]->Release();
    CoTaskMemFree(activate);
  }
  MFShutdown();
  if (should_uninit_com) CoUninitialize();
  return supported;
}

HRESULT WmfAv1Encoder::InitMediaFoundation() {
  HRESULT com_hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
  if (SUCCEEDED(com_hr)) {
    com_initialized_ = true;
  } else if (com_hr != RPC_E_CHANGED_MODE) {
    RTC_LOG(LS_ERROR) << "CoInitializeEx failed: " << HrStr(com_hr);
    return com_hr;
  }
  HRESULT hr = MFStartup(MF_VERSION);
  if (FAILED(hr)) {
    RTC_LOG(LS_ERROR) << "MFStartup failed: " << HrStr(hr);
    return hr;
  }
  mf_started_ = true;
  return S_OK;
}

HRESULT WmfAv1Encoder::CreateEncoder() {
  IMFActivate** activate = nullptr;
  UINT32 count = 0;
  HRESULT hr = EnumHardwareEncoders(&activate, &count);
  if (FAILED(hr)) {
    RTC_LOG(LS_WARNING) << "No hardware AV1 encoder: " << HrStr(hr);
    if (activate) CoTaskMemFree(activate);
    return E_FAIL;
  }
  name_ = FriendlyName(activate[0]);
  hr = activate[0]->ActivateObject(IID_PPV_ARGS(&encoder_));
  for (UINT32 i = 0; i < count; i++) activate[i]->Release();
  CoTaskMemFree(activate);
  if (FAILED(hr)) {
    RTC_LOG(LS_ERROR) << "Activating " << name_ << " failed: " << HrStr(hr);
    return hr;
  }

  Microsoft::WRL::ComPtr<IMFAttributes> attributes;
  if (SUCCEEDED(encoder_->GetAttributes(&attributes)) && attributes) {
    // Hardware encoders are asynchronous MFTs, locked until unlocked.
    UINT32 is_async = 0;
    if (FAILED(attributes->GetUINT32(MF_TRANSFORM_ASYNC, &is_async))) {
      is_async = 0;
    }
    if (is_async) {
      hr = attributes->SetUINT32(MF_TRANSFORM_ASYNC_UNLOCK, TRUE);
      if (FAILED(hr)) {
        RTC_LOG(LS_ERROR) << "Unlocking " << name_ << " failed: " << HrStr(hr);
        return hr;
      }
      is_async_ = true;
    }
    attributes->SetUINT32(MF_LOW_LATENCY, TRUE);
  }
  if (is_async_) {
    hr = encoder_.As(&event_generator_);
    if (FAILED(hr)) return hr;
    // Frames come from system memory, not a D3D device.
    encoder_->ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, 0);
  }
  return S_OK;
}

HRESULT WmfAv1Encoder::ConfigureOutputType() {
  // Main profile (8 bit, 4:2:0), what WebRTC offers and every AV1 decoder plays; then whatever the encoder picks
  // itself, for one that doesn't take a profile.
  const int profiles[] = {1 /* eAVEncAV1VProfile_Main_420_8 */, -1};
  HRESULT hr = E_FAIL;
  for (int profile : profiles) {
    output_type_.Reset();
    hr = MFCreateMediaType(&output_type_);
    if (FAILED(hr)) return hr;
    output_type_->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    output_type_->SetGUID(MF_MT_SUBTYPE, kMfVideoFormatAv1);
    MFSetAttributeSize(output_type_.Get(), MF_MT_FRAME_SIZE, width_, height_);
    MFSetAttributeRatio(output_type_.Get(), MF_MT_FRAME_RATE, frame_rate_, 1);
    output_type_->SetUINT32(MF_MT_AVG_BITRATE,
                            std::max<uint32_t>(target_bitrate_bps_, 100000));
    output_type_->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    MFSetAttributeRatio(output_type_.Get(), MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
    if (profile >= 0) {
      output_type_->SetUINT32(MF_MT_MPEG2_PROFILE, static_cast<UINT32>(profile));
    }
    hr = encoder_->SetOutputType(output_stream_id_, output_type_.Get(), 0);
    if (SUCCEEDED(hr)) {
      RTC_LOG(LS_INFO) << name_ << ": AV1 profile " << profile;
      return S_OK;
    }
  }
  RTC_LOG(LS_ERROR) << name_ << ": SetOutputType failed: " << HrStr(hr);
  return hr;
}

HRESULT WmfAv1Encoder::ConfigureInputType() {
  HRESULT hr = MFCreateMediaType(&input_type_);
  if (FAILED(hr)) return hr;
  input_type_->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
  input_type_->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_NV12);
  MFSetAttributeSize(input_type_.Get(), MF_MT_FRAME_SIZE, width_, height_);
  MFSetAttributeRatio(input_type_.Get(), MF_MT_FRAME_RATE, frame_rate_, 1);
  input_type_->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
  input_type_->SetUINT32(MF_MT_DEFAULT_STRIDE, width_);
  MFSetAttributeRatio(input_type_.Get(), MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
  hr = encoder_->SetInputType(input_stream_id_, input_type_.Get(), 0);
  if (FAILED(hr)) {
    RTC_LOG(LS_ERROR) << name_ << ": SetInputType failed: " << HrStr(hr);
  }
  return hr;
}

// Real-time settings. Each is optional: an encoder that doesn't take one keeps its own.
void WmfAv1Encoder::ConfigureCodecApi() {
  Microsoft::WRL::ComPtr<ICodecAPI> api;
  if (FAILED(encoder_.As(&api))) return;
  SetCodecValue(api.Get(), CODECAPI_AVEncCommonRateControlMode,
                eAVEncCommonRateControlMode_CBR);
  SetCodecValue(api.Get(), CODECAPI_AVEncCommonMeanBitRate,
                std::max<uint32_t>(target_bitrate_bps_, 100000));
  SetCodecBool(api.Get(), CODECAPI_AVLowLatencyMode, true);
  SetCodecValue(api.Get(), CODECAPI_AVEncMPVDefaultBPictureCount, 0);
  // Key frames only when WebRTC asks (a viewer joins or loses packets), not every second or two: they are big.
  SetScreenGop(api.Get());
}

// Creates the encoder and starts it. [settings_first]: the real-time settings also go in before the formats are
// set. NVIDIA's encoder only keeps the key frame spacing it's given then (it made a key frame about every second
// otherwise, each of them big; with the settings first it made one a minute and the ones asked for). They go in
// again after the formats, as before, for an encoder that only takes them then.
HRESULT WmfAv1Encoder::StartEncoder(bool settings_first) {
  HRESULT hr = InitMediaFoundation();
  if (SUCCEEDED(hr)) hr = CreateEncoder();
  if (FAILED(hr)) return hr;

  DWORD input_count = 0, output_count = 0;
  if (SUCCEEDED(encoder_->GetStreamCount(&input_count, &output_count)) &&
      input_count > 0 && output_count > 0) {
    std::vector<DWORD> input_ids(input_count), output_ids(output_count);
    if (SUCCEEDED(encoder_->GetStreamIDs(input_count, input_ids.data(),
                                         output_count, output_ids.data()))) {
      input_stream_id_ = input_ids[0];
      output_stream_id_ = output_ids[0];
    }
  }

  if (settings_first) ConfigureCodecApi();
  // Output type before input type, as most encoders want.
  hr = ConfigureOutputType();
  if (SUCCEEDED(hr)) hr = ConfigureInputType();
  if (FAILED(hr)) return hr;
  ConfigureCodecApi();

  input_queue_ = {};
  frame_timing_.clear();
  last_timing_ = FrameTiming();
  sequence_header_.clear();

  encoder_->ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
  encoder_->ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
  hr = encoder_->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
  if (FAILED(hr)) {
    RTC_LOG(LS_ERROR) << name_ << ": starting failed: " << HrStr(hr);
    return hr;
  }
  settings_first_ = settings_first;
  delivered_ = false;
  asked_bps_ = std::max<uint32_t>(target_bitrate_bps_, 100000);
  start_note_ = settings_first ? "; settings first" : "; formats first";
  Microsoft::WRL::ComPtr<ICodecAPI> api;
  if (SUCCEEDED(encoder_.As(&api))) {
    start_note_ += "; " + ScreenGopNote(api.Get());
  }
  return S_OK;
}

// What may go out at most while WebRTC wants [wanted_bps]: half as much again (the encoder's own swings fit), never
// under a quarter of the stream's highest bitrate (a share starts low and its first key frame is big) and never over
// that highest bitrate, which is the bitrate chosen in Go live.
uint32_t WmfAv1Encoder::CapLimit(uint32_t wanted_bps) const {
  const uint64_t highest = static_cast<uint64_t>(codec_settings_.maxBitrate) * 1000;
  uint64_t limit = static_cast<uint64_t>(wanted_bps) * 3 / 2;
  limit = std::max<uint64_t>(limit, highest > 0 ? highest / 4 : 2000000);
  if (highest > 0) limit = std::min(limit, highest);
  return static_cast<uint32_t>(limit);
}

void WmfAv1Encoder::UpdateEncoderRate() {
  const uint32_t bps = std::max<uint32_t>(cap_.EncoderRate(target_bitrate_bps_), 100000);
  if (bps == asked_bps_ || !encoder_) return;
  Microsoft::WRL::ComPtr<ICodecAPI> api;
  if (SUCCEEDED(encoder_.As(&api))) {
    SetCodecValue(api.Get(), CODECAPI_AVEncCommonMeanBitRate, bps);
    asked_bps_ = bps;
  }
}

int WmfAv1Encoder::InitEncode(const VideoCodec* codec_settings,
                               const Settings& settings) {
  if (!codec_settings || codec_settings->width < 2 ||
      codec_settings->height < 2) {
    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
  }
  if (codec_settings->numberOfSimulcastStreams > 1) {
    // One stream per encoder (SimulcastEncoderAdapter splits them).
    return WEBRTC_VIDEO_CODEC_ERR_SIMULCAST_PARAMETERS_NOT_SUPPORTED;
  }

  Release();

  codec_settings_ = *codec_settings;
  width_ = codec_settings->width & ~1;
  height_ = codec_settings->height & ~1;
  target_bitrate_bps_ = codec_settings->startBitrate * 1000;
  cap_.Reset();
  cap_.SetLimit(CapLimit(target_bitrate_bps_), target_bitrate_bps_);
  key_frame_owed_ = false;
  cap_note_.clear();
  cap_noted_ = 0;
  cap_noted_ms_ = 0;
  frame_rate_ = codec_settings->maxFramerate;
  if (frame_rate_ == 0) frame_rate_ = 30;

  if (FAILED(StartEncoder(/*settings_first=*/true))) {
    Release();
    if (FAILED(StartEncoder(/*settings_first=*/false))) {
      Release();
      return WEBRTC_VIDEO_CODEC_ERROR;
    }
  }

  initialized_ = true;
  RTC_LOG(LS_INFO) << "Hardware AV1 (" << name_ << "): " << width_ << "x"
                   << height_ << " @ " << frame_rate_ << " fps, "
                   << target_bitrate_bps_ / 1000 << " kbps"
                   << (is_async_ ? " (async)" : "");
  return WEBRTC_VIDEO_CODEC_OK;
}

HRESULT WmfAv1Encoder::ProcessInput(const VideoFrame& frame) {
  scoped_refptr<I420BufferInterface> i420 = frame.video_frame_buffer()->ToI420();
  if (!i420) return E_FAIL;
  if (i420->width() != width_ || i420->height() != height_) {
    if (!scaled_ || scaled_->width() != width_ || scaled_->height() != height_)
      scaled_ = I420Buffer::Create(width_, height_);
    scaled_->ScaleFrom(*i420);
    i420 = scaled_;
  }

  const DWORD size = width_ * height_ * 3 / 2;
  Microsoft::WRL::ComPtr<IMFMediaBuffer> buffer;
  HRESULT hr = MFCreateMemoryBuffer(size, &buffer);
  if (FAILED(hr)) return hr;
  BYTE* dst = nullptr;
  hr = buffer->Lock(&dst, nullptr, nullptr);
  if (FAILED(hr)) return hr;
  // Straight into the encoder's buffer: one copy, no extra frame in between.
  const int converted = libyuv::I420ToNV12(i420->DataY(), i420->StrideY(), i420->DataU(),
                     i420->StrideU(), i420->DataV(), i420->StrideV(), dst,
                     width_, dst + width_ * height_, width_, width_, height_);
  hr = buffer->Unlock();
  if (FAILED(hr)) return hr;
  if (converted != 0) return E_FAIL;
  hr = buffer->SetCurrentLength(size);
  if (FAILED(hr)) return hr;

  Microsoft::WRL::ComPtr<IMFSample> sample;
  hr = MFCreateSample(&sample);
  if (FAILED(hr)) return hr;
  hr = sample->AddBuffer(buffer.Get());
  if (FAILED(hr)) return hr;
  LONGLONG sample_time = frame.timestamp_us() * 10;
  sample->SetSampleTime(sample_time);
  sample->SetSampleDuration(static_cast<LONGLONG>(10000000.0 / frame_rate_));

  hr = encoder_->ProcessInput(input_stream_id_, sample.Get(), 0);
  if (FAILED(hr)) return hr;

  FrameTiming timing;
  timing.timestamp_us = frame.timestamp_us();
  timing.ntp_time_ms = frame.ntp_time_ms();
  timing.rtp_timestamp = frame.rtp_timestamp();
  timing.color_space = frame.color_space();
  frame_timing_[sample_time] = timing;
  last_timing_ = timing;
  while (frame_timing_.size() > kMaxPendingFrameTimings) {
    frame_timing_.erase(frame_timing_.begin());
  }
  return S_OK;
}

HRESULT WmfAv1Encoder::ProcessOutput() {
  MFT_OUTPUT_DATA_BUFFER output_data = {};
  output_data.dwStreamID = output_stream_id_;

  MFT_OUTPUT_STREAM_INFO stream_info = {};
  HRESULT hr = encoder_->GetOutputStreamInfo(output_stream_id_, &stream_info);
  if (FAILED(hr)) return hr;
  bool provides_samples =
      (stream_info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES |
                              MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES)) != 0;

  Microsoft::WRL::ComPtr<IMFSample> own_sample;
  if (!provides_samples) {
    hr = MFCreateSample(&own_sample);
    if (FAILED(hr)) return hr;
    DWORD buffer_size = std::max(stream_info.cbSize,
                                 static_cast<DWORD>(width_ * height_ * 2));
    hr = output_buffer_.Attach(own_sample.Get(), buffer_size);
    if (FAILED(hr)) return hr;
    output_data.pSample = own_sample.Get();
  }

  DWORD status = 0;
  hr = encoder_->ProcessOutput(0, 1, &output_data, &status);
  if (output_data.pEvents) {
    output_data.pEvents->Release();
    output_data.pEvents = nullptr;
  }
  if (hr == MF_E_TRANSFORM_STREAM_CHANGE) {
    // The encoder wants its output type set again (some do once at the start).
    Microsoft::WRL::ComPtr<IMFMediaType> type;
    if (SUCCEEDED(encoder_->GetOutputAvailableType(output_stream_id_, 0, &type))) {
      encoder_->SetOutputType(output_stream_id_, type.Get(), 0);
    }
    return MF_E_TRANSFORM_NEED_MORE_INPUT;
  }
  if (hr == MF_E_TRANSFORM_NEED_MORE_INPUT) return hr;
  if (FAILED(hr)) {
    RTC_LOG(LS_ERROR) << name_ << ": ProcessOutput failed: " << HrStr(hr);
    return hr;
  }

  // A sample the encoder made is ours to release.
  Microsoft::WRL::ComPtr<IMFSample> result;
  if (provides_samples) {
    result.Attach(output_data.pSample);
  } else {
    result = own_sample;
  }
  if (!result) return E_FAIL;

  Microsoft::WRL::ComPtr<IMFMediaBuffer> contiguous;
  hr = result->ConvertToContiguousBuffer(&contiguous);
  if (FAILED(hr)) return hr;
  BYTE* data = nullptr;
  DWORD length = 0;
  hr = contiguous->Lock(&data, nullptr, &length);
  if (FAILED(hr)) return hr;
  LONGLONG sample_time = -1;
  if (FAILED(result->GetSampleTime(&sample_time))) sample_time = -1;
  UINT32 clean_point = 0;
  if (FAILED(result->GetUINT32(MFSampleExtension_CleanPoint, &clean_point))) clean_point = 0;
  UINT64 encode_qp = 0;
  int qp = -1;
  if (SUCCEEDED(result->GetUINT64(kSampleEncodeQp, &encode_qp))) {
    qp = static_cast<int>(encode_qp & 0xFFFF);  // the first of up to four: the picture's own
    if (qp > 255) qp = -1;
  }
  if (length > 0) Deliver(data, length, sample_time, clean_point != 0, qp);
  contiguous->Unlock();
  return S_OK;
}

void WmfAv1Encoder::Deliver(const uint8_t* data, size_t size, LONGLONG sample_time,
                            bool clean_point, int qp) {
  if (!callback_) return;

  FrameTiming timing = last_timing_;
  auto it = frame_timing_.find(sample_time);
  if (it != frame_timing_.end()) {
    timing = it->second;
    frame_timing_.erase(frame_timing_.begin(), std::next(it));
  }

  // A key frame says so at the start of its frame header (shown now, frame type 0). When the bytes can't be read
  // as OBUs, what the encoder marked the frame as counts.
  bool is_keyframe = clean_point;
  bool has_sequence_header = false;
  wmf_headers::Av1Headers headers;
  if (wmf_headers::ReadAv1(data, size, headers)) {
    if (headers.sequence_end) {
      has_sequence_header = true;
      sequence_header_.assign(data + headers.sequence_start, data + headers.sequence_end);
    }
    if (headers.has_frame) is_keyframe = headers.key;
  } else if (!warned_format_) {
    warned_format_ = true;
    RTC_LOG(LS_WARNING) << name_ << ": AV1 output isn't a row of OBUs with sizes (first byte "
                        << (size > 0 ? static_cast<int>(data[0]) : -1) << ")";
  }

  // Every key frame needs the sequence header in front, for whoever starts watching then: the last one seen is put
  // there when the encoder left it out.
  const uint8_t* payload = data;
  size_t payload_size = size;
  if (is_keyframe && !has_sequence_header && !sequence_header_.empty()) {
    out_.clear();
    out_.insert(out_.end(), sequence_header_.begin(), sequence_header_.end());
    out_.insert(out_.end(), data, data + size);
    payload = out_.data();
    payload_size = out_.size();
  }

  EncodedImage image;
  image.SetEncodedData(EncodedImageBuffer::Create(payload, payload_size));
  image._encodedWidth = width_;
  image._encodedHeight = height_;
  image.SetRtpTimestamp(timing.rtp_timestamp);
  image.capture_time_ms_ = timing.timestamp_us / 1000;
  image.ntp_time_ms_ = timing.ntp_time_ms;
  image.SetColorSpace(timing.color_space);
  image.set_frame_type(is_keyframe ? VideoFrameType::kVideoFrameKey
                                   : VideoFrameType::kVideoFrameDelta);
  image.qp_ = qp;

  // One layer, each frame built on the one before (L1T1): told to WebRTC the way its own AV1 encoder does, so the
  // frames go out with the description the voice server reads to pass AV1 on.
  CodecSpecificInfo info;
  info.codecType = kVideoCodecAV1;
  info.scalability_mode = ScalabilityMode::kL1T1;
  GenericFrameInfo frame_info;
  frame_info.encoder_buffers.emplace_back(0, /*referenced=*/!is_keyframe, /*updated=*/true);
  frame_info.decode_target_indications = {DecodeTargetIndication::kSwitch};
  frame_info.part_of_chain = {true};
  info.generic_frame_info = std::move(frame_info);
  if (is_keyframe) {
    FrameDependencyStructure structure;
    structure.num_decode_targets = 1;
    structure.num_chains = 1;
    structure.decode_target_protected_by_chain = {0};
    FrameDependencyTemplate key_frame;
    key_frame.decode_target_indications = {DecodeTargetIndication::kSwitch};
    key_frame.chain_diffs = {0};
    structure.templates.push_back(key_frame);
    FrameDependencyTemplate delta_frame;
    delta_frame.decode_target_indications = {DecodeTargetIndication::kSwitch};
    delta_frame.chain_diffs = {1};
    delta_frame.frame_diffs = {1};
    structure.templates.push_back(delta_frame);
    structure.resolutions = {RenderResolution(width_, height_)};
    info.template_structure = std::move(structure);
  }
  cap_.Sent(image.size(), is_keyframe);
  delivered_ = true;
  callback_->OnEncodedImage(image, &info);
}

HRESULT WmfAv1Encoder::PumpEvent() {
  Microsoft::WRL::ComPtr<IMFMediaEvent> event;
  HRESULT hr =
      event_generator_->GetEvent(MF_EVENT_FLAG_NO_WAIT, &event);
  if (FAILED(hr)) return hr;
  MediaEventType type = MEUnknown;
  hr = event->GetType(&type);
  if (FAILED(hr)) return hr;
  switch (type) {
    case METransformNeedInput:
      input_queue_.Request();
      return S_OK;
    case METransformHaveOutput:
      hr = ProcessOutput();
      return hr == MF_E_TRANSFORM_NEED_MORE_INPUT ? S_OK : hr;
    case MEError: {
      HRESULT status = S_OK;
      event->GetStatus(&status);
      RTC_LOG(LS_ERROR) << name_ << ": MEError " << HrStr(status);
      return FAILED(status) ? status : E_FAIL;
    }
    default:
      return S_OK;
  }
}

int WmfAv1Encoder::Encode(const VideoFrame& input_image,
                           const std::vector<VideoFrameType>* frame_types) {
  if (!initialized_ || !callback_) return WEBRTC_VIDEO_CODEC_UNINITIALIZED;

  bool key_frame = key_frame_owed_;
  if (frame_types) {
    for (VideoFrameType type : *frame_types) {
      if (type == VideoFrameType::kVideoFrameKey) key_frame = true;
    }
  }

  // The hard limit on what goes out (wmf_rate_cap.h): leave this frame out when too much went out just before, and
  // ask the encoder for less while it makes more than it may. A key frame asked for meanwhile comes with the next
  // frame that goes in. What the limit did shows in the encoder's name, brought up to date every half minute.
  const int64_t now_ms = webrtc::TimeMillis();
  const bool room = cap_.Allow(now_ms);
  UpdateEncoderRate();
  if (cap_.Count() != cap_noted_ && now_ms - cap_noted_ms_ >= 30000) {
    cap_noted_ = cap_.Count();
    cap_noted_ms_ = now_ms;
    cap_note_ = cap_.Note();
  }
  if (!room) {
    key_frame_owed_ = key_frame;
    return WEBRTC_VIDEO_CODEC_OK;
  }
  key_frame_owed_ = false;

  // Force an IDR only once the transform is ready to consume the frame.
  auto submit = [&]() {
    if (key_frame) {
      Microsoft::WRL::ComPtr<ICodecAPI> api;
      if (SUCCEEDED(encoder_.As(&api))) {
        SetCodecValue(api.Get(), CODECAPI_AVEncVideoForceKeyFrame, 1);
      }
    }
    return ProcessInput(input_image);
  };

  HRESULT hr;
  if (is_async_) {
    hr = input_queue_.Encode(now_ms, [this] { return PumpEvent(); }, submit);
  } else {
    hr = submit();
    if (hr == MF_E_NOTACCEPTING) {
      while (true) {
        HRESULT out = ProcessOutput();
        if (out == MF_E_TRANSFORM_NEED_MORE_INPUT || FAILED(out)) break;
      }
      hr = submit();
    }
    if (SUCCEEDED(hr)) {
      while (true) {
        HRESULT out = ProcessOutput();
        if (out == MF_E_TRANSFORM_NEED_MORE_INPUT || FAILED(out)) break;
      }
    }
  }
  if (hr == MF_E_NOTACCEPTING) {
    key_frame_owed_ = key_frame;
    return WEBRTC_VIDEO_CODEC_OK;
  }
  if (FAILED(hr) && settings_first_ && !delivered_) {
    // Started with the settings before the formats and no frame ever came out: once more the way it always started,
    // before handing over to the processor.
    RTC_LOG(LS_WARNING) << name_ << ": encode failed (" << HrStr(hr)
                        << ") before any frame, starting again without the key frame settings first.";
    Release();
    if (SUCCEEDED(StartEncoder(/*settings_first=*/false))) {
      initialized_ = true;
      key_frame_owed_ = true;
      return WEBRTC_VIDEO_CODEC_OK;  // this frame is left out
    }
    Release();
    return WEBRTC_VIDEO_CODEC_FALLBACK_SOFTWARE;
  }
  if (FAILED(hr)) {
    // Hand over to the CPU encoder for the rest of this share (see wmf_av1_factory.cc).
    RTC_LOG(LS_ERROR) << name_ << ": encode failed (" << HrStr(hr)
                      << "), using the software encoder.";
    return WEBRTC_VIDEO_CODEC_FALLBACK_SOFTWARE;
  }
  return WEBRTC_VIDEO_CODEC_OK;
}

int WmfAv1Encoder::RegisterEncodeCompleteCallback(
    EncodedImageCallback* callback) {
  callback_ = callback;
  return WEBRTC_VIDEO_CODEC_OK;
}

void WmfAv1Encoder::SetRates(const RateControlParameters& parameters) {
  if (!initialized_ || !encoder_) return;
  uint32_t bps = parameters.bitrate.get_sum_bps();
  if (parameters.framerate_fps >= 1) {
    frame_rate_ = static_cast<uint32_t>(parameters.framerate_fps + 0.5);
  }
  if (bps == 0) return;  // the layer is paused
  // The limit follows what WebRTC wants to go out (before it corrects for an encoder that makes too much).
  const uint32_t wanted = parameters.target_bitrate.get_sum_bps();
  const uint32_t requested = wanted > 0 ? wanted : bps;
  cap_.SetLimit(CapLimit(requested), requested);
  target_bitrate_bps_ = bps;
  UpdateEncoderRate();
}

VideoEncoder::EncoderInfo WmfAv1Encoder::GetEncoderInfo() const {
  EncoderInfo info;
  info.implementation_name = "WMF_AV1 (" + name_ + start_note_ + cap_note_ + ")";
  info.is_hardware_accelerated = true;
  info.supports_native_handle = false;
  info.supports_simulcast = false;
  info.requested_resolution_alignment = 2;  // NV12 needs even sizes
  return info;
}

int WmfAv1Encoder::Release() {
  if (encoder_) {
    encoder_->ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
    encoder_->ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
    encoder_->ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
    // Async hardware MFTs hold a reference to themselves until shut down.
    Microsoft::WRL::ComPtr<IMFShutdown> shutdown;
    if (SUCCEEDED(encoder_.As(&shutdown))) shutdown->Shutdown();
    encoder_.Reset();
  }
  event_generator_.Reset();
  scaled_ = nullptr;
  output_buffer_.Reset();
  input_type_.Reset();
  output_type_.Reset();
  is_async_ = false;
  input_queue_ = {};
  frame_timing_.clear();
  last_timing_ = FrameTiming();
  if (mf_started_) {
    MFShutdown();
    mf_started_ = false;
  }
  if (com_initialized_) {
    CoUninitialize();
    com_initialized_ = false;
  }
  initialized_ = false;
  return WEBRTC_VIDEO_CODEC_OK;
}

}  // namespace webrtc
