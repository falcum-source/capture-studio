// Destinova: see wmf_h264_factory.h.

#include "src/win/wmf_h264_factory.h"

#include <string>
#include <vector>

#include "absl/strings/match.h"
#include "api/environment/environment.h"
#include "api/video_codecs/video_decoder_software_fallback_wrapper.h"
#include "api/video_codecs/sdp_video_format.h"
#include "media/base/media_constants.h"
#include "media/engine/simulcast_encoder_adapter.h"
#include "rtc_base/logging.h"
#include "src/win/wmf_h264_encoder.h"
#include "src/win/wmf_h265_decoder.h"

namespace webrtc {
namespace {

bool IsH264Mode1(const SdpVideoFormat& format) {
  if (!absl::EqualsIgnoreCase(format.name, kH264CodecName)) return false;
  auto it = format.parameters.find(kH264FmtpPacketizationMode);
  return it != format.parameters.end() && it->second == "1";
}

// Makes only the hardware encoder; SimulcastEncoderAdapter pairs each with a fallback from `builtin`.
class HardwareH264Factory : public VideoEncoderFactory {
 public:
  explicit HardwareH264Factory(std::vector<SdpVideoFormat> formats)
      : formats_(std::move(formats)) {}

  std::unique_ptr<VideoEncoder> Create(const Environment& env,
                                       const SdpVideoFormat& format) override {
    return std::make_unique<WmfH264Encoder>();
  }

  std::vector<SdpVideoFormat> GetSupportedFormats() const override {
    return formats_;
  }

 private:
  std::vector<SdpVideoFormat> formats_;
};

class WmfH264VideoEncoderFactory : public VideoEncoderFactory {
 public:
  explicit WmfH264VideoEncoderFactory(
      std::unique_ptr<VideoEncoderFactory> builtin)
      : builtin_(std::move(builtin)) {
    std::string name;
    supported_ = WmfH264Encoder::IsSupported(&name);
    if (supported_) {
      RTC_LOG(LS_INFO) << "Hardware H.264 encoder: " << name;
      std::vector<SdpVideoFormat> h264;
      for (const SdpVideoFormat& f : builtin_->GetSupportedFormats()) {
        if (IsH264Mode1(f)) h264.push_back(f);
      }
      hardware_ = std::make_unique<HardwareH264Factory>(std::move(h264));
    } else {
      RTC_LOG(LS_INFO) << "No hardware H.264 encoder; H.264 uses OpenH264.";
    }
  }

  std::unique_ptr<VideoEncoder> Create(const Environment& env,
                                       const SdpVideoFormat& format) override {
    if (supported_ && IsH264Mode1(format)) {
      // One hardware encoder per simulcast layer, each falling back to the builtin (CPU) encoder on its own.
      return std::make_unique<SimulcastEncoderAdapter>(env, hardware_.get(),
                                                       builtin_.get(), format);
    }
    return builtin_->Create(env, format);
  }

  std::vector<SdpVideoFormat> GetSupportedFormats() const override {
    return builtin_->GetSupportedFormats();
  }

  CodecSupport QueryCodecSupport(
      const SdpVideoFormat& format,
      std::optional<std::string> scalability_mode) const override {
    if (supported_ && IsH264Mode1(format) && !scalability_mode) {
      return {.is_supported = true, .is_power_efficient = true};
    }
    return builtin_->QueryCodecSupport(format, scalability_mode);
  }

 private:
  std::unique_ptr<VideoEncoderFactory> builtin_;
  std::unique_ptr<HardwareH264Factory> hardware_;
  bool supported_ = false;
};

class WmfH264VideoDecoderFactory : public VideoDecoderFactory {
 public:
  explicit WmfH264VideoDecoderFactory(std::unique_ptr<VideoDecoderFactory> builtin)
      : builtin_(std::move(builtin)),
        supported_(WmfH265Decoder::IsH264Supported()),
        av1_supported_(WmfH265Decoder::IsAv1Supported()) {}

  std::unique_ptr<VideoDecoder> Create(const Environment& env,
                                       const SdpVideoFormat& format) override {
    std::unique_ptr<VideoDecoder> software = builtin_->Create(env, format);
    const bool h264 = supported_ && absl::EqualsIgnoreCase(format.name, kH264CodecName);
    // AV1 on the graphics card too where Windows has its AV1 decoder; dav1d (on the processor) otherwise and
    // whenever that one can't.
    const bool av1 = av1_supported_ && absl::EqualsIgnoreCase(format.name, kAv1CodecName);
    if (!software || !(h264 || av1)) return software;
    return CreateVideoDecoderSoftwareFallbackWrapper(
        env, std::move(software), std::make_unique<WmfH265Decoder>(h264, av1));
  }

  std::vector<SdpVideoFormat> GetSupportedFormats() const override {
    return builtin_->GetSupportedFormats();
  }

  CodecSupport QueryCodecSupport(const SdpVideoFormat& format,
                                 bool reference_scaling) const override {
    return builtin_->QueryCodecSupport(format, reference_scaling);
  }

 private:
  std::unique_ptr<VideoDecoderFactory> builtin_;
  bool supported_ = false;
  bool av1_supported_ = false;
};

}  // namespace

std::unique_ptr<VideoDecoderFactory> CreateWmfH264DecoderFactory(
    std::unique_ptr<VideoDecoderFactory> builtin) {
  return std::make_unique<WmfH264VideoDecoderFactory>(std::move(builtin));
}

std::unique_ptr<VideoEncoderFactory> CreateWmfH264EncoderFactory(
    std::unique_ptr<VideoEncoderFactory> builtin) {
  return std::make_unique<WmfH264VideoEncoderFactory>(std::move(builtin));
}

}  // namespace webrtc
