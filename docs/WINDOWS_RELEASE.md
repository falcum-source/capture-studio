# Capture Studio 0.1.17 for Windows

Update checks now use the stable release download link so they can work even when GitHub limits API requests. The editor and **Add source** show the running version. The menu bar identifies backup copies.

**Add source** includes Display capture, Window capture, Device capture, Webcam, Browser, Picture, Text, Chat overlay and Alert overlay. You can move and resize sources or hold **Alt** while dragging a handle to crop them. This build also includes the recent mixer, preview, recording, transparency and Settings fixes.

Fixed a display capture issue that could leave both preview canvases black with only the cursor visible after another app requested administrator permission.

Windows keeps the secure desktop private. The picture may pause while the prompt is open. Capture Studio reconnects to the same monitor when you approve or cancel the prompt. This also applies to recording and streaming.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
