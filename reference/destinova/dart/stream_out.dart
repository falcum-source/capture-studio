// Streaming your phone's screen to Twitch, YouTube or another site that takes RTMP, straight from the phone:
// Destinova's server isn't involved and the stream key never leaves the phone (it's kept in the app's own settings).
// The screen, the phone's sound (the game, and friends in the call in game audio mode) and your voice.
//  * Android: StreamService.kt and StreamSound.kt. It answers "started" once Android's prompt is answered, and sends
//    what the stream is doing ("state") and, with the replay buffer or the full recording on (ReplayRecorder.kt),
//    what they hold every second ("replay").
//  * iPhone: the screen extension streams (StreamOut in ios/Broadcast/SampleHandler.swift). The app writes down where
//    to (StreamOutBridge in ios/Runner/AppDelegate.swift) and opens iOS's Start Broadcast sheet; what the stream is
//    doing is asked every second ("status"), as iOS doesn't say whether the sheet was cancelled.
//
// The phone's screen recording is used by one thing at a time, so it can't run while you share your screen in a
// call (and the other way round).
import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:permission_handler/permission_handler.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'audio_mode.dart' show isAndroid, isIOS;
import 'device_heat.dart';
import 'stream_alerts.dart';
import 'stream_overlay.dart';
import 'twitch_sign_in.dart';

enum ReplayLayout { wide, vertical, both }

/// Where to stream to.
enum StreamSite {
  twitch('Twitch', 'rtmp://live.twitch.tv/app'),
  youtube('YouTube', 'rtmps://a.rtmps.youtube.com:443/live2'),
  other('your server', '');

  const StreamSite(this.label, this.server);
  final String label;

  /// The site's RTMP address, without the stream key ('' for [other]: you type it).
  final String server;
}

/// How the stream is sent: size, frames per second and its bitrate. The bitrate stays the same all the time (as OBS
/// does), high enough that fast games don't turn blocky. 1440p is sent even from a smaller screen: YouTube gives a
/// 1440p stream a better encoding, so it looks sharper than a 1080p one even when watched at 1080p.
// Bitrates: YouTube's recommended ones for HEVC (support.google.com/youtube/answer/2853702, Dec 2026).
enum StreamQuality {
  p720('720p, 30 fps', 1280, 720, 30, 6000000),
  p720fps60('720p, 60 fps', 1280, 720, 60, 6000000),
  p1080('1080p, 30 fps', 1920, 1080, 30, 10000000),
  p1080fps60('1080p, 60 fps', 1920, 1080, 60, 12000000),
  p1440('1440p, 30 fps', 2560, 1440, 30, 15000000),
  p1440fps60('1440p, 60 fps', 2560, 1440, 60, 24000000);

  const StreamQuality(this.label, this.width, this.height, this.fps, this.bitrate);
  final String label;
  final int width, height, fps, bitrate;
}

/// How the screen fills the output picture (iPhone).
enum StreamFit {
  stretch('Stretch'),
  crop('Crop'),
  bars('Black bars');

  const StreamFit(this.label);
  final String label;
}

/// Twitch's usual limit: every quality goes to Twitch as 1080p at most, at 6 Mbit/s (what Twitch recommends).
const twitchBitrate = 6000000;

class StreamOut extends ChangeNotifier {
  StreamOut._() {
    _channel.setMethodCallHandler((call) async {
      final before = _display;
      if (call.method == 'replay') {
        final info = Map<String, Object?>.from(call.arguments as Map)['replay'];
        if (info is Map) _replayInfo(info);
        if (_display != before) notifyListeners();
        return;
      }
      if (call.method != 'state') return;
      final map = Map<String, Object?>.from(call.arguments as Map);
      final next = map['state'] as String? ?? 'off';
      if (next == 'off') {
        error = map['error'] as String?;
        since = null;
        bitrate = null;
      } else {
        localOnly = next == 'local';
        if (next == 'live' || localOnly) since ??= DateTime.now();
        if (map['bitrate'] case final num b) bitrate = b.toInt();
      }
      state = next;
      if (_display != before) notifyListeners();
    });
  }

