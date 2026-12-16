#ifndef LIB_WEBRTC_WIN_GAME_CURSOR_COMPOSER_H_
#define LIB_WEBRTC_WIN_GAME_CURSOR_COMPOSER_H_

#include <windows.h>
#include <memory>
#include <utility>
#include "modules/desktop_capture/desktop_and_cursor_composer.h"

namespace libwebrtc {

// Keep the OS cursor monitor running across Alt-Tab and game mode changes.
// Moving only the composited pointer outside the frame leaves the local pointer
// and cursors drawn by a game untouched. Older runners keep the regular cursor.
class GameCursorComposer final : public webrtc::DesktopAndCursorComposer {
 public:
  GameCursorComposer(std::unique_ptr<webrtc::DesktopCapturer> capturer,
                     const webrtc::DesktopCaptureOptions& options, HWND window)
      : DesktopAndCursorComposer(std::move(capturer), options), window_(window) {}

  void OnMouseCursorPosition(const webrtc::DesktopVector& position) override {
    using HideCursor = BOOL (*)(HWND);
    static const auto hide = reinterpret_cast<HideCursor>(
        GetProcAddress(GetModuleHandleW(nullptr), "destinova_hide_game_cursor_v1"));
    DesktopAndCursorComposer::OnMouseCursorPosition(
        hide && hide(window_) ? webrtc::DesktopVector(-1000000, -1000000) : position);
  }

 private:
  HWND window_;
};

}  // namespace libwebrtc
#endif
