// Settings → Streaming & replays (Android and iPhone): the replay buffer and full recording, where to, the stream key,
// the quality, and the button to go live (see stream_out.dart).
import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../audio_mode.dart' show isAndroid, isIOS;
import '../main.dart' show AppScope;
import '../stream_out.dart';
import '../stream_overlay.dart';
import '../twitch_sign_in.dart';
import '../visible_timer.dart';
import 'stream_alerts_view.dart';
import 'stream_overlay_editor.dart';
import 'settings_screen.dart' show SettingsPage, SettingsSection;
import 'theme.dart';
import 'window_active.dart' show windowShown;

class StreamOutScreen extends StatefulWidget {
  const StreamOutScreen({super.key});

  @override
  State<StreamOutScreen> createState() => _StreamOutScreenState();
}

class _StreamOutScreenState extends State<StreamOutScreen> {
  final out = StreamOut.instance;
  final twitch = TwitchAccount.instance;
  final verticalKey = TextEditingController();
  final keyField = TextEditingController();
  final serverField = TextEditingController();
  bool showKey = false;
  bool editPortrait = false;
  late final VisibleTimer clock;
  final elapsed = ValueNotifier<int>(0);
  // Keep the editor mounted when the heartbeat changes only the bitrate or buffer count.
  late final wideEditor = StreamLayoutPanel(key: const ValueKey(false), scene: StreamOverlay.instance);
  late final verticalEditor = StreamLayoutPanel(key: const ValueKey(true), scene: StreamOverlay.portrait);
  // Streaming both: the one being edited with the other's preview next to it.
  late final wideBoth = StreamLayoutPanel(
    key: const ValueKey('wide both'),
    scene: StreamOverlay.instance,
    beside: StreamOverlay.portrait,
    onBeside: () => setState(() => editPortrait = true),
  );
  late final verticalBoth = StreamLayoutPanel(
    key: const ValueKey('vertical both'),
    scene: StreamOverlay.portrait,
    beside: StreamOverlay.instance,
    onBeside: () => setState(() => editPortrait = false),
  );
  // Back from Android's "Display over other apps" page: whether the clip button may show now.
  AppLifecycleListener? resumed;

  @override
  void initState() {
    super.initState();
    unawaited(out.load().then((_) => _fill()));
    if (isIOS) unawaited(out.refreshExport());
    // Whether you're a member now (an admin may have given you a membership since you signed in).
    if (isIOS) {
      WidgetsBinding.instance.addPostFrameCallback((_) async {
        if (!mounted) return;
        await AppScope.of(context).loadShop();
        if (mounted) setState(() {});
      });
    }
    unawaited(twitch.load());
    if (isAndroid) {
      resumed = AppLifecycleListener(onResume: () {
        if (!out.clipBubble) return;
        unawaited(out.checkBubble().then((allowed) async {
          if (allowed && out.on && out.replayEnabled) await out.setClipBubble(true);
        }));
      });
    }
    out.addListener(_changed);
    twitch.addListener(_changed);
    // The time live, every second.
    clock = VisibleTimer(windowShown, const Duration(seconds: 1), () {
      if (isIOS && !out.on && (out.replayEnabled || out.fullRecording || out.exportStatus == 'Saving video…')) {
        unawaited(out.refreshExport());
      }
      if (out.since != null) elapsed.value++;
    }, refreshOnResume: true)..shown = isIOS || out.state == 'live';
  }

  void _fill() {
    if (!mounted) return;
    keyField.text = out.keys[out.site] ?? '';
    serverField.text = out.server;
    setState(() {});
  }

  void _changed() {
    clock.shown = isIOS || out.state == 'live' || out.state == 'local';
    if (mounted) setState(() {});
  }

  @override
  void dispose() {
    out.removeListener(_changed);
    twitch.removeListener(_changed);
    clock.dispose();
    resumed?.dispose();
    elapsed.dispose();
    verticalKey.dispose();
    keyField.dispose();
    serverField.dispose();
    super.dispose();
  }

