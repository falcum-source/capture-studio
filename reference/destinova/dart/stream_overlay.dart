// The stream's layout (mobile, Settings → Stream to Twitch or YouTube → Layout): pictures and text placed on top of
// the screen, like an overlay in OBS. Edited in ui/stream_overlay_editor.dart. When the stream starts, the app draws
// them into one picture (render) that the screen extension lays over every frame (StreamPicture in
// ios/Broadcast/SampleHandler.swift). Kept on the phone only: the layout in the app's settings, the pictures in the
// app's own folder.
import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/painting.dart';
import 'package:flutter/services.dart' show MethodChannel, rootBundle;
import 'package:path_provider/path_provider.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'image_resources.dart';

/// One picture or text on the stream. Places and sizes are parts of the stream's picture (0 to 1), so a layout looks
/// the same at 720p and 1080p.
class OverlayItem {
  OverlayItem({
    required this.id,
    required this.kind,
    this.visible = true,
    this.name = '',
    this.file = '',
    this.text = '',
    this.url = '',
    this.color = 0xFFFFFFFF,
    this.aspect = 1,
    this.x = 0.05,
    this.y = 0.05,
    this.size = 0.2,
    this.before,
  });

  final String id;

  /// 'image', 'text', 'web' (a web page, drawn into a picture: see [StreamOverlay.addWeb]), 'camera' (a live
  /// webcam from VDO.Ninja, received by the stream itself: see [VdoNinjaLink]) or 'screen' (the phone's or iPad's own
  /// screen, which the stream captures: always in the first scene, see [StreamOverlay.screenLocked]).
  final String kind;
  bool visible;
  String name;

  String get label => name.isNotEmpty
      ? name
      : switch (kind) {
          'camera' => 'Webcam',
          'screen' => screenName,
          'web' => 'Web page',
          'alerts' => 'Alerts',
          'chat' => 'Twitch chat',
          'image' => 'Picture',
          _ => text,
        };

  /// A web page's address.
  String url;

  /// A picture's file name in the layout's folder.
  final String file;
  String text;
  int color;

  /// A picture's width / height (changed by [StreamOverlay.toggleFull], which stretches a source over the stream).
  double aspect;

  /// Where the source was before it was stretched over the whole stream: [x, y, size, aspect].
  List<double>? before;

  /// What this device's own screen is called in the sources.
  static String get screenName {
    final views = ui.PlatformDispatcher.instance.views;
    final view = views.isEmpty ? null : views.first;
    final tablet = view != null && (view.physicalSize / view.devicePixelRatio).shortestSide >= 600;
    if (!kIsWeb && Platform.isIOS) return tablet ? 'iPad screen' : 'iPhone screen';
    return tablet ? 'Tablet screen' : 'Phone screen';
  }

  /// The top left corner, as a part of the stream's width and height.
  double x, y;

  /// The height (a picture's, or the text's letters), as a part of the stream's height.
  double size;

  /// Shown as a picture (a picture, or a web page's drawing).
  bool get isImage => kind == 'image' || kind == 'web';
  bool get isWeb => kind == 'web';
  bool get isCamera => kind == 'camera';
  bool get isScreen => kind == 'screen';

  /// Placed and sized as a box ([aspect] wide for each 1 high): a picture, a web page, a camera or the screen.
  bool get isBox => isImage || isCamera || isLive || isScreen;

  /// Drawn by the stream itself (live), not into the layout's picture.
  bool get drawnLive => isCamera || isLive || isScreen;

  /// Can be stretched over the whole stream.
  bool get canFill => isImage || isCamera || isScreen;

  /// Layers the stream draws underneath the rest: the screen, then webcams, then everything else.
  int get layer => isScreen ? 0 : (isCamera ? 1 : 2);
  bool get isLive => kind == 'alerts' || kind == 'chat';

  /// Anchor the source in a 3 × 3 grid, leaving a small inset where space permits.
  (double, double) placement(int index, {double canvasAspect = 16 / 9}) {
    double offset(double free, int step) {
      final margin = math.min(.05, free / 2);
      return [margin, free / 2, free - margin][step];
    }
    return (offset(math.max(0, 1 - size * aspect / canvasAspect), index % 3), offset(1 - size, index ~/ 3));
  }

