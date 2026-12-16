"""Adds Destinova's hardware H.264 encoder (src/) and lighter screen capture to a webrtc-sdk/libwebrtc checkout:
python apply.py <libwebrtc dir>.

Only the Windows build changes, and only inside the library: its public headers (what flutter_webrtc compiles
against) stay as they are, so the result is a drop-in libwebrtc.dll.
"""
import os
import shutil
import sys

lib = sys.argv[1]
here = os.path.dirname(os.path.abspath(__file__))

# Our H.264 encoder, and our H.265 decoder in place of the library's (which showed shared screens black or at about
# a frame a second; see wmf_h265_decoder.h).
for name in ('wmf_frame_headers.h', 'wmf_video_io.h', 'screen_fit.h', 'game_cursor_composer.h', 'wmf_screen_gop.h', 'screen_sharpen.h', 'wmf_rate_cap.h', 'wmf_h264_encoder.h', 'wmf_h264_encoder.cc', 'wmf_h264_factory.h', 'wmf_h264_factory.cc',
             'wmf_av1_encoder.h', 'wmf_av1_encoder.cc', 'wmf_av1_factory.h', 'wmf_av1_factory.cc',
             'wmf_h265_decoder.h', 'wmf_h265_decoder.cc'):
    shutil.copy2(os.path.join(here, 'src', name), os.path.join(lib, 'src', 'win', name))


def replace_once(path, old, new):
    with open(path, encoding='utf-8') as f:
        text = f.read()
    if text.count(old) != 1:
        sys.exit(f'{path}: expected exactly one "{old[:60]}..." (found {text.count(old)}); the library changed')
    with open(path, 'w', encoding='utf-8', newline='') as f:
        f.write(text.replace(old, new))


# Built with the Windows Media Foundation H.265 files (Windows, without the Intel Media SDK).
replace_once(os.path.join(lib, 'BUILD.gn'),
             '      "src/win/wmf_h265_factory.h",\n',
             '      "src/win/wmf_h265_factory.h",\n'
             '      "src/win/wmf_h264_encoder.cc",\n'
             '      "src/win/wmf_h264_encoder.h",\n'
             '      "src/win/screen_fit.h",\n'
             '      "src/win/game_cursor_composer.h",\n'
             '      "src/win/wmf_screen_gop.h",\n'
             '      "src/win/screen_sharpen.h",\n'
             '      "src/win/wmf_rate_cap.h",\n'
             '      "src/win/wmf_frame_headers.h",\n'
             '      "src/win/wmf_video_io.h",\n'
             '      "src/win/wmf_h264_factory.cc",\n'
             '      "src/win/wmf_h264_factory.h",\n'
             '      "src/win/wmf_av1_encoder.cc",\n'
             '      "src/win/wmf_av1_encoder.h",\n'
             '      "src/win/wmf_av1_factory.cc",\n'
             '      "src/win/wmf_av1_factory.h",\n')
replace_once(os.path.join(lib, 'BUILD.gn'),
             '    "../media:rtc_media_base",\n',
             '    "../media:rtc_media_base",\n'
             '    "../media:rtc_simulcast_encoder_adapter",\n')

factory = os.path.join(lib, 'src', 'rtc_peerconnection_factory_impl.cc')
replace_once(factory,
             '#include "src/win/wmf_h265_factory.h"\n',
             '#include "src/win/wmf_h265_factory.h"\n#include "src/win/wmf_h264_factory.h"\n'
             '#include "src/win/wmf_av1_factory.h"\n')
replace_once(factory,
             '        webrtc::CreateWmfH265EncoderFactory(\n'
             '            webrtc::CreateBuiltinVideoEncoderFactory()),\n',
             '        webrtc::CreateWmfH265EncoderFactory(webrtc::CreateWmfAv1EncoderFactory(\n'
             '            webrtc::CreateWmfH264EncoderFactory(webrtc::CreateBuiltinVideoEncoderFactory()))),\n')
# Shared screens in H.264 decoded on the graphics card too (Windows' decoder, WebRTC's own as the fallback).
replace_once(factory,
             '        webrtc::CreateWmfH265DecoderFactory(\n'
             '            webrtc::CreateBuiltinVideoDecoderFactory()),\n',
             '        webrtc::CreateWmfH265DecoderFactory(webrtc::CreateWmfH264DecoderFactory(\n'
             '            webrtc::CreateBuiltinVideoDecoderFactory())),\n')
replace_once(os.path.join(lib, 'BUILD.gn'),
             '    "../media:rtc_simulcast_encoder_adapter",\n',
             '    "../media:rtc_simulcast_encoder_adapter",\n'
             '    "../api/video_codecs:rtc_software_fallback_wrappers",\n')
# The library's H.265 encoder (shared screens from the Windows app): the real-time settings our H.264 encoder uses,
# set before its media types as some encoders only take them then. Without them the graphics card's encoder held
# frames back (B-frames, no low-latency mode) and sent a key frame every second or two, which at a screen's bitrate
# made the picture blocky.
h265_encoder = os.path.join(lib, 'src', 'win', 'wmf_h265_encoder.cc')
replace_once(h265_encoder, '#include <wmcodecdsp.h>\n',
             '#include <wmcodecdsp.h>\n#include "src/win/wmf_screen_gop.h"\n')
replace_once(h265_encoder, '  codec_settings_ = *codec_settings;\n',
             '  blocked_since_ms_ = -1;\n  key_frame_owed_ = false;\n'
             '  gop_note_.clear();\n  codec_settings_ = *codec_settings;\n')
# Write straight into the sample, avoiding a full NV12 copy per frame. Match
# H.264 and AV1 when WebRTC delivers a different size during a live switch.
hevc_header = os.path.join(lib, 'src', 'win', 'wmf_h265_encoder.h')
replace_once(hevc_header, '#include "api/video/video_frame.h"',
             '#include "api/video/i420_buffer.h"\n#include "api/video/video_frame.h"')
replace_once(hevc_header, '  std::vector<uint8_t> nv12_buffer_;',
             '  scoped_refptr<I420Buffer> scaled_;')
replace_once(h265_encoder, '''  // Pre-allocate NV12 conversion buffer
  nv12_buffer_.resize(width_ * height_ * 3 / 2);
''', '  scaled_ = nullptr;\n')
replace_once(h265_encoder, '  int y_stride = i420_buffer->StrideY();', '''  if (!i420_buffer) return E_FAIL;
  if (i420_buffer->width() != width_ || i420_buffer->height() != height_) {
    if (!scaled_) scaled_ = I420Buffer::Create(width_, height_);
    scaled_->ScaleFrom(*i420_buffer);
    i420_buffer = scaled_;
  }
  int y_stride = i420_buffer->StrideY();''')
