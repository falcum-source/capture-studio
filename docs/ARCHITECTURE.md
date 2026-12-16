# Architecture

| Platform | Language | Folder |
|---|---|---|
| Android | Flutter UI + Kotlin capture service | `app/` |
| iPhone | Swift (SwiftUI) if it's lighter than Flutter there, else the Flutter app; the Broadcast Extension is Swift either way | `ios/` or `app/ios/` |
| Windows | **Rust** (windows-rs), no Flutter | `windows/` |

The UI only does settings, start/stop and status. All capture, encoding, muxing and network work happens in native
code, which sends small status updates to the UI about once a second. Video frames never reach the UI layer.

```
Flutter UI (settings, start/stop, status)
        │  MethodChannel "capturestudio/stream"   (start, stop, mic, saveReplay, scene, status)
        ▼
Native capture engine (per platform)
  capture ─► (overlay on the GPU) ─► HARDWARE encoder ─┬─► RTMP / RTMPS ─► Twitch / YouTube / custom
  sound mix (device + mic [+ RNNoise]) ─► AAC ─────────┼─► full recording (.mp4, written as it goes)
                                                       └─► replay buffer (disk pieces of ~4 s, keyframe-aligned)
```

The key rule from Destinova: **encode once.** The stream, the full recording and the replay buffer all use the same
encoded frames. Saving a clip joins pieces without re-encoding.

## The engine interface (same on every platform)

On Android it's the method channel below; on Windows (Rust) and a Swift iPhone app the same commands and status
fields are plain function calls/events, so behaviour and setting names stay identical.

`start` takes a map: `url` (empty = record only), `where`, `width`, `height`, `fps`, `bitrate`, `audioBitrate`,
`replaySeconds` (0, 15, 30, 60, 120, 180, 300, 600), `fullRecording`, `mic`, `clean` (noise removal), `overlay` (PNG
bytes) + `overlayRect`, `clipBubble` (Android). It answers `started`, `declined`, `busy` or `error: ...`.
Native → Dart: `state` (`off|connecting|live|reconnecting|local`, `bitrate`, `error`) and `replay` (`seconds`,
`buffered`, `full`, `message`, `failed`). iOS can't call into the app while the extension runs, so on iOS Dart reads
`status` every second from the App Group (as Destinova does).

## Android

Port `reference/destinova/android/` (see FROM_DESTINOVA.md): `StreamService` (foreground service, MediaProjection),
`RtmpStream` + `ScreenSource` from **RootEncoder 2.8.2**, `StreamSound` (playback capture + mic), `ReplayRecorder`,
`ClipBubble`, `StreamScene` (overlay only, no webcam WebViews). MediaCodec hardware H.264. HEVC only where the target
accepts it (YouTube) and the device has a hardware encoder.

## iPhone

A **Broadcast Upload Extension** (ReplayKit) does the work, ported from `StreamOut` in
`reference/destinova/ios/Broadcast/SampleHandler.swift` with **HaishinKit 1.9.9**, plus `ReplayBuffer.swift`. The app
writes settings into a shared App Group and opens the system Start Broadcast picker (`RPSystemBroadcastPickerView`),
as `StreamOutBridge` does. The extension has a memory limit of about **50 MB**: VideoToolbox hardware encoding only,
no Flutter, small buffers.

## Windows

A Rust app in `windows/` (crate `windows` for WinRT/Win32/D3D11/Media Foundation/WASAPI), porting Destinova's C++
pieces to Rust (or calling them through FFI where porting is risky):

1. **Capture:** Windows.Graphics.Capture (a monitor or one window) into a D3D11 texture. Use a frame pool of 2 and the
   GPU only (no CPU readback). Fall back to DXGI Desktop Duplication on Windows 10 before 1903.
2. **Scale + colour convert on the GPU:** a D3D11 Video Processor (`ID3D11VideoProcessor`) to NV12 at the output
   size, with the overlay blended in.
3. **Encode:** the Media Foundation hardware H.264 MFT, set up the way `reference/destinova/windows/libwebrtc/src/
   wmf_h264_encoder.cc` does it (D3D11 device manager, async MFT events, GOP/low-latency settings), with
   `wmf_rate_cap.h` as a hard bitrate cap. AV1 (`wmf_av1_encoder.cc`) for recording on cards that have it. If no
   hardware MFT exists, use the Microsoft software H.264 MFT at 720p30 or lower.
4. **Sound:** WASAPI loopback of the whole system or of one app (`loopback_audio/application_loopback_capturer.*`)
   plus the microphone, mixed at 48 kHz, encoded with the Media Foundation AAC encoder.
5. **Outputs:** MP4 through `IMFSinkWriter` (fragmented MP4, so a crash doesn't lose the file) or a small MP4 muxer;
   the replay buffer as keyframe-aligned disk pieces; RTMP through a small FLV muxer and RTMP client (librtmp-style
   handshake; RTMPS with Schannel). Run network sending on its own thread with a bounded queue that drops non-key
   frames when the connection falls behind.

Rust rules: no per-frame heap allocations in the frame path, reuse buffers, bounded channels between the capture,
encode, sound and network threads; release profile `lto = true`, `codegen-units = 1`, `panic = "abort"`. The UI
(plain Win32 or a small immediate-mode UI) redraws only on input or when a status value changes.

## Settings and storage

Stream keys are stored with `flutter_secure_storage`, everything else with `shared_preferences`. Recordings go to
Movies/Capture Studio (Android), Photos or Files (iPhone), and `Videos\Capture Studio` (Windows).