  List<int> rect(int width, int height) => [
    (x * width).round(),
    (y * height).round(),
    (size * height * aspect).round(),
    (size * height).round(),
  ];

  Map<String, Object> toJson() => {
    'id': id,
    'kind': kind,
    'visible': visible,
    'name': name,
    'file': file,
    'text': text,
    'url': url,
    'color': color,
    'aspect': aspect,
    'x': x,
    'y': y,
    'size': size,
    'before': ?before,
  };

  static OverlayItem? fromJson(Object? json) {
    if (json is! Map) return null;
    num n(String k, num d) => json[k] is num ? json[k] as num : d;
    return OverlayItem(
      id: '${json['id'] ?? DateTime.now().microsecondsSinceEpoch}',
      visible: json['visible'] != false,
      name: '${json['name'] ?? ''}',
      kind: const ['image', 'web', 'camera', 'alerts', 'chat', 'screen'].contains(json['kind']) ? '${json['kind']}' : 'text',
      file: '${json['file'] ?? ''}',
      text: '${json['text'] ?? ''}',
      url: '${json['url'] ?? ''}',
      color: n('color', 0xFFFFFFFF).toInt(),
      aspect: n('aspect', 1).toDouble(),
      x: n('x', 0.05).toDouble(),
      y: n('y', 0.05).toDouble(),
      size: n('size', 0.2).toDouble(),
      before: json['before'] is List && (json['before'] as List).length == 4 && (json['before'] as List).every((v) => v is num)
          ? [for (final v in json['before'] as List) (v as num).toDouble()]
          : null,
    );
  }

  /// The text's look on the stream; [height]: the stream's height in pixels (or the preview's).
  TextStyle textStyle(double height) => TextStyle(
    color: Color(color),
    fontSize: math.max(1, size * height),
    fontWeight: FontWeight.w800,
    height: 1.1,
    shadows: [Shadow(color: const Color(0xCC000000), blurRadius: size * height * 0.12, offset: Offset.zero)],
  );
}

class StreamScene {
  StreamScene(this.name, this.items);
  String name;
  final List<OverlayItem> items;

  Map<String, Object> toJson() => {'name': name, 'items': items.map((i) => i.toJson()).toList()};

  static StreamScene decode(String name, List data) {
    final items = data.map(OverlayItem.fromJson).whereType<OverlayItem>().toList();
    // The broadcast draws the screen, then webcams, below the single rendered overlay.
    return StreamScene(name, [for (var layer = 0; layer < 3; layer++) ...items.where((i) => i.layer == layer)]);
  }
}

class StreamOverlay extends ChangeNotifier {
  StreamOverlay._(this.vertical);
  static final instance = StreamOverlay._(false);
  static final portrait = StreamOverlay._(true);

  final bool vertical;
  double get aspect => webWidth / webHeight;
  String get _key => vertical ? 'streamOut.overlay.vertical' : 'streamOut.overlay';
  @visibleForTesting
  StreamOverlay.forTest() : vertical = false;

  final scenes = [StreamScene('Scene 1', [])];
  int _index = 0;
  StreamScene get active => scenes[_index];
  List<OverlayItem> get items => active.items;
  Future<void>? _loading;
  bool _loaded = false;
  Directory? _dir;

  /// Where the layout's pictures are kept.
  Future<Directory> folder() async {
    final dir = _dir ??= Directory('${(await getApplicationSupportDirectory()).path}/stream_overlay');
    if (!dir.existsSync()) await dir.create(recursive: true);
    return dir;
  }

  Future<void> load() => _loaded ? Future<void>.value() : (_loading ??= _load());