replace_once(h265_encoder, '''  // Convert I420 to NV12 using pre-allocated buffer
  libyuv::I420ToNV12(
      i420_buffer->DataY(), y_stride, i420_buffer->DataU(), u_stride,
      i420_buffer->DataV(), v_stride, nv12_buffer_.data(), width_,
      nv12_buffer_.data() + width_ * height_, width_, width_, height_);

''', '')
replace_once(h265_encoder, '  memcpy(buffer_data, nv12_buffer_.data(), nv12_size);',
             '''  if (libyuv::I420ToNV12(
          i420_buffer->DataY(), y_stride, i420_buffer->DataU(), u_stride,
          i420_buffer->DataV(), v_stride, buffer_data, width_,
          buffer_data + width_ * height_, width_, width_, height_) != 0) {
    buffer->Unlock();
    return E_FAIL;
  }''')
# Recycle only caller-owned output storage, never the MFT's input samples.
replace_once(hevc_header, '#include "api/video/i420_buffer.h"',
             '#include "src/win/wmf_video_io.h"\n#include "api/video/i420_buffer.h"')
replace_once(hevc_header, '  scoped_refptr<I420Buffer> scaled_;',
             '  scoped_refptr<I420Buffer> scaled_;\n  WmfOutputBuffer output_buffer_;')
replace_once(h265_encoder, '  event_generator_.Reset();\n',
             '  event_generator_.Reset();\n  output_buffer_.Reset();\n  scaled_ = nullptr;\n')
replace_once(h265_encoder, '    Microsoft::WRL::ComPtr<IMFMediaBuffer> output_buffer;\n', '')
replace_once(h265_encoder,
             '    hr = MFCreateMemoryBuffer(buffer_size, &output_buffer);\n'
             '    if (FAILED(hr)) return hr;\n\n'
             '    hr = output_sample->AddBuffer(output_buffer.Get());',
             '    hr = output_buffer_.Attach(output_sample.Get(), buffer_size);')
# Adopt the transform's sample immediately so an early return also releases it.
replace_once(h265_encoder, '  hr = encoder_->ProcessOutput(0, 1, &output_data, &status);\n',
             '  hr = encoder_->ProcessOutput(0, 1, &output_data, &status);\n'
             '  if (provides_samples) output_sample.Attach(output_data.pSample);\n'
             '  if (output_data.pEvents) output_data.pEvents->Release();\n'
             '  output_data.pEvents = nullptr;\n')
replace_once(h265_encoder, '  if (provides_samples && output_data.pSample) {\n'
             '    output_data.pSample->Release();\n  }\n', '')
# Identify IRAPs while collecting parameter sets, avoiding a second scan.
replace_once(h265_encoder, '#include "src/win/wmf_screen_gop.h"',
             '#include "src/win/wmf_screen_gop.h"\n#include "src/win/wmf_frame_headers.h"')
replace_once(h265_encoder, """    // Determine frame type by scanning NALUs
    bool is_keyframe = false;
    uint8_t sc_length = 0;
    size_t offset = 0;

    while (offset < data_length) {
      int nalu_pos =
          NextNaluPosition(data + offset, data_length - offset, &sc_length);
      if (nalu_pos < 0) break;

      size_t nalu_start = offset + nalu_pos + sc_length;
      if (nalu_start < data_length) {
        // H.265 NALU type is in bits 1-6 of the first byte
        uint8_t nalu_type = (data[nalu_start] >> 1) & 0x3F;
        // IRAP VCL NALUs only: BLA_W_LP(16) through RSV_IRAP_VCL23(23)
        // VPS(32)/SPS(33)/PPS(34) are non-VCL and should NOT mark keyframe
        if (nalu_type >= 16 && nalu_type <= 23) {
          is_keyframe = true;
        }
      }
      offset = nalu_start + 1;
    }

""", '')
# Restore H.265's two-second recovery interval before and after negotiation.
# Keep the longer spacing used by the AV1 and H.264 encoders separate.
replace_once(h265_encoder,
             '  hr = codec_api->SetValue(&CODECAPI_AVEncCommonRateControlMode, &var);\n',
             '  hr = codec_api->SetValue(&CODECAPI_AVEncCommonRateControlMode, &var);\n'
             '  SetScreenGop(codec_api.Get(), 2 * frame_rate_);\n'
             '  gop_note_ = ScreenGopNote(codec_api.Get());\n')
# Rewriting even an unchanged rate can start another GOP on some drivers.
replace_once(h265_encoder,
             '  target_bitrate_bps_ = parameters.bitrate.get_sum_bps();\n'
             '  frame_rate_ = static_cast<uint32_t>(parameters.framerate_fps);\n'
             '  if (frame_rate_ == 0) frame_rate_ = 30;\n',
             '  if (parameters.framerate_fps >= 1)\n'
             '    frame_rate_ = static_cast<uint32_t>(parameters.framerate_fps + 0.5);\n'
             '  const uint32_t bps = parameters.bitrate.get_sum_bps();\n'
             '  if (!bps || bps == target_bitrate_bps_) return;\n')
replace_once(h265_encoder,
             '    var.ulVal = target_bitrate_bps_;\n'
             '    codec_api->SetValue(&CODECAPI_AVEncCommonMeanBitRate, &var);\n',
             '    var.ulVal = bps;\n'
             '    if (SUCCEEDED(codec_api->SetValue(&CODECAPI_AVEncCommonMeanBitRate, &var)))\n'
             '      target_bitrate_bps_ = bps;\n')
