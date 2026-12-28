# Potato mode: performance rules

The app must stay usable on a 2 GB RAM Android phone, an iPhone 8 or a 2019 iPad, and a Windows PC with a 4-core CPU
and integrated graphics, **while a game runs at the same time**. Every rule below applies to all builds. On weak
devices the defaults are simply lower.

## Hard rules (never break these)

1. **Hardware encoding only** while streaming (MediaCodec, VideoToolbox, Media Foundation MFTs). A software encoder is
   only a last-resort fallback, capped at 720p30.
2. **Encode once.** The stream, the full recording and the replay buffer share the same encoded frames.
3. **Frames stay on the GPU** from capture to encoder (GL/OES textures, CVPixelBuffer, D3D11 textures). No copies to
   the CPU, no Dart in the frame path.
4. **The replay buffer lives on disk**, never in RAM: keyframe-aligned pieces of about 4 s, the old ones deleted.
   Check free space before starting.
5. **Share live capture inputs on Windows.** The preview stays on by default. Share one reusable GPU snapshot
   per visible input across both canvases, skip busy frames and stop preview copies when disabled or minimized.
   Never open an extra camera, display reader, decoder or encoder for the live preview. On mobile keep the
   static status screen during capture.
6. **Pause editor animation when minimized.** On Windows the visible preview and active mixer meters
   share a 60 Hz timer on every tier, even when another app has focus. Video stays on the GPU. A meter
   change redraws just its bar. The dB label follows the volume slider. Disable the preview to reduce GPU work. Status, Chat and Events
   check for changes at most once per second in the background. Capture uses its own clock.
7. **Bounded queues everywhere.** If the network falls behind, drop non-key frames and lower the bitrate. Never let
   memory grow.
8. **Constant bitrate with a hard cap** (Destinova's `wmf_rate_cap.h` on Windows). Adapt down only on real congestion
   and climb back slowly (Destinova's StreamService: −20% on congestion, +25% every 5 s up to the target).

## Device tiers

Pick the tier at first start from total RAM, CPU cores and the hardware encoder's limits
(`MediaCodecInfo.VideoCapabilities`, `ProcessInfo`/model, the DXGI adapter and MFT list). The user can change it.

| Tier | Typical device | Default stream | Default recording | Replay | Noise removal |
|---|---|---|---|---|---|
| Potato | ≤3 GB RAM, ≤4 cores, iGPU, iPhone 8 / iPad 2019 | 720p30, 2.5 Mbit/s | 720p30, 4 Mbit/s | ≤60 s | Off (RNNoise classic if on) |
| Normal | 4-6 GB, mid GPU | 720p60 or 1080p30, 4.5-6 Mbit/s | 1080p30, 8 Mbit/s | ≤180 s | RNNoise classic |
| Strong | 8 GB+, dedicated GPU | 936p60 at 6 Mbit/s (Windows Twitch), 1080p60 at up to 12 Mbit/s (YouTube) | 1440p60, 16 Mbit/s | ≤600 s | On |

Twitch: 1080p max and 6 Mbit/s max (Destinova's `twitchBitrate`). Keyframes every 2 s for streams, every 4 s or so
for recordings. Audio AAC at 48 kHz: 96 kbit/s on potato, 160 kbit/s otherwise.

## Noise cancelling switches

Three switches, all changeable while live: **Noise cancelling** (mic, classic RNNoise, about 1-2% of one core),
**Strong noise cancelling** (bigger model, hidden on Potato tier, auto-off while hot) and **Clean game sound** (also
filters the device sound, off by default). Run the filter on the audio thread in 10 ms blocks, with no allocation per
block; when a switch is off, skip the filter completely (don't run it and throw the result away).

## Heat and battery

Read the heat state (Android `PowerManager` thermal status, iOS `ProcessInfo.thermalState`; see Destinova's
`device_heat.dart`). At "severe" (Android) or "serious" (iOS): drop to 30 fps and −30% bitrate, and turn off noise
removal until it cools down. Show a small notice. Don't restart the encoder if the platform can change rates while
running.

## Windows specifics

- Capture at the **output** size where possible (WGC window capture at its own size, then one GPU scale).
- Frame pool of 2, `MinUpdateInterval` matched to the target fps, and skip frames when the encoder is busy instead
  of queueing them.
- Lower the process priority to `BELOW_NORMAL` except for the encoder and network threads; never use `HIGH`.
- No topmost overlay window over the game (Destinova found it cost game FPS); use a hotkey and a tray icon instead.
- The Rust window: no transparency or acrylic, redraw only on input or a status change, and nothing while minimised.

## Build size

Android: `--split-per-abi`, R8 with `minifyEnabled` + `shrinkResources`, armeabi-v7a + arm64 only. No webcam
WebViews. Classic RNNoise (0.5 MB), not RNNoise 2025 (30 MB). Windows: release build, no debug CRT, one encoder DLL.

## How to check it

Add a small "Performance" page that shows the app's CPU %, memory, encoder name (hardware or software), dropped
frames, real output bitrate and heat state, and can save it as a text report. Test on the weakest device you have,
with a game running.