  Future<void> _load() async {
    final prefs = await SharedPreferences.getInstance();
    final raw = prefs.getString(_key);
    if (raw != null) {
      try {
        final data = jsonDecode(raw);
        if (data is List) {
          scenes[0] = StreamScene.decode('Scene 1', data);
        } else if (data is Map && data['scenes'] is List) {
          final restored = [
            for (final scene in data['scenes'] as List)
              if (scene is Map && scene['items'] is List)
                StreamScene.decode('${scene['name'] ?? 'Scene'}', scene['items'] as List),
          ];
          if (restored.isNotEmpty) {
            scenes
              ..clear()
              ..addAll(restored);
            if (data['active'] is int) _index = (data['active'] as int).clamp(0, scenes.length - 1);
          }
        }
      } on FormatException {
        // Keep the empty scene if the saved JSON was truncated.
      }
    }
    // Older layouts always had alerts, positioned separately.
    if (!vertical && !prefs.containsKey('$_key.sources')) {
      final position = prefs.getString('streamOut.alerts.position');
      final configured = prefs.getKeys().any((key) => key.startsWith('streamOut.alerts.')) ||
          prefs.containsKey('streamOut.twitch.token');
      if (configured && source('alerts') == null) {
        items.add(_alerts(position));
      }
      if (configured) await prefs.setString(_key, jsonEncode({'active': _index, 'scenes': scenes}));
      await prefs.setBool('$_key.sources', true);
    }
    _ensureScreen();
    _loaded = true;
    notifyListeners();
  }

  Future<void> save() async {
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(_key, jsonEncode({'active': _index, 'scenes': scenes}));
  }

  Future<void> select(StreamScene scene) async {
    _index = scenes.indexOf(scene);
    await save();
  }

  Future<void> create(String name, {bool duplicate = false}) {
    final scene =
        duplicate ? StreamScene.decode(name, items.map((i) => i.toJson()).toList()) : StreamScene(name, [_screen()]);
    scenes.add(scene);
    return select(scene);
  }

  Future<void> deleteActive() async {
    if (scenes.length == 1) return;
    final removed = scenes.removeAt(_index);
    _index = math.min(_index, scenes.length - 1);
    _ensureScreen();
    await save();
    for (final item in removed.items) {
      await _deleteUnused(item);
    }
  }

  bool canMove(OverlayItem item, int delta) {
    final index = items.indexOf(item) + delta;
    return !item.isScreen && index >= 0 && index < items.length && items[index].layer == item.layer;
  }

  /// The screen the stream captures, filling the stream at first.
  OverlayItem _screen() => OverlayItem(id: 'screen', kind: 'screen', aspect: aspect, x: 0, y: 0, size: 1);

  /// The first scene always has the screen (it can be moved, resized or hidden there, not removed).
  void _ensureScreen() {
    final first = scenes.first.items;
    if (!first.any((i) => i.isScreen)) first.insert(0, _screen());
  }

  /// The screen can't be removed from the first scene.
  bool screenLocked(OverlayItem item) => item.isScreen && scenes.first.items.contains(item);

  /// Puts the screen back in a scene that doesn't have it.
  OverlayItem addScreen() {
    final existing = source('screen');
    if (existing != null) return existing;
    final item = _screen();
    items.insert(0, item);
    unawaited(save());
    return item;
  }

  /// Whether a source covers the whole stream.
  bool isFull(OverlayItem item) =>
      item.x.abs() < .001 && item.y.abs() < .001 && (item.size - 1).abs() < .001 && (item.aspect - aspect).abs() < .001;

  /// Stretches a source over the whole stream, or puts it back where it was before.
  void toggleFull(OverlayItem item) {
    if (!item.canFill) return;
    final before = item.before;
    if (isFull(item) && before != null) {
      item
        ..x = before[0]
        ..y = before[1]
        ..size = before[2]
        ..aspect = before[3]
        ..before = null;
    } else if (!isFull(item)) {
      item
        ..before = [item.x, item.y, item.size, item.aspect]
        ..x = 0
        ..y = 0
        ..size = 1
        ..aspect = aspect;
    }
    unawaited(save());
  }

  void move(OverlayItem item, int delta) {
    if (!canMove(item, delta)) return;
    final index = items.indexOf(item);
    items.removeAt(index);
    items.insert(index + delta, item);
    unawaited(save());
  }

