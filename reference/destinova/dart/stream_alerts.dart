// Pop-up alerts on a stream from the phone (iPhone): follows, subscribers, members, donations, bits, raids and Super
// Chats on Twitch and YouTube, from Streamlabs. The screen extension listens to Streamlabs itself with the socket token
// and draws each pop-up into the picture (StreamAlerts in ios/Broadcast/SampleHandler.swift), so they show wherever
// the stream goes. Set up in Settings → Stream to Twitch or YouTube → Layout → Alerts (ui/stream_alerts_view.dart). Kept on the
// phone only.
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:path_provider/path_provider.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'state.dart' show builtInServer;

/// One kind of alert: its key (as the extension names Streamlabs' events), where it comes from, and its text.
class AlertKind {
  const AlertKind(this.key, this.label, this.text);
  final String key, label;

  /// The default text: {name}, {amount} and {months} are filled in.
  final String text;
}

const alertKinds = [
  AlertKind('follow', 'Twitch: new followers', '{name} just followed!'),
  AlertKind('subscription', 'Twitch: new subscribers', '{name} just subscribed!'),
  AlertKind('bits', 'Twitch: bits', '{name} cheered {amount} bits!'),
  AlertKind('raid', 'Twitch: raids', '{name} is raiding with {amount} viewers!'),
  AlertKind('youtube_follow', 'YouTube: new subscribers', '{name} just subscribed!'),
  AlertKind('youtube_subscription', 'YouTube: new members', '{name} just became a member!'),
  AlertKind('superchat', 'YouTube: Super Chats', '{name} sent a Super Chat of {amount}!'),
  AlertKind('donation', 'Streamlabs: donations', '{name} donated {amount}!'),
];

const alertStyles = ['Modern', 'Classic', 'Neon', 'Minimal'];

enum StreamColour {
  color('Accent', 0xFFC9F569),
  title('Title', 0xFFFFFFFF),
  message('Message', 0xFFE0E2DD),
  background('Background', 0xFF101210),
  border('Glow', 0xFFC9F569),
  chatName('Names', 0xFFC9F569),
  chatText('Messages', 0xFFFFFFFF),
  chatBackground('Background', 0xFF101210);

  const StreamColour(this.label, this.initial);
  final String label;
  final int initial;
}

const _prefix = 'streamOut.alerts.';

/// Only store fields that were changed. Unset fields follow the shared defaults.
class AlertProfile {
  AlertProfile._(this.owner, this.kind);
  final StreamAlerts owner;
  final AlertKind? kind;
  String get _scope => kind == null ? _prefix : '${_prefix}event.${kind!.key}.';
  String get _stem => kind == null ? 'stream_alert' : 'stream_alert_${kind!.key}';
  SharedPreferences? get _prefs => owner._prefs;
  AlertProfile get _defaults => owner.defaults;

  T? _own<T>(String field) => _prefs?.get('$_scope$field') as T?;
  T _value<T>(String field, T fallback) => _own<T>(field) ?? _defaults._own<T>(field) ?? fallback;
  int? get position => _own<int>('anchor');
  Future<void> setPosition(int? index) => _set('anchor', index);
  bool get customised => kind != null && (_prefs?.getKeys().any((key) => key.startsWith(_scope)) ?? false);
  String get style => _value('style', 'Modern');
  int get duration => _value('duration', 6);
  int get volume => _value('volume', 70);
  bool get speech => _value('speech', false);
  String get sound => _value('sound', 'Off');
  String get customName => _own<String>('customName') ?? '';
  AlertProfile get _audioOwner => _own<String>('sound') == null ? _defaults : this;
  String get activeName => _audioOwner.customName;
  File get soundFile => File('${owner._dir}/$_stem.audio');
  File get ownPicture => File('${owner._dir}/$_stem.png');
  bool get hasOwnPicture => _own<bool>('picture') != null;
  File? get picture {
    if (owner._dir == null) return null;
    if (kind != null && !hasOwnPicture) return _defaults.picture;
    return (_own<bool>('picture') ?? owner._legacyPicture) ? ownPicture : null;
  }

  int colour(StreamColour part, {String? previewStyle}) {
    final current = previewStyle ?? style;
    final followsAccent =
        part == StreamColour.border || (part == StreamColour.title && (current == 'Classic' || current == 'Neon'));
    return _value(part.name, followsAccent ? colour(StreamColour.color) : part.initial);
  }

