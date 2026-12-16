#ifndef APPLICATION_LOOPBACK_CAPTURER_H_
#define APPLICATION_LOOPBACK_CAPTURER_H_

// Destinova's own copy of flutter_webrtc's Windows screen-sound capture, put in place of the package's at build time
// (.github/use-own-screen-sound.ps1). The package captured every app's sound except this one's, on every device; with
// a mixer such as Elgato Wave Link, which plays the microphone and the call back to your headphones from its own
// process, people watching heard your microphone and the call a second time. Here, while such a mixer is playing, a
// whole screen's sound is the sound of the apps playing on any output device, leaving out this app and the mixer
// itself. Without a mixer it's every app's sound but this one's, as in the package (v0.1.14 took only the apps on the
// call's output device, and some people's screens sent no sound).
// A window's sound is still only its app's, as in the package.

#ifdef _WIN32

#include <atomic>
#include <map>
#include <memory>
#include <mutex>
#include <set>
#include <string>
#include <thread>
#include <vector>

#include <audioclient.h>
#include <windows.h>

#include "loopback_capturer.h"

namespace flutter_webrtc_plugin {

class ApplicationLoopbackCapturer : public LoopbackCapturer {
 public:
  ApplicationLoopbackCapturer();
  ~ApplicationLoopbackCapturer() override;

  // Call before Start() to capture only this process's (a shared window's app's) sound. 0: the output device's apps.
  void SetTargetProcessId(DWORD pid) { target_pid_ = pid; }

  bool Start(scoped_refptr<RTCAudioSource> source) override;
  void Stop() override;

  // One process's sound (with its child processes'), captured with Windows' process loopback.
  struct Source;

 private:
  void WatchThread();
  void FeederThread();
  // Which processes play on any output device now (not this app, nor one that started it, nor a mixer); false if no
  // device's sessions can be read.
  // A process below another of the same program is taken with it; a different program below a launcher is taken on
  // its own and the launcher left out, unless it's in `failed` (couldn't be captured). *names: each
  // process's program; *inside: those captured with a process above them, and which.
  bool ProcessesOnDevice(const std::wstring& device_id, const std::set<DWORD>& failed, std::vector<DWORD>* result,
                         std::map<DWORD, std::wstring>* names, std::map<DWORD, DWORD>* inside);

  scoped_refptr<RTCAudioSource> source_;
  std::atomic<bool> running_{false};
  std::thread watch_thread_;
  std::thread feeder_thread_;
  HANDLE stop_event_ = nullptr;

  std::mutex sources_mutex_;
  std::vector<std::shared_ptr<Source>> sources_;

  DWORD target_pid_ = 0;
};

}  // namespace flutter_webrtc_plugin

#endif  // _WIN32
#endif  // APPLICATION_LOOPBACK_CAPTURER_H_
