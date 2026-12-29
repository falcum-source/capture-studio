# Capture Studio 0.1.76 for Windows

- After a slowdown, streams can regain picture detail sooner. Capture Studio waits five seconds before raising the bitrate, then checks whether all live uploads using the same encoder are keeping up. When the queues stay clear it can raise the bitrate more often. A single late frame can delay an early increase until the write finishes without restarting the whole wait.
- If an encoder keeps sending more video than a reduced upload budget allows, Capture Studio can ask it to slow down a little more to avoid skipping frames. Your saved bitrate and recording settings stay the same.
- When every upload sharing an encoder is nearly full, the app can skip a frame before encoding it so later pictures stay decodable. This check preserves scheduled keyframes and leaves shared recordings and delayed streams alone.
- Each audio mix has room to ride out a short capture stall, even when all six mixes are active. New streams and changed routes exclude earlier buffered sound. The **Performance** text report now separates audio lost before routing from losses on recording, replay and live outputs.
- The editor and preview can use fewer CPU instructions to prepare colours for Windows, especially on PCs with AVX2. Text, artwork and transparency keep the same appearance.

### Also included from 0.1.75

- On a Strong PC using one encoder, Capture Studio can now use high-quality downscaling for compatible game windows and display captures through Windows Graphics Capture. For best results, keep the full source visible as the bottom layer without cropping, rotation, transparency or blur.
- If video loses a reference frame during a stream, audio can continue while the encoder prepares the next keyframe. This also covers a separate Twitch VOD track. The **Performance** text report shows dropped audio packets for each active stream.
- The editor draws square panel borders with less work at common display scales while preserving their colour and transparency.

### Also included from 0.1.74

- When a live upload slows down and video starts queuing up, Capture Studio can lower the bitrate sooner to keep motion smooth. It raises the bitrate in steps as the connection recovers. Your saved settings stay the same.
- When a stream ends, Capture Studio briefly accepts final replies from the server so Windows can finish sending the last packets.
- The encoder now gets an earlier warning during sustained bursts of high motion. If a hardware driver declines to ease its workload during heat or repeated delays, Capture Studio tries again.
- The editor reuses the shapes of recently drawn letters and draws flat panels with less CPU work. Text, theme colours and transparency keep their appearance.

### Also included from 0.1.73

- **Sources** now shows a scrollbar on the right when the list is longer than the panel. Drag the thumb or click the track to move through the list. This works in the dock and in a separate Sources window.

### Also included from 0.1.72

- Read public TikTok LIVE comments alongside Twitch and YouTube without running TikFinity. While idle, choose **Tools → Chat and events → TikTok**, enter your **@username** and click **Connect and test**. Open **Windows → Chat → All** for combined chat or choose **TikTok** to see only that feed.
- The optional username reader uses an unofficial connection through TikTok and Euler Stream. They receive public channel and connection information. Free usage limits and service changes can affect access. Chat stays private and read-only. You can also choose **Use TikFinity** to read comments from a local TikFinity Desktop connection.
- Using Restream for video? Link TikTok in Restream, then choose **TikTok LIVE → No TikTok key? → Use Custom RTMP** and enter the server URL and key from Restream. Check that your account can publish to TikTok through Restream.
- Stream directly to TikTok LIVE with a server URL and stream key from TikTok. Open **Settings → Multistream**, select **Vertical 9:16** or **Wide 16:9**, then choose **Add output → TikTok LIVE**.
- Click **Open LIVE Center** while idle to sign in on TikTok’s website. Your account needs access to external streaming software. Copy both values into Capture Studio and save. Windows protects the key for that server.
- If you only have a LIVE Studio login, click **No TikTok key?** for connection options. A TikTok login alone cannot start a broadcast from Capture Studio.
- TikTok starts at 720p and 30 fps to keep the workload down. The default video bitrate is 3 Mbps on Normal and Strong PCs or 2.5 Mbps on Potato.

### Also included from 0.1.71

- Scroll over the **Sources** list with the mouse wheel or two fingers on a touchpad. This works on both canvases, including when Sources is in a separate window. Scrolling keeps your selection in place.
- Drag the horizontal handle above **Scenes** through **Controls** up or down to resize the bottom row. Side panels stay in place. Capture Studio remembers the height. **Windows → Reset layout** restores automatic sizing.

### Also included from 0.1.70

- **Stream events** now shows the viewer’s name on more Streamer.bot follows and subscriptions. Anonymous events stay anonymous.
- In **Stream events** and **Chat → Events**, messages appear below the amount or action. You can read a Super Chat, cheer or resubscription message without switching to chat.

### Also included from 0.1.69

- Choose **Virtual camera → Start horizontal** or **Start vertical**, then select **OBS Virtual Camera** in your video app. Install OBS Studio for Windows with its virtual camera driver first. OBS can stay closed.
- The camera sends one layout at a time at 30 fps, even with preview off. Use **Camera on → Stop virtual camera** to keep an active stream or recording running. Choose a microphone in your video app.