  static final instance = StreamOut._();
  static const _channel = MethodChannel('destinova/stream');

  /// On Android and the iPhone (live since Dec 14, 2026).
  static bool get available => isAndroid || isIOS;

  /// Whether your voice can be turned on and off while streaming (the iPhone's extension reads it once, at the start).
  static bool get micChangesLive => isAndroid;

  /// 'off', 'starting' (Android's prompt), 'connecting', 'live' or 'reconnecting'.
  String state = 'off';
  bool get on => state != 'off';

  /// Why the last stream stopped by itself (a wrong key, the connection lost); null when you stopped it.
  String? error;

  /// When it went live, and what it sends now (bits per second).
  DateTime? since;
  int? bitrate;

  /// Where the stream goes (for the page and the notification).
  StreamSite site = StreamSite.twitch;

  // Saved on the phone only.
  static const _siteKey = 'streamOut.site', _qualityKey = 'streamOut.quality', _micKey = 'streamOut.mic';
  static const _fitKey = 'streamOut.fit', _cleanKey = 'streamOut.clean';
  static const _voiceLevelKey = 'streamOut.voiceLevel', _soundLevelKey = 'streamOut.soundLevel';
  static const _flipKey = 'streamOut.flip';
  static String _keyKey(StreamSite s) => 'streamOut.key.${s.name}';
  static const _serverKey = 'streamOut.server';

  StreamQuality quality = StreamQuality.p720;
  StreamFit _wideFit = StreamFit.stretch, _verticalFit = StreamFit.bars;
  ReplayLayout _localLayout = ReplayLayout.wide, _streamLayout = ReplayLayout.wide;

  // The 2019 iPad (A10), mini 5 and Air 3 (A12), Wi-Fi and cellular.
  static const _ipads2019 = {'iPad7,11', 'iPad7,12', 'iPad11,1', 'iPad11,2', 'iPad11,3', 'iPad11,4'};
  bool preferLightCapture = false;

  StreamQuality localQuality = StreamQuality.p1440fps60;
  StreamQuality portraitQuality = StreamQuality.p1080fps60;
  StreamQuality get captureQuality => localOnly ? localQuality : quality;
  bool get youtube => isIOS && !localOnly && site == StreamSite.youtube;
  bool get canChooseLayout => isIOS && (replayEnabled || youtube);
  String? verticalStatus;

  Future<void> saveCaptureQuality(StreamQuality value, {bool secondary = false}) async {
    if (on || !isIOS) return;
    if (secondary) {
      portraitQuality = value;
    } else {
      localQuality = value;
    }
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(secondary ? 'streamOut.portraitQuality' : 'streamOut.localQuality', value.name);
  }

  // Switching from local capture to streaming shouldn't change the live scene.
  ReplayLayout get layout {
    if (!canChooseLayout) return ReplayLayout.wide;
    return localOnly ? _localLayout : _streamLayout;
  }

  bool get vertical => layout == ReplayLayout.vertical;
  bool get dual => layout == ReplayLayout.both;
  StreamFit get fit => vertical ? _verticalFit : _wideFit;
  StreamFit get verticalFit => _verticalFit;
  StreamOverlay get scene => vertical ? StreamOverlay.portrait : StreamOverlay.instance;

  Future<void> selectLayout(ReplayLayout value) async {
    if (on || !canChooseLayout) return;
    final local = localOnly;
    if (local) {
      _localLayout = value;
    } else {
      _streamLayout = value;
    }
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(local ? 'streamOut.localLayout' : 'streamOut.streamLayout', value.name);
  }

  bool mic = true;
  bool motionFilter = true;
  bool localOnly = false;
  bool replayEnabled = false;
  bool fullRecording = false;
  bool savePhotos = false;
  int replaySeconds = 60;
  int buffered = 0;
  bool replayFailed = false;
  String? replayStatus;
  String? exportStatus;
  static const lengths = [15, 30, 60, 120, 180, 300, 600];

