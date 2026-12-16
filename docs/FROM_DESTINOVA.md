# Reference code from Destinova

Copied unchanged from `falcum-source/voice-app` at commit `3a8d4fc` (2026-12-16). In Destinova this code also runs
inside a voice-chat app, so some parts talk to the call (a "voice room", `inVoice`, `MicChainPlugin`, the
`destinova/...` channels). Capture Studio has no calls: leave those parts out when porting.

## Android: `reference/destinova/android/`

| File | What it does | Port? |
|---|---|---|
| `StreamService.kt` | Foreground service of the media-projection type. Asks for screen capture, starts RootEncoder's `RtmpStream` with `ScreenSource`, runs its own bitrate control (drops only on congestion and climbs back +25% every 5 s), shows a notification with Stop and Save replay, and reconnects. Channel `destinova/stream`: `start`, `stop`, `mic`, `scene`, `saveReplay`, `bubble`... | **Yes**, rename the channel to `capturestudio/stream` and the package. |
| `StreamSound.kt` | 48 kHz stereo mixer: the phone's sound (AudioPlaybackCapture, Android 10+) plus the microphone, mixed every 10 ms by the clock so the audio never stalls. | **Yes**, but drop `inVoice`/`tap` (call audio). |
| `ReplayRecorder.kt` | Replay buffer and full recording. It reuses the stream's **already encoded** frames (nothing is encoded twice) and keeps the buffer **on disk** in about 4 s pieces that each start on a keyframe. Save joins pieces without re-encoding. Writes to Movies/<app>. | **Yes**, rename the folder from "Destinova". |
| `ClipBubble.kt` | Floating "clip" button over games (draw-over-apps permission). | Yes |
| `StreamScene.kt` | Puts an overlay PNG (drawn by Flutter) and the screen's position into the video with GL filters. Its webcam part uses WebViews (vdo.ninja). | Overlay: yes. **Webcam WebViews: no** (too heavy for potato devices). |
| `ScreenPlaceFilter.kt` | GL filter that moves or scales the screen inside the frame. | Yes |

The Gradle part from Destinova's `app/android/app/build.gradle.kts`:
`implementation("com.github.pedroSG94.RootEncoder:library:2.8.2")`, plus `maven { url = uri("https://jitpack.io") }`
in the repositories. The manifest needs `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_MEDIA_PROJECTION`,
`FOREGROUND_SERVICE_MICROPHONE`, `RECORD_AUDIO`, `POST_NOTIFICATIONS`, `SYSTEM_ALERT_WINDOW` (bubble), and
`<service android:name=".StreamService" android:foregroundServiceType="mediaProjection|microphone" />`.
`MainActivity.onActivityResult` must hand `REQUEST_CODE` results to `StreamService.consent(...)`.

## iPhone: `reference/destinova/ios/`

| File | What it does | Port? |
|---|---|---|
| `Broadcast/SampleHandler.swift` | The ReplayKit Broadcast Upload Extension. It holds **both** Destinova's call screen sharing (WebRTC, `SampleUploader`, `SocketConnection`, `ScreenPacket`) **and** `StreamOut`, the RTMP streaming with HaishinKit (hardware H.264/HEVC, overlay, alerts, vertical second output, mic, noise removal). | **Keep only `StreamOut`** and what it needs. Drop the WebRTC/socket screen share. |
| `Broadcast/ReplayBuffer.swift` | Replay buffer and full recording in the extension (encoded samples into segment files). | Yes |
| `Broadcast/Atomic.swift`, `DarwinNotificationCenter.swift` | Small helpers. | Yes |
| `Broadcast/SampleUploader.swift`, `SocketConnection.swift`, `ScreenPacket.swift` | Call screen-share transport. | No |
| `BroadcastSupport/` | Audio level meter, tests and a patch script for the extension. | Meter: yes |
| `Runner/StreamOutBridge_from_AppDelegate.swift` | The app side (an excerpt of AppDelegate): writes the stream settings into the shared App Group, opens the Start Broadcast sheet, reads status back. Channel `destinova/stream`. | **Yes**, with a new App Group id and channel name. |
| `Runner/ReplayExport.swift` | Saves finished clips to Photos/Files. | Yes |
| `Podfile` | Shows `pod 'HaishinKit', '1.9.9'` on the extension target. | Take that line only. |