  Future<void> _set(String field, Object? value) async {
    final prefs = await SharedPreferences.getInstance();
    final key = '$_scope$field';
    switch (value) {
      case null:
        await prefs.remove(key);
      case int n:
        await prefs.setInt(key, n);
      case bool flag:
        await prefs.setBool(key, flag);
      case String text:
        await prefs.setString(key, text);
      default:
        throw ArgumentError.value(value);
    }
    owner._changed();
  }

  Future<void> setColour(StreamColour part, int? rgb) => _set(part.name, rgb == null ? null : 0xFF000000 | rgb);

  Future<void> save({
    String? style,
    String? sound,
    String? customName,
    int? volume,
    int? duration,
    bool? speech,
  }) async {
    if (style != null) await _set('style', style);
    if (customName != null) await _set('customName', customName);
    if (sound != null) await _set('sound', sound);
    if (volume != null) await _set('volume', volume);
    if (duration != null) await _set('duration', duration);
    if (speech != null) await _set('speech', speech);
  }

  Future<void> inheritPicture() async {
    if (kind == null) return;
    await _set('picture', null);
    if (await ownPicture.exists()) await ownPicture.delete();
  }

  Future<void> reset() async {
    if (kind == null) return;
    final prefs = await SharedPreferences.getInstance();
    for (final key in prefs.getKeys().where((key) => key.startsWith(_scope)).toList()) {
      await prefs.remove(key);
    }
    for (final file in [ownPicture, soundFile]) {
      if (await file.exists()) await file.delete();
    }
    owner._changed();
  }

  Future<Uint8List?> audioBytes() async {
    if (sound == 'Chime') return (await rootBundle.load('assets/sounds/ping.wav')).buffer.asUint8List();
    final file = _audioOwner.soundFile;
    if (sound == 'Custom' && await file.exists()) return file.readAsBytes();
    return null;
  }

  Map<String, Object> forStream() => {
    'anchor': ?position,
    'style': style,
    'duration': duration,
    'volume': volume,
    'speech': speech && (kind?.key == 'donation' || kind?.key == 'superchat'),
    for (final part in StreamColour.values.where((c) => !c.name.startsWith('chat'))) part.name: colour(part),
    if (picture case final file?) 'image': file.uri.pathSegments.last,
    if (sound == 'Chime') 'audio': 'ping.wav',
    if (sound == 'Custom') ...{
      'audio': _audioOwner.soundFile.uri.pathSegments.last,
      'ext': activeName.split('.').last.toLowerCase(),
    },
  };

  /// Keep animated GIFs intact and downsample static artwork.
  Future<bool> setPicture(String? path) async {
    final file = ownPicture;
    if (path == null) {
      if (file.existsSync()) await file.delete();
      await _set("picture", false);
      return true;
    }
    try {
      final input = File(path);
      if (await input.length() > 5 * 1024 * 1024) return false;
      final bytes = await input.readAsBytes();
      final codec = await ui.instantiateImageCodec(bytes);
      if (codec.frameCount > 1 && bytes.length >= 3 && String.fromCharCodes(bytes.take(3)) == 'GIF') {
        codec.dispose();
        await file.writeAsBytes(bytes);
        await _set("picture", true);
        return true;
      }
      final frame = await codec.getNextFrame();
      codec.dispose();
      final image = frame.image;
      final scale = math.min(1.0, 300 / math.max(image.width, image.height));
      final w = math.max(1, (image.width * scale).round()), h = math.max(1, (image.height * scale).round());
      final recorder = ui.PictureRecorder();
      ui.Canvas(recorder).drawImageRect(
        image,
        ui.Rect.fromLTWH(0, 0, image.width.toDouble(), image.height.toDouble()),
        ui.Rect.fromLTWH(0, 0, w.toDouble(), h.toDouble()),
        ui.Paint()..filterQuality = ui.FilterQuality.high,
      );
      image.dispose();
      final picture = recorder.endRecording();
      final small = await picture.toImage(w, h);
      picture.dispose();
      final png = await small.toByteData(format: ui.ImageByteFormat.png);
      small.dispose();
      if (png == null) return false;
      await file.writeAsBytes(png.buffer.asUint8List());
      await _set("picture", true);
      return true;
    } catch (_) {
      return false;
    }
  }
}