  Future<void> _go() async {
    final state = AppScope.of(context);
    final voice = state.voice;
    if (voice.sharingScreen) {
      showMessage(context, 'Stop sharing your screen in the call first: the screen is recorded for one at a time.');
      return;
    }
    if (!out.localOnly) await out.save(key: keyField.text, server: serverField.text);
    final problem = await out.start(inVoice: voice.connected, verticalKey: verticalKey.text, noWatermark: state.noWatermark);
    if (problem != null && mounted) showMessage(context, problem);
  }

  Future<void> _twitchSignIn() async {
    final problem = await twitch.signIn(
      gotKey: (key) async {
        if (out.site != StreamSite.twitch) await out.save(site: StreamSite.twitch);
        await out.save(key: key);
        keyField.text = key;
      },
    );
    if (problem != null && mounted) showMessage(context, problem);
  }

  /// A volume slider (0 to 200 %), which also works while streaming.
  Widget _level(IconData icon, String label, double value, void Function(double, bool save) set) => Padding(
    padding: const EdgeInsets.fromLTRB(16, 4, 8, 0),
    child: Row(
      children: [
        Icon(icon, size: 20),
        const SizedBox(width: 12),
        SizedBox(width: 110, child: Text(label, style: const TextStyle(fontSize: 13))),
        Expanded(
          child: Slider(
            value: value.clamp(0, 2),
            max: 2,
            divisions: 40,
            onChanged: (v) => set(v, false),
            onChangeEnd: (v) => set(v, true),
          ),
        ),
        SizedBox(width: 44, child: Text('${(value * 100).round()}%', style: const TextStyle(fontSize: 12))),
      ],
    ),
  );

  String _live() {
    final since = out.since;
    if (since == null) return '';
    final d = DateTime.now().difference(since);
    String two(int n) => n.toString().padLeft(2, '0');
    final time = d.inHours > 0
        ? '${d.inHours}:${two(d.inMinutes % 60)}:${two(d.inSeconds % 60)}'
        : '${d.inMinutes}:${two(d.inSeconds % 60)}';
    final rate = out.bitrate == null ? '' : ' · ${(out.bitrate! / 1e6).toStringAsFixed(1)} Mbit/s';
    return '$time$rate';
  }

