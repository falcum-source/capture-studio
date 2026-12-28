# Capture Studio 0.1.46 for Windows

- Choose **Windows → Chat** and **Stream events** to open two columns on the right. Drag titles to either side or onto another monitor. Add separate Twitch and YouTube chats from the same menu.
- Choose **Simulate overlays** to test messages, alerts and events together. You can also practice moderation without signing in or changing your real chat.
- In **Direct setup**, opt in to posting and moderation when connecting Twitch. For YouTube, link the matching channel owner with moderation enabled in **YouTube subs**. Click a viewer’s message to delete it, time them out or ban them. Streamer.bot connections remain read-only.

### Also included from 0.1.45

- **Start streaming** leaves full recording off, including after an upgrade. Start and stop recording separately while live, or start a stream during a recording. **Stop all** ends both.
- **Settings → Multistream** shows wide and vertical destinations together. Turn each channel on or off, click **Edit** to change video settings, or type the bitrate in kbps. The window expands when there’s room.
- Choose **Add output → YouTube** or edit a YouTube destination to select H.264, HEVC or AV1. Run **PC check** to check the selected hardware encoders. Local files and replay use H.264.
- At **1440p60**, try **24 Mbps** for YouTube H.264, **18 Mbps** for HEVC or AV1, and **32 Mbps** for a custom recording. Review available upload capacity before increasing a stream bitrate. Matching H.264 outputs share an encoder. Different settings require another GPU encoding session.
- The 60 fps clock reuses unchanged frames on the GPU. **Performance** shows average encoded FPS per format. Save the text report to distinguish repeated inputs, missed deadlines, bitrate limits and busy hardware.
- **Audio → Outputs** keeps your recording, livestream and Twitch VOD tracks separate when you start or stop an output.
- Replay can keep buffering across recording starts and stops. **Save replay** saves only the buffered clip.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
