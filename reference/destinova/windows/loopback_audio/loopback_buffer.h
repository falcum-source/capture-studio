#pragma once

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <cstring>

namespace flutter_webrtc_plugin {

#ifdef DESTINOVA_RUST_LOOPBACK
extern "C" void loopback_add(int32_t* mix, const int16_t* input, size_t count);
extern "C" void loopback_finish(const int32_t* mix, int16_t* output, size_t count);
#else
inline void loopback_add(int32_t* mix, const int16_t* input, size_t count) {
  for (size_t i = 0; i < count; ++i) mix[i] += input[i];
}
inline void loopback_finish(const int32_t* mix, int16_t* output, size_t count) {
  for (size_t i = 0; i < count; ++i) output[i] = static_cast<int16_t>(std::clamp<int32_t>(mix[i], -32768, 32767));
}
#endif

// Interleaved stereo. The feeder only ever takes the newest 120 ms, so
// overwrite older sound on arrival. The source mutex guards both operations.
class LoopbackBuffer {
 public:
  static constexpr size_t kCapacity = 12 * 480;

  // WASAPI can supply a null pointer for a silent packet.
  void Write(const int16_t* input, size_t frames) {
    if (frames > kCapacity) {
      if (input) input += (frames - kCapacity) * 2;
      frames = kCapacity;
    }
    const size_t first = (std::min)(frames, kCapacity - write_);
    Copy(data_ + write_ * 2, input, first);
    if (frames > first) Copy(data_, input ? input + first * 2 : nullptr, frames - first);
    write_ = (write_ + frames) % kCapacity;
    available_ = (std::min)(available_ + frames, kCapacity);
  }

  void Mix(int32_t* mix, size_t frames, size_t target, size_t maximum) {
    available_ = (std::min)(available_, maximum);
    if (prebuffering_ && available_ < target) return;
    const size_t at = (write_ + kCapacity - available_) % kCapacity;
    const size_t take = (std::min)(frames, available_);
    const size_t first = (std::min)(take, kCapacity - at);
    loopback_add(mix, data_ + at * 2, first * 2);
    if (take > first) loopback_add(mix + first * 2, data_, (take - first) * 2);
    available_ -= take;
    prebuffering_ = available_ == 0;
  }

 private:
  static void Copy(int16_t* dest, const int16_t* input, size_t frames) {
    const size_t bytes = frames * 2 * sizeof(int16_t);
    if (input) std::memcpy(dest, input, bytes);
    else std::memset(dest, 0, bytes);
  }

  int16_t data_[kCapacity * 2] = {};
  size_t write_ = 0;
  size_t available_ = 0;
  bool prebuffering_ = true;
};

}  // namespace flutter_webrtc_plugin