class StreamAlerts extends ChangeNotifier {
  StreamAlerts._();
  static final instance = StreamAlerts._();

  String token = '';
  final enabled = <String, bool>{};
  final texts = <String, String>{};
  SharedPreferences? _prefs;
  String? _dir;
  bool _legacyPicture = false;
  late final defaults = AlertProfile._(this, null);
  late final _profiles = {for (final k in alertKinds) k.key: AlertProfile._(this, k)};
  AlertProfile profile(AlertKind? kind) => kind == null ? defaults : _profiles[kind.key]!;
  void _changed() => notifyListeners();

  /// Destinova's Streamlabs app; the code it sends back is swapped for the socket token by the server
  /// (server/app.mjs, /streamlabs-auth), which holds the app's secret.
  static const streamlabsClientId = '01a26ee6-5f48-73a1-a4f0-f5e54538bcba';

  /// Signs in with Streamlabs and keeps the socket token. Null when it worked (or was cancelled), else what to say.
  Future<String?> signInWithStreamlabs() async {
    final random = math.Random.secure();
    final state = List.generate(16, (_) => random.nextInt(256).toRadixString(16).padLeft(2, '0')).join();
    final url = Uri.https('streamlabs.com', '/api/v2.0/authorize', {
      'client_id': streamlabsClientId,
      'redirect_uri': '${builtInServer.replaceAll(RegExp(r'/+$'), '')}/streamlabs-auth',
      'response_type': 'code',
      'scope': 'socket.token',
      'state': state,
    });
    final String? back;
    try {
      back = await const MethodChannel('destinova/stream')
          .invokeMethod<String>('webAuth', {'url': '$url', 'scheme': 'destinova-streamlabs'});
    } catch (e) {
      return 'Streamlabs’ sign-in didn’t open: $e';
    }
    if (back == null) return null;
    final answer = Uri.parse(back).queryParameters;
    if (answer['state'] != state) return 'Streamlabs’ sign-in didn’t go through.';
    switch (answer['error']) {
      case null:
        break;
      case 'access_denied':
        return null;
      case 'not_set_up':
        return 'Signing in with Streamlabs isn’t set up on this server yet. Paste your socket token instead.';
      default:
        return 'Streamlabs’ sign-in didn’t go through (${answer['error']}). Try again, or paste your socket token.';
    }
    final token = answer['socket_token'] ?? '';
    if (token.isEmpty) return 'Streamlabs didn’t send a token.';
    await save(token: token);
    return null;
  }

  Future<void> load() async {
    if (_prefs != null) return;
    final prefs = await SharedPreferences.getInstance();
    _dir = (await getApplicationSupportDirectory()).path;
    _legacyPicture = defaults.ownPicture.existsSync();
    _prefs = prefs;
    token = prefs.getString('${_prefix}token') ?? '';
    for (final k in alertKinds) {
      enabled[k.key] = prefs.getBool('${_prefix}on.${k.key}') ?? true;
      texts[k.key] = prefs.getString('${_prefix}text.${k.key}') ?? k.text;
    }
    notifyListeners();
  }

  Future<void> save({String? token, String? kind, bool? on, String? text}) async {
    final prefs = await SharedPreferences.getInstance();
    if (token != null) {
      this.token = token.trim();
      await prefs.setString('${_prefix}token', this.token);
    }
    if (kind != null && on != null) {
      enabled[kind] = on;
      await prefs.setBool('${_prefix}on.$kind', on);
    }
    if (kind != null && text != null) {
      texts[kind] = text;
      await prefs.setString('${_prefix}text.$kind', text);
    }
    notifyListeners();
  }

  Future<Map<String, Object>?> forStream({required List<int>? bounds, required List<int>? chat}) async {
    await load();
    final on = {
      for (final k in alertKinds)
        if (enabled[k.key] ?? true) k.key: (texts[k.key] ?? k.text).trim().isEmpty ? k.text : texts[k.key]!,
    };
    if ((bounds == null || on.isEmpty) && chat == null) return null;
    return {
      if (bounds != null && on.isNotEmpty) ...{
        'token': token,
        'texts': on,
        'bounds': bounds,
        'profiles': {for (final key in on.keys) key: _profiles[key]!.forStream()},
      },
      'chat': ?chat,
      if (chat != null)
        for (final part in StreamColour.values.where((c) => c.name.startsWith('chat')))
          part.name: defaults.colour(part),
    };
  }
}
