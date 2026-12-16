#include "../src/wmf_rate_cap.h"

#include <cassert>

int main() {
  webrtc::WmfRateCap cap;
  constexpr uint32_t rate = 16000000;
  cap.SetLimit(rate, rate);

  // One 800 KB key frame followed by a steady 16 Mbps stream at 60 fps.
  assert(cap.Allow(1000));
  cap.Sent(800000, true);
  for (int i = 1; i <= 120; ++i) {
    assert(cap.Allow(1000 + i * 1000 / 60));
    assert(cap.EncoderRate(rate) == rate);
    cap.Sent(33333, false);
  }
  assert(cap.Count() == 0);

  // The key frame still counts in full for admission.
  cap.Sent(800000, true);
  assert(!cap.Allow(3017));
  assert(cap.Allow(4000));

  // Sustained excess triggers feedback. WebRTC has already halved its allocation.
  for (int i = 0; i < 5; ++i) {
    cap.Sent(200000, false);
    assert(cap.Allow(4020 + i * 20));
  }
  assert(cap.EncoderRate(rate) == rate / 2);
  assert(cap.EncoderRate(rate / 2) == rate / 2);
  assert(cap.EncoderRate(rate / 4) == rate / 4);
  cap.SetLimit(rate, 12000000);
  assert(cap.EncoderRate(rate / 2) == 6000000);
  assert(cap.Allow(5000));
  assert(cap.EncoderRate(rate) == rate);

  // A driver ignoring the requested bitrate still gets throttled.
  cap.Reset();
  cap.SetLimit(rate, rate);
  uint32_t sent = 0;
  for (int i = 0; i < 240; ++i) {
    if (cap.Allow(1000 + i * 1000 / 60)) {
      cap.Sent(195000, false);
      ++sent;
    }
  }
  assert(sent * 195000 * 8 <= rate * 4 + rate / 2 + 195000 * 8);
  assert(cap.EncoderRate(rate) == rate * 15 / 100);
}