  Future<void> replayLength(int seconds) async {
    if (on || !lengths.contains(seconds)) return;
    replaySeconds = seconds;
    notifyListeners();
    await (await SharedPreferences.getInstance()).setInt('streamOut.replaySeconds', seconds);
  }

  Future<bool> allowPhotos() async => await _channel.invokeMethod<bool>('replayPhotos') ?? false;

  Future<bool> saveReplay() async => await _channel.invokeMethod<bool>('saveReplay') ?? false;

  /// Android: the floating clip button over your game while the replay buffer runs (ClipBubble.kt). On by default;
  /// turned off, replays are saved from the notification only. It needs "Display over other apps"; [bubbleAllowed]
  /// is whether Android gave it.
  bool clipBubble = true;
  bool bubbleAllowed = false;

  /// Whether Android lets the button show; with [ask], opens Android's page to allow it when it doesn't.
  Future<bool> checkBubble({bool ask = false}) async {
    if (!isAndroid) return false;
    final allowed = await _channel.invokeMethod<bool>('bubbleAllowed', ask) ?? false;
    if (allowed != bubbleAllowed) {
      bubbleAllowed = allowed;
      notifyListeners();
    }
    return allowed;
  }

  Future<void> setClipBubble(bool value) async {
    clipBubble = value;
    notifyListeners();
    await (await SharedPreferences.getInstance()).setBool('streamOut.clipBubble', value);
    if (value) await checkBubble(ask: true);
    if (isAndroid && on && replayEnabled) await _channel.invokeMethod<bool>('bubble', value);
  }

  Future<void>? _exportRead;

  // The viewer can resume while the previous tick is still awaiting the exporter.
  Future<void> refreshExport() {
    if (!isIOS) return Future.value();
    return _exportRead ??= _readExport().whenComplete(() => _exportRead = null);
  }

  Future<void> _readExport() async {
    final value = await _channel.invokeMethod<String>('replayExport');
    if (value != exportStatus) {
      exportStatus = value;
      notifyListeners();
    }
  }

  // Consent applies to one broadcast only. Never persist this with stream settings.
  bool recordClip = false;
  String? clipStatus;

  /// Noise removal on your voice when you're not in a voice room (iPhone; in one, the call's clean-up is used).
  bool clean = true;

  /// Volumes on the stream (iPhone), 0 to 2 (1: as it is): your voice and the phone's own sound.
  double voiceLevel = 1, soundLevel = 1;

  /// iPhone: turn the screen picture around (upside down) on top of the phone's own turning, for when the game
  /// doesn't turn with the phone (rotation lock) and the stream comes out upside down. Changes live too.
  bool flip = false;
  final keys = <StreamSite, String>{};
  String server = '';
  bool _loaded = false;