  Widget _replays(bool busy) {
    final active = out.state == 'local' || out.state == 'live';
    final duration = out.replaySeconds;
    final bitrate = out.localOnly ? out.localQuality.bitrate : StreamOut.bitrateFor(out.site, out.quality);
    final megabytes = ((bitrate + 128000 + (out.dual ? out.portraitQuality.bitrate + 128000 : 0)) * duration / 8000000).ceil();
    final enabled = out.replayEnabled || out.fullRecording;
    return SettingsSection('Capture', [
      Padding(
        padding: const EdgeInsets.all(14),
        child: SegmentedButton<bool>(
          segments: const [
            ButtonSegment(value: false, label: Text('Stream')),
            ButtonSegment(value: true, label: Text('Replay only')),
          ],
          selected: {out.localOnly},
          onSelectionChanged: busy ? null : (values) => setState(() {
            out.localOnly = values.first;
            if (out.localOnly) out.replayEnabled = true;
            out.replayStatus = null;
          }),
        ),
      ),
      if (out.localOnly && isIOS)
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: SegmentedButton<StreamQuality>(
            showSelectedIcon: false,
            segments: const [
              ButtonSegment(value: StreamQuality.p720, label: Text('720p30')),
              ButtonSegment(value: StreamQuality.p1080fps60, label: Text('1080p60')),
              ButtonSegment(value: StreamQuality.p1440fps60, label: Text('1440p60')),
            ],
            selected: {out.localQuality},
            onSelectionChanged: busy ? null : (values) => out.saveCaptureQuality(values.first),
          ),
        ),
      AppSwitchTile(
        title: const Text('Replay buffer'),
        subtitle: Text(out.replayEnabled ? 'About $megabytes MB of temporary storage' : 'Keep recent gameplay until you save or stop.'),
        value: out.replayEnabled,
        onChanged: busy ? null : (value) => setState(() => out.replayEnabled = value),
      ),
      if (out.replayEnabled && !busy)
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: Wrap(spacing: 8, children: [
            for (final n in StreamOut.lengths)
              ChoiceChip(
                label: Text(n < 60 ? '$n s' : '${n ~/ 60} min'),
                selected: n == duration,
                onSelected: (_) => out.replayLength(n),
              ),
          ]),
        ),
      if (out.replayEnabled && isAndroid)
        AppSwitchTile(
          title: const Text('Floating clip button'),
          subtitle: Text(!out.clipBubble
              ? 'Off: save replays from the notification instead.'
              : out.bubbleAllowed
                  ? 'A small button over your game: tap to save a replay, drag to move. It shows in the video.'
                  : 'Needs “Display over other apps” for Destinova. Until then, use the notification.'),
          value: out.clipBubble,
          onChanged: (value) => out.setClipBubble(value),
        ),
      if (out.replayEnabled && isAndroid && out.clipBubble && !out.bubbleAllowed)
        Align(
          alignment: Alignment.centerLeft,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 8),
            child: TextButton(
              onPressed: () => out.checkBubble(ask: true),
              child: const Text('Allow display over other apps'),
            ),
          ),
        ),
      AppSwitchTile(
        title: const Text('Record the full session'),
        subtitle: Text('Save when capture ends · about ${((bitrate + 128000) * 60 / 8000000).ceil()} MB/min'),
        value: out.fullRecording,
        onChanged: busy ? null : (value) => setState(() => out.fullRecording = value),
      ),
      if (enabled && isIOS)
        AppSwitchTile(
          title: const Text('Save to Photos'),
          subtitle: Text(out.savePhotos ? 'Falls back to Files if Photos is unavailable.' : 'Files → On My iPad → Destinova'),
          value: out.savePhotos,
          onChanged: busy ? null : (value) async {
            final allowed = !value || await out.allowPhotos();
            if (!mounted) return;
            setState(() => out.savePhotos = value && allowed);
            if (!allowed) showMessage(context, 'Photos access is off. Videos will be saved in Files.');
          },
        ),
      if (out.replayEnabled && busy)
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
          child: FilledButton.icon(
            onPressed: !active || out.replayFailed ? null : () async {
              final requested = await out.saveReplay();
              if (mounted) showMessage(context, requested ? 'Saving replay…' : 'Replay buffer is not ready yet.');
            },
            icon: const Icon(Icons.replay_rounded),
            label: Text('Save Replay · ${out.buffered} / $duration s'),
          ),
        ),
      if (enabled || out.exportStatus?.isNotEmpty == true)
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 4, 16, 14),
          child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
            if (out.replayStatus case final message?)
              Text(message, style: TextStyle(color: out.replayFailed ? Colors.redAccent : mutedText)),
            if (out.exportStatus?.isNotEmpty == true) Text(out.exportStatus!),
            if (out.replayEnabled && isIOS)
              const Text('Add Save Replay to Control Center on iOS 18 or later, or use the Live Activity. Unsaved footage clears when you stop.'),
            if (out.replayEnabled && !isIOS)
              Text('Save a replay from ${out.clipBubble ? 'the floating button or ' : ''}the notification while you play, too. '
                  'Unsaved footage clears when you stop.'),
            if (enabled && isIOS) const Text('Return to Destinova to finish saving.'),
            if (isIOS && !AppScope.of(context).noWatermark)
              Text(out.localOnly
                  ? 'Replay only recordings don’t show “Powered by Destinova”.'
                  : 'Your stream shows “Powered by Destinova” for 12 seconds every 5 minutes. Replays and recordings made '
                    'while streaming show it too: they’re saved from the stream’s own video, so the phone doesn’t '
                    'have to encode twice. Replay only recordings never show it, and the membership takes it away '
                    'everywhere.'),
            if (enabled && !isIOS) const Text('Videos are saved in your Gallery, in Movies/Destinova.'),
          ]),
        ),
    ]);
  }

  @override
  Widget build(BuildContext context) {
    final busy = out.on;
    final portrait = out.vertical || (out.dual && editPortrait);
    final fit = portrait ? out.verticalFit : out.fit;
    final site = out.site;
    final status = switch (out.state) {
      'starting' => isIOS ? 'Tap Start Broadcast…' : 'Waiting for Android…',
      'connecting' => 'Connecting to ${site.label}…',
      'local' => 'Local capture',
      'live' => 'Live on ${site.label}',
      'reconnecting' => 'Connection lost, reconnecting…',
      _ => null,
    };
    return SettingsPage(
      title: 'Streaming & replays',
      builder: () => [
        _replays(busy),
        if (isIOS)
          SettingsSection('Layout', [
            if (out.canChooseLayout)
              Padding(
                padding: const EdgeInsets.fromLTRB(12, 12, 12, 0),
                child: SegmentedButton<ReplayLayout>(
                  showSelectedIcon: false,
                  segments: const [
                    ButtonSegment(value: ReplayLayout.wide, label: Text('Wide 16:9')),
                    ButtonSegment(value: ReplayLayout.vertical, label: Text('Vertical 9:16')),
                    ButtonSegment(value: ReplayLayout.both, label: Text('Both')),
                  ],
                  selected: {out.layout},
                  onSelectionChanged: busy ? null : (values) => out.selectLayout(values.first),
                ),
              ),
            if (out.dual) ...[
              if (out.preferLightCapture)
                const Padding(
                  padding: EdgeInsets.fromLTRB(16, 12, 16, 0),
                  child: Text('For smoother gameplay on this iPad, start with both scenes at 720p30. '
                      'Higher settings can cause dropped frames or interrupt capture.'),
                ),
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
                child: Text(
                  '${out.replayEnabled ? 'Save Replay creates two clips. ' : ''}'
                  'Full recordings stay wide. '
                  '${out.youtube ? 'Add a second key under Where to for vertical YouTube Live.' : ''}',
                ),
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(12, 12, 12, 0),
                child: SegmentedButton<StreamQuality>(
                  showSelectedIcon: false,
                  segments: const [
                    ButtonSegment(value: StreamQuality.p720, label: Text('Vertical 720p30')),
                    ButtonSegment(value: StreamQuality.p1080fps60, label: Text('Vertical 1080p60')),
                  ],
                  selected: {out.portraitQuality},
                  onSelectionChanged: busy ? null : (values) => out.saveCaptureQuality(values.first, secondary: true),
                ),
              ),
            ] else if (out.canChooseLayout)
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
                child: Text(
                  '${out.captureSize.width} × ${out.captureSize.height} · ${out.captureQuality.fps} fps · '
                  '${out.localOnly ? 'Replays and recordings' : 'Live stream, replays and recordings'}',
                  style: TextStyle(color: mutedText, fontSize: 13),
                ),
              ),
            Padding(
              padding: const EdgeInsets.all(12),
              child: out.dual ? (portrait ? verticalBoth : wideBoth) : (portrait ? verticalEditor : wideEditor),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  SegmentedButton<StreamFit>(
                    segments: [for (final f in StreamFit.values) ButtonSegment(value: f, label: Text(f.label))],
                    selected: {fit},
                    onSelectionChanged: busy ? null : (picked) => out.save(fit: picked.first, portrait: portrait),
                  ),
                  const SizedBox(height: 8),
                  Text(
                    switch (fit) {
                      StreamFit.stretch => 'Your screen fills the whole picture, stretched to fit.',
                      StreamFit.crop => 'Your screen fills the whole picture; the edges that don’t fit are cut off.',
                      StreamFit.bars => 'Your whole screen, with black bars where needed.',
                    },
                    style: TextStyle(color: mutedText, fontSize: 13),
                  ),
                ],
              ),
            ),
            if (busy)
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
                child: Text('Changes apply to your next capture.', style: TextStyle(color: mutedText, fontSize: 12)),
              ),
          ])
        else
          SettingsSection('Scenes', [Padding(padding: const EdgeInsets.all(12), child: wideEditor)]),
        SettingsSection(out.localOnly ? 'Local capture' : 'Go live', [
          Padding(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (busy && out.verticalStatus != null) Text(out.verticalStatus!),
                if (status != null)
                  Padding(
                    padding: const EdgeInsets.only(bottom: 12),
                    child: Row(
                      children: [
                        Icon(
                          Icons.circle,
                          size: 12,
                          color: out.state == 'live' ? Colors.redAccent : Colors.amber,
                        ),
                        const SizedBox(width: 8),
                        Expanded(
                          child: ValueListenableBuilder<int>(
                            valueListenable: elapsed,
                            builder: (_, _, _) => Text(
                              out.state == 'live' || out.state == 'local' ? '$status · ${_live()}' : status,
                              style: const TextStyle(fontWeight: FontWeight.w600),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                if (!busy && out.error != null)
                  Padding(
                    padding: const EdgeInsets.only(bottom: 12),
                    child: Text(out.error!, style: const TextStyle(color: Colors.redAccent)),
                  ),
                FilledButton.icon(
                  style: busy ? FilledButton.styleFrom(backgroundColor: Colors.redAccent) : null,
                  onPressed: out.state == 'starting' && !isIOS ? null : busy ? out.stop : _go,
                  icon: MotionIcon(busy ? Icons.stop_rounded : Icons.sensors_rounded),
                  label: Text(out.state == 'starting' ? 'Cancel'
                      : out.localOnly ? (busy ? 'Stop capture' : 'Start local capture')
                      : busy ? 'Stop streaming' : 'Go live on ${site.label}'),
                ),
                const SizedBox(height: 8),
                Text(
                  out.localOnly && isIOS
                      ? 'Tap Start Broadcast in the iOS sheet. This records your screen locally, including anything visible until you stop.'
                      : out.localOnly
                      ? 'Allow Android’s recording prompt. This records your screen on this phone, including anything '
                            'visible until you stop it here or from the notification.'
                      : isIOS
                      ? 'Streams your whole screen and its sound, straight from your iPhone. Tap Start Broadcast in '
                            'the sheet, then open your game; stop it here or from the red bar at the top.'
                      : 'Streams your whole screen and its sound, straight from your phone. Open your game once '
                            'you’re live; stop it here or from the notification.',
                  style: TextStyle(color: mutedText, fontSize: 13),
                ),
              ],
            ),
          ),
          AppSwitchTile(
            value: out.mic,
            onChanged: busy && !StreamOut.micChangesLive ? null : out.setMic,
            secondary: MotionIcon(out.mic ? Icons.mic_none_rounded : Icons.mic_off_outlined),
            title: const Text('Your voice on the stream'),
            subtitle: Text(
              isIOS
                  ? 'In a voice room it’s your call microphone: muted there, muted on the stream too. Out of voice, '
                        'turn on the microphone in the Start Broadcast sheet.'
                  : 'In a voice room it’s your call microphone: muted there, muted on the stream too.',
            ),
          ),
          if (isIOS) ...[
            _level(Icons.mic_none_rounded, 'Your voice', out.voiceLevel, (v, save) => out.setLevels(voice: v, save: save)),
            _level(Icons.volume_up_rounded, 'Game and phone sound', out.soundLevel,
                (v, save) => out.setLevels(sound: v, save: save)),
          ],
          if (isIOS)
            AppSwitchTile(
              value: out.clean,
              onChanged: busy || !out.mic ? null : out.setClean,
              secondary: const Icon(Icons.graphic_eq_rounded),
              title: const Text('Noise removal'),
              subtitle: const Text(
                'Takes out background noise, typing and tapping from your voice. In a voice room your call’s own '
                'noise removal is used.',
              ),
            ),
        ]),
        if (!out.localOnly) SettingsSection('Where to', [
          Padding(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                SegmentedButton<StreamSite>(
                  segments: const [
                    ButtonSegment(value: StreamSite.twitch, label: Text('Twitch')),
                    ButtonSegment(value: StreamSite.youtube, label: Text('YouTube')),
                    ButtonSegment(value: StreamSite.other, label: Text('Other')),
                  ],
                  selected: {site},
                  onSelectionChanged: busy
                      ? null
                      : (picked) async {
                          await out.save(key: keyField.text, server: serverField.text);
                          await out.save(site: picked.first);
                          keyField.text = out.keys[out.site] ?? '';
                        },
                ),
                if (site == StreamSite.twitch && isIOS) ...[
                  const SizedBox(height: 16),
                  if (twitch.signedIn)
                    Row(
                      children: [
                        const Icon(Icons.check_circle_rounded, color: Color(0xFF9146FF), size: 20),
                        const SizedBox(width: 8),
                        Expanded(child: Text('Signed in as ${twitch.name ?? twitch.login}')),
                        TextButton(onPressed: busy ? null : twitch.signOut, child: const Text('Sign out')),
                      ],
                    )
                  else
                    FilledButton.icon(
                      style: FilledButton.styleFrom(backgroundColor: const Color(0xFF9146FF), foregroundColor: Colors.white),
                      onPressed: busy ? null : _twitchSignIn,
                      icon: const Icon(Icons.login_rounded),
                      label: const Text('Sign in with Twitch'),
                    ),
                  const SizedBox(height: 4),
                  Text(
                    twitch.signedIn
                        ? 'Your stream key came from Twitch, and your alerts come straight from Twitch.'
                        : 'Fills in your stream key for you, and gets your alerts straight from Twitch. Or paste the key below.',
                    style: TextStyle(color: mutedText, fontSize: 12),
                  ),
                ],
                if (site == StreamSite.other) ...[
                  const SizedBox(height: 16),
                  TextField(
                    controller: serverField,
                    enabled: !busy,
                    keyboardType: TextInputType.url,
                    autocorrect: false,
                    decoration: const InputDecoration(
                      labelText: 'Server address',
                      hintText: 'rtmp://…',
                    ),
                    onChanged: (v) => out.save(server: v),
                  ),
                ],
                const SizedBox(height: 16),
                TextField(
                  controller: keyField,
                  enabled: !busy,
                  obscureText: !showKey,
                  autocorrect: false,
                  enableSuggestions: false,
                  decoration: InputDecoration(
                    labelText: out.youtube && out.dual ? 'Wide stream key' : 'Stream key',
                    helperText: switch (site) {
                      StreamSite.twitch => 'Twitch: Creator Dashboard → Settings → Stream → Primary stream key.',
                      StreamSite.youtube => 'YouTube Studio: Create → Go live → Stream → Stream key.',
                      StreamSite.other => 'Leave it empty if the address already has it.',
                    },
                    helperMaxLines: 3,
                    suffixIcon: IconButton(
                      tooltip: showKey ? 'Hide' : 'Show',
                      icon: MotionIcon(showKey ? Icons.visibility_off_outlined : Icons.visibility_outlined),
                      onPressed: () => setState(() => showKey = !showKey),
                    ),
                  ),
                  onChanged: (v) => out.save(key: v),
                ),
                if (out.youtube && out.dual) ...[
                  const SizedBox(height: 12),
                  TextField(
                    controller: verticalKey,
                    enabled: !busy,
                    obscureText: true,
                    autocorrect: false,
                    enableSuggestions: false,
                    decoration: InputDecoration(
                      labelText: 'Vertical stream key',
                      helperText: 'Use the second key from YouTube Studio’s dual stream settings. '
                          '${out.replayEnabled ? 'Leave blank to stream only the wide scene. ' : ''}'
                          'Both feeds use about ${(out.quality.bitrate + out.portraitQuality.bitrate) ~/ 1000000} Mbit/s plus audio.',
                      helperMaxLines: 5,
                    ),
                  ),
                ],
                const SizedBox(height: 8),
                const Text(
                  'Your key stays on this phone. Don’t show it on stream: anyone with it can stream to your channel.',
                  style: TextStyle(color: mutedText, fontSize: 12),
                ),
              ],
            ),
          ),
        ]),
        if (!out.localOnly) SettingsSection('Quality', [
          for (final q in StreamQuality.values)
            ListTile(
              enabled: !busy,
              leading: MotionIcon(out.quality == q ? Icons.radio_button_checked : Icons.radio_button_unchecked),
              title: Text(q.label),
              subtitle: Text(
                '${(StreamOut.bitrateFor(site, q) / 1e6).toStringAsFixed(0)} Mbit/s'
                '${q.height > 1080 ? (site == StreamSite.twitch ? ' · sent to Twitch as 1080p' : ' · sharpest on YouTube') : ''}',
              ),
              onTap: () => out.save(quality: q),
            ),
        ]),
        if (isIOS)
          SettingsSection('Picture', [
            AppSwitchTile(
              value: out.flip,
              onChanged: out.setFlip,
              secondary: const Icon(Icons.screen_rotation_rounded),
              title: const Text('Turn the picture around'),
              subtitle: const Text('If your stream shows upside down. Works while live too.'),
            ),
            if ((out.localOnly || site == StreamSite.youtube) && out.captureQuality == StreamQuality.p1440fps60)
              AppSwitchTile(
                value: out.motionFilter,
                onChanged: busy ? null : (value) => setState(() => out.motionFilter = value),
                title: const Text('Reduce blocking in fast motion'),
                subtitle: const Text('Lightly smooth moving screen detail at 24 Mbit/s. Camera and overlays stay sharp.'),
              ),
            if (!out.localOnly) AppSwitchTile(
              value: out.recordClip || (busy && out.clipStatus == 'Recording the comparison clip'),
              onChanged: busy ? null : (value) => setState(() {
                out.recordClip = value;
                out.clipStatus = null;
              }),
              title: const Text('Save a comparison clip'),
              subtitle: const Text(
                'Next stream only. Saves up to 3 minutes of video without audio before YouTube processing. '
                'About 540 MB at 24 Mbit/s. Return to Destinova after streaming, then open Files → On My iPad → Destinova.',
              ),
            ),
            if (out.clipStatus case final message?)
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
                child: Text(message, style: TextStyle(color: mutedText)),
              ),
            ListTile(
              leading: const Icon(Icons.notifications_active_outlined),
              title: const Text('Alerts'),
              subtitle: const Text('Pop-ups for follows, subs, donations and more, from Streamlabs'),
              trailing: const Icon(Icons.chevron_right_rounded),
              onTap: () => Navigator.push(context, MaterialPageRoute<void>(builder: (_) => const StreamAlertsScreen())),
            ),
          ]),
        const Padding(
          padding: EdgeInsets.symmetric(horizontal: 4),
          child: Text(
            'Friends in your call are heard on the stream with game audio mode on (Voice & audio). Some games and '
            'apps don’t allow their sound to be recorded.',
            style: TextStyle(color: mutedText, fontSize: 12),
          ),
        ),
      ],
    );
  }
}
