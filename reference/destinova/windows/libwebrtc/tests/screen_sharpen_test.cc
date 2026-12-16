#include "../src/screen_sharpen.h"

#include <cassert>

int main() {
  // Check vector blocks and scalar tails against the original, unmodified pixels.
  for (int w = 3; w < 70; ++w) {
    const int pitch = w + w % 5;
    std::vector<uint8_t> source(pitch * 11);
    for (size_t i = 0; i < source.size(); ++i) source[i] = static_cast<uint8_t>(i * i + i * 31);
    auto gentle = source;
    libwebrtc::SharpenScreen<true>(gentle.data(), pitch, w, 11);
    auto result = source;
    libwebrtc::SharpenScreen(result.data(), pitch, w, 11);
    for (int y = 1; y < 10; ++y) {
      for (int x = 1; x < w - 1; ++x) {
        const int i = y * pitch + x;
        const int diff = 4 * source[i] - source[i - 1] - source[i + 1] - source[i - pitch] - source[i + pitch];
        assert(gentle[i] == std::clamp(source[i] + std::clamp(diff / 16, -4, 4), 16, 235));
        assert(result[i] == std::clamp(source[i] + std::clamp(diff / 8, -8, 8), 16, 235));
      }
    }
  }

  // An edge with flat regions on either side. Borders and stride padding stay untouched.
  constexpr int width = 8, stride = 11, height = 7;
  std::vector<uint8_t> pixels(stride * height, 0xff);
  for (int y = 0; y < height; ++y) {
    for (int x = 0; x < width; ++x) pixels[y * stride + x] = x < 4 ? 60 : 160;
  }
  auto expected = pixels;
  for (int y = 1; y < height - 1; ++y) {
    expected[y * stride + 3] = 52;
    expected[y * stride + 4] = 168;
  }
  libwebrtc::SharpenScreen(pixels.data(), stride, width, height);
  assert(pixels == expected);

  // The result is symmetric across rows and stays inside video range.
  pixels.assign(stride * height, 100);
  pixels[3 * stride + 3] = 230;
  pixels[3 * stride + 5] = 19;
  libwebrtc::SharpenScreen(pixels.data(), stride, width, height);
  assert(pixels[3 * stride + 3] == 235);
  assert(pixels[3 * stride + 5] == 16);
  assert(pixels[2 * stride + 3] == 92 && pixels[4 * stride + 3] == 92);
  assert(pixels[2 * stride + 5] == 108 && pixels[4 * stride + 5] == 108);
  expected = pixels;
  libwebrtc::SharpenScreen(pixels.data(), stride, 2, height);
  libwebrtc::SharpenScreen(pixels.data(), stride, width, 2);
  assert(pixels == expected);
}
