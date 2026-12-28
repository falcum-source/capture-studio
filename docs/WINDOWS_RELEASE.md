# Capture Studio 0.1.24 for Windows

- The mixer’s dB numbers now stay steady until you move a volume slider. At 100% you’ll see 0 dB, at 50% you’ll see −6.0 dB, and at 0% you’ll see −∞ dB.
- The bars still show live audio at up to 60 fps. They respond to peaks immediately, fall more smoothly between sounds, and clear on silence.
- Before recording, the mixer now processes bursts of audio together so the bars can catch up in one pass. Only the bars redraw as the sound changes.

This update also includes the recent **Multistream** and **PC check** settings changes and keeps **Frosted** enabled when you switch apps or open Settings.

Open **Settings → Updates → Get latest update** and choose **Install and restart** while idle. If an older version cannot check for updates, finish recording, close all copies, extract the Windows ZIP into a new folder and launch `capture-studio.exe` there. Update your shortcut to point to that copy.

Windows x64, unsigned.
