# Capture Studio 0.1.49 for Windows

- Open **Tools → Chat designer** and turn on **Glass** beside **Sample chat**. Each message gets a rounded glass card with a soft highlight in the sender’s colour. Adjust the tint and strength in **Layout**. Glass is off by default.
- In **Motion**, choose **Slide + fade**, **Slide**, **Fade**, **Pop** or **Off** independently for arrivals and exits. Choose the starting and ending edges for slides. Click **Replay animation** to preview a new message.
- Transitions ease in and out as messages arrive, time out or leave a full overlay. Set a timer under **Messages → Hide after**. Moderated messages disappear immediately.

### Also included from 0.1.48

- Save MP4 recordings and replay clips in **AV1**, **HEVC** or **H.264**. Use **Settings → PC check** to check hardware support. Playback and editing need a compatible decoder.
- To use one video encoder, choose your codec under **Settings → Multistream → Edit** for YouTube. In **Recording → Main file**, select the numbered YouTube output and keep **Main only**. Recording shows which encoder it shares. Set the clip length in **Replay** and save.
- Start and stop recording separately while live. Adding a matching recording keeps the current scene transition running and reuses the encoded video, including any bitrate changes. Disk writes and audio mixing still use resources.
- Under **Recording → Custom**, choose an independent local codec and quality. Different video settings require another encoder when live. Replay always follows the main file.
- **Fix MP4 timeline** can recover complete samples from interrupted AV1 and HEVC recordings.

### Also included from 0.1.47

- Choose **Settings → Preview → Wide + 9:16** to see both canvases. In **Sources**, select **Horizontal** or **Vertical** before adding a source. Each canvas has its own layer order, visibility, groups, locks and framing.
- Choose **Vertical → Add source → Use from Horizontal** to share a source. Changes to its input, text or effects apply to both canvases. Existing scenes open with their sources linked.
- Choose **⋯ → Duplicate** to make a separate copy on the selected canvas. Move it into place and choose **⋯ → Effects** to adjust opacity or saturation. Try 0% saturation for black and white. Video and live overlay effects during capture require GPU support.
- Choose **⋯ → Make independent** to stop sharing changes and keep both placements. Removing a linked source only removes it from the selected canvas.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
