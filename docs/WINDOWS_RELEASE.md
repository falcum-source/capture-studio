# Capture Studio 0.1.21 for Windows

- The editor preview and active audio meters now target **60 fps** on every PC tier. This applies automatically to existing settings, including Auto, 15 and 30 fps.
- Meter changes redraw only the bars and dB readings. A late audio block can hold the previous reading for one frame to prevent flicker. Silence still appears immediately.
- Recording and streaming keep their own frame rates. The number of new frames the preview can show depends on the source and your PC.

This update also includes **Settings → Multistream**, layered video sources, display recovery after administrator prompts, and **Simulate overlays** for trying chat and alerts before going live.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
