# Capture Studio 0.1.18 for Windows

Update checks now use the stable release download link so they can work even when GitHub limits API requests. The editor and **Add source** show the running version. The menu bar identifies backup copies.

**Add source** includes Display capture, Window capture, Device capture, Webcam, Browser, Picture, Text, Chat overlay and Alert overlay. You can move and resize sources or hold **Alt** while dragging a handle to crop them. This build also includes the recent mixer, preview, recording, transparency, Settings and display recovery fixes.

**Add source** now keeps the other inputs in your scene. Add a Cam Link or webcam over a display, combine windows and browser pages, or remove the display entirely. Move, crop, resize, reorder and hide each layer independently. Both canvases, recordings, streams and replays use the scene layout.

- Cameras now support native YUY2 and a second startup attempt for drivers that reject accelerated video processing. An unavailable camera leaves the other sources running. Use **⋯ → Retry preview** on the affected row.
- Display and camera choices are saved. A visible webcam can turn on when you reopen its scene. Reconnect windows and browser pages with **⋯ → Change source** after restarting.
- New scenes start empty. Existing scenes keep their display placement.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
