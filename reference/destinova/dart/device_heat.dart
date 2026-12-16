// Phone heat from iOS ProcessInfo or Android PowerManager, via the
// "destinova/device" channel, and the app's own processor and memory use for the performance report there.
//
// While the device is hot (iOS says "serious" or "critical", when it starts slowing everything down), the app does
// less until it cools down again: lighter noise removal on iOS, the smallest copy of any stream
// you watch, who's talking checked less often, and no animations (the snow included). Nothing is saved: everything
// goes back by itself.
import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart' show RendererBinding;
import 'package:flutter/scheduler.dart' show SchedulerBinding;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' show AppLifecycleListener;

import 'audio_mode.dart' show isAndroid, isIOS;

class DeviceHeat {
  DeviceHeat._();

  static const _channel = MethodChannel('destinova/device');

  /// Normalized thermal state: 0 normal, 1 warm (fair), 2 hot (serious), 3 very hot (critical).
  static final state = ValueNotifier<int>(0);

  /// Hot enough that the app does less (see above).
  static bool get hot => state.value >= 2;

  /// Both Standard (0) and the iPhone default (2) run DeepFilterNet on every 10 ms block.
  /// Keep RNNoise alone while iOS reports serious or critical heat.
  static int micEngine(int selected) => hot ? 1 : selected;

  static String nameOf(int s) => const ['normal', 'warm', 'hot', 'very hot'][s.clamp(0, 3)];

  static bool _started = false;

  // PowerManager has seven states. Only severe or worse pauses decorative work.
  static int androidLevel(int status) => switch (status) {
    1 || 2 => 1,
    3 => 2,
    4 || 5 || 6 => 3,
    _ => 0,
  };

  static int? androidReading;

  static void _update(int raw) {
    final level = isAndroid ? androidLevel(raw) : raw;
    if (isAndroid) androidReading = level;
    state.value = level;
  }

  /// Listen for thermal transitions on phones without polling.
  static void start() {
    if ((!isIOS && !isAndroid) || _started) return;
    _started = true;
    _channel.setMethodCallHandler((call) async {
      if (call.method == 'thermal' && call.arguments is int) _update(call.arguments as int);
      if (call.method == 'redraw') redraw();
    });
    if (isIOS) AppLifecycleListener(onResume: redraw);
    unawaited(
      _channel
          .invokeMethod<int>('thermal')
          .then((s) {
            if (s != null) _update(s);
          })
          .catchError((Object e) => debugPrint('Device heat: $e')),
    );
  }

  static final _redraws = <Timer>[];

  /// Draws the whole screen again, now and a few times shortly after. Coming back to the app or taking a screenshot
  /// (iOS takes its own picture of the app for both) could leave only the dark background showing until something on
  /// the screen changed: a fresh frame puts everything back.
  static void redraw() {
    void frame() {
      for (final view in RendererBinding.instance.renderViews) {
        view.markNeedsPaint();
      }
      SchedulerBinding.instance.scheduleForcedFrame();
    }

    // Flutter resume and the native activation callback often arrive in the same frame.
    // Keep an immediate repaint and just one set of follow-up frames.
    for (final timer in _redraws) {
      timer.cancel();
    }
    _redraws.clear();
    frame();
    for (final ms in const [150, 600, 1500]) {
      _redraws.add(Timer(Duration(milliseconds: ms), frame));
    }
  }

  /// The app's processor time so far in seconds (user + system), its memory in MB and the thermal state; null where
  /// it can't be read.
  static Future<({double cpuSeconds, double? memoryMb, int thermal})?> usage() async {
    if (!isIOS) return null;
    try {
      final got = await _channel.invokeMapMethod<String, Object?>('usage');
      final cpu = got?['cpuSeconds'];
      if (got == null || cpu is! num) return null;
      final thermal = got['thermal'];
      if (thermal is int) state.value = thermal;
      final memory = got['memoryMb'];
      return (
        cpuSeconds: cpu.toDouble(),
        memoryMb: memory is num ? memory.toDouble() : null,
        thermal: thermal is int ? thermal : state.value,
      );
    } catch (e) {
      debugPrint('Device usage: $e');
      return null;
    }
  }

  /// The device's model ("iPad13,8"), for the report.
  static Future<String?> model() async {
    if (!isIOS) return null;
    try {
      return await _channel.invokeMethod<String>('model');
    } catch (_) {
      return null;
    }
  }
}