  Future<void> load() async {
    if (_loaded) return;
    final prefs = await SharedPreferences.getInstance();
    final seconds = prefs.getInt('streamOut.replaySeconds');
    if (seconds != null && lengths.contains(seconds)) replaySeconds = seconds;
    clipBubble = prefs.getBool('streamOut.clipBubble') ?? true;
    if (clipBubble) unawaited(checkBubble());
    site = StreamSite.values.asNameMap()[prefs.getString(_siteKey)] ?? StreamSite.twitch;
    quality = StreamQuality.values.asNameMap()[prefs.getString(_qualityKey)] ?? StreamQuality.p720;
    mic = prefs.getBool(_micKey) ?? true;
    final qualities = StreamQuality.values.asNameMap();
    preferLightCapture = _ipads2019.contains(await DeviceHeat.model());
    localQuality = qualities[prefs.getString('streamOut.localQuality')] ??
        (preferLightCapture ? StreamQuality.p720 : StreamQuality.p1440fps60);
    portraitQuality = qualities[prefs.getString('streamOut.portraitQuality')] ??
        (preferLightCapture ? StreamQuality.p720 : StreamQuality.p1080fps60);
    final layouts = ReplayLayout.values.asNameMap();
    _localLayout = layouts[prefs.getString('streamOut.localLayout')] ?? ReplayLayout.wide;
    _streamLayout = layouts[prefs.getString('streamOut.streamLayout')] ?? ReplayLayout.wide;
    _verticalFit = StreamFit.values.asNameMap()[prefs.getString('$_fitKey.vertical')] ?? StreamFit.bars;
    _wideFit = StreamFit.values.asNameMap()[prefs.getString(_fitKey)] ?? StreamFit.stretch;
    clean = prefs.getBool(_cleanKey) ?? true;
    voiceLevel = prefs.getDouble(_voiceLevelKey) ?? 1;
    soundLevel = prefs.getDouble(_soundLevelKey) ?? 1;
    flip = prefs.getBool(_flipKey) ?? false;
    for (final s in StreamSite.values) {
      keys[s] = prefs.getString(_keyKey(s)) ?? '';
    }
    server = prefs.getString(_serverKey) ?? '';
    _loaded = true;
    // A stream may still be running from before (the page was closed and opened again).
    try {
      if (isIOS && !on) {
        final status = await _channel.invokeMapMethod<String, Object?>('status');
        final at = (status?['at'] as num?)?.toDouble() ?? 0;
        if (status != null && status['state'] != 'off' && DateTime.now().millisecondsSinceEpoch / 1000 - at < 10) {
          _watch();
          _applyStatus(status);
        }
      }
      if (isAndroid && await _channel.invokeMethod<bool>('streaming') == true && state == 'off') {
        localOnly = await _channel.invokeMethod<bool>('local') == true;
        state = localOnly ? 'local' : 'live';
        since ??= DateTime.now();
      }
    } catch (_) {}
    notifyListeners();
  }

  Future<void> save({StreamSite? site, StreamQuality? quality, StreamFit? fit, bool portrait = false, String? key, String? server}) async {
    final prefs = await SharedPreferences.getInstance();
    if (fit != null) {
      if (portrait) {
        _verticalFit = fit;
      } else {
        _wideFit = fit;
      }
      await prefs.setString(portrait ? '$_fitKey.vertical' : _fitKey, fit.name);
    }
    if (site != null) {
      this.site = site;
      await prefs.setString(_siteKey, site.name);
    }
    if (quality != null) {
      this.quality = quality;
      await prefs.setString(_qualityKey, quality.name);
    }
    if (key != null) {
      keys[this.site] = key.trim();
      await prefs.setString(_keyKey(this.site), key.trim());
    }
    if (server != null) {
      this.server = server.trim();
      await prefs.setString(_serverKey, server.trim());
    }
    notifyListeners();
  }

  /// Changes the volumes; [save] when the slider is let go. They apply while streaming too.
  Future<void> setLevels({double? voice, double? sound, bool save = false}) async {
    if (voice != null) voiceLevel = voice;
    if (sound != null) soundLevel = sound;
    notifyListeners();
    if (!save) return;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setDouble(_voiceLevelKey, voiceLevel);
    await prefs.setDouble(_soundLevelKey, soundLevel);
    await _sendLevels();
  }

  Future<void> _sendLevels() async {
    if (!isIOS) return;
    try {
      await _channel.invokeMethod('levels', {'voice': voiceLevel, 'sound': soundLevel, 'flip': flip});
    } catch (_) {}
  }

  Future<void> setFlip(bool on) async {
    flip = on;
    notifyListeners();
    await (await SharedPreferences.getInstance()).setBool(_flipKey, on);
    await _sendLevels();
  }

  Future<void> setClean(bool on) async {
    clean = on;
    notifyListeners();
    await (await SharedPreferences.getInstance()).setBool(_cleanKey, on);
  }

  /// Your voice on the stream (while streaming too).
  Future<void> setMic(bool on) async {
    mic = on;
    notifyListeners();
    await (await SharedPreferences.getInstance()).setBool(_micKey, on);
    try {
      if (isAndroid) await _channel.invokeMethod('mic', on);
    } catch (_) {}
  }

