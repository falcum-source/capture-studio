// Destinova: a hard limit on what a graphics card encoder sends.
//
// The encoders are asked for a constant bitrate, but that's an average: when the picture changes a lot (a video
// starting, a scene cut) NVIDIA's AV1 encoder sent 50 to 94 Mbit/s for two to four seconds on a 16 Mbit/s share. That
// is more than the sharer's upload or a viewer's download takes, so it stutters for everyone.
//
// This counts what really went out against what may go out (a leaky bucket that empties at the limit and holds half a
// second of it). As it fills, the encoder is asked for less, so it makes smaller frames instead of more of them; once
// it's full, frames are left out until there's room again. So over any stretch no more than the limit plus that half
// second goes out, whatever the encoder does.

#ifndef LIB_WEBRTC_WIN_WMF_RATE_CAP_H_
#define LIB_WEBRTC_WIN_WMF_RATE_CAP_H_

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <string>

namespace webrtc {

class WmfRateCap {
 public:
  // What may go out, in bits a second (0: no limit yet).
  void SetLimit(uint32_t bps, uint32_t wanted_bps) {
    limit_bps_ = bps;
    wanted_bps_ = wanted_bps;
  }

  // WebRTC may already have reduced its allocation to correct an overshoot. Apply the tighter
  // of the two corrections once, so a 50% allocation and a 50% cap still give 50%.
  uint32_t EncoderRate(uint32_t allocation_bps) const {
    if (step_ == 0) return allocation_bps;
    static constexpr int kSteps[] = {100, 70, 50, 35, 25, 15};
    const uint64_t ceiling = static_cast<uint64_t>(wanted_bps_) * kSteps[step_] / 100;
    return std::min(allocation_bps, static_cast<uint32_t>(ceiling));
  }

  void Reset() { *this = WmfRateCap(); }

  // Before a frame goes to the encoder: false when it has to be left out (too much went out just before).
  bool Allow(int64_t now_ms) {
    Drain(now_ms);
    Adjust(now_ms);
    if (limit_bps_ == 0 || level_bits_ <= Room()) return true;
    ++left_out_;
    return false;
  }

  // An encoded frame of [bytes] goes out.
  void Sent(size_t bytes, bool key_frame) {
    const double bits = static_cast<double>(bytes) * 8.0;
    level_bits_ += bits;
    // Count every byte for frame admission. For bitrate feedback, a single large key frame
    // should stay below the first reduction threshold even if it fills the entire bucket.
    const bool isolated_key = key_frame && pressure_bits_ < Room() * 0.1;
    pressure_bits_ += isolated_key ? std::min(bits, Room() * 0.4) : bits;
  }

  // For the encoder's name (the performance report shows it): what the limit had to do so far, empty when nothing.
  std::string Note() const {
    if (left_out_ == 0 && turned_down_ == 0) return std::string();
    char text[160];
    std::snprintf(text, sizeof(text), "; held to %.1f Mbit/s: turned down %d times, %d frames left out",
                  limit_bps_ / 1000000.0, turned_down_, left_out_);
    return text;
  }

  // Changes when [Note] would say something new.
  int Count() const { return left_out_ + turned_down_; }

 private:
  // Adjust only for sustained excess. Keep the lower rate until the pressure drains.
  void Adjust(int64_t now_ms) {
    static constexpr int kLast = 5;
    if (limit_bps_ == 0) return;
    const double full = pressure_bits_ / Room();
    int want = full >= 1.0 ? 3 : full >= 0.75 ? 2 : full >= 0.5 ? 1 : 0;
    if (full >= 1.0 && step_ >= 3 && now_ms - stepped_ms_ >= 250) want = std::min(step_ + 1, kLast);
    if (want > step_) {
      if (step_ == 0) ++turned_down_;
      step_ = want;
      stepped_ms_ = now_ms;
    } else if (full < 0.25) {
      step_ = 0;
    }
  }

  // Half a second of the limit: a key frame or a busy moment fits, seconds of too much don't.
  double Room() const { return std::max(limit_bps_ * 0.5, 200000.0); }

  void Drain(int64_t now_ms) {
    if (last_ms_ != 0 && now_ms > last_ms_) {
      const double gone = static_cast<double>(limit_bps_) * static_cast<double>(now_ms - last_ms_) / 1000.0;
      pressure_bits_ = std::max(0.0, pressure_bits_ - gone);
      level_bits_ = std::max(0.0, level_bits_ - gone);
    }
    last_ms_ = now_ms;
  }

  uint32_t limit_bps_ = 0;
  uint32_t wanted_bps_ = 0;
  double pressure_bits_ = 0;
  double level_bits_ = 0;
  int64_t last_ms_ = 0;
  int step_ = 0;
  int64_t stepped_ms_ = 0;
  int left_out_ = 0;
  int turned_down_ = 0;
};

}  // namespace webrtc

#endif  // LIB_WEBRTC_WIN_WMF_RATE_CAP_H_
