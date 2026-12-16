#ifndef LIB_WEBRTC_WIN_SCREEN_FIT_H_
#define LIB_WEBRTC_WIN_SCREEN_FIT_H_

#include <algorithm>
#include <cstdint>

namespace libwebrtc {

struct ScreenFit {
  int width, height, content_width, content_height;
};

// A fixed 1440p canvas keeps ultrawide sources inside the HEVC level's pixel
// budget. Preserve orientation and align the picture to I420 chroma samples.
inline ScreenFit FitScreen1440(int w, int h) {
  if (w <= 0 || h <= 0 || std::min(w, h) >= 1440) return {w, h, w, h};
  const int width = w >= h ? 2560 : 1440;
  const int height = w >= h ? 1440 : 2560;
  const double scale = std::min(double(width) / w, double(height) / h);
  const auto even = [scale](int n) {
    return std::max(2, static_cast<int>(n * scale + 1) & ~1);
  };
  return {width, height, even(w), even(h)};
}

}  // namespace libwebrtc
#endif
