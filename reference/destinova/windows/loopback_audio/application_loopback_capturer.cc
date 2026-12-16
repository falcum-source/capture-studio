#ifdef _WIN32

// Destinova's screen-sound capture (see application_loopback_capturer.h). Put in place of flutter_webrtc's own
// windows/application_loopback_capturer.cc by .github/use-own-screen-sound.ps1. Its activation code and jitter buffer
// come from flutter_webrtc 1.7.0's; what's new is which processes are captured: those with sound on the call's output
// device, each with its own process loopback, mixed together.

#include "application_loopback_capturer.h"
#include "loopback_buffer.h"

#include <audiopolicy.h>
#include <avrt.h>
#include <mmdeviceapi.h>
#include <roapi.h>
#include <timeapi.h>
#include <tlhelp32.h>

#include <algorithm>
#include <chrono>
#include <cstring>
#include <cwctype>
#include <iterator>
#include <iostream>
#include <map>
#include <set>

// ApplicationLoopbackAudio API types (Windows SDK 10.0.20348.0), for older SDKs.
#ifndef AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK

typedef enum AUDIOCLIENT_ACTIVATION_TYPE {
  AUDIOCLIENT_ACTIVATION_TYPE_DEFAULT = 0,
  AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK = 1,
} AUDIOCLIENT_ACTIVATION_TYPE;

typedef enum PROCESS_LOOPBACK_MODE {
  PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE = 0,
  PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE = 1,
} PROCESS_LOOPBACK_MODE;

typedef struct AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
  DWORD TargetProcessId;
  PROCESS_LOOPBACK_MODE ProcessLoopbackMode;
} AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS;

typedef struct AUDIOCLIENT_ACTIVATION_PARAMS {
  AUDIOCLIENT_ACTIVATION_TYPE ActivationType;
  union {
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS ProcessLoopbackParams;
  };
} AUDIOCLIENT_ACTIVATION_PARAMS;

#define VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK L"VAD\\Process_Loopback"

#endif  // AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK

#ifndef AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
#define AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM 0x80000000
#endif
#ifndef AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
#define AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY 0x08000000
#endif

namespace flutter_webrtc_plugin {

namespace {

// Every process is captured in this format (Windows converts to it), so they can be mixed as they are.
constexpr int kSampleRate = 48000;
constexpr int kChannelsIn = 2;
constexpr size_t kFramesPer10ms = kSampleRate / 100;

// Set by the app (flutter_window.cpp, "screenSoundDevice"): the output device the call plays on. Unset: Windows'
// default one, which the app plays on with "System default" (voice.dart's _defaultOutput).
constexpr wchar_t kDeviceVariable[] = L"DESTINOVA_SCREEN_SOUND_DEVICE";

template <typename T>
void Release(T*& p) {
  if (p) {
    p->Release();
    p = nullptr;
  }
}

struct HandleDeleter {
  void operator()(HANDLE h) const {
    if (h) CloseHandle(h);
  }
};
using UniqueHandle = std::unique_ptr<std::remove_pointer_t<HANDLE>, HandleDeleter>;

class ActivationCompletionHandler : public IActivateAudioInterfaceCompletionHandler {
 public:
  UniqueHandle event_{CreateEvent(nullptr, FALSE, FALSE, nullptr)};
  IAudioClient* client_ = nullptr;
  HRESULT activation_result_ = E_FAIL;

  HRESULT STDMETHODCALLTYPE ActivateCompleted(IActivateAudioInterfaceAsyncOperation* op) override {
    IUnknown* unk = nullptr;
    op->GetActivateResult(&activation_result_, &unk);
    if (SUCCEEDED(activation_result_) && unk) {
      unk->QueryInterface(IID_PPV_ARGS(&client_));
      unk->Release();
    }
    if (event_) SetEvent(event_.get());
    return S_OK;
  }

