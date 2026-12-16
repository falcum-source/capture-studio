#include "../src/screen_fit.h"
#include <cassert>

int main() {
  for (int w : {1280, 1920, 2560, 3840}) {
    auto fit = libwebrtc::FitScreen1440(w, w * 9 / 16);
    assert(fit.width == std::max(2560, w) && fit.height == fit.width * 9 / 16);
    assert(fit.width == fit.content_width && fit.height == fit.content_height);
  }
  auto portrait = libwebrtc::FitScreen1440(1080, 1920);
  assert(portrait.width == 1440 && portrait.height == 2560);
  auto wide = libwebrtc::FitScreen1440(3840, 1080);
  assert(wide.content_width == 2560 && wide.content_height == 720);
  auto square = libwebrtc::FitScreen1440(901, 901);
  assert(square.content_width == 1440 && square.content_height == 1440);
}
