#include <windows.h>
#include "../src/wmf_video_io.h"
#include <initializer_list>
#include <cassert>

int main() {
  webrtc::WmfInputQueue queue;
  int submitted = 0;
  auto submit = [&]() -> HRESULT { ++submitted; return S_OK; };
  auto empty = []() -> HRESULT { return MF_E_NO_EVENTS_AVAILABLE; };
  assert(queue.Encode(0, empty, submit) == MF_E_NOTACCEPTING);
  assert(queue.Encode(1999, empty, submit) == MF_E_NOTACCEPTING);
  assert(!submitted);
  int events = 0;
  auto ready = [&]() -> HRESULT {
    if (++events == 2) queue.Request();
    return events <= 3 ? S_OK : MF_E_NO_EVENTS_AVAILABLE;
  };
  assert(queue.Encode(2000, ready, submit) == S_OK);
  assert(submitted == 1 && events == 4);
  assert(queue.Encode(2010, empty, submit) == MF_E_NOTACCEPTING);
  assert(queue.Encode(4010, empty, submit) == E_FAIL);
  queue = {};
  int polls = 0;
  assert(queue.Encode(5000, [&]() -> HRESULT { ++polls; return S_OK; }, submit) == MF_E_NOTACCEPTING);
  assert(polls == 256 && submitted == 1);
  queue.Request();
  assert(queue.Encode(5010, empty, submit) == S_OK);
  assert(submitted == 2);

  assert(SUCCEEDED(CoInitializeEx(nullptr, COINIT_MULTITHREADED)));
  assert(SUCCEEDED(MFStartup(MF_VERSION)));
  {
    webrtc::WmfOutputBuffer storage;
    Microsoft::WRL::ComPtr<IMFMediaBuffer> previous;
    for (DWORD size : {4096UL, 4096UL, 8192UL}) {
      Microsoft::WRL::ComPtr<IMFSample> sample;
      assert(SUCCEEDED(MFCreateSample(&sample)));
      assert(SUCCEEDED(storage.Attach(sample.Get(), size)));
      Microsoft::WRL::ComPtr<IMFMediaBuffer> buffer;
      assert(SUCCEEDED(sample->GetBufferByIndex(0, &buffer)));
      DWORD used = 1;
      assert(SUCCEEDED(buffer->GetCurrentLength(&used)) && used == 0);
      if (previous) assert((previous.Get() == buffer.Get()) == (size == 4096));
      assert(SUCCEEDED(buffer->SetCurrentLength(size)));
      previous = buffer;
    }
  }
  MFShutdown();
  CoUninitialize();
}