  /// Adds a picture from the phone (a copy is kept, so it stays when the original is deleted).
  Future<OverlayItem?> addImage(String path) async {
    final target = active;
    final bytes = await File(path).readAsBytes();
    final ui.Image image;
    try {
      image = await _decode(bytes);
    } catch (_) {
      return null;
    }
    final aspect = image.width / math.max(1, image.height);
    image.dispose();
    final id = '${DateTime.now().microsecondsSinceEpoch}';
    final dot = path.lastIndexOf('.');
    final ext = dot >= 0 && path.length - dot <= 5 ? path.substring(dot).toLowerCase() : '.png';
    final file = '$id$ext';
    await File('${(await folder()).path}/$file').writeAsBytes(bytes);
    // A wide picture (a banner) starts lower than a square one (a logo).
    final item = OverlayItem(id: id, kind: 'image', file: file, aspect: aspect, size: aspect > 2.5 ? 0.12 : 0.25);
    if (!scenes.contains(target)) {
      await _deleteUnused(item);
      return null;
    }
    target.items.add(item);
    await save();
    return item;
  }

  static const _channel = MethodChannel('destinova/stream');

  /// The size web pages are laid out at (CSS pixels), as in OBS: most stream overlays are made for 1920x1080.
  int get webWidth => vertical ? 1080 : 1920;
  int get webHeight => vertical ? 1920 : 1080;

  /// Draws a web page into a see-through picture (the iPhone's web view; the stream can't run a browser itself).
  Future<Uint8List?> _snapshot(String url) async {
    try {
      return await _channel
          .invokeMethod<Uint8List>('snapshotWeb', {'url': url, 'width': webWidth, 'height': webHeight})
          .timeout(const Duration(seconds: 20));
    } catch (_) {
      return null;
    }
  }

  /// Adds a web page (a browser overlay: a banner, a goal, a widget from StreamElements or Streamlabs), filling the
  /// stream at first. It's drawn now and again each time you go live, and shows as that picture: what the page draws
  /// later (moving things, alerts) doesn't reach the stream. Null when it couldn't be loaded.
  Future<OverlayItem?> addWeb(String url) async {
    final target = active;
    var address = url.trim();
    if (!address.contains('://')) address = 'https://$address';
    final png = await _snapshot(address);
    if (png == null) return null;
    final id = '${DateTime.now().microsecondsSinceEpoch}';
    await File('${(await folder()).path}/$id.png').writeAsBytes(png);
    final item = OverlayItem(
      id: id,
      kind: 'web',
      file: '$id.png',
      url: address,
      aspect: aspect,
      x: 0,
      y: 0,
      size: 1,
    );
    if (!scenes.contains(target)) {
      await _deleteUnused(item);
      return null;
    }
    target.items.add(item);
    await save();
    return item;
  }

  /// Draws the web pages again (before going live), keeping the old drawing of one that doesn't load.
  Future<void> refreshWeb([List<OverlayItem>? sources]) async {
    final pages = (sources ?? items).where((i) => i.isWeb && i.url.isNotEmpty).toList();
    if (pages.isEmpty) return;
    final dir = await folder();
    for (final i in pages) {
      final png = await _snapshot(i.url);
      if (png != null) await File('${dir.path}/${i.file}').writeAsBytes(png);
    }
  }

  /// Adds a live webcam from a VDO.Ninja link (16:9, a quarter of the stream's height, at the bottom left).
  OverlayItem addCamera(VdoNinjaLink link) {
    final count = items.where((i) => i.isCamera).length;
    final at = items.where((i) => i.layer <= 1).length;
    final item = OverlayItem(
      id: '${DateTime.now().microsecondsSinceEpoch}',
      kind: 'camera',
      name: 'Webcam ${count + 1}',
      url: link.url,
      aspect: 16 / 9,
      x: 0.02 + (count % 3) * 0.34,
      y: 0.71 - (count ~/ 3 % 3) * 0.34,
      size: 0.27,
    );
    items.insert(at, item);
    unawaited(save());
    return item;
  }

  /// The live cameras for the stream, in pixels from the top left at the stream's size; the stream draws them under
  /// the rest of the layout.
  List<Map<String, Object>> _cameras(List<OverlayItem> items, int width, int height) {
    return [
      for (final i in items.where((i) => i.isCamera))
        if (VdoNinjaLink.parse(i.url) case final link?)
          {
            'view': link.view,
            'password': link.password,
            'rect': [
              (i.x * width).round(),
              (i.y * height).round(),
              (i.size * height * i.aspect).round(),
              (i.size * height).round(),
            ],
          },
    ];
  }

