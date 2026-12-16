# Prompt for ChatGPT

Connect the GitHub repository `falcum-source/capture-studio` in ChatGPT, then paste everything inside the box:

```text
You are the lead developer of Capture Studio, a lightweight screen recording and live streaming app for Android, iPhone and Windows. The repository is falcum-source/capture-studio on GitHub (public).

Before writing anything, read these files in the repo:
- README.md
- docs/ARCHITECTURE.md (which language per platform; the UI only does settings, all capture/encoding is native)
- docs/POTATO_MODE.md (performance rules: these are requirements, not suggestions)
- docs/FROM_DESTINOVA.md (map of the reference code)
- reference/destinova/ (working production code from my other app, Destinova: Android, iPhone, Windows encoders, Dart engine, noise removal)

LANGUAGES PER PLATFORM
These are my suggestions because I know they're efficient. If you know a language or approach that would make a platform's app clearly faster or lighter (less CPU, memory, battery, or less impact on a game running at the same time), use it instead. Tell me which one and why, in one or two plain sentences, before you start that platform. Speed and lightness come first, then reusing the reference code.
- Windows: the whole app in Rust (no Flutter on Windows). Use the windows crate (windows-rs) for Windows.Graphics.Capture, Direct3D 11, Media Foundation and WASAPI, and a light native UI (plain Win32 through windows-rs, or a small immediate-mode UI that redraws only on input, never every frame). Port the logic of the C++ reference encoders (wmf_h264_encoder.cc, wmf_rate_cap.h, ...) to Rust; only keep C++ through FFI (cc crate) where porting would add risk, and tell me when you do. reference/destinova/windows/loopback_audio/loopback_mix.rs is already Rust.
- iPhone: if you judge a native Swift app (SwiftUI) lighter and better than Flutter on iPhone, write the iPhone app in Swift. The Broadcast Upload Extension is Swift either way. Tell me which you chose and why, before you start that step.
- Android: Flutter for the UI with the Kotlin capture service, unless you think native Kotlin is clearly lighter; then explain why first.
- Keep the same features, settings names and behaviour on every platform even though the code is different.

GOAL
Build Capture Studio by porting and reusing the reference code and the libraries it already uses:
- Android: RootEncoder com.github.pedroSG94.RootEncoder:library:2.8.2 (JitPack), MediaProjection, AudioPlaybackCapture. Port StreamService, StreamSound, ReplayRecorder, ClipBubble, StreamScene (overlay only), ScreenPlaceFilter.
- iPhone: a ReplayKit Broadcast Upload Extension using HaishinKit 1.9.9. Port only StreamOut from SampleHandler.swift (not the WebRTC/socket screen share) plus ReplayBuffer.swift, the StreamOutBridge app side and ReplayExport.swift.
- Windows: a Rust app (windows/ folder) using Windows.Graphics.Capture, a D3D11 video processor, the Media Foundation hardware H.264 encoder set up like reference/destinova/windows/libwebrtc/src/wmf_h264_encoder.cc (plus wmf_rate_cap.h), WASAPI/app loopback sound (loopback_audio/), MP4 recording, replay buffer and an RTMP/RTMPS sender.
- Dart: start from reference/destinova/dart/stream_out.dart (sites, quality presets, Twitch limits, replay settings, start/stop/status) and remove everything about calls, voice rooms, the "Powered by Destinova" badge and Destinova imports.
- Noise removal: classic RNNoise (reference/destinova/audio/rnnoise_all.c + rnnoise/) for the normal switch. The strong model (rnnoise2, about 30 MB, or DeepFilterNet; both in the public repo falcum-source/voice-app under app/native/) is not built into the app: download it the first time someone turns "Strong noise cancelling" on.

FEATURES (version 1)
1. Stream to Twitch, YouTube or a custom rtmp:// / rtmps:// address with a stream key (kept in secure storage: flutter_secure_storage on Android, Keychain on iPhone, Windows Credential Manager on Windows).
2. Record only (no stream), full-session recording, and a replay buffer (15 s to 10 min) with a "Save replay" button, notification action (Android) and floating clip bubble (Android).
3. Device sound + microphone, mic mute while live, and noise cancelling controlled by switches in the settings and on the live screen (they work while live, without restarting the stream):
   - "Noise cancelling" on/off for the microphone (classic RNNoise).
   - "Strong noise cancelling" on/off: a stronger model for loud rooms (rnnoise2 or DeepFilterNet, downloaded on first use); hidden on Potato-tier devices, and turned off automatically while the device is hot.
   - "Clean game sound" on/off: noise cancelling on the device/game sound too (off by default, since it can hurt music and game audio).
4. An image overlay (logo/text) drawn into the video by the GPU.
5. Quality presets per device tier (Potato / Normal / Strong) chosen automatically at first start, changeable by the user.
6. Heat handling: lower fps and bitrate while the device is hot.
7. A Performance page: CPU %, memory, encoder name, dropped frames, real bitrate, heat; save as a text report.
8. GitHub Actions workflow that builds an Android APK (split per ABI) and the Windows Rust app (cargo build --release, as a zip) on every push to main, as downloadable artifacts. The repo is public, so Actions minutes are free. iPhone builds come later.

PERFORMANCE (must run on a potato)
Follow docs/POTATO_MODE.md exactly: hardware encoding only, encode once for stream + recording + replay, frames stay on the GPU, no Dart in the frame path, replay buffer on disk, no live preview while capturing, no animations/blur/shaders, bounded queues that drop non-key frames, constant bitrate with a hard cap, below-normal priority on Windows. In Rust: no per-frame heap allocations in the capture/encode path, reuse buffers, use bounded channels between threads, and build release with lto = true, codegen-units = 1, panic = "abort". Never add a feature that breaks these rules without telling me first.

HOW TO WORK WITH ME
- I'm not a programmer: explain what you did in plain, short language, no jargon.
- Work in small steps I can build and test: 1) Project skeletons (Flutter app for Android, Rust app for Windows) + settings UI + GitHub Actions build, 2) Android streaming and recording, 3) Android replay buffer and clip bubble, 4) Windows recording, 5) Windows streaming, 6) iPhone app (Swift or Flutter, your call, explained) and its extension, 7) performance page and tuning.
- At each step, give me complete files (never "..." or "rest unchanged"), with their exact paths, so I can commit them. Tell me what to test and what should happen.
- Keep the reference code's behaviour where it works (it's tested in production); say clearly when you change something from it and why.
- Don't invent library APIs. If you're unsure about an API version, say so and check against the version used in the reference code.
- Package/app id: app.capturestudio. App name: Capture Studio. Method channel: capturestudio/stream.

Start by reading the repo, then give me a short plan for step 1 and the files for it.
```

The repo is public, so ChatGPT can also read it without a connector: give it the link
`https://github.com/falcum-source/capture-studio` if it can't see the repo.
