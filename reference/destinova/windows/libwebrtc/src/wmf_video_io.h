#ifndef LIB_WEBRTC_WIN_WMF_VIDEO_IO_H_
#define LIB_WEBRTC_WIN_WMF_VIDEO_IO_H_

#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <wrl/client.h>
#include <cstdint>

namespace webrtc {

// Only for caller-provided ProcessOutput storage. Each sample has fresh
// timestamps and attributes. Deliver copies the bytes before the next drain.
// ProcessInput, in contrast, may retain its buffer across many submissions.
class WmfOutputBuffer {
 public:
  HRESULT Attach(IMFSample* sample, DWORD bytes) {
    if (!buffer_ || bytes != size_) {
      Reset();
      HRESULT hr = MFCreateAlignedMemoryBuffer(bytes, MF_64_BYTE_ALIGNMENT, &buffer_);
      if (FAILED(hr)) return hr;
      size_ = bytes;
    }
    HRESULT hr = buffer_->SetCurrentLength(0);
    if (FAILED(hr)) return hr;
    return sample->AddBuffer(buffer_.Get());
  }

  void Reset() {
    buffer_.Reset();
    size_ = 0;
  }

 private:
  Microsoft::WRL::ComPtr<IMFMediaBuffer> buffer_;
  DWORD size_ = 0;
};

// Poll only ready events. A temporary stall leaves the keyframe request
// with the caller. A stuck transform goes through the normal fallback path.
class WmfInputQueue {
 public:
  void Request() { ++requests_; }

  template <typename Poll, typename Submit>
  HRESULT Encode(int64_t now_ms, Poll poll, Submit submit) {
    int budget = 256;
    while (!requests_ && budget > 0) {
      --budget;
      HRESULT hr = poll();
      if (hr == MF_E_NO_EVENTS_AVAILABLE) break;
      if (FAILED(hr)) return hr;
    }
    if (!requests_) return Busy(now_ms);
    --requests_;
    HRESULT hr = submit();
    if (hr == MF_E_NOTACCEPTING) return Busy(now_ms);
    if (FAILED(hr)) return hr;
    blocked_since_ = -1;
    while (budget-- > 0) {
      hr = poll();
      if (hr == MF_E_NO_EVENTS_AVAILABLE) break;
      if (FAILED(hr)) return hr;
    }
    return S_OK;
  }

 private:
  HRESULT Busy(int64_t now_ms) {
    if (blocked_since_ < 0) blocked_since_ = now_ms;
    return now_ms - blocked_since_ >= 2000 ? E_FAIL : MF_E_NOTACCEPTING;
  }

  int requests_ = 0;
  int64_t blocked_since_ = -1;
};

}  // namespace webrtc
#endif  // LIB_WEBRTC_WIN_WMF_VIDEO_IO_H_
