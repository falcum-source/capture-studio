# Capture Studio 0.1.56 for Windows

- **Chat** now shows the name and message together in one continuous feed. Long messages wrap, and you can click anywhere on a viewer’s message to moderate it.
- Chat uses your overlay’s name and message colours. Animated names keep their colours in a still pattern. Your on-stream overlay stays unchanged.
- Click the gear in Chat while idle or open **Settings → Appearance**. Adjust **Transparency** and **Frosted** for both docked and floating chat. The message field stays solid.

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

### Also included from 0.1.52

- In **Chat designer**, click a value to open its dropdown and pick any option directly. This includes fonts, text styling, layout, message lifetime and platform filtering.
- In **Alert designer**, choose duration and volume from dropdowns for shared defaults or individual events.
- In **Settings → Keybinds → Scene keys & icons**, choose a scene by name. Scroll through longer lists with the wheel or drag the scrollbar.
- The check mark shows the current value. Press **Esc** or click outside the list to cancel.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