  ULONG STDMETHODCALLTYPE AddRef() override { return InterlockedIncrement(&ref_); }
  ULONG STDMETHODCALLTYPE Release() override {
    ULONG r = InterlockedDecrement(&ref_);
    if (r == 0) delete this;
    return r;
  }
  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
    // ActivateAudioInterfaceAsync needs the handler to be agile (IAgileObject).
    static const GUID kIAgileObject = {0x94ea2b94, 0xe9cc, 0x49e0, {0xc0, 0xff, 0xee, 0x64, 0xca, 0x8f, 0x5b, 0x90}};
    if (riid == IID_IUnknown || riid == __uuidof(IActivateAudioInterfaceCompletionHandler) || riid == kIAgileObject) {
      *ppv = static_cast<IActivateAudioInterfaceCompletionHandler*>(this);
      AddRef();
      return S_OK;
    }
    *ppv = nullptr;
    return E_NOINTERFACE;
  }

 private:
  volatile ULONG ref_ = 1;
};

WAVEFORMATEX CaptureFormat() {
  WAVEFORMATEX f = {};
  f.wFormatTag = WAVE_FORMAT_PCM;
  f.nChannels = kChannelsIn;
  f.nSamplesPerSec = kSampleRate;
  f.wBitsPerSample = 16;
  f.nBlockAlign = static_cast<WORD>(f.nChannels * f.wBitsPerSample / 8);
  f.nAvgBytesPerSec = f.nSamplesPerSec * f.nBlockAlign;
  return f;
}

// An initialised (not started) process-loopback client, or null. Runs on a thread of its own (multithreaded COM).
IAudioClient* OpenProcessLoopback(DWORD pid, PROCESS_LOOPBACK_MODE mode) {
  IAudioClient* opened = nullptr;
  std::thread worker([&opened, pid, mode]() {
    const HRESULT init_hr = RoInitialize(RO_INIT_MULTITHREADED);
    if (FAILED(init_hr) && init_hr != RPC_E_CHANGED_MODE) return;
    auto* handler = new ActivationCompletionHandler();
    AUDIOCLIENT_ACTIVATION_PARAMS ap = {};
    ap.ActivationType = AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK;
    ap.ProcessLoopbackParams.TargetProcessId = pid;
    ap.ProcessLoopbackParams.ProcessLoopbackMode = mode;
    PROPVARIANT pv;
    PropVariantInit(&pv);
    pv.vt = VT_BLOB;
    pv.blob.cbSize = sizeof(ap);
    pv.blob.pBlobData = reinterpret_cast<BYTE*>(&ap);
    IActivateAudioInterfaceAsyncOperation* async_op = nullptr;
    HRESULT hr = handler->event_
                     ? ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, __uuidof(IAudioClient), &pv,
                                                   handler, &async_op)
                     : E_FAIL;
    if (SUCCEEDED(hr)) {
      WaitForSingleObject(handler->event_.get(), 5000);
      if (async_op) async_op->Release();
      IAudioClient* client = handler->client_;
      handler->client_ = nullptr;
      if (SUCCEEDED(handler->activation_result_) && client) {
        WAVEFORMATEX fmt = CaptureFormat();
        hr = client->Initialize(AUDCLNT_SHAREMODE_SHARED,
                                AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK |
                                    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                                0, 0, &fmt, nullptr);
        if (SUCCEEDED(hr)) {
          opened = client;
        } else {
          std::cerr << "[ScreenSound] Initialize failed for " << pid << ": 0x" << std::hex << hr << "\n";
          client->Release();
        }
      } else {
        if (client) client->Release();
        std::cerr << "[ScreenSound] Activation failed for " << pid << ": 0x" << std::hex
                  << handler->activation_result_ << "\n";
      }
    } else {
      std::cerr << "[ScreenSound] ActivateAudioInterfaceAsync failed: 0x" << std::hex << hr << "\n";
    }
    handler->Release();
    if (SUCCEEDED(init_hr)) RoUninitialize();
  });
  worker.join();
  return opened;
}

}  // namespace

