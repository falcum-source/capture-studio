#ifndef LIB_WEBRTC_WIN_SCREEN_SHARPEN_H_
#define LIB_WEBRTC_WIN_SCREEN_SHARPEN_H_

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <vector>
#if defined(_M_X64) || defined(__SSE2__)
#include <emmintrin.h>
#endif

namespace libwebrtc {

// Mild unsharp mask on I420 brightness only. Limit contrast gain to eight video
// levels to keep high-contrast type from developing conspicuous halos.
template <bool gentle = false>
inline void SharpenScreen(uint8_t* data, int stride, int width, int height) {
  if (width < 3 || height < 3) return;
  // Delay writing each row until its original pixels have been used by the row below.
  constexpr int shift = gentle ? 4 : 3;
  constexpr int limit = gentle ? 4 : 8;
  static thread_local std::vector<uint8_t> rows;
  if (rows.size() < static_cast<size_t>(width) * 2) rows.resize(2 * width);
  auto* previous = rows.data();
  auto* output = previous + width;
  auto* row = data + stride;
  for (int y = 1; y < height - 1; ++y, row += stride) {
    int x = 1;
#if defined(_M_X64) || defined(__SSE2__)
    // Windows x64 always has SSE2. Widen eight pixels at once so the signed
    // differences fit, and round negative values toward zero like C++ division.
    const auto load = [](const uint8_t* src) {
      return _mm_unpacklo_epi8(_mm_loadl_epi64(reinterpret_cast<const __m128i*>(src)), _mm_setzero_si128());
    };
    for (; x + 8 < width; x += 8) {
      const auto* src = row + x;
      const auto center = load(src);
      const auto sides = _mm_add_epi16(load(src - 1), load(src + 1));
      const auto vertical = _mm_add_epi16(load(src - stride), load(src + stride));
      const auto detail = _mm_sub_epi16(_mm_slli_epi16(center, 2), _mm_add_epi16(sides, vertical));
      const auto bias = _mm_srli_epi16(_mm_srai_epi16(detail, 15), 16 - shift);
      const auto gain = _mm_srai_epi16(_mm_add_epi16(detail, bias), shift);
      const auto limited = _mm_max_epi16(_mm_set1_epi16(-limit), _mm_min_epi16(gain, _mm_set1_epi16(limit)));
      const auto value = _mm_add_epi16(center, limited);
      const auto y8 = _mm_max_epi16(_mm_set1_epi16(16), _mm_min_epi16(value, _mm_set1_epi16(235)));
      _mm_storel_epi64(reinterpret_cast<__m128i*>(output + x), _mm_packus_epi16(y8, y8));
    }
#endif
    for (; x < width - 1; ++x) {
      const int detail = 4 * row[x] - row[x - 1] - row[x + 1] - row[x - stride] - row[x + stride];
      const int value = row[x] + std::clamp(detail / (1 << shift), -limit, limit);
      output[x] = static_cast<uint8_t>(std::clamp(value, 16, 235));
    }
    if (y > 1) std::memcpy(row - stride + 1, previous + 1, width - 2);
    std::swap(previous, output);
  }
  std::memcpy(row - stride + 1, previous + 1, width - 2);
}

}  // namespace libwebrtc
#endif  // LIB_WEBRTC_WIN_SCREEN_SHARPEN_H_