# A busy HEVC transform must not block WebRTC's encoder queue. Service
# ready events and retry on the next fresh capture, retaining IDR requests.
replace_once(h265_encoder, '#include <algorithm>\n', '#include <algorithm>\n#include "rtc_base/time_utils.h"\n')
replace_once(h265_encoder, '''  // Wait for the MFT to ask for input, servicing output it produces meanwhile.
  while (pending_input_requests_ == 0) {
    if (++serviced > kMaxEventsPerEncode) {
      RTC_LOG(LS_ERROR) << "HEVC MFT never requested input; dropping frame.";
      return MF_E_NOTACCEPTING;
    }
    HRESULT hr = PumpEvent(/*wait=*/true);
    if (FAILED(hr)) {
      RTC_LOG(LS_ERROR) << "Waiting for HEVC MFT input request failed: "
                        << HrStr(hr);
      return hr;
    }
  }
''', '''  while (!pending_input_requests_ && ++serviced <= kMaxEventsPerEncode) {
    HRESULT event = PumpEvent(/*wait=*/false);
    if (event == MF_E_NO_EVENTS_AVAILABLE) break;
    if (FAILED(event)) return event;
  }
  if (!pending_input_requests_) {
    const int64_t now = webrtc::TimeMillis();
    if (blocked_since_ms_ < 0) blocked_since_ms_ = now;
    return now - blocked_since_ms_ >= 2000 ? E_FAIL : MF_E_NOTACCEPTING;
  }
  blocked_since_ms_ = -1;
''')
replace_once(h265_encoder, '  bool force_key_frame = false;\n',
             '  bool force_key_frame = key_frame_owed_;\n  key_frame_owed_ = false;\n')
replace_once(h265_encoder, '    HRESULT async_hr = EncodeAsync(input_image);\n',
             '    HRESULT async_hr = EncodeAsync(input_image);\n'
             '    if (async_hr == MF_E_NOTACCEPTING) {\n'
             '      key_frame_owed_ = force_key_frame;\n'
             '      return WEBRTC_VIDEO_CODEC_OK;\n'
             '    }\n')
# The level the encoder writes is set by the picture's size and rate further down. What the receiver is offered:
# Main tier level 5.1 covers 1440p60 and up to 40 Mbps.
replace_once(os.path.join(lib, 'src', 'win', 'wmf_h265_factory.cc'),
             '{"level-id", "120"}})};  // Level 4.0',
             '{"level-id", "153"}})};  // Level 5.1')
# Never prepend parameter sets from a previous encoder configuration.
replace_once(h265_encoder,
             '  is_async_ = false;\n  pending_input_requests_ = 0;\n  frame_timing_.clear();\n  last_timing_ = FrameTiming();\n',
             '  is_async_ = false;\n  pending_input_requests_ = 0;\n  frame_timing_.clear();\n  last_timing_ = FrameTiming();\n'
             '  vps_.clear();\n  sps_.clear();\n  pps_.clear();\n')
replace_once(h265_encoder,
             'HRESULT WmfH265Encoder::ConfigureOutputType() {\n'
             '  HRESULT hr = MFCreateMediaType(&output_type_);\n',
             'HRESULT WmfH265Encoder::ConfigureOutputType() {\n'
             '  {\n'
             '    // Destinova: real-time settings, as in wmf_h264_encoder.cc. Each is optional.\n'
             '    Microsoft::WRL::ComPtr<ICodecAPI> api;\n'
             '    if (SUCCEEDED(encoder_.As(&api))) {\n'
             '      VARIANT var;\n'
             '      VariantInit(&var);\n'
             '      var.vt = VT_UI4;\n'
             '      var.ulVal = eAVEncCommonRateControlMode_CBR;\n'
             '      api->SetValue(&CODECAPI_AVEncCommonRateControlMode, &var);\n'
             '      var.ulVal = std::max<UINT32>(target_bitrate_bps_, 100000);\n'
             '      api->SetValue(&CODECAPI_AVEncCommonMeanBitRate, &var);\n'
             '      var.ulVal = 0;\n'
             '      api->SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &var);\n'
             '      SetScreenGop(api.Get(), 2 * frame_rate_);\n'
             '      var.vt = VT_BOOL;\n'
             '      var.boolVal = VARIANT_TRUE;\n'
             '      api->SetValue(&CODECAPI_AVLowLatencyMode, &var);\n'
             '    }\n'
             '  }\n'
             '  HRESULT hr = MFCreateMediaType(&output_type_);\n')
# The library's H.265 encoder: every key frame carries the stream's parameter sets (VPS, SPS, PPS). Graphics card
# encoders (NVIDIA's) put them only before the first key frame, so whoever started watching later got key frames they
# couldn't decode and saw black, while those watching from the start (or after the encoder restarted) saw it fine.
# Done as in wmf_h264_encoder.cc: the last ones seen are kept and put before a key frame that comes without them.
replace_once(os.path.join(lib, 'src', 'win', 'wmf_h265_encoder.h'),
             '  H265BitstreamParser bitstream_parser_;\n',
             '  H265BitstreamParser bitstream_parser_;\n'
             '  // Destinova: the last parameter sets (without start codes), for key frames that come without them.\n'
             '  std::vector<uint8_t> vps_, sps_, pps_, with_params_;\n'
             '  // Destinova: where the last key frame got them (0 none yet, 1 its own, 2 an earlier key frame,\n'
             '  // 3 the output type, 4 nowhere); shown in the encoder name.\n'
             '  int params_state_ = 0;\n')
