#ifndef RUNNER_CAPTURE_GUARD_H_
#define RUNNER_CAPTURE_GUARD_H_

#include <windows.h>

// Keeps the app's windows over games (the in-game overlay, the notifications, the in-game chat) out of screenshots,
// recordings and shared screens, but only while you're sharing your screen in Destinova. A window kept out of capture
// (WDA_EXCLUDEFROMCAPTURE) counts as protected content for NVIDIA ShadowPlay, which then turns its recording and
// Instant Replay off, so it's only done while it matters (your chats over the game you're showing).
namespace capture_guard {

// A window to follow: kept out of capture now if you're sharing, and from then on whenever you are.
void Track(HWND window);

// Whether you're sharing your screen (from lib/voice.dart's sharingScreen).
void SetSharing(bool sharing);

}  // namespace capture_guard

#endif  // RUNNER_CAPTURE_GUARD_H_