  /// The bitrate sent to [site]: the quality's, at most Twitch's limit there.
  static int bitrateFor(StreamSite site, StreamQuality q) =>
      site == StreamSite.twitch && q.bitrate > twitchBitrate ? twitchBitrate : q.bitrate;

  /// The picture's size sent to [site]: the quality's, at most 1080p on Twitch.
  static ({int width, int height}) sizeFor(StreamSite site, StreamQuality q) =>
      site == StreamSite.twitch && q.height > 1080 ? (width: 1920, height: 1080) : (width: q.width, height: q.height);

  ({int width, int height}) get captureSize {
    final size = sizeFor(localOnly ? StreamSite.youtube : site, captureQuality);
    return vertical ? (width: size.height, height: size.width) : size;
  }

  /// The full address the stream goes to, or null when something is missing.
  String? get address {
    final key = keys[site]?.trim() ?? '';
    final base = site == StreamSite.other ? server.trim() : site.server;
    if (base.isEmpty || !RegExp(r'^rtmps?://', caseSensitive: false).hasMatch(base)) return null;
    if (key.isEmpty) return site == StreamSite.other ? base : null;
    return '${base.replaceAll(RegExp(r'/+$'), '')}/$key';
  }

  Future<void> applyScene() async {
    final size = captureSize;
    final scene = await this.scene.output(size.width, size.height, refresh: false);
    if (state != 'live') throw StateError('Stream ended');
    await _channel.invokeMethod<void>('scene', scene);
  }