replace_once(h265_encoder,
             '    // Create encoded image\n'
             '    EncodedImage encoded_image;\n'
             '    encoded_image.SetEncodedData(\n'
             '        EncodedImageBuffer::Create(data, data_length));\n',
             '    bool is_keyframe = false;\n'
             '    // Destinova: parameter sets before every key frame (see apply.py).\n'
             '    const uint8_t* payload = data;\n'
             '    size_t payload_size = data_length;\n'
             '    {\n'
             '      // Keeps the parameter sets found in `bytes`; says which were there.\n'
             '      auto keep_sets = [this](uint8_t* bytes, size_t byte_count, bool* vps_seen,\n'
             '                              bool* sps_seen, bool* pps_seen) {\n'
             '        bool irap = false;\n'
             '        wmf_headers::VisitNalus(bytes, byte_count, [&](size_t first, size_t last) {\n'
             '          const uint8_t kind = (bytes[first] >> 1) & 0x3F;\n'
             '          if (kind >= 16 && kind <= 23) irap = true;\n'
             '          if (kind == 32) {\n'
             '            *vps_seen = true;\n'
             '            vps_.assign(bytes + first, bytes + last);\n'
             '          } else if (kind == 33) {\n'
             '            *sps_seen = true;\n'
             '            sps_.assign(bytes + first, bytes + last);\n'
             '          } else if (kind == 34) {\n'
             '            *pps_seen = true;\n'
             '            pps_.assign(bytes + first, bytes + last);\n'
             '          }\n'
             '        });\n'
             '        return irap;\n'
             '      };\n'
             '      bool has_vps = false, has_sps = false, has_pps = false;\n'
             '      is_keyframe = keep_sets(data, data_length, &has_vps, &has_sps, &has_pps);\n'
             '      if (is_keyframe && has_vps && has_sps && has_pps) {\n'
             '        params_state_ = 1;\n'
             '      } else if (is_keyframe) {\n'
             '        bool from_header = false;\n'
             '        if (vps_.empty() || sps_.empty() || pps_.empty()) {\n'
             '          // None in the stream so far: some encoders give them only with their output type.\n'
             '          Microsoft::WRL::ComPtr<IMFMediaType> current;\n'
             '          UINT32 blob_size = 0;\n'
             '          if (encoder_ &&\n'
             '              SUCCEEDED(encoder_->GetOutputCurrentType(output_stream_id_, &current)) &&\n'
             '              current &&\n'
             '              SUCCEEDED(current->GetBlobSize(MF_MT_MPEG_SEQUENCE_HEADER, &blob_size)) &&\n'
             '              blob_size > 0) {\n'
             '            std::vector<uint8_t> header(blob_size);\n'
             '            bool h_vps = false, h_sps = false, h_pps = false;\n'
             '            if (SUCCEEDED(current->GetBlob(MF_MT_MPEG_SEQUENCE_HEADER, header.data(),\n'
             '                                           blob_size, nullptr))) {\n'
             '              keep_sets(header.data(), header.size(), &h_vps, &h_sps, &h_pps);\n'
             '              from_header = h_vps || h_sps || h_pps;\n'
             '            }\n'
             '          }\n'
             '        }\n'
             '        if (!vps_.empty() && !sps_.empty() && !pps_.empty()) {\n'
             '          static const uint8_t kStartCode[] = {0, 0, 0, 1};\n'
             '          with_params_.clear();\n'
             '          for (const std::vector<uint8_t>* set : {&vps_, &sps_, &pps_}) {\n'
             '            with_params_.insert(with_params_.end(), kStartCode, kStartCode + 4);\n'
             '            with_params_.insert(with_params_.end(), set->begin(), set->end());\n'
             '          }\n'
             '          with_params_.insert(with_params_.end(), data, data + data_length);\n'
             '          payload = with_params_.data();\n'
             '          payload_size = with_params_.size();\n'
             '          params_state_ = from_header ? 3 : 2;\n'
             '        } else {\n'
             '          params_state_ = 4;\n'
             '        }\n'
             '      }\n'
             '    }\n'
             '\n'
             '    // Create encoded image\n'
             '    EncodedImage encoded_image;\n'
             '    encoded_image.SetEncodedData(\n'
             '        EncodedImageBuffer::Create(payload, payload_size));\n')
# The encoder's name says which encoder it is and where its key frames get their parameter sets, so a performance
# report from the sharer shows it: the voice server only starts sending a stream to a viewer at a key frame that
# carries them. When no encoder could be started it says why instead (see InitEncode below).
replace_once(h265_encoder,
             '  info.implementation_name = "WMF_H265";\n',
             '  // Destinova: see apply.py.\n'
             '  const char* params =\n'
             '      params_state_ == 1   ? "key frames come with parameter sets"\n'
             '      : params_state_ == 2 ? "parameter sets added to key frames"\n'
             '      : params_state_ == 3 ? "parameter sets added from the output type"\n'
             '      : params_state_ == 4 ? "key frames without parameter sets"\n'
             '                           : "";\n'
             '  std::string notes;\n'
             '  auto note = [&notes](const std::string& text) {\n'
             '    if (text.empty()) return;\n'
             '    if (!notes.empty()) notes += "; ";\n'
             '    notes += text;\n'
             '  };\n'
             '  if (dead_) {\n'
             '    note(trouble_);\n'
             '  } else {\n'
             '    note(mft_name_);\n'
             '    note(gop_note_);\n'
             '    note(params);\n'
             '    if (!trouble_.empty()) note("started after: " + trouble_);\n'
             '  }\n'
             '  info.implementation_name = dead_ ? "H265 encoder not running" : "WMF_H265";\n'
             '  if (!notes.empty()) info.implementation_name += " (" + notes + ")";\n')
# A new encoder starts without the old one's parameter sets (another size has other ones).
replace_once(h265_encoder,
             '  last_timing_ = FrameTiming();\n'
             '\n'
             '  // Start processing\n',
             '  last_timing_ = FrameTiming();\n'
             '  vps_.clear();\n'
             '  sps_.clear();\n'
             '  pps_.clear();\n'
             '  params_state_ = 0;\n'
             '\n'
             '  // Start processing\n')
# The library's H.265 encoder always asked for level 4.0, which holds 1080p at 30 fps at most: a 1080p 60 fps or
# 1440p screen is above it. The level the picture's size and frame rate need instead (H.265 table A.8; the value is
# 30 times the level), and left to the encoder if it turns that down.
replace_once(h265_encoder,
             '  output_type_->SetUINT32(MF_MT_MPEG2_LEVEL, 120);   // Level 4.0\n',
             '  {\n'
             '    // Destinova: the level this size and frame rate need (see apply.py).\n'
             '    const uint64_t picture = static_cast<uint64_t>(width_) * static_cast<uint64_t>(height_);\n'
             '    const uint64_t rate = picture * (frame_rate_ > 0 ? frame_rate_ : 30);\n'
             '    UINT32 level = 186;  // 6.2\n'
             '    if (picture <= 2228224 && rate <= 66846720) {\n'
             '      level = 120;  // 4.0\n'
             '    } else if (picture <= 2228224 && rate <= 133693440) {\n'
             '      level = 123;  // 4.1\n'
             '    } else if (picture <= 8912896 && rate <= 267386880) {\n'
             '      level = 150;  // 5.0\n'
             '    } else if (picture <= 8912896 && rate <= 534773760) {\n'
             '      level = 153;  // 5.1\n'
             '    } else if (picture <= 8912896 && rate <= 1069547520) {\n'
             '      level = 156;  // 5.2\n'
             '    }\n'
             '    // Main tier 4.1 and 5.0 stop at 20 and 25 Mbps respectively.\n'
             '    if (max_bitrate_bps_ > 20000000) level = std::max<UINT32>(level, 153);\n'
             '    output_type_->SetUINT32(MF_MT_MPEG2_LEVEL, level);\n'
             '  }\n')