### Also included from 0.1.68

- For slides, code or desktop sharing, open **Settings → Multistream → Edit** beside Twitch and choose **Sharp text**. It uses 1080p30 on Normal and Strong PCs, or 720p30 on Potato, at 6 Mbps. Choose **Fast motion** for games. Save settings before starting the next stream.
- YouTube now offers a bitrate for each supported resolution, frame rate and codec. Choose **Use … Mbps** to apply it. Your manual rates, keys, audio tracks and delay stay in place when you update.
- Large keyframes can clear a healthy upload without an unnecessary bitrate cut. Small, sustained encoder overruns get a gentler correction before frames are skipped. Moving a source no longer forces an extra keyframe. The sender combines ready packets without waiting for another frame.
- Compatible hardware can spend more time on motion detail. Strong PCs using one encoder can also filter downscaled desktop captures for clearer edges. Capture backs off this extra work during heat or repeated delays.
- Chat and alerts update independently in preview and on stream. Small changes to a captured desktop can use partial GPU copies. The mixer skips silent tracks and handles multiple sources with less CPU work.
- **Performance → Save text report** now separates the measured video rate, target, upload budget and bitrate requested from each encoder.

### Also included from 0.1.67

- For blocky gameplay, open **Settings → Multistream → Edit** beside Twitch, choose **Fast motion** and click **Save settings**. The next stream uses 936p60 on Strong PCs, 720p60 on Normal and 720p30 on Potato.
- Automatic Twitch settings on Strong PCs now use 936p60 at 6 Mbps. Manual settings stay in place. If Twitch already shares 1080p60 video with a manually matched output, the update keeps them together.
- Short upload stalls can now clear without skipping video or lowering quality. A second Twitch VOD audio track no longer counts against the video backlog. Slow recordings no longer reduce the stream bitrate.

### Also included from 0.1.66

- Pinned taskbar shortcuts and File Explorer now show the Capture Studio logo. If Windows still shows the generic icon after updating, unpin the old shortcut and pin Capture Studio again.

### Also included from 0.1.65

- The **Chat overlay** now shows a white sword on a green square for Twitch moderators and a blue wrench for YouTube moderators. You can see both badges in **Chat designer**.

### Also included from 0.1.64

- A visible **Chat overlay** now reaches separate YouTube video during a Twitch simulcast, even with preview closed. Chat filters still apply. Twitch video, shared outputs and alert sounds keep their existing protections.
- Check **Chat on YouTube · Filtering** or **Chat preview only · Filtering** in the top bar. If Twitch and YouTube share one video, choose a different YouTube bitrate in **Settings → Multistream** before your next stream to send chat only to YouTube.
- When the game and webcam use all available video inputs, Capture Studio can now combine layers in extra GPU passes to include chat. If the driver cannot do that, the stream keeps running and shows a warning in the editor.

### Also included from 0.1.63

- The full menu bar stays visible above the capture timer. Create, duplicate, rename or delete scenes while streaming, recording or buffering replays.
- Open **Settings → Audio** to change microphones, playback devices, apps and track assignments. **Save settings** applies them to the running capture.
- Change replay length without clearing the existing buffer, or turn replay on and off while streaming or recording. Preview, cursor, appearance and shortcut settings are also available.
- Save new video formats, stream destinations, keys and delays for the next start. Open files and connected streams keep their current format and destination.

### Also included from 0.1.62

- **Chat** in the live toolbar opens the private feed. New messages appear on visible chat overlays. Connecting Streamer.bot or a Twitch account no longer hides chat when streaming two YouTube outputs.
- During a Twitch simulcast, **Chat preview only · Filtering** lets you review the sharing setting. Combined overlays stay private unless you allow them.
- Edit either canvas while streaming, recording or buffering replays. Move, resize, crop, reorder, add or change sources. Release the mouse or arrow key to apply adjustments to active outputs. **Ctrl+Z** undoes a change on air.

### Also included from 0.1.61

- Open **Settings → Multistream → Edit** beside any destination. Under **Stream delay (seconds)** choose **Off**, **10**, **30** or **60**, or type **1–600**. Click **Save settings**.
- Set delays independently for Twitch, YouTube and custom RTMP outputs. The destination list shows each saved delay. **Performance** shows a countdown while each output buffers.
- Audio and video are delayed together. Local recording and replay stay current. Existing outputs have delay off by default.
- **End stream** discards unsent footage. To show the whole ending, leave a closing scene up for the longest delay plus a few seconds.

### Also included from 0.1.60

- **Browser** sources now reopen web links by default after you restart Capture Studio. Windows protects the link, custom CSS and page settings for your account.
- If an older version lost a link, choose **⋯ → Change source**, paste the link again and click **Apply** with **Reopen on startup** on.
- Turn off **Reopen on startup** for a temporary source. Editing the address or switching between a web page and a local HTML file keeps your choice.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