  OverlayItem? source(String kind) => items.where((i) => i.kind == kind).firstOrNull;

  OverlayItem _alerts(String? position) => OverlayItem(
    id: 'alerts',
    kind: 'alerts',
    size: .3,
    aspect: 3,
    x: .246875,
    y: switch (position) {
      'center' => .35,
      'bottom' => .65,
      _ => .05,
    },
  );

  OverlayItem addLive(String kind) {
    final existing = source(kind);
    if (existing != null) return existing;
    final item = kind == 'alerts'
        ? _alerts(null)
        : OverlayItem(id: 'chat', kind: 'chat', size: .42, aspect: 1.25, x: .03, y: .53);
    items.add(item);
    unawaited(save());
    return item;
  }

  OverlayItem addText(String text) {
    final item = OverlayItem(id: '${DateTime.now().microsecondsSinceEpoch}', kind: 'text', text: text, size: 0.07);
    items.add(item);
    unawaited(save());
    return item;
  }

  Future<void> remove(OverlayItem item) async {
    if (screenLocked(item)) return;
    items.remove(item);
    await save();
    await _deleteUnused(item);
  }

  Future<void> _deleteUnused(OverlayItem item) async {
    if (item.isImage && item.file.isNotEmpty && !scenes.any((s) => s.items.any((i) => i.file == item.file))) {
      try {
        await File('${(await folder()).path}/${item.file}').delete();
      } catch (_) {}
    }
  }

  // Freeze both layers before waiting for web snapshots or image decoding.
  Future<Map<String, Object>> output(int width, int height, {bool refresh = true}) async {
    await load();
    final sources = [
      for (final i in items)
        if (i.visible) OverlayItem.fromJson(i.toJson())!,
    ];
    final screen = items.where((i) => i.isScreen && !(i.visible && isFull(i))).firstOrNull;
    final screenRect = screen == null ? null : screen.visible ? screen.rect(width, height) : const [0, 0, 0, 0];
    if (refresh) await refreshWeb(sources);
    final layer = await _render(sources, width, height);
    // Where the screen goes, in pixels from the top left; [0, 0, 0, 0] when it's hidden. Left out when it fills the
    // stream (or a scene doesn't have it): the stream then draws the screen as it always has.
    return {
      if (layer != null) 'overlay': layer.png,
      if (layer != null) 'overlayRect': layer.rect,
      'cameras': _cameras(sources, width, height),
      'screenRect': ?screenRect,
    };
  }

  /// The layout drawn at the stream's size, cut to the part that has something in it: a PNG and where it goes
  /// ([x, y, width, height] in pixels from the top left). Null when the layout is empty.
  Future<({Uint8List png, List<int> rect})?> _render(List<OverlayItem> items, int width, int height) async {
    if (items.every((i) => i.drawnLive)) return null;
    final images = <String, ui.Image>{};
    final placed = <(OverlayItem, Rect, TextPainter?)>[];
    try {
      final canvasRect = Rect.fromLTWH(0, 0, width.toDouble(), height.toDouble());
      Directory? dir;
      for (final i in items) {
        if (i.drawnLive) continue;
        final at = Offset(i.x * width, i.y * height);
        final h = i.size * height;
        if (i.isImage) {
          final rect = at & Size(h * i.aspect, h);
          if (!rect.overlaps(canvasRect)) continue;
          if (!images.containsKey(i.file)) {
            dir ??= await folder();
            try {
              images[i.file] = await _decode(await File('${dir.path}/${i.file}').readAsBytes());
            } catch (_) {
              continue;
            }
          }
          placed.add((i, rect, null));
        } else if (i.text.trim().isNotEmpty) {
          final painter = TextPainter(
            text: TextSpan(text: i.text, style: i.textStyle(height.toDouble())),
            textDirection: TextDirection.ltr,
          )..layout();
          placed.add((i, (at & painter.size).inflate(h * 0.25), painter));
        }
      }
      return await _draw(placed, images, canvasRect);
    } finally {
      for (final im in images.values) {
        im.dispose();
      }
      for (final (_, _, painter) in placed) {
        painter?.dispose();
      }
    }
  }