// ---------------------------------------------------------------------------
// Source: one process loopback, read into its own ring buffer (stereo int16, left and right side by side).
// ---------------------------------------------------------------------------
struct ApplicationLoopbackCapturer::Source {
  DWORD pid = 0;
  IAudioClient* client = nullptr;
  IAudioCaptureClient* capture = nullptr;
  HANDLE ready = nullptr;
  std::atomic<bool> running{false};
  std::thread thread;

  std::mutex ring_mutex;
  LoopbackBuffer ring;

  ~Source() {
    running = false;
    if (ready) SetEvent(ready);
    if (thread.joinable()) thread.join();
    if (client) client->Stop();
    Release(capture);
    Release(client);
    if (ready) CloseHandle(ready);
  }

  bool Start(IAudioClient* opened) {
    client = opened;
    ready = CreateEvent(nullptr, FALSE, FALSE, nullptr);
    if (!ready || FAILED(client->SetEventHandle(ready)) || FAILED(client->GetService(IID_PPV_ARGS(&capture))) ||
        FAILED(client->Start())) {
      return false;
    }
    running = true;
    thread = std::thread(&Source::Capture, this);
    return true;
  }

  void Capture() {
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    DWORD task_index = 0;
    HANDLE task = AvSetMmThreadCharacteristicsW(L"Audio", &task_index);
    while (running) {
      const DWORD waited = WaitForSingleObject(ready, 200);
      if (!running) break;
      if (waited == WAIT_TIMEOUT) continue;
      if (waited != WAIT_OBJECT_0) break;
      UINT32 packet = 0;
      while (SUCCEEDED(capture->GetNextPacketSize(&packet)) && packet > 0) {
        BYTE* data = nullptr;
        UINT32 frames = 0;
        DWORD flags = 0;
        if (FAILED(capture->GetBuffer(&data, &frames, &flags, nullptr, nullptr))) break;
        const bool silent = (flags & AUDCLNT_BUFFERFLAGS_SILENT) != 0;
        const int16_t* in = reinterpret_cast<const int16_t*>(data);
        {
          std::lock_guard<std::mutex> lock(ring_mutex);
          ring.Write(silent ? nullptr : in, frames);
        }
        capture->ReleaseBuffer(frames);
      }
    }
    if (task) AvRevertMmThreadCharacteristics(task);
    CoUninitialize();
  }
};

namespace {

std::shared_ptr<ApplicationLoopbackCapturer::Source> StartSource(DWORD pid, PROCESS_LOOPBACK_MODE mode) {
  IAudioClient* client = OpenProcessLoopback(pid, mode);
  if (!client) return nullptr;
  auto source = std::make_shared<ApplicationLoopbackCapturer::Source>();
  source->pid = pid;
  if (!source->Start(client)) return nullptr;
  return source;
}

// What the shared screen's sound is taking now, for the app's performance report (flutter_window.cpp,
// "screenSoundStatus"; same process). Empty: not sharing sound.
void SetStatus(const std::wstring& status) {
  SetEnvironmentVariableW(L"DESTINOVA_SCREEN_SOUND_STATUS", status.empty() ? nullptr : status.c_str());
}

std::wstring ExeOf(DWORD pid) {
  std::wstring name;
  HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
  if (snapshot != INVALID_HANDLE_VALUE) {
    PROCESSENTRY32W entry = {};
    entry.dwSize = sizeof(entry);
    if (Process32FirstW(snapshot, &entry)) {
      do {
        if (entry.th32ProcessID == pid) name = entry.szExeFile;
      } while (name.empty() && Process32NextW(snapshot, &entry));
    }
    CloseHandle(snapshot);
  }
  return name;
}

}  // namespace

ApplicationLoopbackCapturer::ApplicationLoopbackCapturer() = default;

