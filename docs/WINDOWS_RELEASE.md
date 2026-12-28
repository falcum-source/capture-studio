# Capture Studio 0.1.56 for Windows

- Choose **⋯ → Effects** and drag the **Blur** slider from **0%** to **100%**. Start at **3–5%** for a subtle effect. The old **Light** preset was **25%**.
- See the undimmed preview as you drag. Press **Esc** while dragging to cancel, or use **←** and **→** on the selected slider for **1%** adjustments. Each drag is one undo step.
- Low strengths preserve finer detail. Saved scenes keep their blur percentage. Linked sources still share blur across both canvases, and duplicates can have their own settings.

### Also included from 0.1.55

- At source resolution, display preview on supported GPUs skips an extra full-frame copy and updates smaller areas when possible. The preview still targets 60 fps. Stream and recording quality settings stay the same.
- The studio does less work when switching apps, updating multiple audio meters or showing a scene with only static artwork.
- **Performance → Save text report** now separates current activity from past captures. It counts pauses of at least 50 ms and shows how long preview polling and window painting took.

### Also included from 0.1.54

- The editor stays frosted when you switch apps or open Settings. You can still see movement behind the blur. The Windows title bar changes shade to show which window has focus.
- If you already use **Frosted**, keep your current settings. To turn it on, open **Settings → Appearance**, raise **Transparency** above 0% and choose **Frosted → Yes**. On supported Windows 11 systems, turn on **Transparency effects** and turn off energy saver to see the blur.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
