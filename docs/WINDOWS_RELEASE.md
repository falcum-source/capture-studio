# Capture Studio 0.1.59 for Windows

- Choose **⋯ → Effects** and drag the **Blur** slider from **0%** to **100%**. Start at **3–5%** for a subtle effect. The old **Light** preset was **25%**.
- See the undimmed preview as you drag. Press **Esc** while dragging to cancel, or use **←** and **→** on the selected slider for **1%** adjustments. Each drag is one undo step.
- Low strengths preserve finer detail. Saved scenes keep their blur percentage. Linked sources still share blur across both canvases, and duplicates can have their own settings.

### Also included from 0.1.58

- Choose **Windows → Stream stats** for a compact viewer graph. Drag its title to either side, stack it with Chat, or float and resize it on another monitor. Your layout is saved.
- Pick **All**, **YouTube** or **Twitch**. Hover over the graph for the exact count and local time. See current, average and peak viewers plus estimated revenue from reported paid activity.
- Stats use your existing audience connection. Chat and Stream events can stay closed.

### Also included from 0.1.57

- **Chat** now shows the name and message together in one continuous feed. Long messages wrap, and you can click anywhere on a viewer’s message to moderate it.
- Chat uses your overlay’s name and message colours. Animated names keep their colours in a still pattern. Your on-stream overlay stays unchanged.
- Click the gear in Chat while idle or open **Settings → Appearance**. Adjust **Transparency** and **Frosted** for both docked and floating chat. The message field stays solid.

### Also included from 0.1.56

- **Browser** sources now reopen local HTML files by default after a restart. This works with **Browse**, pasted Windows paths and file URLs.
- If an existing source says **Choose source again**, use **⋯ → Change source** to select the file once more and click **Apply**.
- Turn off **Reopen on startup** to use a file only for this session. Web addresses still require you to turn it on.

### Also included from 0.1.55

- At source resolution, display preview on supported GPUs skips an extra full-frame copy and updates smaller areas when possible. The preview still targets 60 fps. Stream and recording quality settings stay the same.
- The studio does less work when switching apps, updating multiple audio meters or showing a scene with only static artwork.
- **Performance → Save text report** now separates current activity from past captures. It counts pauses of at least 50 ms and shows how long preview polling and window painting took.

### Also included from 0.1.54

- The editor stays frosted when you switch apps or open Settings. You can still see movement behind the blur. The Windows title bar changes shade to show which window has focus.
- If you already use **Frosted**, keep your current settings. To turn it on, open **Settings → Appearance**, raise **Transparency** above 0% and choose **Frosted → Yes**. On supported Windows 11 systems, turn on **Transparency effects** and turn off energy saver to see the blur.

### Also included from 0.1.53

- Open **Settings → Audio → App mixer → Choose apps** to mix up to six apps. Click **Done** to see a fader, mute button and live level meter for each app. Click **Save settings** before starting capture.
- During capture, click **App mixer** in the Audio mixer panel to adjust individual levels. Changes affect the app's assigned tracks for streaming, recording and replay. Windows playback stays unchanged.
- **All apps** controls the combined app level. Your microphone and alerts remain independent. Existing app selections start at 100% and keep their track assignments.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