ApplicationLoopbackCapturer::~ApplicationLoopbackCapturer() { Stop(); }

bool ApplicationLoopbackCapturer::Start(scoped_refptr<RTCAudioSource> source) {
  if (running_) return true;
  source_ = source;
  if (target_pid_ != 0) {
    // A window: only its app's sound.
    auto one = StartSource(target_pid_, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE);
    if (!one) {
      SetStatus(L"the window's app (" + ExeOf(target_pid_) + L"): couldn't be captured");
      source_ = nullptr;
      return false;
    }
    sources_.push_back(one);
    SetStatus(L"the window's app: " + ExeOf(target_pid_));
  }
  stop_event_ = CreateEvent(nullptr, TRUE, FALSE, nullptr);
  running_ = true;
  // A whole screen: the apps on the output device, found (and kept up to date) by WatchThread.
  if (target_pid_ == 0) watch_thread_ = std::thread(&ApplicationLoopbackCapturer::WatchThread, this);
  feeder_thread_ = std::thread(&ApplicationLoopbackCapturer::FeederThread, this);
  return true;
}

void ApplicationLoopbackCapturer::Stop() {
  if (!running_) return;
  running_ = false;
  if (stop_event_) SetEvent(stop_event_);
  if (watch_thread_.joinable()) watch_thread_.join();
  if (feeder_thread_.joinable()) feeder_thread_.join();
  std::vector<std::shared_ptr<Source>> ending;
  {
    std::lock_guard<std::mutex> lock(sources_mutex_);
    ending.swap(sources_);
  }
  ending.clear();
  if (stop_event_) {
    CloseHandle(stop_event_);
    stop_event_ = nullptr;
  }
  source_ = nullptr;
  SetStatus(L"");
}

