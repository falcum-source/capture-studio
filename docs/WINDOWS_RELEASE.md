# Capture Studio 0.1.33 for Windows

- Connect Twitch and YouTube through **Streamer.bot** on the same PC. You can use chat, events and overlays without entering a Twitch client ID, YouTube watch links or a Google API key in Capture Studio.
- Sign in to your channels in Streamer.bot and start **Servers/Clients → WebSocket Server**. In Capture Studio open **Chat → Accounts**, enter the WebSocket password if needed and choose **Save and test**. Keep Streamer.bot open while streaming.
- Existing direct connections keep working. Choosing Streamer.bot pauses them until you disconnect it. Viewer counts appear when Streamer.bot reports them.
- Choose **Fade** or **Move** at the bottom of **Scenes**. **Cut** keeps instant switching.
- Both transitions start gently, speed up through the middle and slow down as they finish. Each takes 0.4 seconds.
- With **Move**, a fullscreen facecam slides and shrinks into its saved gameplay corner. Use the same camera in both scenes.
- Click a scene or press its shortcut to switch. Your choice applies to preview, recording, replay and streaming.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