replace_once(h265_encoder,
             '  hr = encoder_->SetOutputType(output_stream_id_, output_type_.Get(), 0);\n'
             '  if (FAILED(hr)) {\n'
             '    RTC_LOG(LS_ERROR) << "SetOutputType failed: " << HrStr(hr);\n',
             '  hr = encoder_->SetOutputType(output_stream_id_, output_type_.Get(), 0);\n'
             '  if (FAILED(hr)) {\n'
             '    // Destinova: once more with the level left to the encoder.\n'
             '    output_type_->DeleteItem(MF_MT_MPEG2_LEVEL);\n'
             '    hr = encoder_->SetOutputType(output_stream_id_, output_type_.Get(), 0);\n'
             '  }\n'
             '  if (FAILED(hr)) {\n'
             '    RTC_LOG(LS_ERROR) << "SetOutputType failed: " << HrStr(hr);\n')

# The library's H.265 encoder let go of the graphics card's encoder without shutting it down. Windows asks for that
# of every asynchronous (hardware) encoder: left out, the encoder keeps itself alive, and with it its place on the
# graphics card (NVIDIA cards give out only a few). WebRTC starts the encoder anew every time a shared screen gets its
# first viewer again, so after a few of those no new one could start: WebRTC then quietly sent the screen in VP8 on
# the processor, which the voice server doesn't pass on for a stream announced as H.265 (viewers saw black, "no video
# arriving"). As in wmf_h264_encoder.cc.
replace_once(h265_encoder,
             '    encoder_->ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);\n'
             '    encoder_.Reset();\n',
             '    encoder_->ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);\n'
             '    // Destinova: async hardware MFTs hold a reference to themselves until shut down.\n'
             '    Microsoft::WRL::ComPtr<IMFShutdown> shutdown;\n'
             '    if (SUCCEEDED(encoder_.As(&shutdown))) shutdown->Shutdown();\n'
             '    encoder_.Reset();\n')
# Starting it no longer fails for WebRTC, which answers a failed start by sending VP8 (see above). Every hardware
# H.265 encoder Windows lists is tried, NVIDIA's first as for H.264 (the library took only the first of the list: on a
# computer with two graphics cards that can be the one that isn't in use), then the first once more after a moment (a
# graphics card still letting go of the encoder just released turns a new one down). If none starts, the encoder
# stays quiet and its name says which step failed with which error ("H265 encoder not running (…)"): the app reads
# that, shares the screen in H.264 instead and keeps the reason for the performance report.
replace_once(os.path.join(lib, 'src', 'win', 'wmf_h265_encoder.h'),
             '  int params_state_ = 0;\n',
             '  int params_state_ = 0;\n'
             '  // Destinova: starting the encoder (see apply.py). InitEncodeOnce tries the encoder numbered mft_index_\n'
             '  // of mft_count_; trouble_ collects what failed; dead_ when none could be started.\n'
             '  int InitEncodeOnce(const VideoCodec* codec_settings,\n'
             '                     const Settings& settings);\n'
             '  void Trouble(const char* step, HRESULT hr);\n'
             '  UINT32 mft_index_ = 0;\n'
             '  UINT32 mft_count_ = 0;\n'
             '  int64_t blocked_since_ms_ = -1;\n'
             '  bool key_frame_owed_ = false;\n'
             '  std::string gop_note_;\n'
             '  std::string mft_name_;\n'
             '  std::string trouble_;\n'
             '  bool dead_ = false;\n')
replace_once(h265_encoder,
             '#include <algorithm>\n',
             '#include <wchar.h>\n'
             '\n'
             '#include <algorithm>\n')
replace_once(h265_encoder,
             'int WmfH265Encoder::InitEncode(const VideoCodec* codec_settings,\n'
             '                                const Settings& settings) {\n'
             '  if (!codec_settings) {\n'
             '    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;\n'
             '  }\n'
             '\n'
             '  Release();\n',
             '// Destinova: see apply.py.\n'
             'void WmfH265Encoder::Trouble(const char* step, HRESULT hr) {\n'
             '  char code[32];\n'
             '  snprintf(code, sizeof(code), " 0x%08X", static_cast<unsigned int>(hr));\n'
             '  if (trouble_.size() > 400) return;\n'
             '  if (!trouble_.empty()) trouble_ += "; ";\n'
             '  trouble_ += (mft_name_.empty() ? std::string("encoder") : mft_name_) + ": " + step + code;\n'
             '}\n'
             '\n'
             'int WmfH265Encoder::InitEncode(const VideoCodec* codec_settings,\n'
             '                                const Settings& settings) {\n'
             '  if (!codec_settings) {\n'
             '    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;\n'
             '  }\n'
             '  trouble_.clear();\n'
             '  mft_name_.clear();\n'
             '  dead_ = false;\n'
             '  mft_count_ = 0;\n'
             '  for (UINT32 index = 0; index < 4; ++index) {\n'
             '    mft_index_ = index;\n'
             '    if (InitEncodeOnce(codec_settings, settings) == WEBRTC_VIDEO_CODEC_OK) {\n'
             '      return WEBRTC_VIDEO_CODEC_OK;\n'
             '    }\n'
             '    if (index + 1 >= mft_count_) break;\n'
             '  }\n'
             '  Release();\n'
             '  Sleep(300);\n'
             '  mft_index_ = 0;\n'
             '  if (InitEncodeOnce(codec_settings, settings) == WEBRTC_VIDEO_CODEC_OK) {\n'
             '    return WEBRTC_VIDEO_CODEC_OK;\n'
             '  }\n'
             '  Release();\n'
             '  dead_ = true;\n'
             '  RTC_LOG(LS_ERROR) << "WMF H.265 encoder not running: " << trouble_;\n'
             '  // Not an error for WebRTC: it would send the screen in VP8 instead (see apply.py).\n'
             '  return WEBRTC_VIDEO_CODEC_OK;\n'
             '}\n'
             '\n'
             'int WmfH265Encoder::InitEncodeOnce(const VideoCodec* codec_settings,\n'
             '                                    const Settings& settings) {\n'
             '  Release();\n')
replace_once(h265_encoder,
             '  HRESULT hr = InitMediaFoundation();\n'
             '  if (FAILED(hr)) {\n',
             '  HRESULT hr = InitMediaFoundation();\n'
             '  if (FAILED(hr)) {\n'
             '    Trouble("Media Foundation", hr);\n')