  Future<({Uint8List png, List<int> rect})?> _draw(
    List<(OverlayItem, Rect, TextPainter?)> placed,
    Map<String, ui.Image> images,
    Rect canvasRect,
  ) async {
    Rect? bounds;
    for (final (_, r, _) in placed) {
      bounds = bounds == null ? r : bounds.expandToInclude(r);
    }
    bounds = bounds?.intersect(canvasRect);
    if (bounds == null || bounds.width < 1 || bounds.height < 1) return null;
    final cut = Rect.fromLTRB(
      bounds.left.floorToDouble(),
      bounds.top.floorToDouble(),
      bounds.right.ceilToDouble(),
      bounds.bottom.ceilToDouble(),
    );
    final recorder = ui.PictureRecorder();
    final canvas = Canvas(recorder)..translate(-cut.left, -cut.top);
    final paint = Paint()
      ..filterQuality = FilterQuality.high
      ..isAntiAlias = true;
    for (final (i, r, painter) in placed) {
      if (painter != null) {
        final pad = i.size * canvasRect.height * 0.25;
        painter.paint(canvas, r.topLeft + Offset(pad, pad));
      } else {
        final im = images[i.file]!;
        canvas.drawImageRect(im, Rect.fromLTWH(0, 0, im.width.toDouble(), im.height.toDouble()), r, paint);
      }
    }
    final data = await drawingBytes(recorder, cut.width.toInt(), cut.height.toInt());
    if (data == null) return null;
    return (
      png: data.buffer.asUint8List(),
      rect: [cut.left.toInt(), cut.top.toInt(), cut.width.toInt(), cut.height.toInt()],
    );
  }