  /// Starts streaming: the phone asks first. Null when it started (or is waiting for the person's yes), else what to
  /// tell the person. [inVoice]: whether you're in a voice room (your voice then comes from the call).
  /// [noWatermark]: a member's (shop.mjs): no "Powered by Destinova" anywhere.
  Future<String?> start({bool inVoice = false, String verticalKey = '', bool noWatermark = false}) async {
    if (on) return null;
    if (localOnly && !replayEnabled && !fullRecording) return 'Enable replay or full recording first.';
    final secondKey = youtube && dual ? verticalKey.trim() : '';
    if (dual && !replayEnabled && secondKey.isEmpty) return 'Enter a vertical YouTube stream key or enable replays.';
    if (secondKey.isNotEmpty && secondKey == keys[site]?.trim()) return 'Use a different key for the vertical stream.';
    final url = localOnly ? '' : address;
    if (url == null) {
      return site == StreamSite.other ? 'Type the server’s rtmp:// address first.' : 'Paste your stream key first.';
    }
    // Android: your voice and the phone's sound both need the microphone permission. (iOS asks by itself.)
    if (isAndroid && !(await Permission.microphone.request()).isGranted) {
      return 'Destinova needs the microphone permission for the stream’s sound.';
    }
    error = null;
    clipStatus = null;
    verticalStatus = null;
    replayStatus = null;
    exportStatus = null;
    buffered = 0;
    replayFailed = false;
    state = 'starting';
    notifyListeners();
    // The iPhone's extension takes the address and the key apart.
    final cut = url.lastIndexOf('/');
    try {
      if (isIOS) await _micChannel.invokeMethod('streamVoice', mic);
      await _sendLevels();
      // The layout's pictures and text, drawn at the stream's size (the extension lays it over the screen).
      final target = localOnly ? StreamSite.youtube : site;
      final preset = captureQuality;
      final size = captureSize;
      final layers = await scene.output(size.width, size.height);
      // "Powered by Destinova" is only for streams, and not a member's: Replay only (nothing streamed) records
      // without it. While streaming, the replay keeps the stream's own encoded frames, so it shows there too (leaving
      // it out would need a second encoder).
      final watermark = !localOnly && !noWatermark;
      final badge = isIOS && watermark ? await StreamOverlay.renderBadge(size.width, size.height) : null;
      final portrait = StreamOverlay.portrait;
      final secondWidth = portraitQuality.height;
      final secondHeight = portraitQuality.width;
      final second = dual ? await portrait.output(secondWidth, secondHeight) : null;
      final secondBadge = dual && watermark ? await StreamOverlay.renderBadge(secondWidth, secondHeight) : null;
      List<int>? bounds(String kind) {
        final item = scene.source(kind);
        return item != null && item.visible ? item.rect(size.width, size.height) : null;
      }
      final alerts = isIOS && !localOnly ? await StreamAlerts.instance.forStream(
        bounds: bounds('alerts'), chat: site == StreamSite.twitch ? bounds('chat') : null,
      ) : null;
      // Signed in with Twitch: its alerts come straight from Twitch.
      if (alerts != null && site == StreamSite.twitch && await TwitchAccount.instance.check()) {
        if (TwitchAccount.instance.forAlerts() case final twitch?) alerts['twitch'] = twitch;
      }
      final answer = await _channel.invokeMethod<String>('start', {
        if (!localOnly) 'url': isIOS ? url.substring(0, cut) : url,
        if (isIOS && !localOnly) 'name': url.substring(cut + 1),
        if (isIOS) 'localOnly': localOnly,
        'replaySeconds': replayEnabled ? replaySeconds : 0,
        if (dual) ...{
          'dualReplay': replayEnabled,
          if (preferLightCapture) 'limitCaptureBuffers': true,
          'vertical1080': portraitQuality == StreamQuality.p1080fps60,
          if (secondKey.isNotEmpty) 'verticalKey': secondKey,
          'verticalFit': verticalFit.name,
          'verticalCameras': second?['cameras'],
          if (second?['overlay'] != null) 'verticalOverlay': second!['overlay'],
          if (second?['overlayRect'] != null) 'verticalOverlayRect': second!['overlayRect'],
          if (second?['screenRect'] != null) 'verticalScreenRect': second!['screenRect'],
          if (secondBadge != null) 'verticalBadge': secondBadge.png,
          if (secondBadge != null) 'verticalBadgeRect': secondBadge.rect,
        },
        'fullRecording': fullRecording,
        if (isAndroid) 'clipBubble': clipBubble && replayEnabled,
        if (isIOS) 'savePhotos': savePhotos,
        // Out of voice your voice comes from the sheet's own microphone button.
        if (isIOS) 'micButton': mic && !inVoice,
        'where': localOnly ? 'Local capture' : site.label,
        'width': size.width,
        'height': size.height,
        'fps': preset.fps,
        'bitrate': bitrateFor(target, preset),
        'mic': mic,
        if (isIOS) 'fit': fit.name,
        if (isIOS) 'recordClip': !localOnly && recordClip,
        if (isIOS) 'motionFilter': target == StreamSite.youtube && preset == StreamQuality.p1440fps60 && motionFilter,
        if (isIOS) 'clean': clean,
        // YouTube takes HEVC (the extension uses it when the phone encodes it in hardware); Twitch only H.264.
        if (isIOS) 'hevc': target == StreamSite.youtube,
        ...layers,
        if (badge != null) 'badge': badge.png,
        if (badge != null) 'badgeRect': badge.rect,
        'alerts': ?alerts,
      });
      if (answer == 'armed') {
        recordClip = false;
        notifyListeners();
        _watch();
        return null;
      }
      if (answer == 'started') {
        if (state == 'starting') state = 'connecting';
        notifyListeners();
        return null;
      }
      if (state == 'starting') state = 'off';
      notifyListeners();
      if (answer == 'declined') return null;
      if (answer == 'busy') return 'A stream is already starting.';
      return 'The stream didn’t start: ${answer?.replaceFirst('error: ', '') ?? 'no answer'}';
    } catch (e) {
      if (state == 'starting') state = 'off';
      notifyListeners();
      return 'The stream didn’t start: $e';
    }
  }

  /// The last stream's readings from the screen extension (iPhone), for the performance report.
  String? lastStats;

  Future<void> loadStats() async {
    if (!isIOS) return;
    try {
      lastStats = await _channel.invokeMethod<String>('stats');
    } catch (_) {}
  }

  /// A made-up alert on the stream (iPhone, while live), to see how they look.
  Future<void> testAlert([String? kind]) async {
    try {
      await _channel.invokeMethod('testAlert', kind);
    } catch (_) {}
  }