// ---------------------------------------------------------------------------
// Which processes have sound on the output device
// ---------------------------------------------------------------------------
namespace {

// The program file name (lower case, e.g. "spotify.exe") in a session's instance identifier, which holds its path
// ("...|\Device\HarddiskVolume3\...\Spotify.exe%b{...}|..."); empty if there's none.
std::wstring SessionExe(IAudioSessionControl2* session) {
  LPWSTR id = nullptr;
  std::wstring exe;
  if (SUCCEEDED(session->GetSessionInstanceIdentifier(&id)) && id) {
    std::wstring s(id);
    CoTaskMemFree(id);
    std::transform(s.begin(), s.end(), s.begin(), [](wchar_t c) { return static_cast<wchar_t>(towlower(c)); });
    const size_t end = s.find(L".exe%b");
    if (end != std::wstring::npos) {
      const size_t slash = s.rfind(L'\\', end);
      exe = s.substr(slash == std::wstring::npos ? 0 : slash + 1, end + 4 - (slash == std::wstring::npos ? 0 : slash + 1));
    }
  }
  return exe;
}

// Adds the processes with sound on one output device (not Windows' system sounds) to *playing; false if its sessions
// can't be read. A session shared by several processes (browsers, Spotify and other Chromium-based apps; Windows
// gives it no single process) is added by its program's file name to *shared, if given: before, such apps' sound
// was never captured while a mixer played.
bool SessionsOn(IMMDevice* device, std::set<DWORD>* playing, std::set<std::wstring>* shared = nullptr) {
  IAudioSessionManager2* manager = nullptr;
  IAudioSessionEnumerator* sessions = nullptr;
  bool listed = false;
  if (SUCCEEDED(device->Activate(__uuidof(IAudioSessionManager2), CLSCTX_ALL, nullptr,
                                 reinterpret_cast<void**>(&manager))) &&
      SUCCEEDED(manager->GetSessionEnumerator(&sessions))) {
    int count = 0;
    if (SUCCEEDED(sessions->GetCount(&count))) {
      listed = true;
      for (int i = 0; i < count; i++) {
        IAudioSessionControl* session = nullptr;
        IAudioSessionControl2* session2 = nullptr;
        AudioSessionState state = AudioSessionStateExpired;
        DWORD pid = 0;
        if (SUCCEEDED(sessions->GetSession(i, &session)) && SUCCEEDED(session->QueryInterface(IID_PPV_ARGS(&session2))) &&
            session2->IsSystemSoundsSession() != S_OK && SUCCEEDED(session2->GetState(&state)) &&
            state != AudioSessionStateExpired) {
          const HRESULT got = session2->GetProcessId(&pid);
          if (got == S_OK && pid != 0) {
            playing->insert(pid);
          } else if (shared) {
            const std::wstring exe = SessionExe(session2);
            if (!exe.empty()) shared->insert(exe);
          }
        }
        Release(session2);
        Release(session);
      }
    }
  }
  Release(sessions);
  Release(manager);
  return listed;
}

// Mixers that play your microphone back to your headphones (with the call and the apps routed through them): Elgato
// Wave Link and Voicemeeter. Their sound is never captured; the apps playing into them are, from their own devices.
bool IsMixer(std::wstring exe) {
  std::transform(exe.begin(), exe.end(), exe.begin(), [](wchar_t c) { return static_cast<wchar_t>(towlower(c)); });
  return exe.find(L"wavelink") != std::wstring::npos || exe.find(L"voicemeeter") != std::wstring::npos;
}

// Whether a mixer has sound on any output device. Only then is a whole screen's sound taken app by app (see
// WatchThread); without one it's every app's sound but this one's, as flutter_webrtc does.
bool MixerPlaying() {
  std::set<DWORD> playing;
  IMMDeviceEnumerator* devices = nullptr;
  IMMDeviceCollection* all = nullptr;
  UINT count = 0;
  if (SUCCEEDED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_ALL, IID_PPV_ARGS(&devices))) &&
      SUCCEEDED(devices->EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE, &all)) && SUCCEEDED(all->GetCount(&count))) {
    for (UINT i = 0; i < count; i++) {
      IMMDevice* device = nullptr;
      if (SUCCEEDED(all->Item(i, &device))) SessionsOn(device, &playing);
      Release(device);
    }
  }
  Release(all);
  Release(devices);
  if (playing.empty()) return false;
  bool found = false;
  HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
  if (snapshot != INVALID_HANDLE_VALUE) {
    PROCESSENTRY32W entry = {};
    entry.dwSize = sizeof(entry);
    if (Process32FirstW(snapshot, &entry)) {
      do {
        if (playing.count(entry.th32ProcessID) && IsMixer(entry.szExeFile)) found = true;
      } while (!found && Process32NextW(snapshot, &entry));
    }
    CloseHandle(snapshot);
  }
  return found;
}

}  // namespace

