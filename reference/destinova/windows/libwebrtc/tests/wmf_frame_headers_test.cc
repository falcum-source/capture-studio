#include "../src/wmf_frame_headers.h"

#include <cassert>
#include <vector>

using namespace webrtc::wmf_headers;

int main() {
  // Mixed 3/4-byte start codes, escaped zero runs, empty NAL and trailing prefix.
  const uint8_t bytes[] = {0,0,0,1,0x67,0,0,3,1,0,0,1,0x68,0,0,0,1,0,0,1,0x65,0,0,1};
  std::vector<uint8_t> units;
  VisitNalus(bytes, sizeof(bytes), [&](size_t start, size_t end) {
    assert(start < end && end <= sizeof(bytes));
    if (units.empty()) assert(end - start == 5);
    units.push_back(bytes[start]);
  });
  assert((units == std::vector<uint8_t>{0x67,0x68,0x65}));

  const uint8_t av1[] = {0x12,0,0x0a,1,42,0x32,1,0};
  Av1Headers headers;
  assert(ReadAv1(av1, sizeof(av1), headers));
  assert(headers.sequence_start == 2 && headers.sequence_end == 5);
  assert(headers.has_frame && headers.key);
  const uint8_t broken[] = {0x0a,0,0x32,1,0x20,0x12,0x80};
  assert(!ReadAv1(broken, sizeof(broken), headers));
  assert(headers.sequence_start == 2 && headers.key);
  const uint8_t delta[] = {0x1c,0,0x20};
  assert(ReadAv1(delta, sizeof(delta), headers));
  assert(headers.has_frame && !headers.key && !headers.sequence_end);
  assert(!ReadAv1(delta, 1, headers));
  assert(!ReadAv1(delta, 0, headers));
}
