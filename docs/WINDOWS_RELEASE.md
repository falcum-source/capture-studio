# Capture Studio 0.1.59 for Windows

## Stream stats and chat

- Open **Windows → Stream stats** for a viewer graph with current, average and peak viewers and estimated revenue from reported paid activity. Choose **All**, **YouTube** or **Twitch** and hover over the graph to see the count and local time.
- Dock the panel beside Chat, stack it or move it to another monitor. Capture Studio saves your layout. Stats use your existing audience connection and work with Chat and Stream events closed.
- Chat now shows names and messages together in a continuous feed. Long messages wrap. Click anywhere on a message to moderate it. Names and messages use your overlay colours. Animated names use a still pattern in the editor.
- Click the Chat gear while idle or open **Settings → Appearance** to adjust **Transparency** and **Frosted** for both docked and floating chat. The message field stays solid.

## App mixer

- Open **Settings → Audio → App mixer → Choose apps** to mix up to six apps. Click **Done** to see a fader, mute button and live level meter for each app. Click **Save settings** before starting capture.
- During capture, click **App mixer** in the Audio mixer panel to adjust individual levels on their assigned stream, recording and replay tracks. Windows playback stays unchanged.
- **All apps** controls the combined level. Your microphone and alerts remain independent. Existing app selections start at 100% and keep their track assignments.

## Sources and editor

- Choose **⋯ → Effects** and drag the **Blur** slider from **0%** to **100%**. Try **3–5%** for a subtle effect. The old **Light** preset was **25%**. Saved scenes keep their blur percentage.
- Watch the undimmed preview as you drag. Press **Esc** to cancel a drag or use **←** and **→** for **1%** adjustments. Each drag counts as one undo step.
- Local HTML **Browser** sources reopen by default after a restart. If a source says **Choose source again**, select the file once more under **⋯ → Change source** and click **Apply**. Turn off **Reopen on startup** to use a file for one session. Web addresses still require you to turn it on.
- The editor stays frosted when you switch apps or open Settings. Keep your current appearance settings if you already use **Frosted**.
- At source resolution, display preview on supported GPUs skips an extra full-frame copy and updates smaller areas when possible. The studio also does less work when switching apps, updating multiple meters or showing static artwork. Stream and recording quality settings stay the same.
- **Performance → Save text report** separates current activity from past captures. It counts pauses of at least 50 ms and shows time spent polling the preview and painting windows.

## Install

While idle, open **Settings → Updates → Get latest update** and choose **Install and restart**. If your copy cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