bool ApplicationLoopbackCapturer::ProcessesOnDevice(const std::wstring& device_id, const std::set<DWORD>& failed,
                                                    std::vector<DWORD>* result, std::map<DWORD, std::wstring>* names,
                                                    std::map<DWORD, DWORD>* inside) {
  // Only used while a mixer plays (see WatchThread). The apps on every output device are taken, not only the call's:
  // with Destinova on a mixer channel of its own (Wave Link's), nothing else plays on the call's device, and the
  // screen sent no sound at all. device_id is no longer needed for that.
  (void)device_id;
  result->clear();
  names->clear();
  inside->clear();
  std::set<DWORD> playing;
  std::set<std::wstring> shared;
  IMMDeviceEnumerator* devices = nullptr;
  IMMDeviceCollection* all = nullptr;
  UINT count = 0;
  bool listed = false;
  if (SUCCEEDED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_ALL, IID_PPV_ARGS(&devices))) &&
      SUCCEEDED(devices->EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE, &all)) && SUCCEEDED(all->GetCount(&count))) {
    for (UINT i = 0; i < count; i++) {
      IMMDevice* device = nullptr;
      if (SUCCEEDED(all->Item(i, &device)) && SessionsOn(device, &playing, &shared)) listed = true;
      Release(device);
    }
  }
  Release(all);
  Release(devices);
  if (!listed) return false;

  // Each process is captured with its child processes. Leave out this app, any process that started it (its
  // capture would include this app's sound: the call), and any whose parent is already captured (heard twice).
  std::map<DWORD, DWORD> parent;
  std::map<DWORD, std::wstring> exe;
  HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
  if (snapshot != INVALID_HANDLE_VALUE) {
    PROCESSENTRY32W entry = {};
    entry.dwSize = sizeof(entry);
    if (Process32FirstW(snapshot, &entry)) {
      do {
        parent[entry.th32ProcessID] = entry.th32ParentProcessID;
        exe[entry.th32ProcessID] = entry.szExeFile;
        std::wstring lower = entry.szExeFile;
        std::transform(lower.begin(), lower.end(), lower.begin(),
                       [](wchar_t c) { return static_cast<wchar_t>(towlower(c)); });
        // A program whose sound is shared by its processes: all of them (the top one covers the rest below).
        if (shared.count(lower)) playing.insert(entry.th32ProcessID);
      } while (Process32NextW(snapshot, &entry));
    }
    CloseHandle(snapshot);
  }

  // The mixers themselves play your microphone back to your headphones: never captured.
  for (auto it = playing.begin(); it != playing.end();) {
    it = IsMixer(exe[*it]) ? playing.erase(it) : std::next(it);
  }

  auto ancestors = [&parent](DWORD pid) {
    std::set<DWORD> found;
    for (int depth = 0; depth < 64; depth++) {
      auto it = parent.find(pid);
      if (it == parent.end() || it->second == 0 || found.count(it->second)) break;
      pid = it->second;
      found.insert(pid);
    }
    return found;
  };
  const DWORD self = GetCurrentProcessId();
  std::set<DWORD> mine = ancestors(self);
  mine.insert(self);
  auto lower = [](std::wstring s) {
    std::transform(s.begin(), s.end(), s.begin(), [](wchar_t c) { return static_cast<wchar_t>(towlower(c)); });
    return s;
  };
  std::vector<DWORD> own;
  for (DWORD pid : playing) {
    if (mine.count(pid)) continue;
    // Covered by a process above it of the same program (a browser's helpers), captured with its children (not one
    // that couldn't be captured). A different program started by one that plays (a game started by Steam, Google
    // Play Games' crosvm.exe by its Service.exe) is captured on its own: its sound never came through its launcher's
    // capture.
    DWORD covered = 0;
    for (DWORD up : ancestors(pid)) {
      if (playing.count(up) && !mine.count(up) && !failed.count(up) && lower(exe[up]) == lower(exe[pid])) covered = up;
    }
    (*names)[pid] = exe[pid];
    if (covered) {
      (*inside)[pid] = covered;
      (*names)[covered] = exe[covered];
    } else {
      own.push_back(pid);
    }
  }
  // A launcher above an app captured on its own is left out (its capture takes its children too: heard twice),
  // unless that app couldn't be captured (then the launcher's capture is the only chance of hearing it).
  std::set<DWORD> below;
  for (DWORD pid : own) {
    if (failed.count(pid)) continue;
    for (DWORD up : ancestors(pid)) below.insert(up);
  }
  for (DWORD pid : own) {
    if (!below.count(pid)) result->push_back(pid);
  }
  // Ones covered by a launcher that's left out: on their own (the top ones; they take those below them).
  std::set<DWORD> freed;
  for (auto it = inside->begin(); it != inside->end();) {
    if (below.count(it->second)) {
      if (!below.count(it->first)) freed.insert(it->first);
      it = inside->erase(it);
    } else {
      ++it;
    }
  }
  for (DWORD pid : freed) {
    bool under = false;
    for (DWORD up : ancestors(pid)) under = under || freed.count(up) > 0;
    if (!under) result->push_back(pid);
  }
  return true;
}