  /// "Powered by Destinova" with the app's icon, in the app's look (its dark panels, lime accent and Inter), which the
  /// stream shows for a few seconds every five minutes, sliding in with a shine (StreamPicture in
  /// ios/Broadcast/SampleHandler.swift): a PNG and where it goes, at the bottom right.
  static Future<({Uint8List png, List<int> rect})?> renderBadge(int width, int height) async {
    ui.Image? icon;
    TextPainter? top, name;
    try {
      final data = await rootBundle.load('assets/icon/icon.png');
      icon = await _decode(data.buffer.asUint8List());
      const accent = Color(0xFFC9F569);
      final h = (math.min(width, height) * 0.082).roundToDouble();
      final pad = (h * 0.2).roundToDouble();
      final shadow = (h * 0.3).roundToDouble(); // room for the soft shadow around the card
      final iconSize = h - pad * 2;
      top = TextPainter(
        text: TextSpan(
          text: 'POWERED BY',
          style: TextStyle(
            fontFamily: 'Inter',
            fontSize: h * 0.17,
            fontWeight: FontWeight.w600,
            letterSpacing: h * 0.03,
            color: const Color(0x99FFFFFF),
            height: 1,
          ),
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      name = TextPainter(
        text: TextSpan(
          text: 'Destinova',
          style: TextStyle(
            fontFamily: 'Inter',
            fontSize: h * 0.34,
            fontWeight: FontWeight.w800,
            letterSpacing: -h * 0.005,
            color: const Color(0xFFFFFFFF),
            height: 1,
          ),
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      final gap = h * 0.07;
      final textW = math.max(top.width, name.width);
      final cardW = (pad + iconSize + pad * 0.9 + textW + pad * 1.4).ceilToDouble();
      final w = cardW + shadow * 2, fullH = h + shadow * 2;
      final card = Rect.fromLTWH(shadow, shadow, cardW, h);
      final radius = Radius.circular(h * 0.3);
      final shape = RRect.fromRectAndRadius(card, radius);
      final recorder = ui.PictureRecorder();
      final canvas = Canvas(recorder);
      // Soft shadow, then the card: the app's dark panel, a faint lime glow from the left, and a thin accent edge.
      canvas.drawRRect(
        shape.shift(Offset(0, h * 0.06)),
        Paint()
          ..color = const Color(0x8C000000)
          ..maskFilter = MaskFilter.blur(BlurStyle.normal, h * 0.12),
      );
      canvas.drawRRect(shape, Paint()..color = const Color(0xEB151619));
      canvas.drawRRect(
        shape,
        Paint()
          ..shader = ui.Gradient.linear(
            card.centerLeft,
            card.centerRight,
            [accent.withValues(alpha: 0.16), accent.withValues(alpha: 0)],
            [0, 0.55],
          ),
      );
      canvas.drawRRect(
        shape.deflate(0.5),
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = math.max(1, h * 0.018)
          ..shader = ui.Gradient.linear(card.topLeft, card.bottomRight, [
            accent.withValues(alpha: 0.55),
            const Color(0x26FFFFFF),
          ]),
      );
      // The icon, with rounded corners like the app's.
      final iconRect = Rect.fromLTWH(card.left + pad, card.top + pad, iconSize, iconSize);
      canvas.save();
      canvas.clipRRect(RRect.fromRectAndRadius(iconRect, Radius.circular(iconSize * 0.26)));
      canvas.drawImageRect(
        icon,
        Rect.fromLTWH(0, 0, icon.width.toDouble(), icon.height.toDouble()),
        iconRect,
        Paint()..filterQuality = FilterQuality.high,
      );
      canvas.restore();
      final textX = iconRect.right + pad * 0.9;
      final textTop = card.top + (h - top.height - gap - name.height) / 2;
      top.paint(canvas, Offset(textX, textTop));
      name.paint(canvas, Offset(textX, textTop + top.height + gap));
      final png = await drawingBytes(recorder, w.ceil(), fullH.ceil());
      if (png == null) return null;
      final margin = (math.min(width, height) * 0.035).round();
      return (
        png: png.buffer.asUint8List(),
        rect: [
          width - margin - w.ceil() + shadow.toInt(),
          height - margin - fullH.ceil() + shadow.toInt(),
          w.ceil(),
          fullH.ceil(),
        ],
      );
    } catch (_) {
      return null;
    } finally {
      icon?.dispose();
      top?.dispose();
      name?.dispose();
    }
  }

  static Future<ui.Image> _decode(Uint8List bytes) async {
    final codec = await ui.instantiateImageCodec(bytes);
    return takeFirstFrame(codec);
  }
}

/// A VDO.Ninja link to a webcam (the view link, https://vdo.ninja/?view=abc, or the sender's ?push=abc): the stream
/// connects to VDO.Ninja itself and plays the camera live (StreamCamera in ios/Broadcast/SampleHandler.swift).
class VdoNinjaLink {
  const VdoNinjaLink({required this.url, required this.view, required this.password});

  final String url;

  /// The camera's stream id.
  final String view;

  /// The link's password: VDO.Ninja's own default when it has none, '' when it's turned off (&password=false).
  final String password;

  static const defaultPassword = 'someEncryptionKey123';

  static VdoNinjaLink? parse(String text) {
    var address = text.trim();
    if (!address.contains('://')) address = 'https://$address';
    final uri = Uri.tryParse(address);
    if (uri == null ||
        !const ['http', 'https'].contains(uri.scheme) ||
        !(uri.host == 'vdo.ninja' || uri.host.endsWith('.vdo.ninja'))) {
      return null;
    }
    final q = uri.queryParameters;
    final view = q['view'] ?? q['v'] ?? q['push'] ?? q['streamid'] ?? q['permaid'] ?? '';
    // A view link may name several cameras (view=a,b): the first.
    final id = view.split(',').first.trim();
    if (id.isEmpty || !RegExp(r'^[\w-]+$').hasMatch(id)) return null;
    final pw = q['password'] ?? q['pass'] ?? q['pw'] ?? q['p'];
    final password = pw == null || pw.isEmpty
        ? defaultPassword
        : const ['false', '0', 'off', 'no'].contains(pw.toLowerCase())
        ? ''
        : pw;
    return VdoNinjaLink(url: address, view: id, password: password);
  }
}
