#ifndef LIB_WEBRTC_WIN_WMF_FRAME_HEADERS_H_
#define LIB_WEBRTC_WIN_WMF_FRAME_HEADERS_H_

#include <cstddef>
#include <cstdint>
#include <cstring>

namespace webrtc::wmf_headers {

// Annex B. Visit each span without allocating a list of NAL units. Search
// for the 01 terminator of a start code with the platform's vectorized scan.
template <typename Visit>
void VisitNalus(const uint8_t* data, size_t size, Visit visit) {
  size_t start = 0;
  size_t pos = 2;
  while (pos < size) {
    const auto* one = static_cast<const uint8_t*>(std::memchr(data + pos, 1, size - pos));
    if (!one) break;
    const size_t i = one - data;
    pos = i + 1;
    if (data[i - 1] != 0 || data[i - 2] != 0) continue;
    size_t end = i - 2;
    if (end > start && data[end - 1] == 0) --end;
    if (start && start < end) visit(start, end);
    start = pos;
  }
  if (start && start < size) visit(start, size);
}

// Validate the entire sample before using its sequence header or changing
// keyframe state. Only the last sequence header before the first frame matters.
struct Av1Headers {
  size_t sequence_start = 0;
  size_t sequence_end = 0;
  bool has_frame = false;
  bool key = false;
};

constexpr int kObuSequenceHeader = 1;
constexpr int kObuFrameHeader = 3;
constexpr int kObuFrame = 6;

// The OBUs of one frame, each with its size written in it (AV1's "low overhead" format, what Media Foundation and
// WebRTC both use); one without a size runs to the end. False when the bytes aren't that.
inline bool ReadAv1(const uint8_t* data, size_t size, Av1Headers& result) {
  Av1Headers headers;
  size_t i = 0;
  while (i < size) {
    const uint8_t header = data[i];
    if (header & 0x80) return false;  // always 0 in an OBU header
    const int type = (header >> 3) & 0xF;
    size_t content = i + 1 + ((header & 0x04) ? 1 : 0);
    if (content > size) return false;
    size_t length = size - content;
    if (header & 0x02) {
      uint64_t value = 0;
      bool ended = false;
      for (int n = 0; n < 8 && content < size; n++) {
        const uint8_t piece = data[content++];
        value |= static_cast<uint64_t>(piece & 0x7F) << (7 * n);
        if (!(piece & 0x80)) {
          ended = true;
          break;
        }
      }
      if (!ended || value > size - content) return false;
      length = static_cast<size_t>(value);
    }
    if (!headers.has_frame) {
      if (type == kObuSequenceHeader) {
        headers.sequence_start = i;
        headers.sequence_end = content + length;
      } else if ((type == kObuFrame || type == kObuFrameHeader) && length > 0) {
        headers.has_frame = true;
        headers.key = (data[content] & 0xE0) == 0;
      }
    }
    i = content + length;
  }
  if (!size) return false;
  result = headers;
  return true;
}

}  // namespace webrtc::wmf_headers
#endif  // LIB_WEBRTC_WIN_WMF_FRAME_HEADERS_H_