// ---------------------------------------------------------------------------
// WatchThread: every second, starts capturing processes that began playing on the output device and stops those
// that left it (or when another output device is picked).
// ---------------------------------------------------------------------------
void ApplicationLoopbackCapturer::WatchThread() {
  const HRESULT com = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
  std::set<DWORD> failed;  // couldn't be captured: tried again every 10 seconds while they're still there
  std::set<DWORD> uncaptured;  // failed at least once and not captured since (their launcher is taken instead)
  bool whole_system = false;
  int turn = 0;
  std::wstring reported;
  do {
    if (++turn % 10 == 0) failed.clear();
    wchar_t buffer[512] = {};
    const DWORD length = GetEnvironmentVariableW(kDeviceVariable, buffer, 512);
    const std::wstring device_id = (length > 0 && length < 512) ? std::wstring(buffer, length) : std::wstring();

    // App by app only with a mixer (Wave Link, Voicemeeter) playing, which would otherwise send your microphone
    // again. Without one, taking apps one by one lost the sound for some (v0.1.14): apps on another output device
    // than the call's, and apps that can't be captured on their own (games run as administrator, say).
    std::vector<DWORD> wanted;
    std::map<DWORD, std::wstring> names;
    std::map<DWORD, DWORD> inside;
    const bool by_app = MixerPlaying() && ProcessesOnDevice(device_id, uncaptured, &wanted, &names, &inside);

    std::vector<std::shared_ptr<Source>> ending;
    if (!by_app) {
      // No mixer, or no such device (or its sessions can't be read): every app's sound but this one's, as
      // flutter_webrtc does.
      if (!whole_system) {
        {
          std::lock_guard<std::mutex> lock(sources_mutex_);
          ending.swap(sources_);
        }
        ending.clear();
        auto all = StartSource(GetCurrentProcessId(), PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE);
        if (all) {
          std::lock_guard<std::mutex> lock(sources_mutex_);
          sources_.push_back(all);
          whole_system = true;
        }
      }
      const std::wstring status = whole_system ? L"every app's sound but Destinova's"
                                               : L"every app's sound but Destinova's: couldn't be started";
      if (status != reported) SetStatus(reported = status);
      continue;
    }
    if (whole_system) {
      std::lock_guard<std::mutex> lock(sources_mutex_);
      ending.swap(sources_);
      whole_system = false;
    }

    std::set<DWORD> want(wanted.begin(), wanted.end());
    for (auto it = failed.begin(); it != failed.end();) it = want.count(*it) ? std::next(it) : failed.erase(it);
    // Still running (wanted, or below a wanted launcher) keeps its mark; gone, it's dropped.
    for (auto it = uncaptured.begin(); it != uncaptured.end();) {
      it = (want.count(*it) || names.count(*it)) ? std::next(it) : uncaptured.erase(it);
    }
    std::set<DWORD> have;
    {
      std::lock_guard<std::mutex> lock(sources_mutex_);
      for (auto it = sources_.begin(); it != sources_.end();) {
        if (want.count((*it)->pid)) {
          have.insert((*it)->pid);
          ++it;
        } else {
          ending.push_back(*it);
          it = sources_.erase(it);
        }
      }
    }
    ending.clear();  // stopped outside the lock
    for (DWORD pid : want) {
      if (have.count(pid) || failed.count(pid) || !running_) continue;
      auto started = StartSource(pid, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE);
      if (started) {
        uncaptured.erase(pid);
        std::lock_guard<std::mutex> lock(sources_mutex_);
        sources_.push_back(started);
      } else {
        failed.insert(pid);
        uncaptured.insert(pid);
      }
    }

    // What the performance report shows (see SetStatus).
    std::set<DWORD> taken;
    {
      std::lock_guard<std::mutex> lock(sources_mutex_);
      for (auto& s : sources_) taken.insert(s->pid);
    }
    std::wstring status = L"app by app (mixer playing): ";
    std::wstring missing;
    bool any = false;
    for (DWORD pid : wanted) {
      if (!taken.count(pid)) {
        missing += (missing.empty() ? L"" : L", ") + names[pid];
        continue;
      }
      status += (any ? L", " : L"") + names[pid];
      any = true;
      std::wstring within;
      for (auto& [child, up] : inside) {
        if (up == pid && names[child] != names[pid]) within += (within.empty() ? L"" : L", ") + names[child];
      }
      if (!within.empty()) status += L" (with " + within + L")";
    }
    if (!any) status += L"nothing";
    if (!missing.empty()) status += L"; couldn't capture " + missing;
    if (status != reported) SetStatus(reported = status);
  } while (running_ && WaitForSingleObject(stop_event_, 1000) == WAIT_TIMEOUT);
  if (SUCCEEDED(com)) CoUninitialize();
}

