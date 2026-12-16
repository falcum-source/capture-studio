# Capture Studio

A lightweight screen **recording** and **live streaming** app for **Android** (Flutter + Kotlin), **iPhone** (Swift)
and **Windows** (Rust).
It's based on the streaming and recording features of Destinova (falcum-source/voice-app), and it must run well on
low-end hardware ("potato mode").

- Stream to Twitch, YouTube or any RTMP/RTMPS server.
- Record the whole session, or keep a replay buffer and save the last N seconds as a clip.
- The device's own sound plus the microphone, with optional noise removal.
- An image overlay (logo, frame, text) drawn into the video.

## What's in here

| Path | What it is |
|---|---|
| `CHATGPT_PROMPT.md` | The prompt to paste into ChatGPT to build the app from this repo. |
| `docs/ARCHITECTURE.md` | How the app is put together, per platform, and which existing library each part uses. |
| `docs/POTATO_MODE.md` | The performance rules: what keeps it light on weak phones and PCs. |
| `docs/FROM_DESTINOVA.md` | Map of the reference code: what each file does and what to keep or leave out. |
| `reference/destinova/` | Code copied **unchanged** from Destinova that already works in production. Read it, port it, don't build it as-is. |
| `app/`, `windows/`, `ios/` | The apps (to be created). |

## Libraries already proven in Destinova

- **Android:** RootEncoder (`com.github.pedroSG94.RootEncoder:library:2.8.2`, from JitPack): RTMP and MediaCodec
  hardware encoding.
- **iPhone:** HaishinKit `1.9.9` (RTMP) in a ReplayKit Broadcast Upload Extension.
- **Windows:** Destinova's own Media Foundation hardware encoders (H.264 and AV1 on NVIDIA, AMD and Intel, with a
  bitrate cap), Windows.Graphics.Capture, and per-app sound capture through the application loopback API.
- **Noise removal:** RNNoise (C, small, runs on any CPU).
