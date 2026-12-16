#ifndef LIB_WEBRTC_WIN_WMF_SCREEN_GOP_H_
#define LIB_WEBRTC_WIN_WMF_SCREEN_GOP_H_

#include <codecapi.h>
#include <string>

namespace webrtc {

// NVIDIA latches the spacing before format negotiation. Other MFTs only accept
// it afterwards. Keep a finite recovery interval if an explicit IDR is ignored.
inline void SetScreenGop(ICodecAPI* api, ULONG frames = 3600) {
  VARIANT gop;
  VariantInit(&gop);
  gop.vt = VT_UI4;
  gop.ulVal = frames;
  api->SetValue(&CODECAPI_AVEncMPVGOPSize, &gop);
}

inline std::string ScreenGopNote(ICodecAPI* api) {
  VARIANT gop;
  VariantInit(&gop);
  std::string note = "GOP unknown";
  if (SUCCEEDED(api->GetValue(&CODECAPI_AVEncMPVGOPSize, &gop))) {
    if (gop.vt == VT_UI4) note = "GOP " + std::to_string(gop.ulVal);
    if (gop.vt == VT_I4) note = "GOP " + std::to_string(gop.lVal);
  }
  VariantClear(&gop);
  return note;
}

}  // namespace webrtc
#endif  // LIB_WEBRTC_WIN_WMF_SCREEN_GOP_H_
