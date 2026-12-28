# Capture Studio 0.1.47 for Windows

- Save MP4 recordings and replay clips in **AV1**, **HEVC** or **H.264**. Use **Settings → PC check** to check hardware support. Playback and editing need a compatible decoder.
- To use one video encoder, choose your codec under **Settings → Multistream → Edit** for YouTube. In **Recording → Main file**, select the numbered YouTube output and keep **Main only**. Recording shows which encoder it shares. Set the clip length in **Replay** and save.
- Start and stop recording separately while live. Adding a matching recording keeps the current scene transition running and reuses the encoded video, including any bitrate changes. Disk writes and audio mixing still use resources.
- Under **Recording → Custom**, choose an independent local codec and quality. Different video settings require another encoder when live. Replay always follows the main file.
- **Fix MP4 timeline** can recover complete samples from interrupted AV1 and HEVC recordings.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