replace_once(h265_encoder,
             '  hr = CreateHEVCEncoder();\n'
             '  if (FAILED(hr)) {\n',
             '  hr = CreateHEVCEncoder();\n'
             '  if (FAILED(hr)) {\n'
             '    Trouble("opening it", hr);\n')
replace_once(h265_encoder,
             '  hr = ConfigureOutputType();\n'
             '  if (FAILED(hr)) {\n',
             '  hr = ConfigureOutputType();\n'
             '  if (FAILED(hr)) {\n'
             '    Trouble("output type", hr);\n')
replace_once(h265_encoder,
             '  hr = ConfigureInputType();\n'
             '  if (FAILED(hr)) {\n',
             '  hr = ConfigureInputType();\n'
             '  if (FAILED(hr)) {\n'
             '    Trouble("input type", hr);\n')
replace_once(h265_encoder,
             '    RTC_LOG(LS_ERROR) << "Failed to start encoder streaming: " << HrStr(hr);\n',
             '    RTC_LOG(LS_ERROR) << "Failed to start encoder streaming: " << HrStr(hr);\n'
             '    Trouble("start of stream", hr);\n')
replace_once(h265_encoder,
             '  // Activate the first (highest priority) encoder\n'
             '  hr = activate[0]->ActivateObject(IID_PPV_ARGS(&encoder_));\n',
             '  // Destinova: NVIDIA\'s first, as in wmf_h264_encoder.cc, then the one InitEncode asks for (see apply.py).\n'
             '  for (UINT32 i = 1; i < count; i++) {\n'
             '    LPWSTR vendor = nullptr;\n'
             '    UINT32 vendor_len = 0;\n'
             '    if (SUCCEEDED(activate[i]->GetAllocatedString(\n'
             '            MFT_ENUM_HARDWARE_VENDOR_ID_Attribute, &vendor, &vendor_len)) &&\n'
             '        vendor) {\n'
             '      const bool nvidia = _wcsicmp(vendor, L"VEN_10DE") == 0;\n'
             '      CoTaskMemFree(vendor);\n'
             '      if (nvidia) {\n'
             '        std::swap(activate[0], activate[i]);\n'
             '        break;\n'
             '      }\n'
             '    }\n'
             '  }\n'
             '  mft_count_ = count;\n'
             '  const UINT32 pick = mft_index_ < count ? mft_index_ : 0;\n'
             '  mft_name_ = "encoder";\n'
             '  {\n'
             '    LPWSTR friendly = nullptr;\n'
             '    UINT32 friendly_len = 0;\n'
             '    if (SUCCEEDED(activate[pick]->GetAllocatedString(\n'
             '            MFT_FRIENDLY_NAME_Attribute, &friendly, &friendly_len)) &&\n'
             '        friendly) {\n'
             '      mft_name_ = webrtc::ToUtf8(friendly, friendly_len);\n'
             '      CoTaskMemFree(friendly);\n'
             '    }\n'
             '    // The name goes between brackets in the encoder\'s name.\n'
             '    for (char& c : mft_name_) {\n'
             '      if (c == \'(\' || c == \')\' || c == \',\' || c == \';\') c = \' \';\n'
             '    }\n'
             '  }\n'
             '  // Only the first may be one that isn\'t on a graphics card, as before.\n'
             '  UINT32 url_len = 0;\n'
             '  const bool hardware = SUCCEEDED(activate[pick]->GetStringLength(\n'
             '      MFT_ENUM_HARDWARE_URL_Attribute, &url_len));\n'
             '  hr = pick > 0 && !hardware\n'
             '           ? MF_E_NOT_FOUND\n'
             '           : activate[pick]->ActivateObject(IID_PPV_ARGS(&encoder_));\n')
replace_once(h265_encoder,
             '  if (!initialized_ || !callback_) {\n'
             '    return WEBRTC_VIDEO_CODEC_UNINITIALIZED;\n'
             '  }\n',
             '  // Destinova: no encoder could be started (its name says why); nothing goes out.\n'
             '  if (dead_) return WEBRTC_VIDEO_CODEC_OK;\n'
             '  if (!initialized_ || !callback_) {\n'
             '    return WEBRTC_VIDEO_CODEC_UNINITIALIZED;\n'
             '  }\n')
# The factory asked Windows for its H.265 encoders once more before making each encoder and made none when that
# failed: WebRTC answers that, too, by sending VP8. The encoder itself now says what's wrong (above).
replace_once(os.path.join(lib, 'src', 'win', 'wmf_h265_factory.cc'),
             '      auto encoder = WmfH265Encoder::Create(codec);\n',
             '      // Destinova: see apply.py.\n'
             '      std::unique_ptr<VideoEncoder> encoder =\n'
             '          std::make_unique<WmfH265Encoder>(codec);\n')

# Microphone clean-up in WebRTC's own code, never Windows' (the Voice Capture DSP). With these on and left to
# "automatic", WebRTC hands echo cancelling to Windows' DSP, which opens the microphone and speakers itself as a phone
# call (so Windows turns other sounds down) and polls the device at top priority every 10 ms in 16 kHz mono: with some
# USB headsets and mics (an Elgato Wave) other sounds went quieter and the mouse lagged in games during calls. Discord
# and browsers use their own clean-up the same way.
replace_once(factory,
             '  rtc_options.highpass_filter = options.highpass_filter;\n',
             '  rtc_options.highpass_filter = options.highpass_filter;\n'
             '  // Destinova: WebRTC\'s own clean-up, never the Windows Voice Capture DSP.\n'
             '  rtc_options.echo_cancellation_mode = webrtc::AudioProcessingMode::kSoftware;\n'
             '  rtc_options.noise_suppression_mode = webrtc::AudioProcessingMode::kSoftware;\n'
             '  rtc_options.auto_gain_control_mode = webrtc::AudioProcessingMode::kSoftware;\n')
