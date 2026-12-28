# Capture Studio 0.1.25 for Windows

- Fixed a startup error that could block recording, replay buffering and streaming even with only a display selected. You can keep your overlays and saved quality settings.
- If one graphics card can open the encoder but cannot prepare the scene, Capture Studio tries the next compatible card before opening any output files or starting a stream.
- **Settings → PC check → Check my PC** now tests video processing with a black frame as well as encoder startup. It keeps your screen private. If capture setup still fails, the message identifies the step, resolution and Windows error code.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
