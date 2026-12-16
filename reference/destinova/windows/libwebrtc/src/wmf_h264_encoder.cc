// Destinova: H.264 encoding on the graphics card through Windows Media Foundation. See wmf_h264_encoder.h.
// Based on wmf_h265_encoder.cc from webrtc-sdk/libwebrtc (BSD-3-Clause).

#include "src/win/wmf_h264_encoder.h"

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

#include "api/video/encoded_image.h"
#include "api/video/i420_buffer.h"
#include "api/video/video_codec_type.h"
#include "modules/video_coding/codecs/h264/include/h264_globals.h"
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

// The hardware H.264 encoders on this computer, NVIDIA's first. The caller releases them and frees the array.
HRESULT EnumHardwareEncoders(IMFActivate*** activate, UINT32* count) {
  MFT_REGISTER_TYPE_INFO output_type = {MFMediaType_Video, MFVideoFormat_H264};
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
  std::string result = "hardware H.264 encoder";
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

WmfH264Encoder::WmfH264Encoder() = default;

WmfH264Encoder::~WmfH264Encoder() {
  Release();
}

bool WmfH264Encoder::IsSupported(std::string* name) {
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

HRESULT WmfH264Encoder::InitMediaFoundation() {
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

HRESULT WmfH264Encoder::CreateEncoder() {
  IMFActivate** activate = nullptr;
  UINT32 count = 0;
  HRESULT hr = EnumHardwareEncoders(&activate, &count);
  if (FAILED(hr)) {
    RTC_LOG(LS_WARNING) << "No hardware H.264 encoder: " << HrStr(hr);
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

HRESULT WmfH264Encoder::ConfigureOutputType() {
  // Baseline first: it's what WebRTC's H.264 offers (constrained baseline) and every viewer decodes it. Main as a
  // last resort for an encoder that won't do Baseline.
  const UINT32 profiles[] = {eAVEncH264VProfile_Base,
                             256 /* constrained baseline */,
                             eAVEncH264VProfile_Main};
  HRESULT hr = E_FAIL;
  for (UINT32 profile : profiles) {
    output_type_.Reset();
    hr = MFCreateMediaType(&output_type_);
    if (FAILED(hr)) return hr;
    output_type_->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    output_type_->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_H264);
    MFSetAttributeSize(output_type_.Get(), MF_MT_FRAME_SIZE, width_, height_);
    MFSetAttributeRatio(output_type_.Get(), MF_MT_FRAME_RATE, frame_rate_, 1);
    output_type_->SetUINT32(MF_MT_AVG_BITRATE,
                            std::max<uint32_t>(target_bitrate_bps_, 100000));
    output_type_->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    MFSetAttributeRatio(output_type_.Get(), MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
    output_type_->SetUINT32(MF_MT_MPEG2_PROFILE, profile);
    hr = encoder_->SetOutputType(output_stream_id_, output_type_.Get(), 0);
    if (SUCCEEDED(hr)) {
      RTC_LOG(LS_INFO) << name_ << ": H.264 profile " << profile;
      return S_OK;
    }
  }
  RTC_LOG(LS_ERROR) << name_ << ": SetOutputType failed: " << HrStr(hr);
  return hr;
}

HRESULT WmfH264Encoder::ConfigureInputType() {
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
void WmfH264Encoder::ConfigureCodecApi() {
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
HRESULT WmfH264Encoder::StartEncoder(bool settings_first) {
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
  sps_.clear();
  pps_.clear();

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
uint32_t WmfH264Encoder::CapLimit(uint32_t wanted_bps) const {
  const uint64_t highest = static_cast<uint64_t>(codec_settings_.maxBitrate) * 1000;
  uint64_t limit = static_cast<uint64_t>(wanted_bps) * 3 / 2;
  limit = std::max<uint64_t>(limit, highest > 0 ? highest / 4 : 2000000);
  if (highest > 0) limit = std::min(limit, highest);
  return static_cast<uint32_t>(limit);
}

void WmfH264Encoder::UpdateEncoderRate() {
  const uint32_t bps = std::max<uint32_t>(cap_.EncoderRate(target_bitrate_bps_), 100000);
  if (bps == asked_bps_ || !encoder_) return;
  Microsoft::WRL::ComPtr<ICodecAPI> api;
  if (SUCCEEDED(encoder_.As(&api))) {
    SetCodecValue(api.Get(), CODECAPI_AVEncCommonMeanBitRate, bps);
    asked_bps_ = bps;
  }
}

int WmfH264Encoder::InitEncode(const VideoCodec* codec_settings,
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
  RTC_LOG(LS_INFO) << "Hardware H.264 (" << name_ << "): " << width_ << "x"
                   << height_ << " @ " << frame_rate_ << " fps, "
                   << target_bitrate_bps_ / 1000 << " kbps"
                   << (is_async_ ? " (async)" : "");
  return WEBRTC_VIDEO_CODEC_OK;
}

HRESULT WmfH264Encoder::ProcessInput(const VideoFrame& frame) {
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

HRESULT WmfH264Encoder::ProcessOutput() {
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
  if (length > 0) Deliver(data, length, sample_time);
  contiguous->Unlock();
  return S_OK;
}

void WmfH264Encoder::Deliver(const uint8_t* data, size_t size,
                             LONGLONG sample_time) {
  if (!callback_) return;

  FrameTiming timing = last_timing_;
  auto it = frame_timing_.find(sample_time);
  if (it != frame_timing_.end()) {
    timing = it->second;
    frame_timing_.erase(frame_timing_.begin(), std::next(it));
  }

  bool is_keyframe = false;
  bool has_sps = false;
  wmf_headers::VisitNalus(data, size, [&](size_t start, size_t end) {
    const uint8_t type = data[start] & 0x1F;
    if (type == 5) is_keyframe = true;
    if (type == 7) {
      has_sps = true;
      sps_.assign(data + start, data + end);
    } else if (type == 8) {
      pps_.assign(data + start, data + end);
    }
  });

  const uint8_t* payload = data;
  size_t payload_size = size;
  if (is_keyframe && !has_sps && !sps_.empty() && !pps_.empty()) {
    static const uint8_t kStartCode[] = {0, 0, 0, 1};
    out_.clear();
    out_.insert(out_.end(), kStartCode, kStartCode + 4);
    out_.insert(out_.end(), sps_.begin(), sps_.end());
    out_.insert(out_.end(), kStartCode, kStartCode + 4);
    out_.insert(out_.end(), pps_.begin(), pps_.end());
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
  bitstream_parser_.ParseBitstream(
      std::span<const uint8_t>(payload, payload_size));
  image.qp_ = bitstream_parser_.GetLastSliceQp().value_or(-1);

  CodecSpecificInfo info;
  info.codecType = kVideoCodecH264;
  info.codecSpecific.H264.packetization_mode =
      H264PacketizationMode::NonInterleaved;
  info.codecSpecific.H264.temporal_idx = kNoTemporalIdx;
  info.codecSpecific.H264.idr_frame = is_keyframe;
  info.codecSpecific.H264.base_layer_sync = false;
  cap_.Sent(image.size(), is_keyframe);
  delivered_ = true;
  callback_->OnEncodedImage(image, &info);
}

HRESULT WmfH264Encoder::PumpEvent() {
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

int WmfH264Encoder::Encode(const VideoFrame& input_image,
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
    // Hand over to the CPU encoder for the rest of this share (see the factory).
    RTC_LOG(LS_ERROR) << name_ << ": encode failed (" << HrStr(hr)
                      << "), using the software encoder.";
    return WEBRTC_VIDEO_CODEC_FALLBACK_SOFTWARE;
  }
  return WEBRTC_VIDEO_CODEC_OK;
}

int WmfH264Encoder::RegisterEncodeCompleteCallback(
    EncodedImageCallback* callback) {
  callback_ = callback;
  return WEBRTC_VIDEO_CODEC_OK;
}

void WmfH264Encoder::SetRates(const RateControlParameters& parameters) {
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

VideoEncoder::EncoderInfo WmfH264Encoder::GetEncoderInfo() const {
  EncoderInfo info;
  info.implementation_name = "WMF_H264 (" + name_ + start_note_ + cap_note_ + ")";
  info.is_hardware_accelerated = true;
  info.supports_native_handle = false;
  info.supports_simulcast = false;
  info.requested_resolution_alignment = 2;  // NV12 needs even sizes
  return info;
}

int WmfH264Encoder::Release() {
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