The extension has a memory limit of about 50 MB: no Flutter in it, no big buffers, and hardware encoding only.

## Dart: `reference/destinova/dart/`

| File | What it does |
|---|---|
| `stream_out.dart` | The `StreamOut` engine: sites (Twitch/YouTube/custom RTMP), quality presets, Twitch's 6 Mbit/s 1080p cap, saved keys, replay settings, start/stop, status polling on iPhone. **The best starting point for the app's Dart engine.** Drop `inVoice`, the "Powered by Destinova" badge, Twitch alerts and Destinova imports. |
| `ui/stream_out_view.dart` | Destinova's streaming page. Use it as a guide for the UI, not as code to copy (it depends on Destinova's theme). |
| `stream_overlay.dart` | Draws the overlay layout into a PNG at the stream size. |
| `stream_alerts.dart` | Twitch alerts on the stream. Optional, later. |
| `device_heat.dart` | Reads the device's heat state (iOS ProcessInfo, Android PowerManager) so the app can do less while it's hot. Port it for potato mode. |

## Windows: `reference/destinova/windows/`

Destinova's Windows app **shares** the screen in calls through WebRTC. It doesn't stream to RTMP or record to a file
yet. These are the parts worth reusing:

| File | What it does |
|---|---|
| `libwebrtc/src/wmf_h264_encoder.*`, `wmf_av1_encoder.*`, `wmf_*_factory.*` | Media Foundation **hardware** encoders (NVIDIA/AMD/Intel MFTs) with all the driver quirks already found: async MFT handling, GOP size, low-latency settings, fallbacks. They are written as `webrtc::VideoEncoder`. Take the MFT setup and `ProcessInput`/`ProcessOutput` code and wrap it in a plain encoder class. |
| `libwebrtc/src/wmf_rate_cap.h` | A leaky-bucket hard bitrate cap (confirmed working in Destinova): keeps the encoder from bursting far above its target. |
| `libwebrtc/src/wmf_screen_gop.h`, `wmf_frame_headers.h`, `wmf_video_io.h` | Keyframe spacing for screen content, H.264/AV1 header handling, and D3D11/NV12 input helpers. |
| `libwebrtc/src/screen_fit.h`, `screen_sharpen.h`, `game_cursor_composer.h` | Fitting a window into the output size, a light sharpen, and drawing the cursor into captured games. |
| `libwebrtc/tests/` | Unit tests for those headers. |
| `libwebrtc/apply.py` | How Destinova patches them into WebRTC. Only for background. |
| `loopback_audio/application_loopback_capturer.*`, `loopback_buffer.h`, `loopback_mix.rs` | Capturing **one app's sound** (or all but one) with `ActivateAudioInterfaceAsync` + `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK` (Windows 10 2004+). |
| `runner/capture_guard.h` | Destinova's guard around capture state. |

Destinova's notes on the Windows encoders: never rebuild a working encoder in place; NVIDIA's MFT made about one
keyframe a second unless GOP settings were applied in the right order; the hard bitrate cap is what fixed bursts of
50-90 Mbit/s on picture changes.

## Audio: `reference/destinova/audio/`

`stream_denoise.c/.h` is a small noise-removal wrapper. `stream_rnnoise.c` includes `rnnoise2_all.c` (the 2025 model,
**about 30 MB**, not copied). For potato mode use the classic RNNoise instead: `rnnoise_all.c` + `rnnoise/` (about
0.5 MB), which is included here.