  Future<void> stop() async {
    try {
      await _channel.invokeMethod('stop');
    } catch (_) {}
    // The iPhone, before Start Broadcast was tapped: nothing runs yet.
    if (isIOS && state == 'starting') _ended(null);
  }

  // The iPhone: what the extension says the stream is doing, asked every second.
  static const _micChannel = MethodChannel('destinova/mic');
  Timer? _watching;
  DateTime? _armedAt;

  void _watch() {
    _armedAt = DateTime.now();
    _watching?.cancel();
    _watching = Timer.periodic(const Duration(seconds: 1), (_) => unawaited(_check()));
  }

  // Elapsed time has its own visible UI clock. An unchanged extension heartbeat
  // should not also rebuild every listener on the stream screen.
  (String, bool, DateTime?, int?, String?, int, bool, int, bool, bool, String?, bool, String?, String?, String?)
  get _display => (state, localOnly, since, bitrate, clipStatus, buffered, replayEnabled, replaySeconds,
      fullRecording, savePhotos, replayStatus, replayFailed, verticalStatus, exportStatus, error);

  Timer? _checking;

  Future<void> _check() async {
    final watch = _watching;
    if (watch == null || _checking == watch) return;
    _checking = watch;
    Map<Object?, Object?>? status;
    try {
      status = await _channel.invokeMethod<Map<Object?, Object?>>('status');
    } catch (_) {
      return;
    } finally {
      if (_checking == watch) _checking = null;
    }
    if (watch != _watching) return;
    if (status == null) {
      // Not started (yet): the sheet may have been cancelled. The extension takes a start up to two minutes later.
      if (state == 'starting' && DateTime.now().difference(_armedAt!) > const Duration(seconds: 120)) _ended(null);
      return;
    }
    final before = _display;
    _applyStatus(status);
    if (_display != before && _watching == watch) notifyListeners();
  }

  // Restore from the same heartbeat that proved capture is active. The
  // caller handles notifications, except when _ended stops the watcher.
  void _applyStatus(Map<Object?, Object?> status) {
    if (status['exportStatus'] case final String message) exportStatus = message;
    verticalStatus = status['verticalStatus'] as String?;
    clipStatus = status['clip'] as String?;
    if (status['replay'] case final Map<Object?, Object?> info) _replayInfo(info);
    final next = status['state'] as String? ?? 'off';
    final at = (status['at'] as num?)?.toDouble() ?? 0;
    if (next == 'off') return _ended(status['error'] as String?);
    // The extension writes every two seconds: silence means iOS closed it.
    if (DateTime.now().millisecondsSinceEpoch / 1000 - at > 10) return _ended('The stream stopped.');
    localOnly = next == 'local';
    if (next == 'live' || localOnly) since ??= DateTime.now();
    if (status['bitrate'] case final num b) bitrate = b.toInt();
    state = next;
  }

  /// What the replay buffer and the full recording hold and say (from the iPhone's extension or Android's service).
  void _replayInfo(Map<Object?, Object?> info) {
    replayStatus = info['message'] as String?;
    // Android: the full recording's last word comes after the capture ended; the settings stay as they were.
    if (isAndroid && !on) return;
    buffered = info['buffered'] as int? ?? 0;
    final duration = info['seconds'] as int? ?? 0;
    replayEnabled = duration > 0;
    if (replayEnabled) replaySeconds = duration;
    fullRecording = info['full'] == true;
    if (isIOS) savePhotos = info['photos'] == true;
    replayFailed = info['failed'] == true;
  }

  void _ended(String? why) {
    _watching?.cancel();
    _watching = null;
    error = why;
    since = null;
    bitrate = null;
    state = 'off';
    notifyListeners();
    if (isIOS) {
      unawaited(_channel.invokeMethod('disarm').catchError((Object _) {}));
      unawaited(_micChannel.invokeMethod('streamVoice', false).catchError((Object _) {}));
    }
  }
}
