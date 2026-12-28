# Capture Studio 0.1.28 for Windows

- YouTube and Twitch now connect directly before sending the stream key. Twitch uses its current default secure server. Custom outputs keep support for older RTMP servers.
- Reconnects try other addresses for the same server when available. A rejected publish stops that output. Other streams, recording and replay can continue.
- **Upload** shows the combined rate sent to connected destinations. It reads zero when none are connected. **Performance** lists each output and shows the local encoder rate separately.
- If a stream stops, look for the service, output number and reason on the canvas or in **Performance**. The text report keeps stream keys and server responses private.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