# The modes above weren't always enough: the voice engine turns Windows' DSP on at startup (its default options), and
# the microphone's own options only turn it off if they arrive before the microphone opens; once it's open the switch
# is refused, and the whole call went through the DSP (other sounds turned down, though Discord didn't do it on the same
# computer). So the sound device says the DSP isn't there at all, and nothing can turn it on.
replace_once(factory,
             'void RTCPeerConnectionFactoryImpl::CreateAudioDeviceModule_w() {\n'
             '  if (!audio_device_module_) {\n',
             '#if defined(WEBRTC_WIN)\n'
             'namespace {\n'
             '// Destinova: the sound device without the Windows Voice Capture DSP (echo cancelling, noise suppression and\n'
             '// gain): WebRTC\'s own clean-up always does it, so calls never open the devices as a phone call.\n'
             'class NoPlatformEffectsAudioDevice : public webrtc::AudioDeviceModuleImpl {\n'
             ' public:\n'
             '  using webrtc::AudioDeviceModuleImpl::AudioDeviceModuleImpl;\n'
             '  bool BuiltInAECIsAvailable() const override { return false; }\n'
             '  bool BuiltInAGCIsAvailable() const override { return false; }\n'
             '  bool BuiltInNSIsAvailable() const override { return false; }\n'
             '  int32_t EnableBuiltInAEC(bool enable) override {\n'
             '    return enable ? -1 : webrtc::AudioDeviceModuleImpl::EnableBuiltInAEC(false);\n'
             '  }\n'
             '  int32_t EnableBuiltInAGC(bool enable) override { return enable ? -1 : 0; }\n'
             '  int32_t EnableBuiltInNS(bool enable) override { return enable ? -1 : 0; }\n'
             '};\n'
             '}  // namespace\n'
             '#endif\n'
             '\n'
             'void RTCPeerConnectionFactoryImpl::CreateAudioDeviceModule_w() {\n'
             '#if defined(WEBRTC_WIN)\n'
             '  // Destinova: as AudioDeviceModuleImpl::Create does, with the DSP left out (see above).\n'
             '  if (!audio_device_module_) {\n'
             '    auto device = webrtc::make_ref_counted<NoPlatformEffectsAudioDevice>(\n'
             '        env_, webrtc::AudioDeviceModule::kPlatformDefaultAudio, false);\n'
             '    if (device->CheckPlatform() == 0 && device->CreatePlatformSpecificObjects(env_) == 0 &&\n'
             '        device->AttachAudioBuffer() == 0) {\n'
             '      audio_device_module_ = device;\n'
             '      audio_device_module_->Init();\n'
             '    }\n'
             '  }\n'
             '#endif\n'
             '  if (!audio_device_module_) {\n')

# Shared windows and screens, lighter on games (a game felt laggy while shared, at the same frame rate):
# - A window is captured with Windows.Graphics.Capture where Windows has it (10 1903 and newer), not with
#   PrintWindow/BitBlt, which make the game's picture be drawn again for each captured frame. Windows 11 drops the
#   capture border where it allows; Windows 10 shows its yellow border around the shared window.
# - No "what changed" pass over each captured frame: it compares the whole picture on the processor 60 times a second,
#   and nothing here uses its result (every frame is sent whole).
capturer = os.path.join(lib, 'src', 'rtc_desktop_capturer_impl.cc')
replace_once(capturer,
             '  options.show_cursor = show_cursor;\n',
             '  options.show_cursor = show_cursor;\n'
             '  options.allow_wgc_window_capturer = true;\n'
             '  options.wgc_border_required = false;\n')
replace_once(capturer,
             '  options_.set_detect_updated_region(true);\n',
             '  options_.set_detect_updated_region(false);\n')

replace_once(capturer,
             '        capturer_ = std::make_unique<webrtc::DesktopAndCursorComposer>(\n'
             '            webrtc::DesktopCapturer::CreateScreenCapturer(options_), options_);\n',
             '        options_.set_prefer_cursor_embedded(false);\n'
             '        capturer_ = std::make_unique<GameCursorComposer>(\n'
             '            webrtc::DesktopCapturer::CreateScreenCapturer(options_), options_, nullptr);\n')

# The SDK already honours showCursor for whole screens, but always draws
# a second cursor over window captures, even when WGC omitted it.
replace_once(capturer,
             '      capturer_ = std::make_unique<webrtc::DesktopAndCursorComposer>(\n'
             '          webrtc::DesktopCapturer::CreateWindowCapturer(options_), options_);\n',
             '      options_.set_prefer_cursor_embedded(false);\n'
             '      auto window = webrtc::DesktopCapturer::CreateWindowCapturer(options_);\n'
             '      if (showCursor) {\n'
             '        capturer_ = std::make_unique<GameCursorComposer>(\n'
             '            std::move(window), options_, reinterpret_cast<HWND>(source_id_));\n'
             '      } else {\n'
             '        capturer_ = webrtc::DesktopAndCursorComposer::CreateWithoutMouseCursorMonitor(std::move(window));\n'
             '      }\n')

# Both desktop capture paths deliver I420 here, before scaling and codec selection.
replace_once(capturer, '#include "rtc_desktop_capturer_impl.h"\n',
             '#include "rtc_desktop_capturer_impl.h"\n'
             '#include <windows.h>\n'
             '#include "src/win/game_cursor_composer.h"\n'
             '#include "src/win/screen_fit.h"\n#include "src/win/screen_sharpen.h"\n')
replace_once(capturer, 'namespace libwebrtc {\n', '''namespace libwebrtc {

static void ApplyScreenFilter(webrtc::scoped_refptr<webrtc::I420Buffer>& frame) {
  wchar_t enabled[2] = {};
  if (GetEnvironmentVariableW(L"DESTINOVA_SCREEN_SHARPEN", enabled, 2) == 1) {
    if (enabled[0] == L'2')
      SharpenScreen<true>(frame->MutableDataY(), frame->StrideY(), frame->width(), frame->height());
    else if (enabled[0] == L'1')
      SharpenScreen(frame->MutableDataY(), frame->StrideY(), frame->width(), frame->height());
  }
  if (GetEnvironmentVariableW(L"DESTINOVA_SCREEN_UPSCALE", enabled, 2) != 1 || enabled[0] != L'1') return;
  const auto fit = FitScreen1440(frame->width(), frame->height());
  if (fit.width == frame->width() && fit.height == frame->height()) return;
  // Separate pool so alternating source and destination sizes do not evict each other.
  static std::mutex* lock = new std::mutex();
  static auto* pool = new webrtc::VideoFrameBufferPool(false, 6);
  webrtc::scoped_refptr<webrtc::I420Buffer> dst;
  {
    std::lock_guard<std::mutex> hold(*lock);
    dst = pool->CreateI420Buffer(fit.width, fit.height);
  }
  if (!dst) dst = webrtc::I420Buffer::Create(fit.width, fit.height);
  const int x = ((fit.width - fit.content_width) / 2) & ~1;
  const int y = ((fit.height - fit.content_height) / 2) & ~1;
  if (fit.width != fit.content_width || fit.height != fit.content_height)
    webrtc::I420Buffer::SetBlack(dst.get());
  if (libyuv::I420Scale(frame->DataY(), frame->StrideY(), frame->DataU(), frame->StrideU(),
                        frame->DataV(), frame->StrideV(), frame->width(), frame->height(),
                        dst->MutableDataY() + y * dst->StrideY() + x, dst->StrideY(),
                        dst->MutableDataU() + y / 2 * dst->StrideU() + x / 2, dst->StrideU(),
                        dst->MutableDataV() + y / 2 * dst->StrideV() + x / 2, dst->StrideV(),
                        fit.content_width, fit.content_height, libyuv::kFilterBilinear) == 0)
    frame = std::move(dst);
}
''')
# Timestamp the acquired frame before conversion and sharpening. CPU time
# spent on a particular frame must not change its presentation interval.
for indent in ('    ', '  '):
    handoff = '\n' + indent + 'OnFrame(webrtc::VideoFrame(i420_buffer_, 0, webrtc::TimeMillis(),'
    replace_once(capturer, handoff, '\n' + indent + 'ApplyScreenFilter(i420_buffer_);' +
                 handoff.replace('webrtc::TimeMillis()', 'captured_ms'))

