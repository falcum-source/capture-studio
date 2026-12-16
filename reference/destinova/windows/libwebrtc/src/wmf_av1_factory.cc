// Destinova: see wmf_av1_factory.h.

#include "src/win/wmf_av1_factory.h"

#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "absl/strings/match.h"
#include "api/environment/environment.h"
#include "api/video_codecs/sdp_video_format.h"
#include "api/video_codecs/video_encoder.h"
#include "api/video_codecs/video_encoder_software_fallback_wrapper.h"
#include "media/base/media_constants.h"
#include "rtc_base/logging.h"
#include "src/win/wmf_av1_encoder.h"

namespace webrtc {
namespace {

bool IsAv1(const SdpVideoFormat& format) {
  return absl::EqualsIgnoreCase(format.name, kAv1CodecName);
}

class WmfAv1VideoEncoderFactory : public VideoEncoderFactory {
 public:
  explicit WmfAv1VideoEncoderFactory(std::unique_ptr<VideoEncoderFactory> builtin)
      : builtin_(std::move(builtin)) {
    std::string name;
    supported_ = WmfAv1Encoder::IsSupported(&name);
    if (supported_) {
      RTC_LOG(LS_INFO) << "Hardware AV1 encoder: " << name;
    } else {
      RTC_LOG(LS_INFO) << "No hardware AV1 encoder; AV1 is encoded on the processor.";
    }
  }

  std::unique_ptr<VideoEncoder> Create(const Environment& env,
                                       const SdpVideoFormat& format) override {
    if (!supported_ || !IsAv1(format)) return builtin_->Create(env, format);
    std::unique_ptr<VideoEncoder> software = builtin_->Create(env, format);
    std::unique_ptr<VideoEncoder> hardware = std::make_unique<WmfAv1Encoder>();
    if (!software) return hardware;
    return CreateVideoEncoderSoftwareFallbackWrapper(
        env, std::move(software), std::move(hardware),
        /*prefer_temporal_support=*/false);
  }

  std::vector<SdpVideoFormat> GetSupportedFormats() const override {
    return builtin_->GetSupportedFormats();
  }

  CodecSupport QueryCodecSupport(
      const SdpVideoFormat& format,
      std::optional<std::string> scalability_mode) const override {
    if (supported_ && IsAv1(format) &&
        (!scalability_mode || *scalability_mode == "L1T1")) {
      return {.is_supported = true, .is_power_efficient = true};
    }
    return builtin_->QueryCodecSupport(format, scalability_mode);
  }

 private:
  std::unique_ptr<VideoEncoderFactory> builtin_;
  bool supported_ = false;
};

}  // namespace

std::unique_ptr<VideoEncoderFactory> CreateWmfAv1EncoderFactory(
    std::unique_ptr<VideoEncoderFactory> builtin) {
  return std::make_unique<WmfAv1VideoEncoderFactory>(std::move(builtin));
}

}  // namespace webrtc
