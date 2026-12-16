// Destinova: AV1 encoding on the graphics card through Windows Media Foundation, for shared screens: NVIDIA RTX 40
// and newer, AMD RX 7000 and newer, Intel Arc and newer built-in graphics. Sharper than H.264 and H.265 at the same
// bitrate. wmf_h264_encoder.{h,cc} for AV1 (based on wmf_h265_encoder.{h,cc} from webrtc-sdk/libwebrtc,
// BSD-3-Clause). Only hardware encoders are used; one layer, no smaller copies. Anything that fails falls back to
// WebRTC's own AV1 encoder on the processor (far too heavy for a game; the app sees it by its name and shares in
// another codec instead): see wmf_av1_factory.cc.

#ifndef LIB_WEBRTC_WIN_WMF_AV1_ENCODER_H_
#define LIB_WEBRTC_WIN_WMF_AV1_ENCODER_H_

#include <d3d11.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <wrl/client.h>

#include <map>
#include <optional>
#include <memory>
#include <string>
#include <vector>

#include "api/video/color_space.h"
#include "api/video/i420_buffer.h"
#include "api/video/video_frame.h"
#include "api/video_codecs/video_codec.h"
#include "api/video_codecs/video_encoder.h"
#include "src/win/wmf_rate_cap.h"
#include "src/win/wmf_video_io.h"

namespace webrtc {

class WmfAv1Encoder : public VideoEncoder {
 public:
  WmfAv1Encoder();
  ~WmfAv1Encoder() override;

  // Whether this computer has a hardware AV1 encoder (and which, for the log).
  static bool IsSupported(std::string* name = nullptr);

  int InitEncode(const VideoCodec* codec_settings,
                 const Settings& settings) override;
  int Encode(const VideoFrame& input_image,
             const std::vector<VideoFrameType>* frame_types) override;
  int RegisterEncodeCompleteCallback(EncodedImageCallback* callback) override;
  void SetRates(const RateControlParameters& parameters) override;
  EncoderInfo GetEncoderInfo() const override;
  int Release() override;

 private:
  HRESULT InitMediaFoundation();
  HRESULT CreateEncoder();
  HRESULT StartEncoder(bool settings_first);
  HRESULT ConfigureOutputType();
  HRESULT ConfigureInputType();
  void ConfigureCodecApi();
  uint32_t CapLimit(uint32_t wanted_bps) const;
  void UpdateEncoderRate();
  HRESULT ProcessInput(const VideoFrame& frame);
  HRESULT ProcessOutput();
  HRESULT PumpEvent();
  void Deliver(const uint8_t* data, size_t size, LONGLONG sample_time, bool clean_point, int qp);

  struct FrameTiming {
    int64_t timestamp_us = 0;
    int64_t ntp_time_ms = 0;
    uint32_t rtp_timestamp = 0;
    std::optional<ColorSpace> color_space;
  };

  EncodedImageCallback* callback_ = nullptr;
  VideoCodec codec_settings_;
  scoped_refptr<I420Buffer> scaled_;  // Only used until conversion into the MF sample.
  int32_t width_ = 0;
  int32_t height_ = 0;
  uint32_t target_bitrate_bps_ = 0;
  uint32_t frame_rate_ = 30;
  bool initialized_ = false;
  bool mf_started_ = false;
  bool com_initialized_ = false;
  std::string name_;

  Microsoft::WRL::ComPtr<IMFTransform> encoder_;
  Microsoft::WRL::ComPtr<IMFMediaEventGenerator> event_generator_;
  Microsoft::WRL::ComPtr<IMFMediaType> input_type_;
  Microsoft::WRL::ComPtr<IMFMediaType> output_type_;

  bool is_async_ = false;
  WmfInputQueue input_queue_;
  WmfOutputBuffer output_buffer_;
  std::map<LONGLONG, FrameTiming> frame_timing_;
  FrameTiming last_timing_;

  DWORD input_stream_id_ = 0;
  DWORD output_stream_id_ = 0;

  // The last sequence header seen (the whole OBU), put in front of a key frame that comes without one.
  std::vector<uint8_t> sequence_header_;
  std::vector<uint8_t> out_;

  // The hard limit on what goes out (wmf_rate_cap.h): the bitrate the encoder is asked for now, a key
  // frame that was asked for while frames were left out, and what the limit did so far, for the encoder's name.
  WmfRateCap cap_;
  bool settings_first_ = false;
  bool delivered_ = false;
  std::string start_note_;
  uint32_t asked_bps_ = 0;
  bool key_frame_owed_ = false;
  std::string cap_note_;
  int cap_noted_ = 0;
  int64_t cap_noted_ms_ = 0;
  bool warned_format_ = false;
};

}  // namespace webrtc

#endif  // LIB_WEBRTC_WIN_WMF_AV1_ENCODER_H_