// ---------------------------------------------------------------------------
// FeederThread: every 10 ms (wall clock), mixes 10 ms from each source and hands it to WebRTC.
// ---------------------------------------------------------------------------
void ApplicationLoopbackCapturer::FeederThread() {
  CoInitializeEx(nullptr, COINIT_MULTITHREADED);
  DWORD task_index = 0;
  HANDLE task = AvSetMmThreadCharacteristicsW(L"Audio", &task_index);

  const size_t frames_per_10ms = kFramesPer10ms;
  const size_t target_prebuf = 8 * frames_per_10ms;   // 80 ms held back to start with
  const size_t max_buffered = 12 * frames_per_10ms;   // 120 ms at most

  // Stereo (left and right side by side): sent as two channels, so the shared sound keeps its sides.
  std::vector<int32_t> mix(frames_per_10ms * kChannelsIn, 0);
  std::vector<int16_t> feed(frames_per_10ms * kChannelsIn, 0);

  HANDLE timer = CreateWaitableTimerW(nullptr, FALSE, nullptr);
  LARGE_INTEGER due = {};
  due.QuadPart = -100000LL;
  SetWaitableTimer(timer, &due, 10, nullptr, nullptr, FALSE);
  timeBeginPeriod(10);

  // Never faster than real time (that overfills the listeners' buffers).
  using Clock = std::chrono::steady_clock;
  const auto start = Clock::now();
  int64_t delivered = 0;
  static_assert(kChannelsIn == 2 && max_buffered <= LoopbackBuffer::kCapacity);

  std::vector<std::shared_ptr<Source>> sources;
  while (running_) {
    if (WaitForSingleObject(timer, 40) == WAIT_FAILED) break;
    if (!running_) break;
    const double elapsed = std::chrono::duration<double>(Clock::now() - start).count();
    if (delivered > static_cast<int64_t>(elapsed * kSampleRate) + static_cast<int64_t>(frames_per_10ms)) continue;

    {
      std::lock_guard<std::mutex> lock(sources_mutex_);
      sources = sources_;
    }
    std::fill(mix.begin(), mix.end(), 0);
    for (auto& s : sources) {
      std::lock_guard<std::mutex> lock(s->ring_mutex);
      s->ring.Mix(mix.data(), frames_per_10ms, target_prebuf, max_buffered);
    }
    loopback_finish(mix.data(), feed.data(), mix.size());
    if (source_) {
      source_->CaptureFrame(feed.data(), 16, kSampleRate, kChannelsIn, frames_per_10ms);
      delivered += static_cast<int64_t>(frames_per_10ms);
    }
    sources.clear();  // Release outside the lock and reuse the storage next tick.
  }

  CancelWaitableTimer(timer);
  CloseHandle(timer);
  timeEndPeriod(10);
  if (task) AvRevertMmThreadCharacteristics(task);
  CoUninitialize();
}

}  // namespace flutter_webrtc_plugin

#endif  // _WIN32
