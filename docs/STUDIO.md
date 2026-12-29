# Studio editor

The main canvas is always horizontal (16:9). Open **Controls → Settings → Preview** and choose **Wide + 9:16** to put a portrait canvas beside it. Remove it and add it again to recover the previous vertical arrangement.

## Use a layout as a virtual camera on Windows

1. Install [OBS Studio for Windows](https://obsproject.com/download) with its **OBS Virtual Camera** driver. Leave OBS closed or stop its virtual camera.
2. In Capture Studio, prepare the scene you want to share. For portrait, enable **Settings → Preview → Wide + 9:16**, save, and arrange the **Vertical** canvas.
3. In the top menu, choose **Virtual camera → Start horizontal** (1280 × 720) or **Start vertical** (720 × 1280). The menu shows **Camera on** and the active aspect ratio.
4. In your call or video app, select **OBS Virtual Camera** as the camera. Select a microphone separately. Both layouts send video at 30 fps.

The camera follows scene switches, source edits, effects and cursor settings even when Capture Studio is minimized or preview is off. As with a local recording, the feed excludes editor controls and the built-in chat and alert layers. Display capture still shows anything visible on the captured display.

Starting the camera alone leaves recording, streaming and replay off. You can start or stop recording and streaming separately. Choose **Camera on → Stop virtual camera** to end just the camera. **Stop all** also ends the camera.

The driver provides one device. To change layouts, stop the camera, start the other layout, then reselect the device in the receiving app. Some apps force a landscape picture or crop portrait video. If the device is missing, install or repair OBS Studio and restart the receiving app. If the camera is busy, stop the other producer. Avoid using OBS Virtual Camera as an input on the layout you send.

## Editing during capture

The menus stay at the top while you stream, record or buffer replays. The timer and stream status appear just below them.

- Add, duplicate, rename or delete scenes from **Scenes**. Choosing or creating a scene puts it on air. Source edits and mixer faders also affect the current capture. Use **Edit → Undo** to undo a source edit.
- Open **Settings**, make changes and choose **Save settings**. You can switch audio devices and apps, change track assignments, adjust preview and cursor settings, update shortcuts, and change the replay length. Switching devices can briefly interrupt that input. **Cancel** discards your draft.
- In **Settings → Replay**, turn buffering on or off during a stream or recording. Increasing the length keeps the footage already buffered. If replay is the only output, use **Stop replay** in Controls to end it.
- An open file, replay buffer or stream keeps its video format, including resolution, frame rate, bitrate and codec. Stop and start the affected output to use a new format. The main recording and replay share a format. New destinations, stream keys, delay changes and enabling or disabling a Twitch VOD track take effect the next time you start streaming. PC mode changes apply to the next capture.

Wait until capture ends to run the PC or audio tests, connect accounts, import from OBS, repair MP4 files or install updates. Keep Settings off a shared display when entering private information.

## Share or duplicate a source

In **Sources**, choose **Horizontal** or **Vertical** (16:9 or 9:16 in a narrow panel). **Add source** adds a layer to that canvas. You can also click a canvas to select it. When the list is longer than the panel, a scrollbar appears on the right. Drag the thumb, click the track, or scroll with the mouse wheel or two fingers on a touchpad. This also works when Sources is in a separate window.

- To use the same camera, title or overlay in both layouts, select **Vertical → Add source → Use from Horizontal**. Click **Link** beside the source. Changing its input, text or effects on either canvas updates both. A stacked layers icon marks linked sources.
- To give a copy its own look, choose **⋯ → Duplicate** on an unlocked source. The copy starts directly above the original with the same placement and effects. Drag it into position and choose **⋯ → Effects**. Try **0% Saturation** for black and white or **50% Opacity** to see the layers underneath. **Reset** restores both settings to 100% and turns blur off.
- To keep a linked layer in place and edit it separately, choose **⋯ → Make independent**. This keeps the current settings on each canvas and stops future changes from syncing.

Each canvas saves its own position, crop, transform, stacking order, groups, locks and visibility. Hiding or removing a linked source affects only the selected canvas. Scenes saved before version 0.1.47 open with their existing sources linked, including the default display.

A link uses one source slot across both canvases. Duplicating or making a source independent needs a free slot of the same type. Video and live overlay effects during capture depend on GPU support. The audio mixer, chat design and alert design remain shared.

## Blur a source

Choose **⋯ → Effects** on an unlocked source and drag the **Blur** slider. Try **3–5%** for subtle softening. The previous **Light** setting was **25%**. Saved scenes keep their percentage, and linked sources share it across Horizontal and Vertical.

The preview brightens to its normal level while you drag. Press **Esc** during a drag to cancel it. With the slider selected, use **←** and **→** to adjust by **1%** at a time. Choose **Done** when you’re happy with the result. Set **Blur** to **0%** to turn it off without changing opacity or saturation.

For a soft background behind a sharp camera, duplicate the camera on the canvas you want. Choose **Move backward** on the copy, enlarge it to fill the canvas and try **50%** blur. The original stays sharp in front.

Blur affects the whole source. It cannot separate a person from the background or reliably hide sensitive information. During capture, the GPU uses more detail for gentle blur and smaller images for stronger blur. At **0%**, Capture Studio skips blur processing.

## Switch scenes with Fade or Move

In the **Scene Transitions** panel next to **Controls**, choose **Cut**, **Fade** or **Move**, then click a scene or use its shortcut. You can change the choice during capture. Capture Studio remembers it after you close the app.

- **Cut** switches instantly and is the default.
- **Fade** blends the complete pictures.
- **Move** slides, resizes and crops shared sources into place. Sources that appear in only one scene fade in or out.

Both transitions ease in and out over 0.4 seconds. Switch back halfway through to reverse the motion from its current position.

For a fullscreen facecam that shrinks into a corner, add your display and webcam to **Gameplay**. Put the webcam above the display and size it in the corner. Duplicate the scene, name the copy **Facecam**, hide the display and choose **Fit to canvas** on the webcam. Choose **Move**, then switch to **Gameplay** and back. Keep the same camera visible in both scenes. Each canvas uses its own saved positions.

Try a short recording with both transitions. Check the preview and play back the file. The same switches apply to streams and saved replays, even when preview is disabled. If the graphics driver cannot blend the scenes, the affected output uses **Cut**.

## Arrange studio windows

Look for **Windows** beside **Settings** at the top. If the menu is missing, check the version in the upper right. The public 0.1.37 release predates these panels. **Backup copy** means automatic updates are paused for that executable. After installing the new build, open its `capture-studio.exe` and point your shortcut there.

Drag the horizontal handle above the bottom row up to show more scenes and sources, or down for more preview space. All five panels resize together. Side panels keep their height. Press **Esc** during the drag to cancel. **Windows → Reset layout** restores automatic sizing.

Drag the title of **Scenes**, **Sources**, **Audio mixer**, **Scene Transitions** or **Controls** along the bottom row. Release at the highlighted line to place the panel there. Drag outside the row or click the arrow beside **×** to open a separate, resizable window. You can move it to another monitor. Drag it back to the row or click its dock icon to return it. Press **Esc** during a drag to cancel.

Click **×** to close a panel. Open **Windows** at the top and select its name to bring it back. For example, choose **Windows → Scene Transitions** to reopen the effect picker. Closing the picker keeps the selected transition. The **Windows** menu is also available while recording or streaming, including when **Controls** is closed.

The layout is saved between sessions. **Windows → Reset layout** returns all five panels to the bottom row in their original order. Choose **Windows → Stream stats**, **Chat** or **Stream events** to open a side panel.

## Select and group sources

Click a source, then **Shift-click** more sources on the canvas or in **Sources**. Shift-click again to remove a source from the selection. Drag any selected source on the canvas to move the selection, or drag an outer handle to resize it. Hidden and locked sources stay in place.

Click **Group** in the Sources header or press **Ctrl+G**. Matching labels such as **G1** show which sources belong together. Clicking one member selects its group. Groups are saved separately for each canvas. You can still reorder individual rows, hide a source or lock it. Choose **Ungroup** or press **Ctrl+Shift+G** to separate the sources, then click one to edit it individually.

## Undo and redo

In the studio, press **Ctrl+Z** to undo and **Shift+Z** or **Ctrl+Shift+Z** to redo. You can also find these commands in **Edit**. One drag counts as one change, even for a group. You can undo adding, editing, removing, reordering, hiding, locking and grouping sources, as well as moving, resizing, fitting and cropping them.

History follows the active scene and keeps up to 64 changes across scenes until you close the app. A new edit clears redo for that scene. Text fields keep their own shortcuts. Canvas shortcuts also work during capture.

## Choose what appears in front

Drag an unlocked source by its name in **Sources**. Release when the line appears where you want it. The top row is in front. To keep your camera over chat, drop **Chat overlay** between **Cam Link 4K** and **Primary display**. Reordering affects only the current canvas and keeps each source's position and crop.

Hold near the top or bottom of a long list to scroll. Press **Esc** or drop outside the list to cancel. You can also use **⋯ → Move forward** or **Move backward** to move one row at a time.

## Preview controls

The preview starts on. Both canvases keep playing when you switch apps, drag a source, or move or resize a studio window. You can hold a window by its title bar without freezing the picture. Minimizing the studio pauses the preview until you restore it.

During recording, streaming or replay buffering, the top bar keeps showing elapsed time and bitrate even when another app has focus.

Right-click anywhere in the preview and choose **Disable Preview**. The picture stops updating and the controls stay in place. Click the centered **Enable Preview** button or right-click the same area and choose **Enable Preview**. The choice applies to both canvases and is saved across restarts. Recording, streaming and replay continue either way.

## Transform a source

Right-click a source in the preview or in **Sources**, then click **Transform**. The menu applies to the canvas you clicked. From the list, it uses the active canvas. Right-clicking a member of the current selection keeps the other sources selected. Hidden and locked members stay in place.

- **Fit to screen** (**Ctrl+F**) centres a source at its natural proportions. **Stretch to screen** (**Ctrl+S**) fills the entire canvas. Both keep your crop.
- **Centre to screen** (**Ctrl+D**) moves the selection without resizing it. Choose **Centre Vertically** or **Centre Horizontally** to move on just one axis.
- Rotate by 90 degrees in either direction or by 180 degrees. Flip horizontally or vertically. Video and live overlays need GPU support for rotation and mirroring during capture.
- **Reset Transform** (**Ctrl+R**) clears cropping, rotation, flipping and stretching and restores the default layout for that source.
- Select one source for **Edit Transform** (**Ctrl+E**). Enter the visible top-left position and full size in output pixels, and the crop on each edge as a percentage. Choose **Apply**.
- To reuse a placement, select one source and choose **Copy Transform** (**Ctrl+Shift+C**), then select another and choose **Paste Transform** (**Ctrl+Shift+V**). The copied transform stays available until you close the app.

## Move, resize and crop a source

With the preview on, click a layer in **Sources** or on the canvas. The three dots beside a video layer open **Change source**, which changes only that input and keeps its position and crop.

- Press an **arrow key** to move the selection by one output pixel on the active canvas, or **Shift+Arrow** for ten pixels. Hold the key to keep moving. **Ctrl+Z** undoes the whole key hold in one step.
- Drag the source to move it. If another layer covers it, select it in **Sources** and drag the outline between handles.
- Drag an edge or corner handle to resize the source proportionally.
- Hold **Alt** and drag a handle inward to crop that edge. A corner trims both edges. Cropped edges turn orange. Alt-drag outward to restore the hidden area.
- For any video layer, **Fit to canvas** restores the full picture and centres it on the active canvas.

Each scene saves separate wide and vertical layouts. Recordings, replays and streams use the layout for their output. Once streaming, recording or replay buffering has started, you can still select, add, change, hide, reorder or remove sources. Adjust either canvas with the same controls and shortcuts you use before going live. Source editing pauses briefly when starting, switching or finishing outputs.

**Changes go on air.** While you drag a source, crop handle or blur slider, the preview shows your adjustment. Release the mouse or arrow key to apply the change to active outputs. Other edits take effect as soon as you confirm them. Undo and redo also update active outputs. Viewers on a delayed destination see edits after its configured delay. Selection outlines and handles stay in the editor. A monitor capture can still show the studio window itself.

## Windows layout check

1. Under Scenes, choose New scene and enter a name. The three dots offer Rename, Duplicate and Delete.
2. Use **Add source → Display capture**, then add **Webcam → Cam Link 4K** or another camera. Check that the display stays visible and both rows appear. Add text over the camera, then drag the text row below the camera in **Sources**. The camera should cover the overlapping text. The lock prevents movement. The eye hides that layer in the preview, recording, replay and stream, including during capture.
3. Add the vertical canvas. Choose **Vertical → Add source → Use from Horizontal**, link the title and move it. The horizontal version should stay where you left it. Reopen the app and check both positions.
4. Use the speaker or microphone icon to mute an input. Drag a slider to set its volume. Open Settings for the destination, quality tier, sound filters and replay duration.
5. Duplicate the title on Vertical and lower the copy’s opacity. Check that the horizontal list still has one title. Start a short recording. Disable the preview from its right-click menu and turn it back on with the button. Repeat using the menu to enable it. Check the saved video for continuous motion. Restore minimized windows and choose **Refresh** to rescan. Browse six choices at a time with Previous, Next, Page Up or Page Down. If a window closes before selection, the original source stays selected. Protected content can appear black.
6. Pictures are linked by path. Keep the original file in place. The editor accepts up to 48 scenes with up to 8 video layers and 8 overlays per scene. The number of simultaneous inputs your GPU can blend may be lower. Each PNG must fit within 8 MB and 4 megapixels, with at most 32 MB of decoded images per scene.

## Video sources

**Sources → Add source** adds an independent layer to the current scene. The first video fits the canvas. Additional videos start smaller so you can see both inputs. Move, resize, crop, reorder, hide or remove any layer. You can remove the display, use only a webcam, or leave the scene empty.

On first launch and when upgrading an older scene, the primary display appears as an ordinary layer. New scenes start empty. Duplicate a scene to keep its inputs and change its arrangement independently. The app remembers display and camera choices. After restarting, use **⋯ → Change source** to reconnect a window or a browser you chose not to reopen automatically. Hide or reconnect any missing inputs before starting capture.

- **Device capture** and **Webcam** can both list the same camera or capture card. Choosing the same device twice shares one reader. A visible camera can turn on when you open its scene. Hide it or turn off preview to release it while idle. Choose audio separately in the mixer.
- If a camera fails, the other layers keep running. Check **Windows Settings → Privacy & security → Camera → Let desktop apps access your camera**, close other apps using it and choose **⋯ → Retry preview** on the red row. If it still fails, report the error code shown there. After reconnecting a device, choose **Change source → Refresh**.
- **Browser** shows a live web page or local HTML overlay through Microsoft Edge WebView2 Runtime. Use **Window capture** for an existing tab with its browser controls.
- Before going live, make a short recording. Check that the selected video moves, your overlays are visible, and the intended audio is present. Changing a video source leaves your audio selection in place. Use **Settings → Audio** to change it.

### Browser sources on Windows

1. Choose **Sources → Add source → Browser**. Paste an HTTP or HTTPS address, or a file URL such as `file:///C:/Overlays/Starting%20Soon.html`. **Local file** can stay unchecked for a file URL. You can also paste a full Windows path or use **Browse** to choose a local `.html` or `.htm` file. Keep its images, stylesheets and scripts in their original folders.
2. Enter the page’s **Width** and **Height** in pixels (1–4096 each, initially 800 × 600). Use the size recommended by the overlay creator. Leave **FPS** blank to follow the preview or output, or enter 1–60 to cap how often Capture Studio captures this page. Resizing the layer on the canvas scales the picture without changing the page layout.
3. **Custom CSS** starts with a transparent body, no margin and hidden overflow. Clear the box to keep the page’s own styling. A page can still draw an opaque background. Choose **Add browser**, then place the layer above the video that should show through it.
4. Use **⋯ → Change source** to edit the page or **⋯ → Refresh browser** to reload it. **Refresh when shown** restarts an overlay when it becomes visible again, including after switching scenes. **Pause when hidden** mutes the page and asks WebView2 to suspend it. **Mute page audio** keeps it silent even when visible.

**Reopen on startup** is on by default for web links and local HTML files. Windows protects the saved address, CSS and options for your Windows account. Turn the switch off to use a source only for this session. WebView2 maintains its own browsing data.

If an older version didn’t save a link or a local file moved, choose **⋯ → Change source**. Paste the link or select the file again, leave **Reopen on startup** on and click **Apply**.

Use files on a local drive. Network shares, URLs with embedded usernames or passwords, pop-ups, downloads, camera and microphone requests are blocked. A web page cannot switch the source to a local file. If an overlay needs a web server for modules or data requests, use the HTTP address supplied by its server. OBS plugins and the OBS scripting API are separate from web overlays.

## Settings in Controls

Drag the top bar of **Settings** to move the window beside the editor or onto another monitor. Canvas layout and appearance changes appear in the editor as you make them. **Save settings** keeps your changes. **Cancel**, Escape or the close button discards the draft. Finish editing before using other studio controls, OBS import or Updates. The folder button in Controls opens your recordings.

- **Preview** and the audio meters target **60 fps** on every PC tier. This also applies if you previously chose Auto, 15 or 30 fps. Recording and streaming keep their own frame rates. Choose Source, 1080p, 720p or 540p for the preview. Scaling preserves proportions, never enlarges and falls back to native size if the GPU rejects scaling. Actual frame delivery depends on the source, Windows and the GPU.
- **Appearance** starts square. The main, Settings, Chat and Events windows and panels keep square corners. Round button corners is optional. Choose one of six accent colours and Inter, Semibold or Segoe UI. Drag a slider or tab to it and press the arrow keys. Save to apply text sizing from 80–140%, limited by available space.
- **Transparency** sets how much shows through the editor workspace and panels, from 0% (solid) to 100% (clear background). **Dark tint** darkens the editor surfaces. Settings keeps an opaque background so the controls stay readable. At 100% transparency the panel colour disappears. Keep the dialog open to compare the changes around it, then Save or Cancel.
- Set **Frosted** to **Yes** and **Transparency** above 0% to blur the windows behind the editor. The blur stays live when you open Settings or switch apps. The Windows title bar still shows which window has focus. Choose **No** for clear transparency. The Chat, Twitch chat and YouTube chat panels follow these settings even when floating. Text, controls, the preview image and the separate Stream events window keep their own opacity. Visible editor windows can appear in monitor recordings.
- Frosting requires a supported Windows 11 build (typically 22H2 or later) with **Transparency effects** on. If blur is unavailable, high contrast is on or Windows is saving power, the editor uses a solid background.
- **Recording** selects the local file and replay profile. Use Custom to choose canvas, resolution, frame rate and bitrate separately from the stream. **Multistream** manages destinations for the current scene. **PC check** sets the device tier for the whole studio. Start recording, streaming and buffering from Controls.
- In **Audio**, select inputs under **Sound** and **Microphone**. Adjust individual programs in **App mixer**, combine sources in **Tracks**, then select a track for each destination in **Outputs**. The mixer gears open the matching input settings.

## Audio mixer

### Play music live and keep it out of Twitch VODs

1. Add your Twitch destination in **Settings → Multistream**. Open your game and music player in separate apps. Two browser tabs in one app share the same audio.
2. Open **Settings → Audio → Sound**. Turn on **Capture sound**, choose **Apps**, check the game and music player, then click **Done**. You can also add a voice chat app. Enable the microphone on the **Microphone** tab if you want commentary.
3. In **Tracks**, use these checkboxes for a two-track setup.

   | Source | Track 1 | Track 2 |
   |---|---|---|
   | Game, microphone and any voice chat you want saved | On | On |
   | Music player | On | Off |
   | Alert sounds | On | Your choice |

4. In **Outputs**, set **Twitch · Live** to **1** and **Twitch VOD** to **2**. Choose **2** for **Recording & replay** if you also want local files without music. Pick a track separately for each other destination. Click **Save settings**.
5. Check the mixes by making short local recordings with **Recording & replay** set to each track in turn. Use headphones to keep music from reaching the microphone. Check a short Twitch broadcast and its saved video before relying on the split.

**Twitch VOD → Off** uses the live mix for the archive. To exchange the live and VOD numbers, turn VOD off first. Twitch must have past broadcasts enabled to save a VOD. You still need permission to play the music live.

### Choose inputs and tracks

Each of the six tracks is a stereo mix. Sources can feed any number of tracks, including none. A track without sources is silent. Existing setups and newly added apps start on track 1. Streams that share video quality can use different tracks. Each distinct track in use gets one audio encoder. A separate Twitch VOD track adds one audio stream to the upload estimate.

**Sound → Apps** captures up to six programs independently of video layers. Open the apps first. Click **Refresh** if one is missing. The picker includes windows and programs with playback sessions. Capture Studio saves the program paths and looks them up when capture starts. An unavailable app stays silent. If an app is missing during capture, reopen it and select it again in **Settings → Audio → Sound**. An empty list captures no app or desktop sound.

Windows app capture needs build 20348 or later. Each app includes its child processes, with up to four independent process trees per app. If a selected launcher contains another selected app, Capture Studio skips the overlapping launcher to avoid duplicating audio. Choose the game itself. Changing scenes leaves the audio selection in place. Use **Settings → Audio** to change apps, devices or tracks during capture.

### Mixer and device controls

Open **Settings → Audio → App mixer → Choose apps**. Select up to six programs and click **Done**. Enable **All apps** with its speaker button. Drag each app's slider and watch its meter, then click **Save settings**. Muting an app keeps its gain and track assignments. The controls change only Capture Studio's outgoing audio. Windows playback, microphone monitoring and alert levels are independent.

While streaming or recording, click **App mixer** in the Audio mixer panel. Adjustments take effect immediately on every track assigned to that app. For example, set music to 25% on track 1 and leave it off track 2, then send track 1 to the stream and track 2 to the recording. The **All apps** level multiplies each app's level. Two 50% faders give 25% amplitude.

The percentage and dB number both show the volume slider setting. At 100% the gain is 0 dB, at 50% it’s −6.0 dB, and at 0% it’s −∞ dB. Muting an input keeps its slider setting. In Apps mode the speaker controls all chosen apps together and its meter shows the highest input peak.

Play audio or speak into an enabled microphone to see the bars move. They show live peaks after filtering and gain. Silence clears the bars. The mixer keeps updating when you switch to another app, even with the video preview off.

Before capture, the studio opens only enabled inputs for metering. Windows may show its microphone indicator. Muting the mic, leaving the studio page or minimizing the window releases the idle mic. Metering alone never saves audio, plays it back or starts a broadcast.

1. Open a device list to refresh it. Choose **Windows default** to follow the default at input start, or choose a named device to keep that selection. Active virtual devices such as Elgato Wave Link appear in their Windows input or playback list. Use Next for additional devices. A missing pinned device needs reconnecting or replacing. These choices leave Windows defaults alone.
2. Under **Sound**, **Selected app** follows the first visible window or browser at capture start. It checks Horizontal first, then Vertical if enabled. **Desktop** includes every program and notification on the chosen playback device. **Apps** replaces desktop capture to keep sources separate. Leave **Device audio noise suppression** off for music or game audio.
3. Enable **Capture microphone** and choose an input. Suppression can be Off or Standard (built in). Strong requires Normal or Strong PC mode and downloads a 30 MB model once. Standard runs while it downloads. **Listen through** sends the processed mic to headphones during capture. It starts off. Keep the volume low and use a separate output from desktop capture. Monitoring is blocked if the two resolve to the same output.
4. In Audio settings, choose **Test levels** to check the enabled sound inputs or microphone for ten seconds before saving changes. This records no file, plays no mic audio and starts no broadcast. Closing the page, changing settings or leaving the app stops the test. Save settings to keep your choices. During capture, use the speaker or mic to mute and the slider to adjust gain. To switch devices, open **Settings → Audio**, pick a device and choose **Save settings**.

## Preview performance

**Performance → Save text report** shows whether capture is running now. Check **Capture now** first. A replay buffer started on its own still encodes video. With capture off, earlier encoder drops, replay seconds and output connections appear under **Last capture**. CPU and memory describe the running app.

To compare preview smoothness, play moving content for 30 seconds with the studio focused and another 30 seconds with a different app focused. Keep both windows visible. Use the same scene and preview resolution for each test.

- **Polling rate** should be close to 60 Hz. The frame rate counts changed pictures and can be lower for still content. Recording and streaming have a separate clock.
- **Missed** counts skipped deadlines. One long pause can miss several. **Max** is the longest gap between polls. The report also counts gaps of 50 ms or longer and shows the time spent in each focus state.
- **Preview polls** and **Window paints** show how often each took longer than the 16.67 ms frame budget. The cursor figure is the mean time from polling through submission for changed cursor visuals. These timings exclude display scanout and system input delay.

If a game stutters while the studio is open, right-click the canvas and choose **Disable Preview** for a comparison. This leaves your output settings intact. **Enable Preview** restores the picture. Minimizing the studio also releases idle preview inputs.

Menus appear above the live picture on both canvases. To check for pauses, play a video in a captured window. Drag the studio, Settings, Chat or Events by its title bar, hold still for a few seconds, then release. The picture should keep moving throughout.

**Cancel** keeps your current preview. Saving a different preview resolution or cursor setting can briefly reopen the source. During capture, each canvas shows its own visible sources. Linked layers use the same input frames. If the preview fails, the studio tries again three times. If it stays unavailable, restore the selected window and choose **Retry preview**.

Windows can switch to a protected desktop for an administrator prompt. Display capture may freeze or go black while the prompt is open. After you approve or cancel it, Capture Studio reconnects to the same monitor. To check recovery, move a window across the display and watch both canvases. You can also make a short test recording and check that motion resumes after the prompt.

By default, screenshots and screen recordings include Capture Studio. A preview of the same monitor may show the window repeated inside itself. To keep it out of captures, open **Settings → Preview → Hide studio on primary display** and save. Windows applies this to the entire studio window while most of it is on the primary monitor. Move it to another monitor to show it again. The option depends on Windows and the capture program. Verify it with a screenshot before opening private information.

Use **Settings → Preview → Show cursor in preview and capture**. In window mode the separate cursor follows the pointer over the chosen window, including when its content is still. Move off that window and it should disappear. The choice lasts across restarts and applies to the preview and the movie. Windows may include a pointer in the screen image itself. The switch can only hide a separate pointer on supported systems. A game’s own crosshair stays visible. Older inverting pointers use a high-contrast approximation. If your graphics card runs out of layers, Capture Studio prioritizes the screen and scene above a separate cursor.

Full displays use Windows Desktop Duplication on compatible graphics adapters. A window, rotated screen or monitor driven by a different GPU may use Windows Graphics Capture. If Windows offers borderless capture, choose Allow to remove the system outline. Windows can still require it depending on version, permission, package support or other capture apps.

The UI renders on demand. Inter is distributed under [the SIL Open Font License](../windows/assets/OFL.txt). The two font files are static weights 450 and 630 generated from the Google Fonts Inter variable font at optical size 14.

For a headless layout check, run `cargo run --example preview -- OUTPUT_DIRECTORY` inside windows/ with an existing directory. Run `cargo test --locked` for scene placement, persistence, limits and settings checks.

## Stream and record independently

**Start streaming** connects the enabled destinations. It leaves full recording off, even if an older version saved a preference to record every stream. **Start recording** saves local MP4 files and never starts a broadcast. Start either one first, then use the other button in **Controls** whenever you want both.

- **Stop recording** finishes the current file set and keeps streaming. Start recording again for a new set of files. A recording starts on the next keyframe.
- **End stream** disconnects every destination and keeps an active recording running. **Stop all** ends both.
- If replay is enabled, the main profile keeps a rolling buffer across these changes. Only **Save replay** creates a clip. To keep buffering after the last stream and recording end, use **Start replay** first. Otherwise, buffering ends with the last output.

### Stream to TikTok LIVE without LIVE Studio

For a direct connection you need a **server URL** and **stream key** from [TikTok LIVE Center](https://livecenter.tiktok.com/). TikTok decides which accounts can use external streaming software. If you only see an option to use LIVE Studio, signing in alone cannot enable direct streaming from Capture Studio.

1. Open **Settings → Multistream**. Choose **Vertical 9:16** for a phone layout or **Wide 16:9** for landscape. Click **Add output → TikTok LIVE**.
2. While idle, click **Open LIVE Center**. Sign in on TikTok’s website in your browser and look for the streaming software option. Keep the page off any display you share.
3. Copy the server URL with its app path into **Server URL without key**. Paste the entire key, including any text after a question mark, into **Stream key**. Use RTMPS when TikTok offers it. Plain RTMP sends the key and stream unencrypted.
4. Click **Save settings**. Check your framing and audio track, then click **Start streaming** when ready. Check the preview and complete any remaining steps in LIVE Center. Use **End stream** in Capture Studio and confirm the broadcast has ended on TikTok.

**No TikTok key?** Click that button on the TikTok output while idle. LIVE Studio access and permission to broadcast from another app are separate. If an app such as Streamlabs Desktop offers TikTok sign-in for your account, you can broadcast from that app. Check eligibility before paying for a subscription.

**Using Restream for video?** Connect your TikTok account in [Restream](https://restream.io/) and check that Restream can publish to it. Open Restream’s encoder setup and copy the RTMP server URL and key. In Capture Studio choose **TikTok LIVE → No TikTok key? → Use Custom RTMP** for the lightweight preset, or add **Custom RTMP** directly. Paste the Restream URL and key into separate fields and save. Check the enabled channels in Restream so each destination receives the stream only once. Restream and TikTok control eligibility and plan requirements.

Windows Credential Manager keeps each key tied to its output and server. If TikTok changes the server or expires the key, open **Multistream → Edit**, check both fields and paste the current key. For chat in Capture Studio, [connect your TikTok username](#tiktok-live-chat). Manage TikTok viewer stats in LIVE Center.

For a lighter workload, **Use defaults** selects H.264 at 720p and 30 fps with AAC audio. Vertical video is 720 × 1280. Video uses 3 Mbps on Normal and Strong PCs, or 2.5 Mbps on Potato. If the stream stutters, check **Performance**. Try a lower bitrate if the dropped frame count rises, or disable preview if the GPU is busy. A separate wide stream needs a second encoder.

### Choose Twitch quality for games or text

If games look blocky during quick turns, open **Settings → Multistream → Edit** beside Twitch, choose **Fast motion** and click **Save settings**. The change takes effect the next time you start the stream. Your canvas, audio tracks, key and delay stay the same.

| PC tier | Fast motion | Video bitrate |
|---|---|---|
| Strong | 1664 × 936 at 60 fps | 6 Mbps |
| Normal | 1280 × 720 at 60 fps | 6 Mbps |
| Potato | 1280 × 720 at 30 fps | 4 Mbps |

For slides, coding or desktop sharing, choose **Sharp text**. It spends 6 Mbps on 30 frames per second, at 1080p on Normal and Strong PCs or 720p on Potato. Check that your upload can handle the extra bitrate before switching from a lower preset.

Strong PCs also use 936p60 on automatic Twitch settings. It gives the encoder about a third more bits per pixel than 1080p60 at the same upload rate. Existing manual settings stay in place. On upgrade, Twitch also keeps 1080p60 if a manually matched stream or custom recording shares its encoder.

Check the combined upload estimate in **Multistream**. Leave room for audio, other destinations and network overhead. If the Twitch dropped frame count keeps rising in **Performance**, try **720p**, **30 fps** and **3,000 kbps**. If the encoder is busy, disable preview or reduce the number of different video formats. A recording that follows Twitch uses the same video settings.

### Choose a YouTube bitrate

Open **Settings → Multistream → Edit** beside YouTube. Choose the resolution, frame rate and hardware codec. Click **Use … Mbps** to apply the suggested rate or enter a custom rate. **Suggested** beside the bitrate field means the values already match. Click **Save settings** before starting the next stream.

| Resolution | H.264 at 30 / 60 fps | HEVC or AV1 at 30 / 60 fps |
|---|---:|---:|
| 720p | 4 / 6 Mbps | 3 / 5 Mbps |
| 936p | 8 / 10 Mbps | 6 / 8 Mbps |
| 1080p | 10 / 12 Mbps | 8 / 10 Mbps |
| 1440p | 15 / 24 Mbps | 12 / 18 Mbps |

These are video rates for one destination. Leave upload capacity for audio and other streams. **Use defaults** returns to the automatic PC tier settings. A custom RTMP server keeps its own bitrate.

### 1440p at 60 fps

In **Settings → Multistream**, click **Edit** beside YouTube or choose **Add output → YouTube**. Set the canvas, **1440p** and **60 fps**. Choose the hardware codec before using the suggested bitrate button. Existing manual rates stay in place until you change them.

| Output | Suggested video bitrate | When to use it |
| --- | ---: | --- |
| YouTube H.264 | 24 Mbps | Widest hardware support. A matching local recording can use the same video packets. |
| YouTube HEVC or AV1 | 18 Mbps | Requires a compatible hardware encoder and driver. These streams use Enhanced RTMPS. |
| Recording → Custom, H.264 | 32 Mbps | Higher local quality for fast motion. Allow about 242 MB per minute including audio. |

Use **Settings → PC check** before going live. If the driver rejects the chosen codec, try H.264. Twitch, TikTok LIVE and custom RTMP outputs use H.264. Add up the bitrate of every destination and allow room for audio and network overhead. A higher bitrate cannot restore detail missing from the source.

### Share one encoder with YouTube, recording and replay

1. In **Settings → Multistream**, edit the YouTube output and select **AV1**, **HEVC** or **H.264**.
2. Open **Recording → Main file**. Choose the numbered YouTube output, for example **1 · YouTube**, and keep **Main only**. Look for **Main file shares an encoder with Output 1**.
3. In **Replay**, choose a buffer length if you want clips. Choose **Save settings**. Streaming and recording still start and stop independently. You can start recording or buffering first without going live.

Recording and replay use the main file’s codec, canvas, resolution, frame rate and bitrate. When those settings match, all three outputs use the same encoded video packets. A drop in stream bitrate also affects the shared recording. Writing files and running separate audio mixes still use resources. Check that your player or editor can open the selected codec before a long session.

Choose **Custom** for independent recording and replay settings, including AV1 or HEVC with no streams configured. A different video format needs another hardware encoding session when live. Opening another session can briefly interrupt frame delivery. If the GPU cannot open the new format, the existing capture continues.

## Windows outputs and PC check

- Arrange the current scene in the editor. Use **Sources** to add or change a display, window, camera or overlay. Each stream includes the visible layers on its canvas and the track selected in **Audio → Outputs**. Switching scenes updates both canvases.
- **Settings → Multistream** lists up to three destinations together. Each row shows the service, resolution, frame rate, codec, bitrate, audio track and canvas. The summary estimates upload speed and how many encoders streaming and replay need. Select **Wide 16:9** or **Vertical 9:16** beside **Add output** to choose the next destination’s canvas. The initial choice follows the editor. Enabling a vertical output adds the portrait canvas to the editor. Each canvas keeps its own framing.
- Click a row or **Edit** to change its settings. Type the video bitrate in kbps or use the minus and plus buttons to change it by 1,000 kbps. Click **Outputs** to return to the list. Turn an output off to skip it without losing the setup. Use the trash icon and confirm **Remove** to free a slot. **Save settings** applies your changes and **Cancel** discards them. The studio remembers displays. Reconnect game windows after a restart.
- Choose the canvas, resolution, frame rate and bitrate separately. With no destinations configured, **Try three-output example** fills in editable sample settings. **Recording** can follow a stream or have its own settings. Replay uses that recording profile. Removing portrait switches destinations to wide and preserves source placements.
- Open **Settings → PC check** to change **Device tier** for the whole studio. Choose **Potato**, **Normal** or **Strong**, then **Save settings**. You can also run **Check my PC** for a recommendation.
- **Check my PC** reads physical CPU cores, memory, graphics adapter and video memory. It tests the configured stream and recording profiles together on Media Foundation hardware encoders, then tries suggested settings. Streaming alone can need fewer encoders. It also processes a black test frame on the GPU for each format. It never captures your screen, sends video or creates a file.
- **Use suggested settings** changes the draft. Review individual outputs, then choose **Save settings**. Cancel discards the draft. The first launch chooses a tier automatically. A later check never changes saved settings on its own.
- When you start a recording, replay buffer or stream, the studio tries the next compatible graphics card if the first one cannot prepare all the selected formats.
- The check tests GPU and encoder setup. It cannot predict game performance, temperature or available upload speed. The upload estimate includes audio for each destination. Allow extra capacity for network overhead. A missing encoder needs a compatible graphics driver and Windows media features.
- The studio shares an encoder across identical profiles. Each distinct combination requires another hardware encoder. Potato mode allows one. If the driver rejects multiple sessions, the check tries to share quality between outputs with matching orientations. It keeps all the destinations and canvas choices.

## Save more than one recording

In **Settings → Recording**, choose a stream profile for the main file or use **Custom**. Choose what to save, then select **Save settings**.

| Save option | MP4 files |
| --- | --- |
| Main only | One file, the default for new and existing setups. |
| Wide + vertical | One 16:9 and one 9:16 file. The second uses the first configured stream on the other canvas if available. Otherwise it uses the main quality with the dimensions swapped. |
| Each format | The main file plus one file per additional distinct stream format, up to four files with three streams and a custom main file. Matching outputs share a file. Different codecs count as separate formats. |

Each file uses the same scene and the **Audio → Outputs → Recording & replay** track. Replay always uses the main profile. The recording shortcut starts and stops the entire file set independently of streaming. Removing the vertical canvas changes **Wide + vertical** back to **Main only**.

To reduce GPU work, open **Settings → Multistream**. If outputs with the same codec and canvas use different quality settings, **Share encoders · match lowest** selects the lowest resolution, frame rate and bitrate in that group. Wide and vertical remain separate. Check the encoder count and upload estimate in Multistream, then review the number of files in Recording before saving. Cancel discards the changes. Each format needs a hardware encoder. Use **Settings → PC check** before a live session. Potato mode allows one format.

The size estimate covers the full MP4 files. Allow extra room for replay, file indexes and long sessions. With several files, the filename includes the file number, dimensions, frame rate, bitrate and codec. File 1 is the main recording. All files start and stop together. If one writer fails, check the recording folder for the files that finished.

## Shortcuts and scene icons

In **Settings → Keybinds** click an assignment and press the new keys. Escape stops listening. The × clears a shortcut. Save settings to register changes. The global switch releases all shortcuts without forgetting them. Choose **Scene keys & icons** and open the scene dropdown to edit any scene without switching the live canvas. Scroll the list with the wheel or drag its scrollbar. A scene's three-dot menu also offers **Shortcut & icon**. Duplicating copies the icon and leaves the new shortcut empty.

| Default keys | Action |
| --- | --- |
| Ctrl + Shift + F6 | Previous scene |
| Ctrl + Shift + F7 | Next scene |
| Ctrl + Shift + F8 | Save replay when buffering |
| Ctrl + Shift + F9 | Mute or unmute microphone |

Direct scene selection, device mute, recording and show studio are unassigned initially. Function keys except F12 can stand alone. For letters, numbers, arrows and other navigation keys add Ctrl or Alt. Windows can reserve combinations. If registration fails, pick another combination. The app uses the Windows global shortcut API with repeat disabled. It installs no keyboard hook.

## Record and save replays on Windows

1. On a PC with Windows 10 version 1903 or later and a hardware encoder for the selected codec, click the three dots beside the display under **Sources**. Check **Audio → Sound** before recording. For window audio isolation, select **Selected app**. Windows app audio needs build 20348 or later. If selected-app audio is unavailable, the app leaves that track silent and tells you.
2. Open **Settings → Replay**, set 15 seconds and save. Add text to one of two scenes. Start recording. Check the timer and bitrate in the top bar. Move the text, release the mouse, wait a moment, then undo. Check both edits in the saved file. Click the microphone or speaker to mute, or open **Audio** to change cleaning while recording. A strong filter downloads once on supported tiers and keeps using the classic filter while it downloads.
3. Switch scenes with Ctrl + Shift + F7. After 20 seconds use **Save replay** or Ctrl + Shift + F8. You can also right-click the Capture Studio tray icon. Left-click shows the studio. Stop and open the folder icon. Play both MP4s in Videos → Capture Studio. Look for your text, a clean scene switch, the expected audio and a replay that starts on a complete frame. It may include up to one extra segment, normally 4 seconds.
4. **Start recording** saves the selected set of full local files. **Start replay** only buffers unless you save a clip. Neither starts a stream. The recording shortcut starts and stops a full local recording and leaves an active stream alone.
5. The app checks available space first. It writes recoverable pieces while recording, finishes the MP4 timeline at stop, and removes temporary replay pieces when their last handle closes. Saving a clip copies encoded samples without encoding them again. If Windows reports a thermal zone at 85 °C, the app caps the session at 30 fps, lowers the target rate by 30% and pauses filters until the reading falls to 75 °C. Many Windows PCs expose no usable temperature counter.

For a reproducible file check with FFmpeg and ffprobe installed, run `cargo test --locked --test record -- --include-ignored --nocapture` from the Windows source folder. The test generates a synthetic video and tone on the test machine, then decodes and checks a full file and two overlapping clips. It also checks three local RTMP receivers, two simultaneous MP4 recordings and a replay. This test never reads the desktop or microphone.

For AV1 and HEVC, run `cargo test --locked --test local_codecs -- --ignored` with FFprobe and a recent FFmpeg build that includes libaom-av1 and libx265. This checks encoded packets, decoded frames, audio and seeking in full recordings, replays and repaired files.

On Windows with Media Foundation installed, run `cargo test --locked --test player -- --ignored --nocapture`. This asks the Windows MP4 reader to report the length of an eight-second recording, replay and repaired copy. It seeks to the middle, near the end and back to the beginning, checking that the playback clock advances after each jump. It uses a generated black frame and silence. No screen access, account or FFmpeg installation is needed.

If replay fails while a full recording is active, the studio keeps writing the full file when possible. A failure of the recording drive itself can affect both outputs. A stopped stream, failed replay or silent audio encoder has a separate warning. Wait for the save confirmation before closing the studio. The text performance report includes refused runtime bitrate requests. A refusal leaves the frame budget active while the app retries at increasing intervals.

## Fix a recording with a stuck progress bar

New Windows recordings and replays get a duration and seek index as they finish. Stop capture and wait for the save message before opening the MP4. Play it in Media Player and drag the progress bar halfway through and near the end. Audio and video should resume together.

For a file made with an earlier Capture Studio build, open **Settings → Replay → Fix MP4 timeline**. Pick the original MP4 and wait for **Saved Repaired-…**. Open the new file beside the original. It needs room for a second copy, keeps the encoded video and audio unchanged, and leaves the original alone. The button shows the percentage copied. To stop, choose **Cancel repair**. Closing the studio cancels an unfinished copy. If the last sample was cut short, the app saves the complete samples and tells you what it skipped. It cannot replace missing video or fix unrelated MP4s.

## Delay a stream

1. Before going live, open **Settings → Multistream** and click **Edit** beside a destination.
2. In the lower right, under **Stream delay (seconds)**, choose **10**, **30** or **60**, or type a whole number from **1** to **600**. Choose **Off** or enter **0** for no added delay. Existing destinations start with delay off.
3. Click **Outputs** to review each delay. For example, set Twitch to 30 seconds and leave YouTube off to send YouTube immediately. To delay all destinations, set the same value on each one. Click **Save settings**.

The countdown starts as Capture Studio buffers that output. **Performance** shows the time left for each destination. The app connects after the countdown, so the service's own connection and playback time can add to the delay. Video, live audio and Twitch VOD audio stay together. Preview, recording and replay stay current.

**End stream discards anything still waiting to go out.** To show the entire ending, keep a closing scene on screen for the longest delay plus a few extra seconds before ending the stream. Each delay uses a temporary file in your recording folder. If buffering fails, the affected stream stops to prevent sending anything early.

## Stream to multiple destinations

1. Open **Settings → Multistream**, select the canvas and click **Add output**. Choose Twitch, YouTube, TikTok LIVE or Custom RTMP and enter a stream key. Under **Video settings**, set the resolution, frame rate and bitrate. YouTube also offers a codec choice. Click **Outputs** to return, then add another destination on either canvas. For TikTok LIVE or Custom RTMP, also enter the server and app path without the key. Use **RTMPS** wherever possible. Plain RTMP sends audio, video and the stream key without encryption.
2. The three-output example is editable. Choose different keys for YouTube wide and YouTube vertical. To share the encoding work with a local file, set **Recording → Main file** to the matching output. Choose a separate custom recording quality only when the hardware check supports it. Potato mode allows one distinct video format.
3. Save settings, check the scene on each canvas, then click **Start streaming** when ready to publish. The live screen shows the combined upload rate of connected outputs. If the count drops to zero, upload reads zero even while recording or replay continues. **Performance** shows the local encoder rate separately. Windows checks for missing keys, changed server URLs and duplicate destinations before capture starts. Credentials are stored in the signed-in user's Windows Credential Manager.
4. A network interruption retries that output up to four times. After reconnecting it waits for a complete keyframe. Other outputs and the local recording can continue. If two outputs share one encoder, a slowdown may temporarily lower the bitrate of both. Choose **End stream** to disconnect the streams. A local recording continues until you choose **Stop recording**.

If a stream stops, check the service and output number in the status bar or open **Performance**. A DNS, network or TLS error happens before publishing. Check the connection, server address and PC clock. For **Publish rejected**, check live access and paste only the current stream key in **Settings → Multistream**. The report excludes server URLs, keys and server response text.

The local streaming test uses three FFmpeg listeners on loopback. Run `cargo test --locked --test record -- --include-ignored --nocapture` with FFmpeg and ffprobe. On a Unix development host with OpenSSL, `cargo test --locked --lib encrypted_publish -- --ignored` also tests certificate rejection, the protected handshake, metadata and media delivery. Use `cargo test --locked --lib enhanced -- --include-ignored` with a recent FFmpeg to decode AV1 and HEVC Enhanced FLV samples. None of these tests contact a streaming platform.

## Bring scenes and video settings over from OBS

- In OBS choose **Scene Collection → Export**. In Capture Studio open **Settings → OBS import → Scene collection** and choose the JSON file. Review the scene names and skipped items. Close the preview to cancel or choose **Import editable copy**. Existing scenes stay in place. The studio fits 48 scenes with eight overlays each.
- Check the imported text and local PNG layers. Keep the original PNGs in place. Complex transforms, fonts and effects can look different. Add the video inputs you want before you go live. The OBS importer skips browser sources, cameras, audio routing, filters and plugin code. This build never runs OBS plugins.
- Open **Settings → OBS import → Video profile** and select the profile’s `basic.ini` (usually under `%APPDATA%\obs-studio\basic\profiles`). Leave `streamEncoder.json` beside it for Advanced mode. Select an output or Recording, check the suggested size, frame rate and bitrate, then choose **Apply quality**. The app fits these to the nearest supported settings. A portrait profile adds the vertical canvas. Your service and keys stay unchanged.
- As a quick check, cancel once and reopen the same collection. After importing, edit the new title and restart. You should see your edit in Capture Studio and the original in OBS.

## Measure performance

Open **Performance** in the bottom bar during capture or after stopping. Choose **Save text report**, then **Open folder** to find the text file in Videos → Capture Studio. It contains readings only. Screen contents, file names, server URLs, keys and scene text stay out of the report.

**FPS avg / target** compares the frames actually emitted by each active encoder with the selected frame rate. A 60 fps profile keeps sending frames when source pixels stay the same. Live 30 fps profiles also do this on capable PCs with spare capacity. A repeated input preserves the timeline but adds no new motion. The text report separates repeats from missed deadlines, bitrate limits, busy hardware and invalid packets. The separate preview section counts changed preview frames.

For each encoder, compare the **average** video rate with the **target** in your profile. Static scenes may use fewer bits. A lower **video upload budget** indicates a slow connection. Heat and bitrate bursts can further reduce the rate **requested from the driver**. Some drivers decline live adjustments, which the report counts separately.

When an encoder runs slightly above target for several seconds, Capture Studio can request a 10% reduction before a larger cut or a skipped frame becomes necessary. If heat or a slow connection has already reduced the live bitrate, the app can also ask the encoder to stay a little below that lower limit while queued video drains. During sustained bursts of fast motion it can request a larger temporary cut sooner, giving the driver time to respond. A large keyframe that clears normally can keep its full bitrate.

When Windows reports how much video is waiting to leave your PC, Capture Studio watches for a growing queue. If the connection falls behind, the app can lower the bitrate sooner. The picture may soften temporarily to keep motion smooth. Outputs sharing that encoder share the adjustment. A slow disk alone cannot lower the upload budget.

After five seconds without congestion, the upload budget starts climbing back toward your saved target. If every active live connection using that encoder keeps sending data and the queues stay clear, the app can raise the budget again about every 1.25 seconds. If a single video frame is still being written, an early increase waits for it to clear. A persistent queue restarts the check. If Windows cannot report the queue size, the app keeps the usual five seconds between increases. New congestion restarts the wait.

If every live destination using an encoder is running out of room for video, Capture Studio can skip a frame before encoding it. This keeps later pictures decodable. The check leaves scheduled keyframes alone and does not skip an input when a recording, delayed stream or another upload still needs it.

Audio can continue while a live stream waits for a new keyframe. This includes the separate Twitch VOD track. Each mix can hold about two seconds of encoded audio during a capture stall. Each live upload has room for about two and a half seconds per track during a network slowdown. Audio goes out as soon as possible. A backlog can add delay and longer interruptions can still cause gaps.

The **Performance** text report lists audio losses before routing and for recording, replay and each stream. One AAC packet represents about 21 ms on one track. If a mix feeds several outputs, a single loss before routing can affect all of them.

On compatible hardware, Capture Studio asks the encoder to spend more time on motion detail. When a Strong PC runs one encoder, the app can also use high-quality cubic filtering to shrink a display or game window that fills most of the canvas. For best results, keep the full source visible as the bottom layer without cropping, rotation, transparency or blur. The filter supports DXGI and compatible Windows Graphics Capture surfaces. Matching streams, recording and replay can share this work. Heat or repeated stalls suspend the extra processing.

CPU shows Capture Studio’s share of the whole PC. Memory is its working set. Thermal zone is the hottest reading Windows provides. The video rate counts matching encodes once. Each active upload shows its own audio and video rate. Drops appear separately at the encoder, disk and each stream, because different outputs can lose the same frame. The display pauses when the app is in the background. After returning, the rate covers the interval since the last visible sample. For a useful comparison, save one report while playing at the default quality and one with fewer distinct formats.

## Update the Windows app

The editor and **Add source** show the version you opened. If **Add source** shows only four choices, check your shortcut. The current build has nine choices, including Device capture, Webcam, Browser, Chat overlay and Alert overlay. **Backup copy** in the menu bar means automatic updates are paused for that copy.

Extract this ZIP once into a folder you can write to and open `capture-studio.exe`. **Automatic updates are on.** Windows checks for a newer stable GitHub release at launch and every 30 minutes while idle. The app downloads and verifies the new EXE in the background. Recording, streaming, replay buffering and MP4 repair take priority. Interrupted downloads retry when that work finishes.

**Update ready** means the next normal close installs the new EXE after recording finishes. Open Capture Studio as usual next time. You can also use **Settings → Updates → Install and restart** while idle, or **Get latest update** to retry (**Check for updates** in older versions). Local builds, workflow artifacts, drafts and prereleases are ignored. If no stable release has been published, there is nothing to install.

Checks use the official [latest stable release](https://github.com/falcum-source/capture-studio/releases/latest) download link. The app can read the version, exact file size and SHA-256 from the release even when GitHub limits API requests. It verifies the executable, Windows program format and on-disk file before installing. This trusts the project's release account. There is no independent publisher signature.

If an older copy cannot check for updates, finish recording and close all copies. Download the [Windows ZIP](https://github.com/falcum-source/capture-studio/releases/latest/download/Capture-Studio-Windows-x64.zip), extract it to a new folder, open `capture-studio.exe` there and update your shortcut. For rollback, open the `Capture-Studio-previous-…exe` copy beside the app. Settings, stream keys, clips and full recordings stay in their usual locations.

## Audience, chat and alerts

While streaming, click **Chat** in the top bar to open the private chat panel. You can also choose **Windows → Stream stats**, **Chat** or **Stream events**. Each opens independently on the right. **Twitch chat** and **YouTube chat** are also available in **Windows**. You can open them while recording or streaming, even when **Controls** is closed.

- **Stack panels** by dragging one title over the top or bottom of another panel. Keep the pointer near the middle of its width. Release when the highlight runs horizontally across the panel.
- **Place panels side by side** by dragging a title to the left or right edge of a panel or the studio. Release on the vertical highlight.
- **Resize** by dragging a vertical divider to change column widths or a horizontal divider to change the height split. **−** and **+** also adjust the width of the whole column. Press **Esc** during a drag to cancel.
- Drag a title away from the docks to float a panel. Click its dock icon to restore it. The studio remembers positions, stacks and sizes. **Windows → Reset layout** closes the side panels and restores the bottom row.

**Stream stats** fits beside a game or above Chat. Drag its title to another monitor or use the pop-out button for a small resizable window. The panel stays out of the scene. You can leave Chat and Stream events closed.

- Select **All**, **YouTube** or **Twitch** at the top. Hover over the graph to see the closest reading and its local time. **All** adds the available concurrent counts at each reading, including both YouTube broadcasts. A dash means no count was reported. Someone watching on two platforms can count twice.
- Watching now, average, peak and the graph use the same filter. Capture Studio samples steady counts about every 30 seconds and records changes between readings. The graph holds the last 2,880 readings. Average and peak cover the full session. Taller windows also show YouTube's reported video views when available.
- Estimated revenue includes new paid activity received during this session. It uses 70% of YouTube Super Chats and Super Stickers, $0.01 per Twitch Bit and half of $4.99, $9.99 or $24.99 per reported Twitch sub, renewal or gift. Missing tiers use the first tier. Currencies stay separate. Ads, local prices, actual revenue splits and taxes can change payouts.
- Stats use the same **Accounts** connection as Chat. Stream keys alone cannot provide viewer counts. Each stream starts a fresh session. Closing the stats panel during a stream keeps the history in memory. Simulation uses separate sample data.

Chat shows names and messages together in a continuous feed, newest at the bottom. Names and messages use your Chat designer colours. The dock shows a still version of animated name effects. Initials stand in for profile pictures. In **All**, purple dots mark Twitch, red dots mark YouTube and cyan dots mark TikTok. When both YouTube feeds are present, numbers identify the broadcasts.

Click the gear in Chat to open **Appearance**, including during a stream. Raise **Transparency** to see through the feed. Turn **Frosted** on for blur or leave it off for a clear view. The message field stays solid.

Switch between **All**, **Twitch**, **YouTube**, **TikTok** and **Events**. Stream events shows the newest activity first. Scroll with the wheel or the arrows. For the animated, read-only view, choose **Windows → Styled chat popout** or **Alert popout**.

Opening a dock or detaching it starts your configured feeds, including before a stream. All docks share the connection. Direct YouTube polling uses API quota. Close the panels and end any connection test to stop idle polling. The Streamer.bot overlay can still listen while visible.

Choose **Accounts** while idle to connect your channels. You can also use **Tools → Chat and events → Accounts**. Audience connections work independently of the stream destinations and keys.

### TikTok LIVE chat

You can read public TikTok LIVE comments in Capture Studio without running TikFinity, a browser or LIVE Studio. Video and chat are independent. If you use Restream, link TikTok there for video and enter the same TikTok username here for chat.

1. While idle, choose **Tools → Chat and events → TikTok**. You can also open **Windows → Chat → TikTok → Set up**.
2. Enter your **@username** and click **Connect and test**. Use the public account name shown in your TikTok profile link. Capture Studio saves the name on your PC. You do not need a password, cookie, stream key or developer key for chat.
3. **Waiting for LIVE** means the reader will check again. **Waiting for chat** means it has connected. During a public LIVE, send a new comment from TikTok and check for **Receiving chat**.
4. Choose **Windows → Chat → All** for combined chat or **TikTok** for just that channel. To unlink, return to **TikTok** in the Audience dialog while idle and click **Disconnect**.

The optional username reader uses the unofficial [TikTokLiveConnectorRust](https://crates.io/crates/tiktok-live-connector-rust/0.2.0) library ([license and credits](https://github.com/falcum-source/capture-studio/blob/main/windows/assets/TikTokLiveConnectorRust-LICENSE.txt)). It contacts TikTok and [Euler Stream](https://www.eulerstream.com/) to connect to the public channel. They can see connection information such as your IP address and public channel identifiers. The reader starts during a connection test, while the combined chat dock is open, or during a stream. To stop it while idle, end the test and close the dock. Free usage limits apply. If you see **Chat rate limited**, leave the connection open and wait for the retry. If access is unavailable, check the spelling, make sure your LIVE is public and try connecting again. Changes at TikTok or Euler Stream can interrupt this unofficial integration.

**Optional TikFinity connection.** If you already run [TikFinity Desktop](https://tikfinity.zerody.one/) on the same PC, connect it to your TikTok LIVE, then choose **Tools → Chat and events → TikTok → Use TikFinity**. This switches the chat source to its local WebSocket server at `ws://127.0.0.1:21213/`. Keep TikFinity running in this mode. If the status says **Offline · retrying**, check the local server. To switch back, enter your username and click **Connect and test**.

Either source works on its own, alongside Streamer.bot, or with direct Twitch and YouTube accounts. TikTok comments are read-only and stay out of public chat overlays. Keep private chat windows off any captured display. Reply and moderate in TikTok. Only new comments appear. TikTok gifts, alerts and viewer counts are outside this integration.

### Streamer.bot on this PC

Open **Chat → Accounts** to follow the four steps in Capture Studio.

1. In [Streamer.bot](https://streamer.bot/) open **Platforms → Twitch → Accounts** or **Platforms → YouTube → Accounts**. Sign in under **Broadcaster Account** for each channel you use. For YouTube, make sure Streamer.bot is monitoring the broadcast you want.
2. In Streamer.bot open **Servers/Clients → WebSocket Server** and start the server. Keep the local address `127.0.0.1`. The default port is `8080` and the endpoint is `/`.
3. In Capture Studio, match the port and endpoint shown in Streamer.bot. If you enabled authentication, enter the WebSocket password. Capture Studio saves it in Windows Credential Manager. Leave the field blank to reuse the saved password.
4. Choose **Save and test**. When your channel says **Waiting for chat**, send a new message. **Receiving chat** means Capture Studio has received a message. Check **Events** for alerts. Choose **End test** or close Audience when done. Testing does not start a stream.

The test only shows new messages. If a message sent from Streamer.bot appears on Twitch but the status stays at **Waiting for chat**, try sending one directly in Twitch chat. Check that the **Broadcaster Account** in Streamer.bot is signed into the same channel. For YouTube, check that Streamer.bot is monitoring the live broadcast.

Keep Streamer.bot running. With the editor preview on and **Chat overlay** visible in your scene, Capture Studio connects automatically. New messages appear on each canvas where the overlay is visible, including before you go live. Closing Audience or choosing **End test** leaves the overlay running. Hide the source with its eye icon on each canvas to stop the preview. The usual chat filters and message expiry still apply.

Preview messages stay out of local recordings and replays. Starting a stream opens a fresh feed at the latest message so earlier test messages won’t go on air. Send a new message after going live to check the connection.

To show messages to viewers, add **Sources → + → Chat overlay**, turn on its eye and place it above your game on the canvas you stream. Send a new message after going live and wait for any stream delay. You can close the preview without hiding chat on the stream.

When streaming to Twitch and YouTube together, check the top bar. Click either label to open **Filtering**.

- **Chat on YouTube · Filtering** means a YouTube output has its own video and a visible chat source. The chat can include both platforms, subject to your chat filters. Twitch and any output sharing its video stay clear of chat.
- **Chat preview only · Filtering** means chat stays local. If YouTube uses the same video as Twitch, change the YouTube bitrate under **Settings → Multistream → Edit → Video settings**. Save and restart streaming when ready. A different video format needs another encoder. Check **Settings → PC check** first.
- Alerts and their sounds stay off during protected Twitch simulcasts. Review the platform rules before enabling **Allow combined overlays on Twitch simulcasts**. That sends the visible overlays to Twitch too.

Two YouTube outputs can show chat without that switch, even with Streamer.bot or a Twitch account connected. A recording or replay sharing a stream’s video includes the same chat.

**Simulate overlays** temporarily shows samples. Stop the simulation to see real messages again.

Capture Studio reconnects if the server goes offline. Chat, alerts and viewer counts depend on what Streamer.bot receives. Counts stay blank until a live count arrives. Two YouTube broadcasts can appear separately when events include broadcast IDs. Private subscriptions may be hidden. The Streamer.bot connection is read-only. For posting and moderation, disconnect it under **Accounts** and use **Direct setup**.

This setup needs no Twitch client ID, watch links or YouTube API key in Capture Studio. It pauses any saved direct connections to avoid duplicates. Choose **Accounts → Disconnect** to remove the WebSocket password and resume those connections. Your streaming destinations and stream keys stay unchanged.

### Direct setup

You can still use **Audience → Direct setup** without Streamer.bot. Existing connections keep working until you choose **Save and test** in Accounts.

- **Twitch** needs a public client ID from the [Twitch developer console](https://dev.twitch.tv/console/apps). Use a Public application with the device code flow. The developer can set `CAPTURE_TWITCH_CLIENT_ID` at build time to prefill it. Choose **Connect Twitch**, open Twitch and enter the short code. Approve only the channels and scopes you expect. Capture Studio reads your channel’s count, chat, follow, subscription, bits and raid events. A missing permission can leave some events unavailable. Disconnect removes the local login. You can also revoke access in Twitch.
- **YouTube** needs a [Google Cloud API key](https://console.cloud.google.com/apis/credentials) restricted to **YouTube Data API v3**. Enable that API for the project. Enter the key and one or two public watch links or video IDs, separated by a space. Save, and replace the links when your broadcasts change. Private or members-only chats need extra authorization and are outside this version. Chat is subject to Google’s quota and polling interval.
- For **ordinary YouTube subscribers**, choose **YouTube subs → Connect channel**. In your own Google Cloud project enable YouTube Data API v3, configure consent, add your account as a test user if needed and download an OAuth client JSON for a Desktop app. Pick that file and approve the requested access in the browser. The default is read-only. Confirm the channel, then repeat for a second channel if needed. Keep that file private. The app stores the authorization in Windows Credential Manager. Disconnect locally or revoke access in Google.
- **Chat → Test connection** reads connected feeds without recording or broadcasting. It uses API quota. Close Audience or choose **End test** when finished. Saved feeds also connect while streaming. Subscriber checks run about once a minute per connected channel. The initial result is a baseline. Only newly reported public subscriptions can generate events. Google can delay updates, hide private subscribers or omit events after a long gap or more than 50 new subscribers between checks.
- **Windows → Stream events** opens the events panel. Move either feed beside a game or onto a second monitor. Use the wheel to review the last 200 entries. Opening a panel leaves the scene layers unchanged. Events includes permitted Twitch activity, YouTube subscribers, Super Chats, Super Stickers, gifts and memberships. Both this panel and **Chat → Events** show the viewer’s name when available and wrap their message below the action or amount. Chat has its own 200-entry list. Missing counts appear as a dash. Combined viewers sums available counts and may count one person twice.

### Send and moderate chat

Direct accounts let you act from Capture Studio without keeping Twitch or YouTube Studio open. The sign-in permission applies to the next connection only. Reconnect any existing read-only account to grant the additional permissions.

- **Twitch** · In **Direct setup**, click the read-only button below the client ID to enable sending and moderation, then choose **Connect Twitch** and approve the request as the broadcaster.
- **YouTube** · Save the API key and video links in **Direct setup**. In **YouTube subs**, enable sending and moderation before **Connect channel**. Connect the owner of the first video in slot 1 and the owner of the second video in slot 2. Capture Studio checks the broadcast owner before sending.
- Choose the destination beside **Send a message**, type and press **Enter**. Press **Esc** to cancel. A message goes only to the displayed destination.
- Click or right-click a viewer’s chat message. Choose **Delete**, **Mute 1m**, **Mute 10m** or **Ban**. Check the name and platform and confirm. A mute is a platform timeout. The app removes messages after the platform accepts the action. Private panel actions cannot change video already sent.

## Chat and alert sources

1. Choose **Sources → + → Chat overlay** to show recent Twitch and YouTube messages or **Alert overlay** to show events. Each scene can have one of each. With Streamer.bot linked, chat appears in the editor automatically. Editor labels for other feeds stay out of the video.
2. Drag each source to position it and drag a handle to resize it. Hold **Alt** to crop the edge instead. Wide and vertical positions are saved separately. Use the eye to hide a feed, including during a stream. Use the three dots to change the stacking order, remove a source or open its controls.
3. Choose **Alert designer** from the alert source menu or **Tools**. Set **Shared defaults** first, then select an event to override them. Pick **Duration** under **Design** or **Volume** under **Text & media** from the dropdowns. The example stays in the editor.

### Chat designer

Choose **Tools → Chat designer** or open the three dots beside **Chat overlay** in Sources. The preview uses sample messages. Changes save automatically across scenes, including during a stream. The wide and portrait canvases keep their own positions, crops and sizes.

Click anywhere in a dropdown to see the choices. A check mark shows the current value. Pick a value to save it, or press **Esc** to cancel. With the keyboard, use **Tab** to focus a field, **Enter** to open it, the arrow keys to move between choices and **Enter** to select.

The designer, simulation and visible chat popout target 60 frames per second. Stream overlays follow the capture frame rate. A 30 fps output shows up to 30 animation frames per second. **Effect speed** changes how long each loop takes. The normal loop lasts 2.5 seconds at either frame rate.

- **Appearance** starts with Large (48 px), Baloo Tammudu 2, Thick, a small soft shadow, white messages and no stroke or platform indicator. Choose a local TTF or OTF up to 12 MB for a custom font. Keep the file in place. Static fonts have their own fixed weights.
- Turn on **Glass** beside **Sample chat** to give each message a rounded, translucent background with a soft highlight in the sender’s name colour. Adjust **Glass tint** and **Glass strength** in **Layout**. Strength affects the card, keeping the text and badges clear. Glass starts off.
- **Layout** starts with a transparent background, 100% chat and emote scales, Smallest line spacing and the newest message at the bottom. Up to ten messages fit by default. Long messages wrap, leaving room for fewer earlier messages. Text size is measured inside a 1200 × 720 source before canvas resizing.
- **Names** gives each Twitch subscriber (including founders) and YouTube member one random animated effect. Choose who gets effects under **Animated names** and adjust **Effect speed** and **Name glow**. Glow follows the colours in each animated name. Start with **Soft**, turn it up with **Bright**, let it fade in and out with **Pulse** or send a moving light across each name with **Sweep**. Set **Name glow** to **Off** to keep just the effect. Select **Everyone** to include all viewers or **Off** to use regular colours. Twitch provides name colours when available. Other names receive a consistent colour. You can brighten dark colours and edit the two colours in Silk wave.
- **Effects** previews all 32 animations. The bottom two rows include moving stars, fireflies, hearts, a meteor, snowflakes, a solar flare, bubbles and bouncing pixels. Check the ones to include. Each person keeps their effect across messages and restarts, using their platform ID or their displayed name when the ID is missing. Both YouTube inputs share the same assignments. Multiple people can get the same effect. Removing an effect reassigns only the viewers who had it. **Shuffle viewers** picks again for everyone. For the purple and white wave alone, choose **Clear all** and check **Silk wave**.
- **Messages** sets **Hide after** and controls names, colons, role badges, Twitch emotes, commands and common bots. The overlay loads static Twitch emotes from Twitch’s CDN in the background. Unavailable images keep their text. Twitch moderators have a white sword on a green square. YouTube moderators have a blue wrench.
- **Motion** lets you choose **Slide + fade**, **Slide**, **Fade**, **Pop** or **Off** separately for **Entrance** and **Exit**. Choose **From** and **To** for slides. **Auto** follows the message order, or you can pick **Left**, **Right**, **Top** or **Bottom**. Each transition eases in and out. Click **Replay animation** to try another sample in the designer. Messages exit when they time out or leave a full overlay. Moderated messages disappear immediately. Turn off **Animate messages** to stop transitions while keeping your choices.
- **Filtering** limits the public overlay by platform, membership or name. Click **Apply name filters** after editing either list. The private chat window keeps its history. Changes here leave alert rules alone.
- **Import link** reads supported appearance settings from a Cyan Chat v2 URL locally. It accepts Baloo and Segoe UI links. Choose Streamer.bot under **Accounts** or connect your channels under **Direct setup**. Pasted links are never opened or saved. The designer does not run voice or media commands or load third-party name paints.
- **Reset chat style** restores the defaults and clears the chat filters. **Simulate on canvas** shows how the style looks over your scene.

The chat dock uses [Poppins](https://github.com/google/fonts/tree/main/ofl/poppins). Poppins and Baloo Tammudu 2 are distributed under the [SIL Open Font License](../windows/assets/OFL.txt). The bold face uses the [Cyan Chat v2 font](https://github.com/Johnnycyan/cyan-chat/tree/ce7dddf/src/v2/styles). The variable Latin face comes from Fontsource 6.0.1.

### Simulate chat and alerts

With the editor preview on, add and show a **Chat overlay**, an **Alert overlay** or both. Click **Simulate overlays** at the top right of the editor or in the source’s three-dot menu. You can move, resize and crop the sources while the samples run. Those layout edits are saved. The sample messages and events are temporary.

- **New message** adds a sample Twitch or YouTube message. Chat also updates every two seconds.
- **Next alert** skips to the next enabled event. To try a particular event first, select it in **Alert designer** and choose **Simulate on canvas**. Each alert uses its configured style, image, title and duration. Simulation is silent. Use **Text & media → Test sound** separately.
- Open **Chat** and **Stream events** to see the same samples marked **Simulation**. A chat-only scene also generates private events. Show an **Alert overlay** to see their animation on the canvas. Try sending a message, deleting one or timing out a simulated viewer. These actions stay local, and your real chat history stays separate.
- Click **Stop simulation** or press **Esc** in the editor. Changing scenes, hiding a feed or starting capture also ends the simulation. Samples never enter the recording, stream or replay overlays.

### Overlay behavior

Earlier versions used two switches for all scenes. Previously enabled overlays are added to each scene with room for them. If a scene is full, remove a layer and add the source you want.

- **Design** offers Glass, Classic, Neon and Minimal. Glass replaces Modern and fits the card to your text within the area you set on the canvas. Choose an accent or use your own image.
- All four styles ease in and out in simulation and on stream. The 2–15 second duration includes the entrance and exit. The card stays still in between.
- **Text & media** lets you change the five colours, select a PNG, and set a title with {name} and {event}. Click **Set title** to apply it. Leave it blank to inherit. Choose Off, Chime or a 16-bit PCM WAV (mono or stereo, 8–192 kHz, up to 5 MiB, first five seconds). Keep linked files in place. Use **Test sound** while idle and keep volume low. Playing sound through a captured device can be heard in a recording.
- New scenes start without chat or alerts. **Allow combined overlays during Twitch simulcasts** is a separate choice. Review the current platform rules before enabling it. Public graphics go to streamed video and any recording or replay sharing that video. Use **Audio → Tracks → Alert sounds** to choose which mixes hear alerts. Disabling an event in the designer hides its pop-up and sound. Its message can still appear in chat.
- Chat reuses its text layout between messages. Entry and name animations update at up to 20 fps. Bursts can skip older pop-ups. Moderation cannot erase past video. Keep the studio, Chat and Events windows off the captured display or test **Settings → Preview → Hide studio on primary display** before sharing anything private. A display capture can show those windows even when overlays are off.