# Captured frames, as OBS does it:
# - On a steady clock: the capturer waited a whole frame time *after* each capture, so the time a capture takes came
#   on top and a 60 fps share went out at 40-50 fps (less while a game kept the computer busy).
# - Each frame in a buffer of its own (from a pool, so nothing is allocated per frame): every frame was written into
#   the same buffer while the encoder could still be reading the one before, which tore pictures.
replace_once(capturer,
             '#include "rtc_base/logging.h"\n',
             '#include "rtc_base/logging.h"\n'
             '#include <mutex>\n'
             '#include "common_video/include/video_frame_buffer_pool.h"\n'
             '#include "rtc_base/time_utils.h"\n')
replace_once(capturer,
             'void RTCDesktopCapturerImpl::OnCaptureResult(\n',
             '// Destinova: a buffer of its own for each captured frame, from a pool shared by the capturers.\n'
             'static webrtc::scoped_refptr<webrtc::I420Buffer> NewI420Buffer(int width,\n'
             '                                                                int height) {\n'
             '  static std::mutex* lock = new std::mutex();\n'
             '  static webrtc::VideoFrameBufferPool* pool =\n'
             '      new webrtc::VideoFrameBufferPool(false, 16);\n'
             '  webrtc::scoped_refptr<webrtc::I420Buffer> buffer;\n'
             '  {\n'
             '    std::lock_guard<std::mutex> hold(*lock);\n'
             '    buffer = pool->CreateI420Buffer(width, height);\n'
             '  }\n'
             '  return buffer ? buffer : webrtc::I420Buffer::Create(width, height);\n'
             '}\n'
             '\n'
             'void RTCDesktopCapturerImpl::OnCaptureResult(\n')
replace_once(capturer,
             '    if (!i420_buffer_ || !i420_buffer_.get() ||\n'
             '        i420_buffer_->width() * i420_buffer_->height() != width * height) {\n'
             '      i420_buffer_ = webrtc::I420Buffer::Create(width, height);\n'
             '    }\n',
             '    const int64_t captured_ms = webrtc::TimeMillis();\n'
             '    i420_buffer_ = NewI420Buffer(width, height);\n')
replace_once(capturer,
             '  if (!i420_buffer_ || i420_buffer_->width() != width ||\n'
             '      i420_buffer_->height() != height) {\n'
             '    i420_buffer_ = webrtc::I420Buffer::Create(width, height);\n'
             '  }\n',
             '  const int64_t captured_ms = webrtc::TimeMillis();\n'
             '  i420_buffer_ = NewI420Buffer(width, height);\n')
replace_once(capturer,
             '    capturer_->CaptureFrame();\n'
             '    thread_->PostDelayedHighPrecisionTask(\n'
             '        [this]() { CaptureFrame(); },\n'
             '        webrtc::TimeDelta::Millis(capture_delay_));\n',
             '    // Destinova: on a steady clock (one capturer per thread, so one clock per thread).\n'
             '    static thread_local int64_t next_us = 0;\n'
             '    const int64_t fps = capture_delay_ <= 16\n'
             '                            ? 60\n'
             '                            : std::max<int64_t>(\n'
             '                                  1, static_cast<int64_t>(1000.0 / capture_delay_ + 0.5));\n'
             '    const int64_t interval_us = 1000000 / fps;\n'
             '    const int64_t now_us = webrtc::TimeMicros();\n'
             '    // Allow small timer jitter, but never bunch captures together after a stall.\n'
             '    if (next_us == 0 || now_us - next_us > interval_us / 2) next_us = now_us;\n'
             '    next_us += interval_us;\n'
             '    capturer_->CaptureFrame();\n'
             '    const int64_t wait_us =\n'
             '        std::max<int64_t>(0, next_us - webrtc::TimeMicros());\n'
             '    thread_->PostDelayedHighPrecisionTask(\n'
             '        [this]() { CaptureFrame(); },\n'
             '        webrtc::TimeDelta::Micros(wait_us));\n')

# The microphone stays processed as one channel when a shared screen's sound (stereo) starts going out. WebRTC
# processes the recorded sound with as many channels as the widest stream being sent, though the screen's sound comes
# from its own capture and never goes through this. Its start switched the microphone from one channel to two, which
# restarted the echo cancelling and noise suppression (and the app's own mic settling, mic_chain_windows.cpp) mid-call:
# going live while talking cut the voice out for a moment, then it came through late and doubled. The microphone goes
# out in mono (voice.dart publishes it so), so one channel is all it ever needs.
replace_once(os.path.join(lib, 'src', 'internal', 'custom_audio_transport_impl.cc'),
             'void CustomAudioTransportImpl::UpdateAudioSenders(\n'
             '    std::vector<AudioSender*> senders, int send_sample_rate_hz,\n'
             '    size_t send_num_channels) {\n',
             'void CustomAudioTransportImpl::UpdateAudioSenders(\n'
             '    std::vector<AudioSender*> senders, int send_sample_rate_hz,\n'
             '    size_t /* widest stream sent */) {\n'
             '  // Destinova: the microphone always as one channel (see apply.py).\n'
             '  const size_t send_num_channels = 1;\n')

print('Hardware H.264, lighter screen capture and a steady microphone added to', lib)
